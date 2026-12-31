//! A fixed package summary above the scrollable inspector.
use super::*;
use crate::{
    grid::{render::Frame, windows::plugin_manager::layout::wrap_description},
    ui::{
        components::grid_button_row::{ButtonSlot, GridButtonRow},
        theme::{ACCENT, MUTED, TEXT},
    },
};

impl ManagerView<'_> {
    /// Drawing and pointer routing use the same measured, right-aligned action row.
    fn summary_buttons(&self, area: Rect, package: &Package) -> Vec<ButtonSlot<BrowserAction>> {
        if area.h < 3 || package.actions.is_empty() {
            return Vec::new();
        }
        let left = area.x + 2;
        let right = area.x + area.w.saturating_sub(2);
        let gap = if area.w >= 60 { 2 } else { 1 };
        let width = package
            .actions
            .iter()
            .map(|a| self.action_shortcut(*a).columns(self.spacing))
            .sum::<usize>()
            + gap * (package.actions.len() - 1);
        let compact = width + self.spacing.columns(package.status) + 1 > right.saturating_sub(left);
        let buttons = GridButtonRow::new(package.actions.iter().map(|&action| {
            let caption = self.action_shortcut(action);
            (
                action,
                if compact && !caption.legend().is_empty() {
                    caption.key_only()
                } else {
                    caption
                },
            )
        }));
        buttons.trailing(left..right, area.y + 1..area.y + 2, gap, self.spacing)
    }

    pub(super) fn summary_hit(&self, area: Rect, x: usize, y: usize) -> BrowserHit {
        self.package()
            .and_then(|p| GridButtonRow::hit_at(&self.summary_buttons(area, p), x, y))
            .map_or(BrowserHit::Blocked, BrowserHit::Action)
    }

    pub(super) fn draw_summary(&self, frame: &mut Frame, area: Rect) {
        if area.h < 3 || area.w <= 4 {
            return;
        }
        let spacing = self.spacing;
        let left = area.x + 2;
        let right = area.x + area.w - 2;
        let mut top = area.y + 1;
        let package = self.package();
        let rows = self.source_rows();
        // Detail navigation never changes the package summary.
        let (name, version, description) = if let Some(p) = package {
            (p.name.as_str(), p.version.as_str(), p.description.as_str())
        } else if let Some(row) = rows.get(rows.selected(self.manager.source_selection())) {
            (row.label.as_str(), "", row.description.as_str())
        } else {
            (i18n::text("plugin_manager.description"), "", "")
        };
        frame.section_border(area, MUTED, |frame, slot| {
            let version_width = if version.is_empty() {
                0
            } else {
                2 + spacing.columns(version)
            };
            let width = slot.len().saturating_sub(version_width).max(1);
            let end = frame.label(
                area.y,
                slot.clone(),
                &spacing.ellipsize(name, width),
                TEXT,
                spacing,
            );
            if version_width == 0 || end + 2 >= slot.end {
                end
            } else {
                frame.label(area.y, end + 2..slot.end, version, MUTED, spacing)
            }
        });
        if let Some(p) = package
            && (!p.status.is_empty() || !p.actions.is_empty())
        {
            let buttons = self.summary_buttons(area, p);
            let end = buttons
                .first()
                .map_or(right, |b| b.columns.start.saturating_sub(1));
            if end > left {
                frame.label(
                    top,
                    left..end,
                    &spacing.ellipsize(p.status, end - left),
                    ACCENT,
                    spacing,
                );
            }
            for button in buttons {
                frame.button(button.row, &button, TEXT, spacing);
            }
            top += 1;
        }
        let lines = (area.y + area.h - 1).saturating_sub(top);
        if lines == 1 {
            frame.label(
                top,
                left..right,
                &spacing.ellipsize(description, right - left),
                MUTED,
                spacing,
            );
        } else if lines > 1 {
            for (offset, line) in wrap_description(description, right - left, spacing)
                .iter()
                .enumerate()
            {
                frame.label(top + offset, left..right, line, MUTED, spacing);
            }
        }
    }
}
