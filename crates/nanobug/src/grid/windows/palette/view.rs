use super::{Kind, Palette, Press};
use crate::{
    grid::render::{Frame, Metrics, Rect},
    ui::{
        components::{
            grid_button_row::{BorrowedButtonRow, BorrowedButtonSlot, ButtonAlign},
            grid_shortcut::GridShortcut,
        },
        text::{LabelStyle, TextSpacing},
        theme::{GOLD, MUTED, SELECTION, TEXT},
    },
};
use nanobug::i18n;

#[derive(Clone, Copy, PartialEq)]
pub(in crate::grid) enum Action {
    Run,
    Close,
    Diagnose,
    Details,
}

pub(in crate::grid) struct Buttons {
    pub center: super::center::Captions,
    pub run: Option<String>,
    pub diagnose: Option<String>,
    pub details: Option<String>,
    pub close: Option<String>,
    pub previous: Option<String>,
    pub next: Option<String>,
}

fn button<'a>(caption: &'static str, compact: bool, key: Option<&'a str>) -> GridShortcut<'a> {
    match key {
        Some(legend) if !compact => GridShortcut::physical("", i18n::text(caption), legend, ""),
        _ => GridShortcut::localized_button(i18n::text(caption)),
    }
}

impl Buttons {
    fn slots(
        &self,
        area: Rect,
        palette: &Palette,
        spacing: &TextSpacing,
    ) -> Vec<BorrowedButtonSlot<'_, Action>> {
        let kind = palette.kind();
        if kind == Kind::Capture {
            return BorrowedButtonRow::new([(
                Action::Close,
                GridShortcut::localized_button(i18n::text("palette.cancel")),
            )])
            .slots(2..area.w.saturating_sub(2), ButtonAlign::Center, 2, spacing);
        }
        let run = Self::action_label(kind);
        let compact = area.w < 76
            || [
                self.run.as_ref(),
                self.diagnose.as_ref(),
                self.details.as_ref(),
                self.close.as_ref(),
            ]
            .into_iter()
            .flatten()
            .map(|s| spacing.columns(s))
            .sum::<usize>()
                + 43
                > area.w;
        let mut actions = vec![(Action::Run, button(run, compact, self.run.as_deref()))];
        if kind == Kind::Commands || palette.can_expand() {
            actions.push((
                Action::Details,
                button(
                    if palette.can_expand() {
                        "palette.expand"
                    } else {
                        "palette.details"
                    },
                    compact,
                    self.details.as_deref(),
                ),
            ));
        }
        if kind != Kind::Details {
            actions.push((
                Action::Diagnose,
                button("palette.inspect", compact, self.diagnose.as_deref()),
            ));
        }
        actions.push((
            Action::Close,
            button("palette.close", compact, self.close.as_deref()),
        ));
        BorrowedButtonRow::new(actions).slots(
            2..area.w.saturating_sub(2),
            ButtonAlign::Center,
            2,
            spacing,
        )
    }

    fn action_label(kind: Kind) -> &'static str {
        match kind {
            Kind::Report => "palette.settings",
            Kind::Bindings => "palette.view",
            Kind::Details => "palette.back",
            _ => "palette.run",
        }
    }

    fn hint(&self, kind: Kind) -> String {
        let unbound = i18n::text("palette.unbound");
        let move_keys = match (self.previous.as_deref(), self.next.as_deref()) {
            (None, None) => unbound.to_string(),
            (previous, next) => format!(
                "{}/{}",
                previous.unwrap_or(unbound),
                next.unwrap_or(unbound)
            ),
        };
        format!(
            "{}: {} | {}: {} | {}: {}",
            i18n::text("palette.navigate"),
            move_keys,
            i18n::text(Self::action_label(kind)),
            self.run
                .as_deref()
                .map(str::trim)
                .unwrap_or_else(|| i18n::text("palette.unbound")),
            i18n::text("palette.close"),
            self.close
                .as_deref()
                .map(str::trim)
                .unwrap_or_else(|| i18n::text("palette.unbound"))
        )
    }
}

