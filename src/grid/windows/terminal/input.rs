//! Route Neovim's terminal escape keys, review motions and VT input to their owners.

use super::{Events, Terminal, view::text_point};
use crate::ui::keys::normal_character;
use alacritty_terminal::{
    grid::{Dimensions, Scroll},
    index::{Column, Line, Point, Side},
    selection::{Selection, SelectionType},
    term::{Term, TermMode, cell::LineLength},
    vi_mode::{ViModeCursor, ViMotion},
};
use gpui::{Keystroke, Modifiers};
use nanobug::vim::{RegisterKind, SequenceHint};

/// Result of handling a native terminal key.
pub(in crate::grid) enum KeyResult {
    /// IME or the native character callback owns this printable key.
    Text,
    /// Key handled by the terminal.
    Consume,
    /// Delegate an Ex prompt to the normal editor's parser.
    Command,
    /// Run a search or character-find motion in the buffer's ordinary Vim model.
    Search { key: char, count: Option<usize> },
    /// Copy terminal text to the clipboard and preserve its shape for Vim puts.
    Copy(String, RegisterKind),
    /// Paste native clipboard text into the terminal.
    Paste,
    /// Remove an exited terminal buffer.
    Close,
}

/// How a Normal-mode motion delimits the range copied by `y`.
#[derive(Clone, Copy)]
enum MotionRange {
    Exclusive,
    Inclusive,
    Lines,
}

impl Terminal {
    /// Describe the pending escape or movement family to the existing delayed hint panel.
    pub(in crate::grid) fn sequence_hint(&self) -> Option<SequenceHint> {
        if self.escape && self.accepts_text() {
            Some(SequenceHint {
                prefix: "Ctrl+\\".into(),
                group: "terminal.group",
                continuations: vec![
                    ("Ctrl+n", "terminal.normal_key", false),
                    ("Ctrl+o", "terminal.once_key", false),
                ],
            })
        } else if self.goto {
            Some(SequenceHint {
                prefix: "g".into(),
                group: "vim_hint.goto_group",
                continuations: vec![("g", "vim_hint.first_line", false)],
            })
        } else {
            None
        }
    }

    /// Discard partial terminal commands without changing the current input mode.
    pub(in crate::grid) fn clear_prefix(&mut self) {
        self.escape = false;
        self.goto = false;
        self.count = None;
        self.yank = None;
    }

    /// Return whether finishing a temporary Normal command resumed live input.
    pub(in crate::grid) fn finish_normal(&mut self) -> bool {
        if std::mem::take(&mut self.once) {
            self.set_input(true);
            return self.accepts_text();
        }
        false
    }

    /// Consume a standalone Normal count for the shared Ctrl+w parser.
    pub(in crate::grid) fn take_window_count(&mut self) -> Option<Option<usize>> {
        (!self.goto && self.yank.is_none() && !self.accepts_text()).then(|| self.count.take())
    }

    /// Enter Terminal-Normal mode and stop positioning around the live PTY cursor.
    pub(in crate::grid) fn enter_normal(&mut self) {
        self.escape = false;
        self.once = false;
        if self.input {
            self.set_input(false);
            let session = self.session.clone();
            let term = session.screen.lock();
            self.goto_review(&term, term.grid().cursor.point);
        }
    }

    /// Enter live Terminal input mode and move the viewport to the child.
    pub(in crate::grid) fn enter_input(&mut self) {
        self.clear_prefix();
        self.once = false;
        self.set_input(true);
    }

    /// Dispatch a `key` either to the active child or through the terminal review mode.
    pub(in crate::grid) fn key(&mut self, key: &Keystroke) -> KeyResult {
        if self.accepts_text() {
            return self.input_key(key);
        }
        self.normal_key(key)
    }

    /// Handle the editor's mode switches and send other input keys to the child.
    fn input_key(&mut self, key: &Keystroke) -> KeyResult {
        if key.key == "escape" && key.modifiers == Modifiers::default() {
            self.enter_normal();
            return KeyResult::Consume;
        }
        let ctrl = key.modifiers
            == (Modifiers {
                control: true,
                ..Modifiers::default()
            });
        if std::mem::take(&mut self.escape) {
            if ctrl && matches!(key.key.as_str(), "n" | "o") {
                self.enter_normal();
                self.once = key.key == "o";
                return KeyResult::Consume;
            }
        } else if ctrl && key.key == "\\" {
            self.escape = true;
            return KeyResult::Consume;
        }
        if key.key == "v"
            && key.modifiers
                == (Modifiers {
                    control: true,
                    shift: true,
                    ..Modifiers::default()
                })
        {
            return KeyResult::Paste;
        }
        let mode = *self.session.screen.lock().mode();
        if let Some(bytes) = vt_key(key, mode) {
            self.write(bytes);
            KeyResult::Consume
        } else {
            KeyResult::Text
        }
    }

