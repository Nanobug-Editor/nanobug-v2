use super::*;
use crate::{
    grid::render::{Frame, LabelStyle},
    ui::{
        components::{
            grid_button_row::{ButtonSlot, GridButtonRow},
            grid_tab_bar::TitleTabs,
        },
        theme::{ACCENT, MUTED, SELECTION, TEXT},
    },
};
use std::ops::Range;

fn rule(
    frame: &mut Frame,
    y: usize,
    columns: Range<usize>,
    spacing: &crate::ui::text::TextSpacing,
) {
    if !columns.is_empty() {
        frame.label(
            y,
            columns.clone(),
            &"─".repeat(columns.len()),
            MUTED,
            spacing,
        );
    }
}

impl ManagerView<'_> {
    fn list_actions(&self, layout: &ListLayout) -> Vec<ButtonSlot<BrowserAction>> {
        let list = layout.list;
        let y = list.y + list.h.saturating_sub(2);
        let available = list.w.saturating_sub(4);
        let mut zip = BrowserAction::Zip.shortcut();
        let mut commands = BrowserAction::Commands.shortcut();
        let width = |s: &GridShortcut<'_>| s.columns(self.spacing);
        if width(&zip) + width(&commands) + 1 > available {
            zip = GridShortcut::localized(i18n::text("plugin_manager.local_zip_short")).button();
        }
        if width(&zip) + width(&commands) + 1 > available {
            commands = commands.key_only();
            zip = zip.key_only();
        }
        GridButtonRow::new([
            (BrowserAction::Commands, commands),
            (BrowserAction::Zip, zip),
        ])
        .trailing(
            list.x + 2..list.x + list.w.saturating_sub(2),
            y..y + 1,
            1,
            self.spacing,
        )
    }

    pub(in crate::grid::windows::plugin_manager) fn draw_list_actions(
        &self,
        frame: &mut Frame,
        layout: &ListLayout,
        rows: &VisibleRows<'_>,
    ) {
        let buttons = self.list_actions(layout);
        let Some(first) = buttons.first() else { return };
        let left = layout.list.x + 2;
        let right = layout.list.x + layout.list.w.saturating_sub(2);
        rule(
            frame,
            first.row.saturating_sub(1),
            left..right,
            self.spacing,
        );
        let count = (0..rows.len())
            .filter(|&i| rows[i].package.is_some())
            .count();
        let label = if count == 1 {
            i18n::text("plugin_manager.one_plugin").into()
        } else {
            i18n::format("plugin_manager.plugin_count", &[("count", &count)])
        };
        let space = left..first.columns.start.saturating_sub(1);
        if self.spacing.columns(&label) <= space.len() {
            frame.label(first.row, space, &label, MUTED, self.spacing);
        } else if self.spacing.columns(&count.to_string()) <= space.len() {
            frame.label(first.row, space, &count.to_string(), MUTED, self.spacing);
        }
        for button in buttons {
            frame.button(button.row, &button, TEXT, self.spacing);
        }
    }

    pub(in crate::grid) fn inspector_tabs(&self, layout: &ListLayout) -> TitleTabs<4> {
        let area = layout.detail;
        let range = area.border_title_columns(None);
        let slot = area.x + range.start..area.x + range.end;
        let package = self.package();
        let mut titles = Detail::titles();
        if package
            .as_ref()
            .is_some_and(|p| p.market || p.actions.is_empty())
        {
            titles[1..].fill("");
        }
        let compact = titles
            .iter()
            .map(|s| self.spacing.columns(s))
            .sum::<usize>()
            + 10
            > slot.len();
        if compact && !titles[1].is_empty() {
            titles[1] = i18n::text("plugin_manager.short_rules");
            titles[0] = i18n::text("plugin_manager.short_overview");
        }
        if !titles[1].is_empty()
            && titles
                .iter()
                .map(|title| self.spacing.columns(title))
                .sum::<usize>()
                + 7
                > slot.len()
        {
            let active = self.page().browser_tab().unwrap_or_default();
            for (index, title) in titles.iter_mut().enumerate() {
                if index != active {
                    *title = " ";
                }
            }
        }
        TitleTabs::numbered(slot, titles, compact, self.spacing, 3)
    }

    /// Markdown and list pages share the space immediately inside the tab border.
    pub(super) fn body_area(&self, layout: &ListLayout) -> Rect {
        let area = layout.detail;
        Rect {
            x: area.x + 2,
            y: area.y + 1,
            w: area.w.saturating_sub(5),
            h: area.h.saturating_sub(2),
        }
    }

    pub(in crate::grid::windows::plugin_manager) fn draw_inspector(
        &self,
        frame: &mut Frame,
        layout: &ListLayout,
    ) {
        let focused = self.manager.detail.is_some() || self.reading_review();
        if layout.compact && !focused {
            return;
        }
        self.draw_summary(frame, layout.summary);
        let area = layout.detail;
        let ink = if focused { ACCENT } else { MUTED };
        let tabs = self.inspector_tabs(layout);
        frame.section_border(area, ink, |frame, slot| {
            self.draw_tabs(frame, area.y, tabs, self.page().browser_tab().unwrap_or(0))
                .unwrap_or(slot.start)
        });
        if self.package().is_none() {
            return;
        }
        let body = self.body_area(layout);
        let state = self.inspector_state(layout);
        if state.count > body.h && body.h > 0 {
            let h = (body.h * body.h / state.count).max(1);
            let top = (self.manager.inspector.scroll.y().position() * (body.h - h) as f32
                / (state.count - body.h) as f32)
                .round() as usize;
            for y in top.min(body.h - h)..top.min(body.h - h) + h {
                frame.vertical_rule(body.x + body.w + 1, body.y + y, MUTED);
            }
        }
    }

    /// Use the same line breaks for painting, navigation and action dispatch.
    pub(in crate::grid) fn with_info_layout(mut self, area: Rect) -> Self {
        if self.manager.detail_page == Detail::Info
            && let Some(body) = self.inspector_body(area)
        {
            self.data.module_text = Some((self.spacing, body.w));
        }
        self
    }

    pub(super) fn inspector_body(&self, area: Rect) -> Option<Rect> {
        if !self.uses_plugin_list_layout() {
            return None;
        }
        let layout = self.plugin_list_layout(area);
        if layout.compact && self.manager.detail.is_none() && !self.reading_review() {
            return None;
        }
        let body = self.body_area(&layout);
        if body.h == 0 || body.w == 0 {
            return None;
        }
        Some(body)
    }

    pub(in crate::grid) fn inspector_layer(&self, area: Rect) -> Option<(Rect, Frame)> {
        let body = self.inspector_body(area)?;
        let p = self.package()?;
        if self.document(p).is_some() {
            return None;
        }
        let position = self.manager.inspector.scroll.y().position();
        let rows = self.body_rows(p);
        let count = rows.len();
        let visible = GridList::scrolled(count, body.h, position).range();
        let mut frame = Frame::viewport(body.w, body.h + 1, visible.start);
        frame.hide_theme_background();
        for (y, index) in visible.enumerate() {
            let row = &rows[index];
            let selected = self.manager.detail.is_some() && index == self.manager.selection;
            if selected {
                frame.tint(y, 0, body.w, SELECTION);
            }
            frame.styled_label(
                y,
                0..body.w,
                &self.spacing.ellipsize(&row.label, body.w),
                if selected {
                    ACCENT
                } else if matches!(row.target, Target::RetryModule(_)) {
                    crate::ui::theme::GOLD
                } else {
                    TEXT
                },
                self.spacing,
                if row.disabled {
                    LabelStyle::Dimmed
                } else {
                    LabelStyle::Text
                },
            );
        }
        if count == 0 {
            frame.label(
                0,
                0..body.w,
                if self.page() == Detail::Overview {
                    i18n::text("plugin_manager.no_readme")
                } else if self.page() == Detail::Logs {
                    i18n::text("plugin_manager.no_logs")
                } else {
                    self.presentation.empty_label
                },
                MUTED,
                self.spacing,
            );
        }
        Some((body, frame))
    }

    pub(in crate::grid) fn browser_hit(
        &self,
        area: Rect,
        x: usize,
        y: usize,
        visual_y: f32,
    ) -> Option<BrowserHit> {
        let layout = self.plugin_list_layout(area);
        let showing_detail =
            !layout.compact || self.manager.detail.is_some() || self.reading_review();
        let review = self.reading_review();
        let focused = self.manager.detail.is_some() || review;
        if !review && (!layout.compact || !focused) && layout.list.contains(x, y) {
            if layout.pinned
                && let Some(action) = GridButtonRow::hit_at(&self.list_actions(&layout), x, y)
            {
                return Some(BrowserHit::Action(action));
            }
            if y == layout.list.y
                && let Some(index) = layout.tabs(self.manager, self.spacing).tab_at(x)
            {
                return Some(BrowserHit::Source(index));
            }
            if layout.entries.contains(x, y) {
                let list = self.plugin_list(layout.entries.h, self.source_rows().len());
                if let Some(index) = list.hit(visual_y - layout.entries.y as f32) {
                    return Some(BrowserHit::Row(index));
                }
            }
            return Some(BrowserHit::Blocked);
        }
        if showing_detail && layout.summary.contains(x, y) {
            return Some(self.summary_hit(layout.summary, x, y));
        }
        if !showing_detail || !layout.detail.contains(x, y) {
            return None;
        }
        let p = self.package()?;
        if !review
            && y == layout.detail.y
            && let Some(tab) = self.inspector_tabs(&layout).tab_at(x)
        {
            return Some(BrowserHit::Detail(Detail::BROWSER[tab]));
        }
        let body = self.body_area(&layout);
        if review {
            return Some(BrowserHit::Blocked);
        }
        if body.contains(x, y) && self.document(p).is_none() {
            let list = GridList::scrolled(
                self.body_rows(p).len(),
                body.h,
                self.manager.inspector.scroll.y().position(),
            );
            if let Some(index) = list.hit(visual_y - body.y as f32) {
                return Some(BrowserHit::DetailRow(index));
            }
        }
        Some(BrowserHit::Focus)
    }
}
