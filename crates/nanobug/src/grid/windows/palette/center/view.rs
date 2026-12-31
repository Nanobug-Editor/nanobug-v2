use super::super::{Buttons, Press};
use super::{Center, Op, Palette};
use crate::{
    grid::render::{Frame, Rect},
    ui::{
        components::grid_button_row::BorrowedButtonRow,
        text::{LabelStyle, TextSpacing},
        theme::{GOLD, MUTED, SELECTION, TEXT},
    },
};
use nanobug::i18n::text;

pub(super) fn value_col(body: Rect) -> usize {
    (body.w / 3).clamp(5, 25)
}

impl Palette {
    pub(in crate::grid::windows::palette) fn center_body(&self, area: Rect) -> Rect {
        Rect {
            x: area.x + 1,
            y: area.y + 4,
            w: area.w.saturating_sub(2),
            h: area.h.saturating_sub(8),
        }
    }

    pub(in crate::grid::windows::palette) fn center_caret(
        &self,
        area: Rect,
        spacing: &TextSpacing,
    ) -> (f32, f32, f32, bool, bool) {
        if !self.accepts_text() {
            return (0., 0., 1., true, false);
        }
        if self.editing_field() {
            let body = self.body(area);
            let col = value_col(body);
            let x = self
                .field
                .layout(
                    &self.query,
                    &self.composition,
                    body.w.saturating_sub(col + 1),
                    spacing,
                )
                .caret_columns();
            let row = self.selected as f32 - self.scroll.y().position();
            return (
                (body.x + col) as f32 + x,
                body.y as f32 + row,
                1.,
                true,
                row >= 0. && row < body.h as f32 && area.w >= 12,
            );
        }
        let x = self
            .field
            .layout(
                &self.query,
                &self.composition,
                area.w.saturating_sub(4),
                spacing,
            )
            .caret_columns();
        (
            (area.x + 2) as f32 + x,
            (area.y + 2) as f32,
            1.,
            true,
            self.accepts_text() && area.h >= 9 && area.w >= 12,
        )
    }

    pub(in crate::grid) fn press_center(
        &mut self,
        area: Rect,
        (x, y): (f32, f32),
        double: bool,
        buttons: &Buttons,
        spacing: &TextSpacing,
    ) -> Option<Press<Op>> {
        if area.w < 12 || area.h < 9 {
            return None;
        }
        if !double
            && let Some(op) = BorrowedButtonRow::hit_at(
                &self.controls(area, buttons, spacing),
                x as usize,
                y as usize,
            )
        {
            return self.enabled(op).then_some(Press::Button(op));
        }
        if self.transfer_page().is_some() {
            return self.press_transfer(area, x, y, spacing);
        }
        if self.sequence_page().is_some() {
            return self.press_sequence(area, x, y, double, spacing);
        }
        if self.preference().is_some()
            && let Some(i) = self
                .scroll
                .rows(self.row_count(), self.body(area).h)
                .hit(y - 4.)
        {
            return Some(Press::Row(i, Some(Op::Edit)));
        }
        if self.draft().is_some()
            && !self.recording()
            && let Some(index) = self
                .scroll
                .rows(self.row_count(), self.body(area).h)
                .hit(y - 4.)
        {
            if self.editing_field() && self.selected == index {
                let body = self.body(area);
                let col = value_col(body);
                let byte = self
                    .field
                    .layout(&self.query, &self.composition, body.w - col - 1, spacing)
                    .byte_at((x - (col + 1) as f32).max(0.), spacing);
                self.field.place(&self.query, byte, false);
                return None;
            }
            return Some(Press::Row(index, Some(Op::Edit)));
        }
        if let Some(Center::List { search, .. }) = self.center.as_deref_mut() {
            if y as usize == 2 {
                *search = true;
                let byte = self
                    .field
                    .layout(&self.query, &self.composition, area.w - 4, spacing)
                    .byte_at((x - 2.).max(0.), spacing);
                self.field.place(&self.query, byte, false);
            } else if let Some(index) = self.scroll.rows(self.matches.len(), area.h - 8).hit(y - 4.)
            {
                return Some(Press::Row(index, double.then_some(Op::Edit)));
            }
        }
        None
    }