    /// Review PTY scrollback using the window's Normal-mode cursor.
    fn normal_key(&mut self, key: &Keystroke) -> KeyResult {
        let raw = key.key.as_str();
        let ctrl = key.modifiers
            == (Modifiers {
                control: true,
                ..Modifiers::default()
            });
        let plain = key.modifiers == Modifiers::default();
        let ch = normal_character(key);
        let normal = ch.as_deref().unwrap_or(raw);
        if let [b @ b'0'..=b'9'] = normal.as_bytes()
            && (plain || key.modifiers.shift && ch.is_some())
            && (*b != b'0' || self.count.is_some())
        {
            self.count = Some((self.count.unwrap_or(0) * 10 + usize::from(*b - b'0')).min(9999));
            return KeyResult::Consume;
        }
        let goto = std::mem::take(&mut self.goto);
        if !goto {
            if ch.as_deref() == Some("g") {
                self.goto = true;
                return KeyResult::Consume;
            }
            if self.yank.is_none() && self.selection.is_none() && ch.as_deref() == Some("y") {
                self.yank = Some(self.count.take());
                return KeyResult::Consume;
            }
        }
        let yank = self.yank.take();
        let count = match (yank.flatten(), self.count.take()) {
            (Some(first), Some(second)) => Some((first * second).min(9999)),
            (first, second) => first.or(second),
        };
        let n = count.unwrap_or(1);
        if !goto && yank.is_none() {
            if let Some(
                key @ ('/' | '?' | 'n' | 'N' | '*' | '#' | 'f' | 'F' | 't' | 'T' | ';' | ','),
            ) = ch.as_deref().and_then(|text| text.chars().next())
            {
                return KeyResult::Search { key, count };
            }
            if matches!(ch.as_deref(), Some("i" | "I" | "a" | "A")) {
                if self.exited() {
                    return KeyResult::Close;
                }
                self.enter_input();
                return KeyResult::Consume;
            }
            if ch.as_deref() == Some(":") {
                return KeyResult::Command;
            }
        }
        let mut copied = None;
        {
            let session = self.session.clone();
            let mut term = session.screen.lock();
            self.sync_review(&term);
            let origin = self.review_point(&term);
            let mut range = None;
            if (goto && ch.as_deref() == Some("g")) || (!goto && ch.as_deref() == Some("G")) {
                let top = term.topmost_line();
                let bottom = term.bottommost_line();
                let line = count.map_or(if goto { top } else { bottom }, |count| {
                    (top + count.saturating_sub(1) as i32).min(bottom)
                });
                self.goto_review(&term, Point::new(line, Column(0)));
                self.motion_review(&mut term, ViMotion::FirstOccupied);
                range = Some(MotionRange::Lines);
            } else if !goto && yank.is_some() && ch.as_deref() == Some("y") {
                if let Some(last) =
                    text_point(&term, Point::new(term.bottommost_line(), Column(0)), false)
                {
                    let mut end = term.line_search_right(origin);
                    for _ in 1..n {
                        if end.line >= last.line {
                            break;
                        }
                        end = term.line_search_right(Point::new(end.line + 1, Column(0)));
                    }
                    let mut selection = Selection::new(SelectionType::Lines, origin, Side::Left);
                    selection.update(end, Side::Right);
                    copied = copy_selection(&mut term, selection);
                }
            } else {
                let motion = review_motion(goto, ctrl, normal)
                    .filter(|_| !key.modifiers.modified() || ctrl || ch.is_some());
                if let Some((motion, kind)) = motion {
                    range = Some(kind);
                    for step in 1..=n {
                        let before = self.review_point(&term);
                        let target = self.motion_review(&mut term, motion);
                        // Vim's final operator-w stops at the end of the word's logical line.
                        if step == n
                            && yank.is_some()
                            && matches!(motion, ViMotion::SemanticRight | ViMotion::WordRight)
                        {
                            let edge = term.line_search_right(before);
                            if target.line > edge.line
                                || target.column >= term.grid()[target.line].line_length()
                            {
                                self.goto_review(&term, edge);
                                range = Some(MotionRange::Inclusive);
                            }
                        }
                    }
                } else if !goto && yank.is_none() {
                    let page = self.view_rows(&term);
                    let scroll = match (ctrl, raw) {
                        (true, "b") | (false, "pageup") => Some(page),
                        (true, "f") | (false, "pagedown") => Some(page),
                        (true, "u" | "d") => Some((page / 2).max(1)),
                        (true, "y" | "e") => Some(1),
                        _ => None,
                    };
                    if let Some(step) = scroll {
                        let up = matches!(raw, "b" | "pageup" | "u" | "y");
                        let delta = step.saturating_mul(n).min(isize::MAX as usize) as isize;
                        self.scroll_review(&term, if up { -delta } else { delta });
                    } else if plain && raw == "escape" {
                        self.selection = None;
                    } else if matches!(ch.as_deref(), Some("v" | "V")) || ctrl && raw == "v" {
                        let ty = match ch.as_deref() {
                            Some("V") => SelectionType::Lines,
                            Some("v") => SelectionType::Simple,
                            _ => SelectionType::Block,
                        };
                        let point = self.review_point(&term);
                        self.selection = match self.selection.take() {
                            _ if term.grid()[point.line].line_length().0 == 0 => None,
                            Some(previous) if previous.ty == ty => None,
                            Some(mut previous) => {
                                previous.ty = ty;
                                previous.include_all();
                                Some(previous)
                            }
                            _ => {
                                let mut selection = Selection::new(ty, point, Side::Left);
                                selection.include_all();
                                Some(selection)
                            }
                        };
                    } else if ch.as_deref() == Some("y") {
                        if let Some(selection) = self.selection.take()
                            && let Some(span) = selection.to_range(&term)
                        {
                            copied = copy_selection(&mut term, selection);
                            self.goto_review(&term, span.start);
                        }
                    } else if self.exited() && plain && raw == "enter" {
                        return KeyResult::Close;
                    }
                }
            }
            if (yank.is_some() || ch.as_deref() == Some("Y"))
                && let Some(range) = range
                && term.grid()[origin.line].line_length().0 != 0
            {
                let end = self.review_point(&term);
                let ty = if matches!(range, MotionRange::Lines) {
                    SelectionType::Lines
                } else {
                    SelectionType::Simple
                };
                let mut selection = Selection::new(ty, origin.min(end), Side::Left);
                let side = if matches!(range, MotionRange::Exclusive) {
                    Side::Left
                } else {
                    Side::Right
                };
                selection.update(origin.max(end), side);
                copied = copy_selection(&mut term, selection);
                self.goto_review(&term, origin);
            }
        }
        self.finish_normal();
        copied.unwrap_or(KeyResult::Consume)
    }

