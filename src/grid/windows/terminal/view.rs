//! Project the PTY grid into the editor's retained frames and smooth scrolling model.

use super::{Events, Size, Terminal};
use crate::{
    grid::render::{Frame, Rect},
    ui::theme::{SELECTION, TEXT, ThemeComponent},
};
use alacritty_terminal::{
    grid::Dimensions,
    index::{Column, Line, Point, Side},
    term::{
        Term, TermMode,
        cell::{Flags, LineLength},
        color::Colors,
    },
    vte::ansi::{Color, CursorShape, NamedColor, Rgb},
};
use nanobug::{animation::scroll::ScrollInput, vim::HighlightStyle};

/// Base ANSI palette for a terminal whose process has not set a custom palette.
const ANSI: [u32; 16] = [
    0x1d1f21ff, 0xcc6666ff, 0xb5bd68ff, 0xf0c674ff, 0x81a2beff, 0xb294bbff, 0x8abeb7ff, 0xc5c8c6ff,
    0x666666ff, 0xd54e53ff, 0xb9ca4aff, 0xe7c547ff, 0x7aa6daff, 0xc397d8ff, 0x70c0b1ff, 0xeaeaeaff,
];

/// Context rows kept above and below the cursor while terminal output can still scroll.
const CURSOR_MARGIN: usize = 3;

impl Terminal {
    /// Track screen `body` using row/column `inputs` at animation time `now`.
    /// Return the retained-frame invalidation bit and fractional caret displacement.
    pub(in crate::grid) fn track_view(
        &mut self,
        body: Rect,
        inputs: [ScrollInput; 2],
        now: f64,
    ) -> (bool, f32, f32) {
        let [input, column_input] = inputs;
        if body.w == 0 || body.h == 0 {
            return (false, 0., 0.);
        }
        let size = Size::view(body.w, body.h);
        let resized = size != self.viewport;
        self.viewport = size;
        let session = self.session.clone();
        let term = session.screen.lock();
        self.sync_review(&term);
        let previous = self.scroll.y().first_cell();
        let previous_left = self.scroll.x().first_cell();
        let height = self.view_rows(&term);
        if let ScrollInput::Wheel(delta) = input {
            self.set_input(false);
            self.scroll_review(&term, delta);
        }
        let target = self.target_top(&term);
        let point = cursor_cell(&term, self.review_point(&term));
        let cells = if term.grid()[point].flags.contains(Flags::WIDE_CHAR) {
            2
        } else {
            1
        };
        let column_delta = self.scroll.x_mut().track_columns(
            column_input,
            Some(point.column.0..point.column.0 + cells),
            body.w,
            Some(term.columns()),
            now,
        );
        let delta = if self.accepts_text() {
            let delta = target as f32 - self.scroll.y().position();
            self.scroll.y_mut().snap(target, now);
            delta
        } else {
            self.scroll
                .y_mut()
                .track_rows(
                    ScrollInput::Position(target),
                    None,
                    height,
                    term.total_lines(),
                    now,
                )
                .1
        };
        (
            resized
                || self.scroll.y().first_cell() != previous
                || self.scroll.x().first_cell() != previous_left,
            delta,
            column_delta,
        )
    }

    /// Number of terminal rows that fit in this view of `term`.
    pub(super) fn view_rows(&self, term: &Term<Events>) -> usize {
        self.viewport.screen_lines().min(term.screen_lines())
    }

    /// Top row measured from the start of scrollback in `term`.
    pub(super) fn target_top(&self, term: &Term<Events>) -> usize {
        let maximum = term.total_lines().saturating_sub(self.view_rows(term));
        self.top
            .unwrap_or_else(|| {
                let line = term
                    .history_size()
                    .saturating_add_signed(term.grid().cursor.point.line.0 as isize);
                // Live input follows the active screen; cleared rows remain available in review.
                self.reveal_top(term, line, self.scroll.y().target())
                    .max(term.history_size())
            })
            .min(maximum)
    }

