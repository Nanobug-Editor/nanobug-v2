use super::super::{Buttons, Press};
use super::{Center, Op, Palette};
use crate::{
    grid::render::{Frame, Rect},
    ui::{
        components::{
            grid_button_row::BorrowedButtonRow, grid_form_row::GridFormRow,
            grid_text_field::FieldLayout,
        },
        text::TextSpacing,
        theme::{GOLD, MUTED, SELECTION, TEXT},
    },
};
use nanobug::i18n::text;

impl Palette {
    pub(super) fn form_row(&self, body: Rect) -> GridFormRow {
        // Binding captions leave an extra column before the value.
        let gap = if self.draft().is_some() { 2 } else { 1 };
        GridFormRow::new(1..body.w.saturating_sub(1), (body.w / 3).clamp(5, 25), gap)
    }

    pub(super) fn form_field(&self, row: &GridFormRow, spacing: &TextSpacing) -> FieldLayout<'_> {
        row.layout(&self.field, &self.query, &self.composition, spacing)
    }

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
            let form = self.form_row(body);
            let layout = self.form_field(&form, spacing);
            let row = self.selected as f32 - self.scroll.y().position();
            return (
                body.x as f32 + form.caret_column(&layout),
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
        let body = self.body(area);
        let hit = self
            .scroll
            .rows(self.row_count(), body.h)
            .hit(y - (body.y - area.y) as f32);
        if self.editing_field() && hit == Some(self.selected) {
            let form = self.form_row(body);
            let offset = form.input_offset(x - (body.x - area.x) as f32);
            let byte = self.form_field(&form, spacing).byte_at(offset, spacing);
            self.field.place(&self.query, byte, false);
            return None;
        }
        if self.sequence_page().is_some() {
            return self.press_sequence(area, (x, y), hit, double, spacing);
        }
        if self.transfer_page().is_some()
            || self.preference().is_some()
            || (self.draft().is_some() && !self.recording())
        {
            return hit.map(|index| Press::Row(index, Some(Op::Edit)));
        }
        if let Some(Center::List { search, .. }) = self.center.as_deref_mut() {
            if y as usize == 2 {
                *search = true;
                let byte = self
                    .field
                    .layout(&self.query, &self.composition, area.w - 4, spacing)
                    .byte_at((x - 2.).max(0.), spacing);
                self.field.place(&self.query, byte, false);
            } else if let Some(index) = hit {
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
            let form = GridFormRow::new(1..body.w - 1, col, 1);
            for (n, row) in self.rows.iter().skip(first).take(body.h + 1).enumerate() {
                rows.form_row(
                    n,
                    &form,
                    (n + first == self.selected).then_some(SELECTION),
                    spacing,
                    |label| label.text(&row.title, GOLD),
                    |value| value.text(&row.id, TEXT),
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
            let form = self.form_row(body);
            let col = form.value().start;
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
                rows.form_row(
                    n,
                    &form,
                    selected.then_some(SELECTION),
                    spacing,
                    |label| label.text(&field.label(col < 20), if selected { GOLD } else { TEXT }),
                    |slot| {
                        if selected && draft.editing {
                            slot.field(&self.form_field(&form, spacing));
                        } else {
                            let value = field.display(&draft.entry);
                            if value.is_empty() {
                                slot.text(&field.placeholder(), MUTED);
                            } else {
                                slot.text(&value, TEXT);
                            }
                        }
                    },
                );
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
        let hints = self.center_hints(buttons, slot.len(), spacing);
        frame.key_hints(area.h - 2, slot.start, &hints, (TEXT, TEXT), spacing);
        (frame, rows)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::grid::windows::palette::center::{Captions, transfer::Stage};
    use gpui::{FontId, NoopTextSystem};
    use std::sync::Arc;

    #[test]
    fn transfer_form_click_caret_and_preedit_share_the_visible_value() {
        let spacing = TextSpacing::new(Arc::new(NoopTextSystem::new()), FontId(0), 16., 8.);
        let buttons = Buttons {
            center: Captions::from_keys(|_| None),
            run: None,
            diagnose: None,
            details: None,
            close: None,
            previous: None,
            next: None,
        };
        let area = Rect {
            x: 7,
            y: 3,
            w: 26,
            h: 14,
        };
        let mut palette = Palette::new(vec![]);
        palette.show_transfer(1, Stage::Import);
        palette.insert("ab\u{301}cd");
        // The value begins at local column 9, or column 16 in the window.
        assert!(
            palette
                .press_center(area, (10.8, 4.25), false, &buttons, &spacing)
                .is_none()
        );
        let (x, y, _, _, visible) = palette.caret(area, &spacing);
        assert!(visible);
        assert_eq!((x, y), (18., 7.));
        palette.composition_mut().mark(None, "中文", Some(1..1));
        let (_, body) = palette.center_frames(area, &buttons, &spacing);
        assert_eq!(body.label_ink("ab\u{301}中文cd"), Some((TEXT, false)));
        palette.insert("中");
        let (_, body) = palette.center_frames(area, &buttons, &spacing);
        assert_eq!(body.label_ink("ab\u{301}中cd"), Some((TEXT, false)));
    }
}
