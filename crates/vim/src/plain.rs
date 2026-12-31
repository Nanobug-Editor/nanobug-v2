//! Nonmodal editing shares the document, mark tracking and undo tree with Vim.

mod find;

use super::{Action, Mode, Register, ScreenMotion, ScreenMotionResolver, Vim};
use nanobug_document::HistoryPosition;
use std::ops::Range;

#[derive(Default)]
pub(super) struct State {
    // Keep both inclusive endpoints and the virtual display column intact until
    // the user actually edits or changes the selection.
    retained: Option<Mode>,
    /// Ordinary selections use two insertion positions and exclude the upper end.
    pub(super) exclusive: bool,
    typing: Option<(HistoryPosition, usize)>,
    last_query: String,
}

/// Motions are semantic, independent of the user's platform shortcuts.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlainMotion {
    Left,
    Right,
    Home,
    End,
    Up,
    Down,
    PageUp,
    PageDown,
    WordLeft,
    WordRight,
    DocumentStart,
    DocumentEnd,
}

impl Vim {
    /// True even while a nonmodal find field owns input.
    pub fn is_plain(&self) -> bool {
        self.plain.is_some()
    }

    /// Visual shape exposed to drawing, target capture and clipboard operations.
    pub fn selection_mode(&self) -> Option<Mode> {
        if let Some(state) = &self.plain {
            state.retained.or(state.exclusive.then_some(Mode::Visual))
        } else {
            self.mode.is_visual().then_some(self.mode)
        }
    }

    /// Switch this view without replaying a counted insertion, moving the caret
    /// or converting an incomplete command into a recorded change.
    pub fn set_vim_enabled(&mut self, enabled: bool, register: &mut Register) {
        if enabled == self.plain.is_none() {
            return;
        }
        if let Some(origin) = self.command_menu_origin.take() {
            self.restore_menu_origin(origin);
        }
        let selection = self.selection_mode();
        if self.plain.as_ref().is_some_and(|state| state.exclusive) {
            if self.doc.cursor > self.anchor {
                self.doc.cursor = self.doc.previous(self.doc.cursor);
            } else {
                self.anchor = self.doc.previous(self.anchor);
            }
        }
        // The mode switch owns the caret. Cancelling a parser request must
        // not first return to an insertion point beyond the last character.
        self.insert_resume = None;
        self.cancel_pending();
        self.stop_deferred_replay();
        self.g.select = false;
        self.g.ex_mode = false;
        self.ex_failed = false;
        self.plain = (!enabled).then_some(State {
            retained: selection,
            ..State::default()
        });
        self.mode = if enabled {
            selection.unwrap_or(Mode::Normal)
        } else {
            Mode::Plain
        };
        self.insert = Default::default();
        self.command.clear();
        self.command_pos = 0;
        self.command_prompt = Default::default();
        self.command_selection = None;
        self.command_menu_origin = None;
        self.expression_prompt = None;
        self.ex_lines = None;
        self.ex_line_input = None;
        self.filter_range = None;
        self.clear_ex_message();
        register.recording = None;
        register.ex_recording = None;
        if !enabled {
            register.input_maps.take_redirection();
            register.input_maps.take_redirected_clipboard();
        }
        Self::cancel_function_definition(register);
    }

    pub(super) fn plain_input(&mut self, text: &str, typed: bool) -> Action {
        if self.mode == Mode::Search {
            self.insert_plain_query(text);
        } else if self.accepts_text() && !text.is_empty() {
            let continuous = typed && !text.contains(['\n', '\r', '\t']);
            self.replace_plain_selection(text, continuous, !typed);
        }
        Action::None
    }

    fn selected_rows(&self) -> Vec<Range<usize>> {
        if self.selection_mode() == Some(Mode::VisualBlock) {
            let (rows, columns) = self.block_bounds();
            rows.map(|row| self.block_range(row, &columns)).collect()
        } else {
            self.selection().into_iter().collect()
        }
    }

    /// Copy selected bytes without touching Vim's register bank.
    pub fn selection_text(&self) -> Option<String> {
        if self.selection_mode() == Some(Mode::VisualBlock) {
            return Some(
                self.selected_rows()
                    .into_iter()
                    .map(|range| &self.doc.text[range])
                    .collect::<Vec<_>>()
                    .join("\n"),
            );
        }
        self.selection()
            .map(|range| self.doc.text[range].to_owned())
    }

    /// Establish a directional half-open selection, including the empty end of a file.
    pub fn select_plain(&mut self, anchor: usize, caret: usize) {
        if self.mode != Mode::Plain {
            return;
        }
        self.set_cursor(caret);
        self.anchor = self
            .doc
            .text
            .floor_char_boundary(anchor.min(self.doc.text.len()));
        if let Some(state) = &mut self.plain {
            state.exclusive = self.anchor != self.doc.cursor;
        }
    }