    /// Reveal a scrollback-relative cursor row with context, bounded by the actual PTY contents.
    fn reveal_top(&self, term: &Term<Events>, line: usize, top: usize) -> usize {
        let height = self.view_rows(term);
        let margin = CURSOR_MARGIN.min(height.saturating_sub(1) / 2);
        let first = line.saturating_sub(height - 1 - margin);
        let last = line.saturating_sub(margin);
        top.clamp(first, last)
            .min(term.total_lines().saturating_sub(height))
    }

    /// Cursor rows inside the viewport margins, relaxing the corresponding margin at either end.
    pub(super) fn review_cursor_rows(&self, term: &Term<Events>) -> (Line, Line) {
        let height = self.view_rows(term);
        let maximum = term.total_lines().saturating_sub(height);
        let target = self.target_top(term);
        let margin = CURSOR_MARGIN.min(height.saturating_sub(1) / 2) as i32;
        let top = term.topmost_line() + target as i32;
        let bottom = top + height.saturating_sub(1) as i32;
        (
            top + if target > 0 { margin } else { 0 },
            bottom - if target < maximum { margin } else { 0 },
        )
    }

    /// Refresh review coordinates when `term` changes grid, width, or scrollback depth.
    pub(super) fn sync_review(&mut self, term: &Term<Events>) {
        let alternate = term.mode().contains(TermMode::ALT_SCREEN);
        let history = term.history_size();
        if alternate != self.alternate_screen {
            self.review = None;
            self.review_column = None;
            self.top = None;
            self.selection = None;
        } else if term.columns() != self.screen_columns {
            self.selection = None;
        } else if history != self.history {
            let delta = history as i32 - self.history as i32;
            self.selection = self.selection.take().and_then(|selection| {
                selection.rotate(term, &(Line(0)..term.bottommost_line() + 1), delta)
            });
        }
        self.alternate_screen = alternate;
        self.history = history;
        self.screen_columns = term.columns();
    }

    /// Caret in `term` grid coordinates, clamped after history changes or a resize.
    pub(super) fn review_point(&self, term: &Term<Events>) -> Point {
        let mut point = if self.accepts_text() {
            term.grid().cursor.point
        } else {
            self.review.map_or(term.grid().cursor.point, |point| {
                Point::new(term.topmost_line() + point.line.0, point.column)
            })
        };
        let top = term.topmost_line() + self.target_top(term) as i32;
        let bottom = top + self.view_rows(term).saturating_sub(1) as i32;
        point.line = point.line.clamp(top, bottom);
        point.column = point.column.min(term.last_column());
        if self.accepts_text() {
            point
        } else {
            text_point(term, point, false).unwrap_or(point)
        }
    }

    /// Reveal a review `point` in this view and include it in a local active selection.
    pub(super) fn goto_review(&mut self, term: &Term<Events>, point: Point) {
        let previous_line = self
            .review
            .map_or(term.grid().cursor.point.line, |previous| {
                term.topmost_line() + previous.line.0
            });
        let Some(point) = text_point(term, point, point.line >= previous_line) else {
            self.review = None;
            self.selection = None;
            return;
        };
        self.review_column = None;
        let line = (point.line.0 - term.topmost_line().0) as usize;
        let top = self.target_top(term);
        let new_top = self.reveal_top(term, line, top);
        if top != new_top {
            self.top = Some(new_top);
        }
        self.review = Some(Point::new(Line(line as i32), point.column));
        if let Some(selection) = &mut self.selection {
            selection.update(point, Side::Left);
            selection.include_all();
        }
    }

    /// Move the review viewport in `term` by a signed number of rows `delta`.
    pub(super) fn scroll_review(&mut self, term: &Term<Events>, delta: isize) {
        let point = self.review_point(term);
        let height = self.view_rows(term);
        let maximum = term.total_lines().saturating_sub(height);
        let target = self
            .target_top(term)
            .saturating_add_signed(delta)
            .min(maximum);
        self.top = Some(target);
        let top = term.topmost_line() + target as i32;
        let bottom = top + height.saturating_sub(1) as i32;
        let (first, last) = self.review_cursor_rows(term);
        let desired = point.line.clamp(first, last);
        // Prefer a character inside the margins, then any text in the requested viewport.
        let row = (top.0..=bottom.0)
            .filter(|&row| term.grid()[Line(row)].line_length().0 > 0)
            .min_by_key(|&row| (!(first.0..=last.0).contains(&row), row.abs_diff(desired.0)));
        self.goto_review(term, Point::new(row.map_or(desired, Line), point.column));
        if row.is_some() {
            self.top = Some(target);
        }
    }

