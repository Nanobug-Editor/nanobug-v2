//! Map Vim's native search and character-find commands onto the terminal's scrollback.

use super::{Terminal, view::text_point};
use alacritty_terminal::{
    grid::Dimensions,
    index::{Column, Line, Point},
    term::{
        TermMode,
        cell::{Flags, LineLength},
    },
};
use nanobug::vim::{Mode, Vim};

/// Byte boundaries of physical PTY rows inside a searchable snapshot of the output.
pub(super) struct ReviewText {
    /// First included row measured from the beginning of scrollback.
    first: usize,
    /// UTF-8 offsets at the start of each row, including soft-wrapped continuations.
    rows: Vec<usize>,
    /// Last Vim cursor projected back into the view.
    cursor: usize,
    /// Grid geometry and screen on which the offsets were measured.
    columns: usize,
    alternate: bool,
}

impl Terminal {
    /// Supply Vim with searchable output and anchor its prompt at the current review character.
    /// Single-line find commands only read the logical line containing the caret.
    pub(in crate::grid) fn prepare_search(&mut self, vim: &mut Vim, key: char) {
        let term = self.session.screen.lock();
        let origin = self.review_point(&term);
        let (first, last) = if matches!(key, 'f' | 'F' | 't' | 'T' | ';' | ',') {
            (
                term.line_search_left(origin).line,
                term.line_search_right(origin).line,
            )
        } else {
            let bottom = Point::new(term.bottommost_line(), Column(0));
            let end = text_point(&term, bottom, false).map_or(origin.line, |point| point.line);
            (term.topmost_line(), end)
        };
        let mut text = String::new();
        let mut rows = Vec::new();
        let mut cursor = 0;
        for row in first.0..=last.0 {
            let line = Line(row);
            let cells = &term.grid()[line];
            rows.push(text.len());
            for column in 0..cells.line_length().0 {
                let point = Point::new(line, Column(column));
                if point == origin {
                    cursor = text.len();
                }
                let cell = &cells[point.column];
                if cell
                    .flags
                    .intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER)
                {
                    continue;
                }
                // The grid already contains the cells occupied by a terminal tab stop.
                text.push(if cell.c == '\t' { ' ' } else { cell.c });
                if let Some(combining) = cell.zerowidth() {
                    text.extend(combining);
                }
            }
            if line != last && !cells[term.last_column()].flags.contains(Flags::WRAPLINE) {
                text.push('\n');
            }
        }
        self.search = Some(ReviewText {
            first: (first.0 - term.topmost_line().0) as usize,
            rows,
            cursor,
            columns: term.columns(),
            alternate: term.mode().contains(TermMode::ALT_SCREEN),
        });
        drop(term);
        vim.doc.refresh_listing(&text);
        vim.doc.cursor = cursor;
    }

    /// Follow incremental matches, accepted motions and canceled prompts in the terminal grid.
    pub(in crate::grid) fn follow_search(&mut self, vim: &Vim) {
        let Some(search) = &mut self.search else {
            return;
        };
        let session = self.session.clone();
        let term = session.screen.lock();
        let offset = vim.doc.cursor;
        if search.columns != term.columns()
            || search.alternate != term.mode().contains(TermMode::ALT_SCREEN)
        {
            self.search = None;
            return;
        }
        if offset != search.cursor {
            let row = search
                .rows
                .partition_point(|start| *start <= offset)
                .saturating_sub(1);
            if let Some(prefix) = vim.doc.text.get(search.rows[row]..offset) {
                let column = nanobug::document::display_width(prefix, 0);
                let line = term.topmost_line() + (search.first + row) as i32;
                search.cursor = offset;
                self.goto_review(&term, Point::new(line, Column(column)));
            }
        }
        if vim.mode != Mode::Search && !vim.awaiting_key() {
            self.search = None;
            self.finish_normal();
        }
    }
}