    /// Move one endpoint or collapse a selection towards the requested direction.
    pub fn move_plain(
        &mut self,
        motion: PlainMotion,
        extend: bool,
        resolve: &mut ScreenMotionResolver<'_>,
    ) {
        if self.is_plain() && self.mode == Mode::Search {
            self.move_in_plain_query(motion);
            return;
        }
        if self.mode != Mode::Plain {
            return;
        }
        let mut caret = self.doc.cursor;
        let mut anchor = caret;
        if let Some(range) = self.selection() {
            if !extend && matches!(motion, PlainMotion::Left | PlainMotion::Right) {
                self.set_cursor(if motion == PlainMotion::Left {
                    range.start
                } else {
                    range.end
                });
                return;
            }
            (anchor, caret) = if self.anchor <= caret {
                (range.start, range.end)
            } else {
                (range.end, range.start)
            };
        }
        let mut desired = None;
        let mut screen = None;
        let next = match motion {
            PlainMotion::Left => self.doc.previous(caret),
            PlainMotion::Right => self.doc.next(caret),
            PlainMotion::Home => self.doc.line_range(self.doc.location(caret).0).start,
            PlainMotion::End => self.doc.line_range(self.doc.location(caret).0).end,
            PlainMotion::DocumentStart => 0,
            PlainMotion::DocumentEnd => self.doc.text.len(),
            PlainMotion::WordLeft => self.word_backward(caret, false),
            PlainMotion::WordRight => self.word_forward(caret, false),
            PlainMotion::Up | PlainMotion::Down | PlainMotion::PageUp | PlainMotion::PageDown => {
                let down = matches!(motion, PlainMotion::Down | PlainMotion::PageDown);
                let count = if matches!(motion, PlainMotion::PageUp | PlainMotion::PageDown) {
                    self.view.rows.saturating_sub(1).max(1)
                } else {
                    1
                };
                let direction = if down {
                    ScreenMotion::Down
                } else {
                    ScreenMotion::Up
                };
                if caret == self.doc.cursor
                    && let Some((offset, col)) = resolve(self, direction, count, self.screen_column)
                {
                    screen = Some(col);
                    offset
                } else {
                    let (row, col) = self.doc.location(caret);
                    let column = self.desired_column.unwrap_or(col);
                    desired = Some(column);
                    let from = self.doc.display_row(row);
                    let to = if down {
                        (from + count).min(self.doc.display_rows() - 1)
                    } else {
                        from.saturating_sub(count)
                    };
                    self.doc.offset(self.doc.document_row(to), column)
                }
            }
        };
        self.select_plain(if extend { anchor } else { next }, next);
        self.desired_column = desired;
        self.screen_column = screen;
    }

    /// Delete one grapheme or the entire selection as one undoable change.
    pub fn delete_plain(&mut self, backward: bool, word: bool) {
        if self.is_plain() && self.mode == Mode::Search {
            self.delete_in_plain_query(backward);
            return;
        }
        if self.mode != Mode::Plain || !self.accepts_text() {
            return;
        }
        if self.selection_mode().is_none() {
            let motion = match (backward, word) {
                (true, false) => PlainMotion::Left,
                (false, false) => PlainMotion::Right,
                (true, true) => PlainMotion::WordLeft,
                (false, true) => PlainMotion::WordRight,
            };
            self.move_plain(motion, true, &mut |_, _, _, _| None);
        }
        self.replace_plain_selection("", false, false);
    }

    fn replace_plain_selection(&mut self, text: &str, continuous: bool, paste: bool) {
        if self.selection_mode() == Some(Mode::VisualBlock) {
            // Work backwards to retain original positions. The last row may be
            // too short to edit, so checkpoint the first actual change.
            let revision = self.doc.revision;
            let rows = self.selected_rows();
            // Preserve the clipboard's row boundaries. A final span absorbs
            // surplus lines instead of dropping text or multiplying it per row.
            let lines = (paste && text.contains('\n'))
                .then(|| text.splitn(rows.len(), '\n').collect::<Vec<_>>());
            for (index, span) in rows.into_iter().enumerate().rev() {
                let replacement = lines
                    .as_ref()
                    .map_or(text, |lines| lines.get(index).copied().unwrap_or(""));
                let end = span.start + replacement.len();
                self.replace(span, replacement, self.doc.revision == revision);
                self.doc.cursor = end;
            }
        } else {
            let caret = self.doc.cursor;
            let span = self.selection().unwrap_or(caret..caret);
            let join = continuous
                && span.is_empty()
                && self.plain.as_ref().and_then(|s| s.typing)
                    == Some((self.doc.history_position(), caret));
            let end = span.start + text.len();
            self.replace(span, text, !join);
            self.doc.cursor = end;
        }
        self.end_selection();
        if continuous && let Some(state) = &mut self.plain {
            state.typing = Some((self.doc.history_position(), self.doc.cursor));
        }
        self.desired_column = None;
        self.screen_column = None;
    }

    pub(super) fn clear_plain_selection(&mut self) {
        if let Some(state) = &mut self.plain {
            state.retained = None;
            state.exclusive = false;
            state.typing = None;
        }
    }
}