    /// Produce PTY cells and an overscan line so fractional offsets remain clipped to `body`.
    pub(in crate::grid) fn frame(&self, body: Rect, composition: &str, opening: u64) -> Frame {
        let first = self.scroll.y().first_cell();
        let mut frame = Frame::viewport(body.w + 1, body.h + 1, first);
        frame.set_theme_component(ThemeComponent::Editor);
        let term = self.session.screen.lock();
        frame.bind_terminal((opening, self.session.revision.load(std::sync::atomic::Ordering::Acquire)));
        let render = term.renderable_content();
        let left = self.scroll.x().first_cell().min(term.columns());
        let selection = self
            .selection
            .as_ref()
            .and_then(|selection| selection.to_range(&term));
        let top = term.topmost_line() + first as i32;
        let mut value = String::new();
        let mut faint = HighlightStyle::default();
        faint.attributes.dim = true;
        for (row, line) in (top.0..=term.bottommost_line().0)
            .take(body.h + 1)
            .enumerate()
        {
            let text_columns = selection.map_or(0, |_| term.grid()[Line(line)].line_length().0);
            for column in 0..(body.w + 1).min(term.columns() - left) {
                let point = Point::new(Line(line), Column(left + column));
                let cell = &term.grid()[point];
                if cell
                    .flags
                    .intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER)
                {
                    continue;
                }
                let width = if cell.flags.contains(Flags::WIDE_CHAR) {
                    2
                } else {
                    1
                };
                let mut fg = color(cell.fg, render.colors, TEXT);
                let mut bg = color(cell.bg, render.colors, 0);
                if cell.flags.contains(Flags::INVERSE) {
                    (fg, bg) = (if bg == 0 { ANSI[0] } else { bg }, fg);
                }
                if point.column.0 < text_columns
                    && selection.is_some_and(|span| span.contains(point))
                {
                    bg = SELECTION;
                }
                if bg != 0 {
                    frame.tint(row, column, column + width, bg);
                }
                if cell.c != ' ' && !cell.flags.contains(Flags::HIDDEN) {
                    value.clear();
                    value.push(cell.c);
                    if let Some(combining) = cell.zerowidth() {
                        value.extend(combining);
                    }
                    let style = cell.flags.contains(Flags::DIM).then_some(faint);
                    frame.highlighted_text(column, row, &value, fg, width, style);
                }
            }
        }
        if !composition.is_empty() && self.accepts_text() {
            let cursor = render.cursor.point;
            let row = cursor.line.0 - top.0;
            if row >= 0
                && (row as usize) < body.h
                && let Some(column) = cursor
                    .column
                    .0
                    .checked_sub(left)
                    .filter(|&column| column < body.w)
            {
                frame.text(
                    column,
                    row as usize,
                    composition,
                    crate::ui::theme::PREEDIT,
                    body.w - column,
                );
            }
        }
        frame
    }

    /// Resolve the physical cursor and review/insert shape in the shared caret coordinates.
    pub(in crate::grid) fn caret(&self, body: Rect) -> (f32, f32, f32, bool, bool) {
        let term = self.session.screen.lock();
        let input = self.accepts_text();
        let live = term.renderable_content().cursor;
        let point = if input {
            live.point
        } else {
            cursor_cell(&term, self.review_point(&term))
        };
        let row = (point.line.0 - term.topmost_line().0) as f32 - self.scroll.y().position();
        let column = point.column.0 as f32 - self.scroll.x().position();
        (
            body.x as f32 + column,
            body.y as f32 + row,
            if !input && term.grid()[point].flags.contains(Flags::WIDE_CHAR) {
                2.
            } else {
                1.
            },
            input,
            (if input {
                live.shape != CursorShape::Hidden
            } else {
                term.grid()[point.line].line_length().0 > 0
            }) && row >= 0.
                && row + 1. <= body.h as f32 + 0.001
                && column >= 0.
                && column < body.w as f32,
        )
    }

    /// Smooth viewport used by the editor frame loop and shared animated caret.
    pub(in crate::grid) fn scroll(&self) -> &nanobug::animation::scroll::GridScroll {
        self.scroll.y()
    }

    /// Horizontal motion when this view is narrower than the shared PTY screen.
    pub(in crate::grid) fn columns(&self) -> &nanobug::animation::scroll::GridScroll {
        self.scroll.x()
    }

    /// Whether either viewport axis still needs animation frames.
    pub(in crate::grid) fn scrolling(&self) -> bool {
        self.scroll.is_active()
    }

    /// Number of lines that can be shown, including both history and the active screen.
    pub(in crate::grid) fn line_count(&self) -> usize {
        self.session.screen.lock().total_lines()
    }
}

