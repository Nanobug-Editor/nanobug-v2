//! Passive project language-loading rows on the shared lower-right hint surface.

use super::Workspace;
use crate::{
    grid::{
        render::{Frame, Rect, exposed_regions},
        workspace::frames::language_server_label,
    },
    ui::{components::grid_popup::GridPopup, text::TextSpacing, theme::MUTED},
};
use gpui::{Bounds, Context, InteractiveElement, IntoElement, ParentElement, Pixels, Styled, div};
use nanobug::{
    i18n,
    plugins::session::{LanguageServerPhase, View},
};

/// Maximum body rows, excluding the title and bottom border.
const MAX_ROWS: usize = 6;
/// Match the usual Leader hint width while allowing long server names to fit.
const MIN_COLUMNS: usize = 34;
/// Keep a long provider name from covering most of a wide workspace.
const MAX_COLUMNS: usize = 60;

/// Collect loading servers for `project` from the published `view`, independent of editor focus.
fn loading_rows(view: &View, project: u64) -> Vec<(&str, LanguageServerPhase)> {
    view.language_server_loading
        .iter()
        .filter(|(key, status)| {
            key.instance.project == project
                && matches!(
                    status.phase,
                    LanguageServerPhase::Starting | LanguageServerPhase::Indexing
                )
        })
        .map(|(_, status)| (status.name.as_str(), status.phase))
        .collect()
}

/// Fit `rows` within `viewport`, limiting body height and measuring captions with `spacing`.
fn hint_area(
    viewport: Rect,
    rows: &[(&str, LanguageServerPhase)],
    spacing: &TextSpacing,
) -> Option<Rect> {
    if rows.is_empty() || viewport.w < 4 || viewport.h < 3 {
        return None;
    }
    let width = rows
        .iter()
        .map(|(name, phase)| {
            spacing.columns(name) + spacing.columns(language_server_label(*phase).0) + 7
        })
        .max()
        .unwrap_or(MIN_COLUMNS)
        .clamp(MIN_COLUMNS, MAX_COLUMNS);
    Some(GridPopup::new(viewport).bottom_right(width, rows.len().min(MAX_ROWS) + 2))
}

impl Workspace {
    /// Locate the passive loading hint, yielding the corner to interactive popups.
    pub(in crate::grid::workspace) fn language_loading_hint_area(&self) -> Option<Rect> {
        if self.modal_open() || self.sequence_hint_area().is_some() {
            return None;
        }
        let project = self.projects.active_project()?;
        let rows = loading_rows(&self.plugins.view, project.plugin_scope);
        hint_area(self.corner_hint_viewport().0, &rows, &self.spacing)
    }

    /// Paint loading rows in `area` through `cx`, excluding higher-priority inline `popup` bounds.
    /// This passive surface installs no focus or key handlers.
    pub(in crate::grid::workspace) fn language_loading_hint_element(
        &self,
        area: Rect,
        popup: Option<Bounds<Pixels>>,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let rows = self
            .projects
            .active_project()
            .map(|project| loading_rows(&self.plugins.view, project.plugin_scope))
            .unwrap_or_default();
        let capacity = area.h.saturating_sub(2).min(MAX_ROWS);
        let shown = if rows.len() > capacity {
            capacity.saturating_sub(1)
        } else {
            rows.len()
        };
        let mut frame = Frame::titled(
            area,
            i18n::text("editor.language_loading_title"),
            &self.spacing,
        );
        frame.offset_pane_borders(gpui::px(0.), self.corner_hint_viewport().1);
        for (index, (name, phase)) in rows.iter().take(shown).enumerate() {
            let (label, color) = language_server_label(*phase);
            let caption = format!("{name} · {label}");
            let caption = self.spacing.ellipsize(&caption, area.w.saturating_sub(4));
            frame.label(
                index + 1,
                2..area.w.saturating_sub(2),
                &caption,
                color,
                &self.spacing,
            );
        }
        if rows.len() > shown && capacity > 0 {
            let count = (rows.len() - shown).to_string();
            let caption = i18n::format("editor.language_loading_more", &[("count", &count)]);
            let caption = self.spacing.ellipsize(&caption, area.w.saturating_sub(4));
            frame.label(
                capacity,
                2..area.w.saturating_sub(2),
                &caption,
                MUTED,
                &self.spacing,
            );
        }
        let panel = self.plugins.loading_panel.clone();
        panel.update(cx, |panel, cx| {
            panel.set_appearance(self.metrics, cx);
            panel.set(frame, cx);
        });
        let bounds = area.pixels(self.metrics);
        // Paint the freshly updated retained frame in this pass, without borrowing popup focus.
        let clips = popup.map_or_else(
            || vec![bounds],
            |popup| exposed_regions(bounds, popup).to_vec(),
        );
        div().absolute().left_0().top_0().size_full().children(
            clips
                .into_iter()
                .filter(|clip| !clip.is_empty())
                .enumerate()
                .map(|(index, clip)| {
                    div()
                        .id(("language-loading-region", index))
                        .absolute()
                        .left(clip.left())
                        .top(clip.top())
                        .w(clip.size.width)
                        .h(clip.size.height)
                        .overflow_hidden()
                        .child(
                            div()
                                .absolute()
                                .left(bounds.left() - clip.left())
                                .top(bounds.top() - clip.top())
                                .w(bounds.size.width)
                                .h(bounds.size.height)
                                .child(panel.clone()),
                        )
                }),
        )
    }
}

#[cfg(test)]
mod tests;