    /// Apply `motion` and return its grid destination before clamping it to visible text.
    fn motion_review(&mut self, term: &mut Term<Events>, motion: ViMotion) -> Point {
        let vertical = matches!(motion, ViMotion::Up | ViMotion::Down);
        let desired = self
            .review_column
            .unwrap_or_else(|| self.review_point(term).column);
        let (point, motion) = match motion {
            ViMotion::High | ViMotion::Middle | ViMotion::Low => {
                let height = self.view_rows(term);
                let first = self.target_top(term);
                let (high, low) = self.review_cursor_rows(term);
                let row = match motion {
                    ViMotion::High => high,
                    ViMotion::Middle => term.topmost_line() + (first + (height - 1) / 2) as i32,
                    _ => low,
                };
                (Point::new(row, Column(0)), ViMotion::FirstOccupied)
            }
            motion => (self.review_point(term), motion),
        };
        let mut point = ViModeCursor::new(point).motion(term, motion).point;
        if vertical {
            point.column = desired;
        }
        // Alacritty's motion updates its own grid offset. Nanobug scrolls each view independently.
        term.grid_mut().scroll_display(Scroll::Bottom);
        self.goto_review(term, point);
        if vertical {
            self.review_column = Some(desired);
        } else if matches!(motion, ViMotion::Last) {
            self.review_column = Some(Column(usize::MAX));
        }
        point
    }

    /// Move the review caret to a clicked cell in the visible terminal.
    pub(in crate::grid) fn click(&mut self, column: usize, row: usize) {
        self.enter_normal();
        let session = self.session.clone();
        let term = session.screen.lock();
        self.sync_review(&term);
        let first = term.topmost_line() + self.scroll.y().first_cell() as i32;
        let row = Line((first.0 + row as i32).min(term.bottommost_line().0));
        let column = Column(
            self.scroll
                .x()
                .first_cell()
                .saturating_add(column)
                .min(term.last_column().0),
        );
        self.goto_review(&term, Point::new(row, column));
    }
}

