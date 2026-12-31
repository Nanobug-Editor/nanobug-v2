//! Reuse prompt display and IME anchoring without starting a Vim pattern or an Ex command.
use super::{Mode, PlainMotion, Vim};
use unicode_segmentation::UnicodeSegmentation;

impl Vim {
    /// The prompt owns its text until acceptance. Escape leaves the selection untouched.
    pub fn start_plain_find(&mut self) {
        if self.mode != Mode::Plain {
            return;
        }
        if let Some(state) = &mut self.plain {
            state.typing = None;
        }
        self.mode = Mode::Search;
        self.prompt = '/';
        self.command.clear();
        self.command_pos = 0;
    }

    pub fn cancel_plain_find(&mut self) {
        if self.is_plain() && self.mode == Mode::Search {
            self.mode = Mode::Plain;
            self.command.clear();
            self.command_pos = 0;
        }
    }

    pub(super) fn insert_plain_query(&mut self, text: &str) {
        let line = text.split(['\n', '\r']).next().unwrap_or_default();
        self.command.insert_str(self.command_pos, line);
        self.command_pos += line.len();
    }

    pub(super) fn move_in_plain_query(&mut self, motion: PlainMotion) {
        let pos = self.command_cursor();
        self.command_pos = match motion {
            PlainMotion::Left => self.command[..pos]
                .grapheme_indices(true)
                .next_back()
                .map_or(0, |(i, _)| i),
            PlainMotion::Right => self.command[pos..]
                .graphemes(true)
                .next()
                .map_or(pos, |g| pos + g.len()),
            PlainMotion::Home => 0,
            PlainMotion::End => self.command.len(),
            _ => pos,
        };
    }

    pub(super) fn delete_in_plain_query(&mut self, backward: bool) {
        let from = self.command_cursor();
        self.move_in_plain_query(if backward {
            PlainMotion::Left
        } else {
            PlainMotion::Right
        });
        let to = self.command_cursor();
        self.command.replace_range(from.min(to)..from.max(to), "");
        self.command_pos = from.min(to);
    }

    /// Find literal UTF-8 text and select the next occurrence, wrapping at either end.
    pub fn find_plain(&mut self, backward: bool) -> bool {
        let caret = self.doc.cursor;
        let (start, end) = self
            .selection()
            .map_or((caret, caret), |s| (s.start, s.end));
        let Some(state) = &mut self.plain else {
            return false;
        };
        if self.mode == Mode::Search && !self.command.is_empty() {
            state.last_query.clone_from(&self.command);
        }
        let query = state.last_query.as_str();
        if query.is_empty() {
            return false;
        }
        let width = query.len();
        let text = &self.doc.text;
        let at = if backward {
            text[..start].rfind(query).or_else(|| text.rfind(query))
        } else {
            text[end..]
                .find(query)
                .map(|i| end + i)
                .or_else(|| text.find(query))
        };
        let Some(at) = at else { return false };
        self.cancel_plain_find();
        self.select_plain(at, at + width);
        true
    }
}
