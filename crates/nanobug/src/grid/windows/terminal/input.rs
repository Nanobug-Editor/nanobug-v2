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
use gpui::Keystroke;
use nanobug::vim::RegisterKind;

/// Result of handling a native terminal key.
pub(in crate::grid) enum KeyResult {
    /// IME or the native character callback owns this printable key.
    Text,
    /// Key handled by the terminal.
    Consume,
    /// Copy terminal text to the clipboard and preserve its shape for Vim puts.
    Copy(String, RegisterKind),
}

/// How a Normal-mode motion delimits the range copied by `y`.
#[derive(Clone, Copy)]
enum MotionRange {
    Exclusive,
    Inclusive,
    Lines,
}

impl Terminal {
    /// Convert a fractional wheel sample into whole rows without leaving live input.
    pub(in crate::grid) fn take_wheel_rows(&mut self, delta: f32) -> isize {
        self.wheel_rows += delta;
        let rows = self.wheel_rows.trunc() as isize;
        self.wheel_rows -= rows as f32;
        rows
    }

    /// Resolve wheel reversals from the visible row, then move the same caret as keyboard review.
    pub(in crate::grid) fn wheel_review(&mut self, rows: isize, now: f64) {
        self.clear_prefix();
        self.enter_normal();
        let session = self.session.clone();
        let term = session.screen.lock();
        self.sync_review(&term);
        let point = self.review_point(&term);
        let height = self.view_rows(&term);
        let scroll = self.scroll.y_mut();
        scroll.track_rows(
            nanobug::animation::scroll::ScrollInput::Wheel(rows),
            None,
            height,
            term.total_lines(),
            now,
        );
        let target = scroll.target();
        self.review_at_top(&term, point, target);
    }

    /// Discard partial terminal commands without changing the current input mode.
    pub(in crate::grid) fn clear_prefix(&mut self) {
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
        (self.yank.is_none() && !self.accepts_text()).then(|| self.count.take())
    }

    /// Enter Terminal-Normal mode and stop positioning around the live PTY cursor.
    pub(in crate::grid) fn enter_normal(&mut self) {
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

    pub(in crate::grid) fn enter_once(&mut self) {
        self.enter_normal();
        self.once = true;
    }

    pub(in crate::grid) fn pending_copy(&self) -> bool {
        self.yank.is_some()
    }

    pub(in crate::grid) fn send_escape(&self) {
        self.write(vec![0x1b]);
    }

    /// Only PTY bytes and numeric motion counts bypass command resolution.
    pub(in crate::grid) fn raw_key(&mut self, key: &Keystroke) -> KeyResult {
        if self.accepts_text() {
            let mode = *self.session.screen.lock().mode();
            if let Some(bytes) = vt_key(key, mode) {
                self.write(bytes);
                return KeyResult::Consume;
            }
            return KeyResult::Text;
        }
        let ch = normal_character(key);
        if let Some([b @ b'0'..=b'9']) = ch.as_deref().map(str::as_bytes)
            && (*b != b'0' || self.count.is_some())
        {
            self.count = Some((self.count.unwrap_or(0) * 10 + usize::from(*b - b'0')).min(9999));
            return KeyResult::Consume;
        }
        self.clear_prefix();
        self.finish_normal();
        KeyResult::Consume
    }

    pub(in crate::grid) fn counting(&self) -> bool {
        self.count.is_some()
    }

    /// Apply the semantic motion to scrollback. Counts before and after a
    /// copy operator multiply just as they do for other review motions.
    pub(in crate::grid) fn review(&mut self, action: &str, count: Option<usize>) -> KeyResult {
        if let Some(count) = count {
            self.count = Some(count);
        }
        if action == "copy" && self.yank.is_none() && self.selection.is_none() {
            self.yank = Some(self.count.take());
            return KeyResult::Consume;
        }
        let yank = self.yank.take();
        let count = match (yank.flatten(), self.count.take()) {
            (Some(first), Some(second)) => Some((first * second).min(9999)),
            (first, second) => first.or(second),
        };
        let n = count.unwrap_or(1);
        let mut copied = None;
        {
            let session = self.session.clone();
            let mut term = session.screen.lock();
            self.sync_review(&term);
            let origin = self.review_point(&term);
            let mut range = None;
            if matches!(action, "first" | "last") {
                let top = term.topmost_line();
                let bottom = term.bottommost_line();
                let line = count.map_or(if action == "first" { top } else { bottom }, |count| {
                    (top + count.saturating_sub(1) as i32).min(bottom)
                });
                self.goto_review(&term, Point::new(line, Column(0)));
                self.motion_review(&mut term, ViMotion::FirstOccupied);
                range = Some(MotionRange::Lines);
            } else if yank.is_some() && action == "copy" {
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
                let motion = review_motion(action);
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
                } else if yank.is_none() {
                    let page = self.view_rows(&term);
                    let scroll = match action {
                        "page_up" | "page_down" => Some(page),
                        "half_up" | "half_down" => Some((page / 2).max(1)),
                        "line_up" | "line_down" => Some(1),
                        _ => None,
                    };
                    if let Some(step) = scroll {
                        let up = action.ends_with("_up");
                        let delta = step.saturating_mul(n).min(isize::MAX as usize) as isize;
                        self.scroll_review(&term, if up { -delta } else { delta });
                    } else if action == "clear" {
                        self.selection = None;
                    } else if matches!(action, "characters" | "lines" | "block") {
                        let ty = match action {
                            "lines" => SelectionType::Lines,
                            "characters" => SelectionType::Simple,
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
                    } else if action == "copy"
                        && let Some(selection) = self.selection.take()
                        && let Some(span) = selection.to_range(&term)
                    {
                        copied = copy_selection(&mut term, selection);
                        self.goto_review(&term, span.start);
                    }
                }
            }
            if (yank.is_some() || action == "to_end")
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
        self.clear_prefix();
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

/// Return the range used when a copy operator precedes the motion.
fn review_motion(action: &str) -> Option<(ViMotion, MotionRange)> {
    use MotionRange::{Exclusive, Inclusive, Lines};
    use ViMotion::*;
    Some(match action {
        "left" => (Left, Exclusive),
        "down" => (Down, Lines),
        "up" => (Up, Lines),
        "right" => (Right, Exclusive),
        "line_start" => (First, Exclusive),
        "line_end" | "to_end" => (Last, Inclusive),
        "first_text" => (FirstOccupied, Exclusive),
        "word" => (SemanticRight, Exclusive),
        "back_word" => (SemanticLeft, Exclusive),
        "word_end" => (SemanticRightEnd, Inclusive),
        "back_word_end" => (SemanticLeftEnd, Inclusive),
        "token" => (WordRight, Exclusive),
        "back_token" => (WordLeft, Exclusive),
        "token_end" => (WordRightEnd, Inclusive),
        "back_token_end" => (WordLeftEnd, Inclusive),
        "high" => (High, Lines),
        "middle" => (Middle, Lines),
        "low" => (Low, Lines),
        "bracket" => (Bracket, Inclusive),
        "paragraph_up" => (ParagraphUp, Exclusive),
        "paragraph_down" => (ParagraphDown, Exclusive),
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