/// Map review keys to Alacritty grid motions and Vim's corresponding yank range.
fn review_motion(goto: bool, ctrl: bool, key: &str) -> Option<(ViMotion, MotionRange)> {
    use MotionRange::{Exclusive, Inclusive, Lines};
    use ViMotion::*;
    if goto {
        return match (ctrl, key) {
            (false, "e") => Some((SemanticLeftEnd, Inclusive)),
            (false, "E") => Some((WordLeftEnd, Inclusive)),
            _ => None,
        };
    }
    Some(match (ctrl, key) {
        (false, "h" | "left" | "backspace") | (true, "h") => (Left, Exclusive),
        (false, "j" | "down") | (true, "n") => (Down, Lines),
        (false, "k" | "up") | (true, "p") => (Up, Lines),
        (false, "l" | "right") => (Right, Exclusive),
        (false, "0" | "home") => (First, Exclusive),
        (false, "$" | "end" | "Y") => (Last, Inclusive),
        (false, "^") => (FirstOccupied, Exclusive),
        (false, "w") => (SemanticRight, Exclusive),
        (false, "b") => (SemanticLeft, Exclusive),
        (false, "e") => (SemanticRightEnd, Inclusive),
        (false, "W") => (WordRight, Exclusive),
        (false, "B") => (WordLeft, Exclusive),
        (false, "E") => (WordRightEnd, Inclusive),
        (false, "H") => (High, Lines),
        (false, "M") => (Middle, Lines),
        (false, "L") => (Low, Lines),
        (false, "%") => (Bracket, Inclusive),
        (false, "{") => (ParagraphUp, Exclusive),
        (false, "}") => (ParagraphDown, Exclusive),
        _ => return None,
    })
}

/// Extract a view's selection without leaking it into the shared emulator or other views.
fn copy_selection(term: &mut Term<Events>, selection: Selection) -> Option<KeyResult> {
    let kind = match selection.ty {
        SelectionType::Lines => RegisterKind::Line,
        SelectionType::Block => {
            let range = selection.to_range(term)?;
            RegisterKind::Block(range.end.column.0 - range.start.column.0 + 1)
        }
        _ => RegisterKind::Character,
    };
    let previous = term.selection.replace(selection);
    let text = term.selection_to_string();
    term.selection = previous;
    text.map(|text| KeyResult::Copy(text, kind))
}

/// Translate a native non-text `key` into terminal bytes for the current VT `mode`.
fn vt_key(key: &Keystroke, mode: TermMode) -> Option<Vec<u8>> {
    let raw = key.key.as_str();
    let mods = key.modifiers;
    let app = mode.contains(TermMode::APP_CURSOR);
    let tail = match raw {
        "up" => Some('A'),
        "down" => Some('B'),
        "right" => Some('C'),
        "left" => Some('D'),
        "home" => Some('H'),
        "end" => Some('F'),
        "f1" => Some('P'),
        "f2" => Some('Q'),
        "f3" => Some('R'),
        "f4" => Some('S'),
        _ => None,
    };
    let modifier = 1 + u8::from(mods.shift) + 2 * u8::from(mods.alt) + 4 * u8::from(mods.control);
    if let Some(tail) = tail {
        return Some(if modifier > 1 {
            format!("\x1b[1;{modifier}{tail}").into_bytes()
        } else if app || matches!(tail, 'P'..='S') {
            format!("\x1bO{tail}").into_bytes()
        } else {
            format!("\x1b[{tail}").into_bytes()
        });
    }
    let csi = match raw {
        "insert" => 2,
        "delete" => 3,
        "pageup" => 5,
        "pagedown" => 6,
        "f5" => 15,
        "f6" => 17,
        "f7" => 18,
        "f8" => 19,
        "f9" => 20,
        "f10" => 21,
        "f11" => 23,
        "f12" => 24,
        _ => 0,
    };
    if csi != 0 {
        return Some(if modifier > 1 {
            format!("\x1b[{csi};{modifier}~").into_bytes()
        } else {
            format!("\x1b[{csi}~").into_bytes()
        });
    }
    if raw == "tab" && mods.shift {
        return Some(b"\x1b[Z".to_vec());
    }
    let mut bytes = match raw {
        "enter" => vec![b'\r'],
        "tab" => vec![b'\t'],
        "escape" => vec![0x1b],
        "backspace" => vec![0x7f],
        _ if mods.control => {
            let value = match raw.as_bytes() {
                [b @ (b'a'..=b'z')] => b & 0x1f,
                [b @ (b'['..=b'_')] => b & 0x1f,
                b" " | b"space" | b"2" | b"@" => 0,
                b"6" => 0x1e,
                b"-" => 0x1f,
                _ => return None,
            };
            vec![value]
        }
        _ if mods.alt && !mods.platform => {
            let mut printable = key.clone();
            printable.modifiers.alt = false;
            normal_character(&printable)?.into_bytes()
        }
        _ => return None,
    };
    if mods.alt {
        bytes.insert(0, 0x1b);
    }
    Some(bytes)
}