/// Snap a point to a character, skipping padding and searching empty rows in the motion direction.
pub(super) fn text_point(term: &Term<Events>, point: Point, forward: bool) -> Option<Point> {
    let top = term.topmost_line().0;
    let bottom = term.bottommost_line().0;
    let line = point.line.0.clamp(top, bottom);
    let on_row = |row| {
        let line = Line(row);
        let end = term.grid()[line].line_length().0.checked_sub(1)?;
        Some(cursor_cell(
            term,
            Point::new(line, point.column.min(Column(end))),
        ))
    };
    if forward {
        (line..=bottom)
            .find_map(on_row)
            .or_else(|| (top..line).rev().find_map(on_row))
    } else {
        (top..=line)
            .rev()
            .find_map(on_row)
            .or_else(|| (line + 1..=bottom).find_map(on_row))
    }
}

/// Resolve the first cell of the character under `point` in `term`.
fn cursor_cell(term: &Term<Events>, mut point: Point) -> Point {
    if term.grid()[point]
        .flags
        .intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER)
    {
        point.column = Column(point.column.0.saturating_sub(1));
    }
    point
}

/// Resolve an ANSI `color` using the child's optional `palette` overrides and UI `default`.
fn color(color: Color, palette: &Colors, default: u32) -> u32 {
    let index = match color {
        Color::Spec(rgb) => return rgba(rgb),
        Color::Indexed(index) => usize::from(index),
        Color::Named(named) => named as usize,
    };
    if let Some(rgb) = palette[index] {
        return rgba(rgb);
    }
    match index {
        0..=15 => ANSI[index],
        16..=231 => {
            let value = index - 16;
            let channel = |amount: usize| if amount == 0 { 0 } else { 55 + 40 * amount } as u8;
            rgba(Rgb {
                r: channel(value / 36),
                g: channel((value / 6) % 6),
                b: channel(value % 6),
            })
        }
        232..=255 => {
            let value = (8 + 10 * (index - 232)) as u8;
            rgba(Rgb {
                r: value,
                g: value,
                b: value,
            })
        }
        _ if matches!(
            color,
            Color::Named(NamedColor::DimForeground | NamedColor::BrightForeground)
        ) =>
        {
            TEXT
        }
        _ => default,
    }
}