impl Palette {
    pub(in crate::grid) fn body(&self, area: Rect) -> Rect {
        if self.center.is_some() {
            return self.center_body(area);
        }
        Rect {
            x: area.x + 1,
            y: area.y + 2,
            w: area.w.saturating_sub(2),
            h: area.h.saturating_sub(6),
        }
    }

    pub(in crate::grid) fn caret(
        &self,
        area: Rect,
        spacing: &TextSpacing,
    ) -> (f32, f32, f32, bool, bool) {
        if self.center.is_some() {
            return self.center_caret(area, spacing);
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
            (area.y + 1) as f32,
            1.,
            true,
            self.accepts_text() && area.w >= 8 && area.h >= 7,
        )
    }

    fn runnable(&self) -> bool {
        self.selected().is_some_and(|row| row.disabled.is_none())
    }

    /// Filtering a pending search only changes the match list, not the source rows.
    pub(in crate::grid) fn search_hit(
        &self,
        area: Rect,
        position: gpui::Point<gpui::Pixels>,
        metrics: Metrics,
    ) -> Option<usize> {
        let body = self.body(area);
        let bounds = body.pixels(metrics);
        if !self.accepts_text() || self.editing_field() || !bounds.contains(&position) {
            return None;
        }
        let y = f32::from(position.y - bounds.top()) / metrics.lh;
        let row = self.scroll.rows(self.matches.len(), body.h).hit(y)?;
        self.matches.get(row).copied()
    }

    pub(in crate::grid) fn press(
        &mut self,
        area: Rect,
        (x, y): (f32, f32),
        double: bool,
        buttons: &Buttons,
        spacing: &TextSpacing,
    ) -> Option<Press<Action>> {
        if area.w < 8 || area.h < 7 {
            return None;
        }
        let row = y as usize;
        if row == area.h - 3 && !double {
            return BorrowedButtonRow::hit(&buttons.slots(area, self, spacing), x as usize)
                .filter(|action| {
                    (*action != Action::Run || self.runnable())
                        && (*action != Action::Details || self.selected().is_some())
                })
                .map(Press::Button);
        }
        if row == 1 && self.accepts_text() && self.composition.is_empty() {
            let byte = self
                .field
                .layout(&self.query, &self.composition, area.w - 4, spacing)
                .byte_at((x - 2.).max(0.), spacing);
            self.field.place(&self.query, byte, false);
        }
        let body = self.body(area);
        if x >= 1.
            && x < (area.w - 1) as f32
            && let Some(index) = self.scroll.rows(self.matches.len(), body.h).hit(y - 2.)
        {
            let run = double && self.rows[self.matches[index]].disabled.is_none();
            return Some(Press::Row(index, run.then_some(Action::Run)));
        }
        None
    }

