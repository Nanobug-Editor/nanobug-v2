use super::super::super::Press;
use super::super::view::value_col;
use super::*;
use crate::{
    grid::render::{Frame, Rect},
    ui::{
        text::TextSpacing,
        theme::{ACCENT, GOLD, MUTED, SELECTION, TEXT},
    },
};

impl Page {
    pub(in crate::grid::windows::palette::center) fn controls(
        &self,
        y: usize,
        narrow: bool,
        append: &mut impl FnMut(usize, &[(Op, &'static str)]),
    ) {
        use Op::*;
        let back = (Close, "palette.back");
        match self.screen {
            Screen::List { .. } => {
                append(
                    1,
                    &[
                        (Global, "key_center.global"),
                        (Project, "key_center.project"),
                        (New, "composites.new"),
                    ],
                );
                let mut actions = vec![back, (Edit, "key_center.edit"), (More, "key_center.more")];
                if !narrow {
                    actions.extend([
                        (Delete, "key_center.delete"),
                        (Bind, "composites.bind"),
                        (Execute, "composites.execute"),
                        (Copy, "composites.copy"),
                        if self.scope == Location::Global {
                            (Local, "composites.local")
                        } else {
                            (Promote, "composites.promote")
                        },
                    ]);
                }
                append(y, &actions);
            }
            Screen::Draft(ref draft) => {
                if matches!(draft.section, Section::Summary) {
                    append(
                        2,
                        &[
                            (Input, "composites.add_input"),
                            (Add, "composites.step_button"),
                            (Output, "composites.add_output"),
                        ],
                    );
                    append(
                        y,
                        &[
                            (Save, "key_center.save"),
                            back,
                            (MoveUp, "composites.up"),
                            (MoveDown, "composites.down"),
                            (Delete, "key_center.delete"),
                        ],
                    );
                } else {
                    append(
                        y,
                        &[(Save, "key_center.save"), back, (Clear, "key_center.clear")],
                    );
                }
            }
            Screen::Review(ref plan) => {
                let keep = if plan.restores_global {
                    "composites.restore"
                } else if plan.references.is_empty() && plan.inherited.is_empty() {
                    "composites.delete"
                } else {
                    "composites.keep"
                };
                if plan.references.is_empty() {
                    append(y, &[(Close, "palette.cancel"), (Confirm, keep)]);
                } else {
                    append(2, &[(Unbind, "composites.unbind"), (Confirm, keep)]);
                    append(
                        y,
                        &[(Close, "palette.cancel"), (Replace, "composites.replace")],
                    );
                }
            }
            Screen::Commands | Screen::Replacements | Screen::Options(_) => {
                append(y, &[(Edit, "key_center.choose"), back])
            }
        }
    }
}

impl Palette {
    pub(in crate::grid::windows::palette::center) fn press_sequence(
        &mut self,
        area: Rect,
        x: f32,
        y: f32,
        double: bool,
        spacing: &TextSpacing,
    ) -> Option<Press<Op>> {
        let body = self.body(area);
        if matches!(
            self.sequence_page().map(|p| &p.screen),
            Some(Screen::Review(_))
        ) {
            return self
                .scroll
                .rows(self.row_count(), body.h)
                .hit(y - 4.)
                .map(|i| Press::Row(i, None));
        }
        if y as usize == 2 && self.sequence_draft().is_none() {
            if let Some(Center::Sequences(page)) = self.center.as_deref_mut() {
                page.search = true;
            }
            let offset = self
                .field
                .layout(&self.query, &self.composition, area.w - 4, spacing)
                .byte_at((x - 2.).max(0.), spacing);
            self.field.place(&self.query, offset, false);
            return None;
        }
        let i = self.scroll.rows(self.row_count(), body.h).hit(y - 4.)?;
        if self.editing_field() && i == self.selected {
            let col = value_col(body);
            let byte = self
                .field
                .layout(&self.query, &self.composition, body.w - col - 1, spacing)
                .byte_at((x - (col + 1) as f32).max(0.), spacing);
            self.field.place(&self.query, byte, false);
            return None;
        }
        let list = matches!(
            self.sequence_page().map(|p| &p.screen),
            Some(Screen::List { .. })
        );
        Some(Press::Row(i, (double || !list).then_some(Op::Edit)))
    }

    pub(in crate::grid::windows::palette::center) fn sequence_frames(
        &self,
        area: Rect,
        frame: &mut Frame,
        rows: &mut Frame,
        spacing: &TextSpacing,
    ) {
        let body = self.body(area);
        let first = self.scroll.y().first_cell();
        let page = self.sequence_page().unwrap();
        let slot = 2..area.w - 2;
        let list = matches!(page.screen, Screen::List { .. });
        let form = matches!(page.screen, Screen::Draft(_));
        let count = if self.matches.is_empty() {
            0
        } else {
            self.selected + 1
        };
        let position = format!("{count}/{}", self.matches.len());
        let end = slot
            .end
            .saturating_sub(spacing.columns(&position) + 1)
            .max(slot.start);
        if !list {
            frame.label(
                1,
                slot.start..end,
                &spacing.ellipsize(&self.header, end - slot.start),
                GOLD,
                spacing,
            );
        }
        let review = matches!(page.screen, Screen::Review(_));
        if !form && !review {
            if self.query.is_empty() && self.composition.is_empty() {
                frame.label(
                    2,
                    slot.clone(),
                    text(if list {
                        "palette.search"
                    } else {
                        "composites.search"
                    }),
                    MUTED,
                    spacing,
                );
            } else {
                let field = self
                    .field
                    .layout(&self.query, &self.composition, slot.len(), spacing);
                frame.text_field(2, slot.clone(), &field, spacing);
            }
        }
        let title = format!("{}   ·   {}", text("composites.title"), self.header);
        let label = if list {
            title.as_str()
        } else if review {
            text("composites.references")
        } else if form {
            text("key_center.fields")
        } else {
            text("key_center.choose")
        };
        frame.label(
            3,
            slot.start..end,
            &spacing.ellipsize(label, end - slot.start),
            MUTED,
            spacing,
        );
        frame.label(3, end..slot.end, &position, MUTED, spacing);
        if self.matches.is_empty() {
            let message = text(if review {
                "composites.no_refs"
            } else if list {
                "composites.empty"
            } else {
                "key_center.empty"
            });
            rows.label(
                0,
                1..body.w - 1,
                &spacing.ellipsize(message, body.w - 2),
                MUTED,
                spacing,
            );
        }
        let col = if form {
            value_col(body)
        } else {
            (body.w * 2 / 5).max(5)
        };
        for (n, &index) in self.matches.iter().skip(first).take(body.h + 1).enumerate() {
            let selected = n + first == self.selected;
            let row = &self.rows[index];
            if selected {
                rows.tint(n, 0, body.w, SELECTION);
            }
            let (left, right) = if form {
                (&row.id, &row.title)
            } else {
                (&row.title, &row.id)
            };
            rows.label(
                n,
                1..col - 1,
                &spacing.ellipsize(left, col - 2),
                if selected { GOLD } else { TEXT },
                spacing,
            );
            let range = col..body.w - 1;
            if selected && page.editing() {
                let field = self
                    .field
                    .layout(&self.query, &self.composition, range.len(), spacing);
                rows.text_field(n, range, &field, spacing);
            } else {
                rows.label(
                    n,
                    range.clone(),
                    &spacing.ellipsize_start(right, range.len()),
                    if selected { ACCENT } else { MUTED },
                    spacing,
                );
            }
        }
        if let Some(row) = self.selected() {
            let detail = if let Some(reason) = &row.disabled {
                format!("{reason}  ·  {}", row.id)
            } else if review {
                format!("{}  ·  {}", row.title, row.id)
            } else if form {
                if spacing.columns(&row.title) <= body.w.saturating_sub(col + 1) {
                    String::new()
                } else {
                    row.title.clone()
                }
            } else if row.keys.is_empty() && spacing.columns(&row.id) < body.w - col {
                String::new()
            } else {
                format!("{}  {}", row.id, row.keys.join(" · "))
            };
            frame.label(
                area.h - 4,
                slot.clone(),
                &spacing.ellipsize(&detail, slot.len()),
                MUTED,
                spacing,
            );
        }
    }
}