/// Encode the terminal's `rgb` for the grid compositor.
fn rgba(rgb: Rgb) -> u32 {
    u32::from_be_bytes([rgb.r, rgb.g, rgb.b, 0xff])
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use gpui::Keystroke;

    /// A freshly opened shell starts at its banner instead of exposing discarded blank history.
    #[test]
    #[ignore = "requires Windows PowerShell startup in ConPTY"]
    fn native_terminal_startup_has_no_extra_blank_row() -> anyhow::Result<()> {
        use std::time::{Duration, Instant};
        let directory = tempfile::tempdir()?;
        let (mut terminal, _events) = Terminal::start(directory.path().to_owned(), None, 80, 12)?;
        let body = Rect {
            x: 0,
            y: 0,
            w: 80,
            h: 12,
        };
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            let ready = {
                let term = terminal.session.screen.lock();
                (0..term.screen_lines()).any(|line| {
                    let row = &term.grid()[Line(line as i32)];
                    row[Column(0)].c == 'P' && row[Column(1)].c == 'S'
                })
            };
            if ready {
                break;
            }
            anyhow::ensure!(
                Instant::now() < deadline,
                "PowerShell startup prompt missing"
            );
            std::thread::sleep(Duration::from_millis(20));
        }
        terminal.track_view(body, [ScrollInput::Reveal, ScrollInput::Reveal], 0.);
        let term = terminal.session.screen.lock();
        assert!(
            term.grid()[Line(0)].line_length().0 > 0,
            "the live screen starts with text"
        );
        let top = term.topmost_line() + terminal.scroll.y().first_cell() as i32;
        assert!(
            term.grid()[top].line_length().0 > 0,
            "the first visible row is blank: history={}, top={}, cursor={:?}",
            term.history_size(),
            top.0,
            term.grid().cursor.point
        );
        Ok(())
    }

    /// Startup and clear-screen redraws keep old rows in history without adding them above live input.
    #[test]
    fn terminal_live_view_stays_on_the_active_screen() -> anyhow::Result<()> {
        use alacritty_terminal::vte::ansi::{Processor, StdSyncHandler};
        let directory = tempfile::tempdir()?;
        let (mut terminal, _events) = Terminal::start(
            directory.path().to_owned(),
            Some("set /p NANOBUG_CLEAR=".into()),
            80,
            12,
        )?;
        let mut vt = Processor::<StdSyncHandler>::new();
        let body = Rect {
            x: 0,
            y: 0,
            w: 80,
            h: 12,
        };
        for output in [
            "\x1b[2J\x1b[Hbanner\r\ncopyright\r\n\r\nPS> ",
            "\x1b[2J\x1b[Hafter clear> ",
            "\x1b[2J\x1b[H\r\nintentional empty first row> ",
        ] {
            vt.advance(&mut *terminal.session.screen.lock(), output.as_bytes());
            terminal.track_view(body, [ScrollInput::Reveal, ScrollInput::Reveal], 0.);
            let term = terminal.session.screen.lock();
            assert_eq!(terminal.scroll.y().first_cell(), term.history_size());
        }
        terminal.enter_normal();
        for key in ["g", "g"] {
            terminal.key(&Keystroke::parse(key)?);
        }
        terminal.track_view(body, [ScrollInput::Reveal, ScrollInput::Reveal], 1.);
        assert!(terminal.scroll.y().target() < terminal.session.screen.lock().history_size());
        terminal.enter_input();
        terminal.track_view(body, [ScrollInput::Reveal, ScrollInput::Reveal], 2.);
        let term = terminal.session.screen.lock();
        assert_eq!(terminal.scroll.y().first_cell(), term.history_size());
        assert_eq!(
            term.grid()[Line(0)].line_length().0,
            0,
            "preserve intentional blank output"
        );
        Ok(())
    }

    /// Review motions and explicit scrolling retain context without changing the shared PTY.
    #[test]
    fn terminal_cursor_keeps_three_context_rows() -> anyhow::Result<()> {
        use alacritty_terminal::vte::ansi::{Processor, StdSyncHandler};
        let directory = tempfile::tempdir()?;
        let (mut terminal, _events) = Terminal::start(
            directory.path().to_owned(),
            Some("set /p NANOBUG_SCROLL=".into()),
            24,
            8,
        )?;
        let mut vt = Processor::<StdSyncHandler>::new();
        let mut output = String::from("\x1b[2J\x1b[3J\x1b[H");
        for line in 0..40 {
            output.push_str(&format!("row{line:02}\r\n"));
        }
        vt.advance(&mut *terminal.session.screen.lock(), output.as_bytes());
        let body = Rect {
            x: 0,
            y: 0,
            w: 24,
            h: 8,
        };
        terminal.track_view(body, [ScrollInput::Reveal, ScrollInput::Reveal], 0.);
        terminal.key(&Keystroke::parse("escape")?);
        terminal.key(&Keystroke::parse("g")?);
        terminal.key(&Keystroke::parse("g")?);
        for row in 1..=12 {
            terminal.key(&Keystroke::parse("j")?);
            terminal.track_view(body, [ScrollInput::Reveal, ScrollInput::Reveal], row as f64);
            assert_eq!(terminal.review.unwrap().line.0, row);
            assert_eq!(
                terminal.scroll.y().target(),
                (row as usize).saturating_sub(4)
            );
        }
        for (row, top) in [(11, 8), (10, 7), (9, 6)] {
            terminal.key(&Keystroke::parse("k")?);
            terminal.track_view(
                body,
                [ScrollInput::Reveal, ScrollInput::Reveal],
                (24 - row) as f64,
            );
            assert_eq!(terminal.review.unwrap().line.0, row);
            assert_eq!(terminal.scroll.y().target(), top);
        }
        for (delta, top, row) in [(4, 10, 13), (-2, 8, 12)] {
            terminal.track_view(body, [ScrollInput::Wheel(delta), ScrollInput::Reveal], 20.);
            assert_eq!(
                terminal.scroll.y().target(),
                top,
                "wheel target must not be pulled back"
            );
            assert_eq!(terminal.review.unwrap().line.0, row);
        }
        for (key, top) in [("ctrl-d", 12), ("ctrl-u", 8)] {
            terminal.key(&Keystroke::parse(key)?);
            terminal.track_view(body, [ScrollInput::Reveal, ScrollInput::Reveal], 21.);
            assert_eq!(terminal.scroll.y().target(), top);
        }
        for (key, row) in [("shift-h", 11), ("shift-l", 12)] {
            terminal.key(&Keystroke::parse(key)?);
            terminal.track_view(body, [ScrollInput::Reveal, ScrollInput::Reveal], 22.);
            assert_eq!(terminal.review.unwrap().line.0, row);
            assert_eq!(
                terminal.scroll.y().target(),
                8,
                "H/L select visible rows without scrolling"
            );
        }
        terminal.track_view(body, [ScrollInput::Advance, ScrollInput::Reveal], 23.);
        assert!(!terminal.scroll.is_active());
        assert_eq!(terminal.scroll.y().fraction(), 0.);

        for (height, cursor_row) in [(2, 1.), (4, 2.), (6, 3.), (8, 4.)] {
            let mut view = terminal.shared_view();
            let body = Rect { h: height, ..body };
            view.track_view(body, [ScrollInput::Reveal, ScrollInput::Reveal], 0.);
            view.key(&Keystroke::parse("escape")?);
            for key in ["g", "g", "1", "5", "g", "g"] {
                view.key(&Keystroke::parse(key)?);
            }
            view.track_view(body, [ScrollInput::Reveal, ScrollInput::Reveal], 1.);
            view.track_view(body, [ScrollInput::Advance, ScrollInput::Reveal], 3.);
            assert_eq!(view.caret(body).1, cursor_row, "height {height}");
            assert_eq!(view.review.unwrap().line.0, 14);
        }
        {
            let mut screen = terminal.session.screen.lock();
            let first = screen.topmost_line();
            for row in 13..20 {
                for column in 0..screen.columns() {
                    screen.grid_mut()[Point::new(first + row, Column(column))] = Default::default();
                }
            }
        }
        terminal.track_view(body, [ScrollInput::Wheel(2), ScrollInput::Reveal], 24.);
        assert_eq!(
            terminal.scroll.y().target(),
            10,
            "empty margin rows must not pull the wheel further"
        );
        assert_eq!(
            terminal.review.unwrap().line.0,
            12,
            "retain a real character within the viewport"
        );
        terminal.key(&Keystroke::parse("shift-g")?);
        terminal.track_view(body, [ScrollInput::Reveal, ScrollInput::Reveal], 24.);
        assert_eq!(terminal.scroll.y().target(), terminal.line_count() - body.h);
        assert_eq!(terminal.session.screen.lock().grid().display_offset(), 0);
        let mut live = terminal.shared_view();
        let small = Rect { h: 4, ..body };
        vt.advance(&mut *terminal.session.screen.lock(), b"\x1b[2;1H");
        live.track_view(small, [ScrollInput::Reveal, ScrollInput::Reveal], 0.);
        assert_eq!(
            live.caret(small).1,
            1.,
            "live input starts within the active screen"
        );
        vt.advance(&mut *terminal.session.screen.lock(), b"\x1b[1;1H");
        live.track_view(small, [ScrollInput::Reveal, ScrollInput::Reveal], 1.);
        assert_eq!(live.caret(small).1, 0.);
        vt.advance(&mut *terminal.session.screen.lock(), b"\x1b[8;1H");
        live.track_view(small, [ScrollInput::Reveal, ScrollInput::Reveal], 2.);
        assert_eq!(live.caret(small).1, 3., "the last PTY row remains visible");

        vt.advance(
            &mut *terminal.session.screen.lock(),
            b"\x1b[?1049h\x1b[8;1H",
        );
        live.track_view(body, [ScrollInput::Reveal, ScrollInput::Reveal], 3.);
        assert_eq!(
            live.scroll.y().target(),
            0,
            "a full-screen application keeps its complete grid"
        );
        assert_eq!(live.caret(body).1, 7.);
        Ok(())
    }

    /// PSReadLine marks the pending suffix faint and redraws it normally when accepted.
    #[test]
    fn terminal_dims_only_the_pending_prediction() -> anyhow::Result<()> {
        use crate::grid::render::CellPaint;
        use alacritty_terminal::vte::ansi::{Processor, StdSyncHandler};
        let directory = tempfile::tempdir()?;
        let (terminal, _events) = Terminal::start(
            directory.path().to_owned(),
            Some("set /p NANOBUG_PREDICTION=".into()),
            24,
            8,
        )?;
        let body = Rect {
            x: 0,
            y: 0,
            w: 24,
            h: 8,
        };
        let mut vt = Processor::<StdSyncHandler>::new();
        vt.advance(
            &mut *terminal.session.screen.lock(),
            b"\x1b[?1049h\x1b[H\x1b[93mfnm\x1b[97m\x1b[2m\x1b[3m ls\x1b[1;4H",
        );
        let frame = terminal.frame(body, "", 1);
        let mut faint = HighlightStyle::default();
        faint.attributes.dim = true;
        assert_eq!(
            frame.cell_paint_at(0, 2),
            CellPaint::new(ANSI[11], 0, false)
        );
        for column in [4, 5] {
            assert_eq!(
                frame.cell_paint_at(0, column),
                CellPaint::new(ANSI[15], 0, false).with_highlight(faint)
            );
        }

        vt.advance(&mut *terminal.session.screen.lock(), b"\x1b[m\x1b[37m ls");
        let frame = terminal.frame(body, "", 1);
        for column in [4, 5] {
            assert_eq!(
                frame.cell_paint_at(0, column),
                CellPaint::new(ANSI[7], 0, false)
            );
        }
        Ok(())
    }

    /// Replay terminal output through the VT parser, then navigate only its printable cells.
    #[test]
    fn terminal_normal_motion_and_selection_follow_text() -> anyhow::Result<()> {
        use crate::grid::windows::terminal::KeyResult;
        use alacritty_terminal::vte::ansi::Processor;
        let temporary = tempfile::tempdir()?;
        let (mut terminal, _events) = Terminal::start(
            temporary.path().to_owned(),
            Some("set /p NANO_REVIEW=".into()),
            24,
            8,
        )?;
        Processor::<alacritty_terminal::vte::ansi::StdSyncHandler>::new().advance(
            &mut *terminal.session.screen.lock(),
            "\x1b[?1049h\x1b[Halpha 中\r\nx\r\n\r\nlong word\r\n".as_bytes(),
        );
        let body = Rect {
            x: 0,
            y: 0,
            w: 24,
            h: 8,
        };
        terminal.key(&Keystroke::parse("escape")?);
        terminal.click(22, 0);
        let position = |terminal: &Terminal| {
            let (x, y, ..) = terminal.caret(body);
            (x as usize, y as usize)
        };
        assert_eq!(
            position(&terminal),
            (6, 0),
            "line end on the leading cell of 中"
        );
        for (key, point) in [
            ("l", (6, 0)),
            ("j", (0, 1)),
            ("j", (6, 3)),
            ("k", (0, 1)),
            ("k", (6, 0)),
            ("g", (6, 0)),
            ("g", (0, 0)),
            ("w", (6, 0)),
        ] {
            terminal.key(&Keystroke::parse(key)?);
            assert_eq!(position(&terminal), point, "{key}");
        }
        terminal.key(&Keystroke::parse("v")?);
        assert!(
            matches!(terminal.key(&Keystroke::parse("y")?), KeyResult::Copy(ref s, _) if s == "中")
        );
        terminal.click(23, 7);
        assert_eq!(
            position(&terminal),
            (8, 3),
            "unused terminal rows are outside the text"
        );
        for (keys, expected, caret) in [
            (&["0", "y", "w"][..], "long ", (0, 3)),
            (&["w", "y", "shift-4"][..], "word", (5, 3)),
            (&["y", "y"][..], "long word\n", (5, 3)),
            (&["y", "w"][..], "word", (5, 3)),
            (&["g", "g", "2", "y", "y"][..], "alpha 中\nx\n", (0, 0)),
            (&["j", "2", "y", "y"][..], "x\n\n", (0, 1)),
            (
                &["g", "g", "v", "j", "shift-v", "y"][..],
                "alpha 中\nx\n",
                (0, 0),
            ),
        ] {
            let mut copied = None;
            for key in keys {
                if let KeyResult::Copy(text, _) = terminal.key(&Keystroke::parse(key)?) {
                    copied = Some(text);
                }
            }
            assert_eq!(copied.as_deref(), Some(expected), "{keys:?}");
            assert_eq!(position(&terminal), caret, "{keys:?}");
        }
        Ok(())
    }

    /// A second view shares the screen while resize, review, and focused input remain independent.
    #[test]
    fn shared_terminal_keeps_view_state_independent() -> anyhow::Result<()> {
        let temporary = tempfile::tempdir()?;
        let (mut live, _events) = Terminal::start(
            temporary.path().to_owned(),
            Some("set /p NANOBUG_TERMINAL_TEST=".into()),
            24,
            8,
        )?;
        let mut review = live.shared_view();
        review.enter_normal();
        assert!(live.resize(30, 12));
        assert!(!review.resize(30, 12));
        assert_eq!(review.line_count(), 12);
        live.enter_input();
        assert!(live.accepts_text());
        assert!(!review.accepts_text());

        let area = Rect {
            x: 0,
            y: 0,
            w: 8,
            h: 3,
        };
        {
            let mut screen = live.session.screen.lock();
            let point = Point::new(Line(10), Column(21));
            screen.grid_mut()[point].c = 'x';
            screen.grid_mut().cursor.point = point;
        }
        live.track_view(area, [ScrollInput::Advance, ScrollInput::Reveal], 0.);
        assert!(live.caret(area).4);
        assert!(live.scroll.x().target() > 0);
        let left = live.scroll.x().target();
        let caret = live.session.screen.lock().grid().cursor.point;
        live.track_view(area, [ScrollInput::Advance, ScrollInput::Wheel(-5)], 0.01);
        assert_eq!(live.scroll.x().target(), left - 5);
        live.track_view(area, [ScrollInput::Advance; 2], 0.04);
        assert_eq!(
            live.scroll.x().target(),
            left - 5,
            "animation must not undo horizontal wheel input"
        );
        assert_eq!(live.session.screen.lock().grid().cursor.point, caret);
        assert_eq!(review.scroll.x().target(), 0);

        review.track_view(area, [ScrollInput::Wheel(-6), ScrollInput::Reveal], 0.);
        review.key(&Keystroke::parse("v")?);
        assert!(review.selection.is_some());
        assert!(live.selection.is_none());
        assert_ne!(review.top, live.top);
        assert!(live.accepts_text());

        drop(live);
        review.enter_input();
        assert!(review.accepts_text());
        Ok(())
    }
}