    pub(in crate::grid) fn frames(
        &self,
        area: Rect,
        buttons: &Buttons,
        spacing: &TextSpacing,
    ) -> (Frame, Frame) {
        if self.center.is_some() {
            return self.center_frames(area, buttons, spacing);
        }
        let title = match self.kind {
            Kind::Commands => "palette.title",
            Kind::Capture => "palette.diagnose",
            Kind::Report => "palette.report",
            Kind::Bindings => "palette.settings",
            Kind::Details => "palette.details",
        };
        let mut frame = Frame::titled(area, i18n::text(title), spacing);
        let body = self.body(area);
        let first = self.scroll.y().first_cell();
        let mut rows = Frame::viewport(body.w, body.h + 1, first);
        if area.w < 8 || area.h < 7 {
            return (frame, rows);
        }
        let slot = 2..area.w - 2;
        if !self.accepts_text() {
            frame.label(1, slot.clone(), &self.header, GOLD, spacing);
        } else if self.query.is_empty() && self.composition.is_empty() {
            frame.label(
                1,
                slot.clone(),
                i18n::text("palette.search"),
                MUTED,
                spacing,
            );
        } else {
            let layout = self
                .field
                .layout(&self.query, &self.composition, slot.len(), spacing);
            frame.text_field(1, slot.clone(), &layout, spacing);
        }
        for (index, &matched) in self.matches.iter().skip(first).take(body.h + 1).enumerate() {
            let row = &self.rows[matched];
            let selected = first + index == self.selected;
            if selected {
                rows.tint(index, 0, body.w, SELECTION);
            }
            let color = if row.disabled.is_some() {
                MUTED
            } else if selected {
                GOLD
            } else {
                TEXT
            };
            let keys = row
                .keys
                .first()
                .map(String::as_str)
                .unwrap_or_else(|| i18n::text("palette.unbound"));
            let keys = if row.keys.len() > 1 {
                format!("{keys} (+{})", row.keys.len() - 1)
            } else {
                keys.to_owned()
            };
            let max_key = if self.kind == Kind::Details {
                body.w.saturating_sub(4)
            } else {
                body.w / 3
            };
            let split = body.w - 1 - spacing.columns(&keys).min(max_key);
            let middle = if body.w >= 52 && split > 36 {
                (body.w * 2 / 5).min(split.saturating_sub(14))
            } else {
                split
            };
            let id_first = matches!(self.kind, Kind::Report | Kind::Bindings);
            let (caption, detail) = if id_first {
                (&row.id, &row.title)
            } else {
                (&row.title, &row.id)
            };
            let left = 1..middle.saturating_sub(1);
            // Distinct commands of one plugin share a long namespace. Preserve the
            // local identifier on the right when the column cannot fit both parts.
            let caption = if id_first {
                spacing.ellipsize_start(caption, left.len())
            } else {
                spacing.ellipsize(caption, left.len())
            };
            rows.label(index, left.clone(), &caption, color, spacing);
            if middle < split {
                let slot = middle..split - 1;
                let ink = if self.kind == Kind::Report || selected {
                    color
                } else {
                    MUTED
                };
                let detail = if id_first {
                    spacing.ellipsize(detail, slot.len())
                } else {
                    spacing.ellipsize_start(detail, slot.len())
                };
                rows.label(index, slot.clone(), &detail, ink, spacing);
            }
            rows.label(
                index,
                split..body.w - 1,
                &spacing.ellipsize(&keys, body.w - 1 - split),
                if row.keys.is_empty() { MUTED } else { GOLD },
                spacing,
            );
        }
        if self.matches.is_empty() && self.kind != Kind::Capture {
            rows.label(
                0,
                1..body.w - 1,
                i18n::text("help.no_matches"),
                MUTED,
                spacing,
            );
        }
        if self.kind != Kind::Capture {
            frame.styled_label(
                area.h - 2,
                slot.clone(),
                &buttons.hint(self.kind),
                TEXT,
                spacing,
                LabelStyle::Dimmed,
            );
        }
        if let Some(selected) = self.selected() {
            let detail = if let Some(reason) = &selected.disabled {
                format!("{reason}   ·   {}", selected.title)
            } else {
                let name = if self.kind == Kind::Details && !selected.keys.is_empty() {
                    &selected.keys[0]
                } else {
                    &selected.title
                };
                let width = slot.len().saturating_sub(spacing.columns(name) + 7);
                if width < 6 {
                    name.to_owned()
                } else {
                    format!(
                        "{name}   ·   {}",
                        spacing.ellipsize_start(&selected.id, width)
                    )
                }
            };
            frame.label(
                area.h - 4,
                slot.clone(),
                &spacing.ellipsize(&detail, slot.len()),
                MUTED,
                spacing,
            );
        }
        for button in buttons.slots(area, self, spacing) {
            frame.button_enabled(
                area.h - 3,
                &button,
                TEXT,
                spacing,
                (button.action != Action::Run || self.runnable())
                    && (button.action != Action::Details || self.selected().is_some()),
            );
        }
        (frame, rows)
    }
}