    pub(in crate::grid::windows::palette) fn center_frames(
        &self,
        area: Rect,
        buttons: &Buttons,
        spacing: &TextSpacing,
    ) -> (Frame, Frame) {
        let mut frame = Frame::titled(area, text("palette.settings"), spacing);
        let body = self.body(area);
        let first = self.scroll.y().first_cell();
        let mut rows = Frame::viewport(body.w, body.h + 1, first);
        if area.w < 12 || area.h < 9 {
            return (frame, rows);
        }
        let slot = 2..area.w - 2;
        let controls = self.controls(area, buttons, spacing);
        for b in &controls {
            let active = matches!(
                (b.action, self.center_scope()),
                (Op::Global, Some(super::Location::Global))
                    | (Op::Project, Some(super::Location::Project))
            );
            frame.button_enabled(
                b.row,
                b,
                if active {
                    crate::ui::theme::ACCENT
                } else {
                    TEXT
                },
                spacing,
                self.enabled(b.action),
            );
        }
        if self.transfer_page().is_some() {
            self.transfer_frames(area, &mut frame, &mut rows, spacing);
        } else if self.sequence_page().is_some() {
            self.sequence_frames(area, &mut frame, &mut rows, spacing);
        } else if let Some(plan) = self.review() {
            let effect = match plan.scope {
                super::Location::Project => "key_center.reset_project",
                super::Location::Global => "key_center.reset_global",
                super::Location::Session => "key_center.reset_session",
            };
            let (title, footer) = if let Some(change) = &plan.replacement {
                (
                    nanobug::i18n::format(
                        "key_center.conflicts",
                        &[("entry", &change.description)],
                    ),
                    text("key_center.keep"),
                )
            } else {
                (
                    nanobug::i18n::format(effect, &[("count", &plan.entries.len())]),
                    text("key_center.preserve_vim"),
                )
            };
            frame.label(
                1,
                slot.clone(),
                &spacing.ellipsize(&title, slot.len()),
                GOLD,
                spacing,
            );
            frame.label(
                2,
                slot.clone(),
                &spacing.ellipsize(&plan.source, slot.len()),
                MUTED,
                spacing,
            );
            frame.label(area.h - 4, slot.clone(), footer, MUTED, spacing);

            let col = self
                .rows
                .iter()
                .map(|row| spacing.columns(&row.title))
                .max()
                .unwrap_or(0)
                .clamp(5, body.w.max(10) / 2)
                + 3;
            for (n, row) in self.rows.iter().skip(first).take(body.h + 1).enumerate() {
                if n + first == self.selected {
                    rows.tint(n, 0, body.w, SELECTION);
                }
                rows.label(
                    n,
                    1..col - 1,
                    &spacing.ellipsize(&row.title, col - 2),
                    GOLD,
                    spacing,
                );
                rows.label(
                    n,
                    col..body.w - 1,
                    &spacing.ellipsize(&row.id, body.w - col - 1),
                    TEXT,
                    spacing,
                );
            }
        } else if let Some(Center::Choose { choices, current }) = self.center.as_deref() {
            let title_end = frame.label(1, slot.clone(), &self.header, GOLD, spacing);
            if choices.len() > body.h {
                let position = format!("{}/{}", self.selected + 1, choices.len());
                let start = slot
                    .end
                    .saturating_sub(spacing.columns(&position))
                    .max(slot.start);
                let y = if title_end < start { 1 } else { 2 };
                frame.label(y, start..slot.end, &position, MUTED, spacing);
            }
            for (n, i) in (first..self.rows.len()).take(body.h + 1).enumerate() {
                if i == self.selected {
                    rows.tint(n, 0, body.w, SELECTION);
                }
                let selected = &choices[i] == current;
                let mark = if matches!(current, super::Choice::Action(_)) {
                    "›"
                } else if selected {
                    "●"
                } else {
                    "○"
                };
                rows.label(n, 1..4, mark, GOLD, spacing);
                rows.label(
                    n,
                    4..body.w - 1,
                    &spacing.ellipsize_start(&self.rows[i].id, body.w - 5),
                    if selected { GOLD } else { TEXT },
                    spacing,
                );
            }
        } else if let Some(draft) = self.draft() {
            frame.label(1, slot.clone(), &self.header, GOLD, spacing);
            let recorded = draft.recording.as_ref().unwrap_or(&draft.entry.keys);
            let start = controls[0].columns.end + 1;
            if start < slot.end {
                frame.label(
                    2,
                    start..slot.end,
                    &crate::grid::keymap::display_keys(recorded),
                    GOLD,
                    spacing,
                );
            }
            if self.recording() {
                frame.label(
                    3,
                    slot.clone(),
                    text("key_center.recording"),
                    MUTED,
                    spacing,
                );
            }
            let col = value_col(body);
            if !self.recording() {
                frame.label(3, 2..col, text("key_center.fields"), MUTED, spacing);
                frame.label(
                    3,
                    col + 1..slot.end,
                    text("key_center.value"),
                    MUTED,
                    spacing,
                );
            }
            for (n, field) in draft.fields.iter().skip(first).take(body.h + 1).enumerate() {
                let selected = n + first == self.selected;
                if selected {
                    rows.tint(n, 0, body.w, SELECTION);
                }
                let label = field.label(col < 20);
                let caption = spacing.ellipsize(&label, col.saturating_sub(3));
                rows.label(
                    n,
                    1..col - 1,
                    &caption,
                    if selected { GOLD } else { TEXT },
                    spacing,
                );
                let range = col..body.w - 1;
                if selected && draft.editing {
                    let layout =
                        self.field
                            .layout(&self.query, &self.composition, range.len(), spacing);
                    rows.text_field(n, range, &layout, spacing);
                } else {
                    let value = field.display(&draft.entry);
                    let (value, ink) = if value.is_empty() {
                        (field.placeholder(), MUTED)
                    } else {
                        (value, TEXT)
                    };
                    rows.label(
                        n,
                        range.clone(),
                        &spacing.ellipsize(&value, range.len()),
                        ink,
                        spacing,
                    );
                }
            }
        } else {
            if let Some(Center::List { prefs, scope, .. }) = self.center.as_deref() {
                frame.label(
                    3,
                    slot.clone(),
                    &spacing.ellipsize(&prefs.status(*scope), slot.len()),
                    MUTED,
                    spacing,
                );
            }
            if self.query.is_empty() && self.composition.is_empty() {
                frame.label(2, slot.clone(), text("palette.search"), MUTED, spacing);
            } else {
                let layout = self
                    .field
                    .layout(&self.query, &self.composition, slot.len(), spacing);
                frame.text_field(2, slot.clone(), &layout, spacing);
            }
            self.center_rows(area, &mut frame, &mut rows, spacing);
        }
        let hint = self.center_hint(buttons, slot.len(), spacing);
        frame.styled_label(area.h - 2, slot, &hint, TEXT, spacing, LabelStyle::Dimmed);
        (frame, rows)
    }
}
