use super::state::GridMenu;
use crate::{
    grid::render::{Frame, GridLayer, Metrics, Rect},
    ui::{
        text::{LabelStyle, TextSpacing},
        theme::{ACCENT, CURRENT, MUTED, TEXT, ThemeComponent},
    },
};
use gpui::{App, AppContext};
use nanobug_ui_model::menu::MenuKind;

/// The last-painted active menu body, shared with the host's animated row cursor.
pub(crate) struct MenuViewport<'a> {
    pub(crate) panel: &'a gpui::Entity<crate::grid::render::Panel>,
    pub(crate) area: Rect,
    pub(crate) scroll: &'a nanobug::animation::scroll::GridScroll,
    pub(crate) rows: usize,
}

impl GridMenu {
    /// Publish border and clipped scrolling rows for every visible menu level.
    pub(crate) fn refresh(
        &mut self,
        viewport: Rect,
        spacing: &TextSpacing,
        metrics: Metrics,
        cx: &mut App,
    ) {
        self.painted_areas = self.areas(viewport, spacing);
        for (depth, area) in self.painted_areas.iter().copied().enumerate() {
            self.levels[depth].panels.get_or_insert_with(|| {
                std::array::from_fn(|_| cx.new(|_| crate::grid::render::Panel::new(metrics)))
            });
            let level = &self.levels[depth];
            let declaration = &self.tree.levels[&level.key];
            let body = self.body(depth, area);
            let mut chrome = Frame::titled(area, &declaration.title, spacing);
            chrome.set_theme_component(ThemeComponent::Editor);
            chrome.exclude_theme_background(Rect {
                x: 1,
                y: 1,
                w: body.w,
                h: body.h,
            });
            chrome.styled_label(
                area.h - 1,
                3..area.w.saturating_sub(3),
                &self.hint,
                MUTED,
                spacing,
                LabelStyle::Dimmed,
            );
            if body.h + 2 < area.h
                && let Some(tip) = level
                    .hovered.or(level.selected)
                    .and_then(|row| declaration.items.get(row))
                    .and_then(|entry| entry.tooltip.as_deref().or(entry.disabled_reason.as_deref()))
            {
                chrome.styled_label(
                    body.h + 1,
                    2..area.w - 2,
                    tip,
                    MUTED,
                    spacing,
                    LabelStyle::Dimmed,
                );
            }
            let height = body.h + usize::from(level.scroll.y().fraction() > 0.);
            let mut rows = Frame::new(body.w, height);
            rows.set_theme_component(ThemeComponent::Editor);
            let first = level.scroll.y().first_cell();
            for (y, entry) in declaration
                .items
                .iter()
                .skip(first)
                .take(height)
                .enumerate()
            {
                if matches!(entry.kind, MenuKind::Separator) {
                    rows.text(
                        1,
                        y,
                        &"─".repeat(body.w.saturating_sub(2)),
                        MUTED,
                        body.w.saturating_sub(2),
                    );
                    continue;
                }
                let color = if !entry.enabled {
                    MUTED
                } else if level.selected == Some(first + y) {
                    rows.tint(y, 0, body.w, CURRENT);
                    ACCENT
                } else {
                    TEXT
                };
                let right = body.w.saturating_sub(1);
                let suffix = if matches!(entry.kind, MenuKind::Submenu { .. }) {
                    Some("›")
                } else {
                    entry.shortcut.as_deref()
                };
                let end = if let Some(suffix) = suffix {
                    let start = right.saturating_sub(spacing.columns(suffix).min(right / 2));
                    rows.styled_label(y, start..right, suffix, MUTED, spacing, LabelStyle::Dimmed);
                    start.saturating_sub(2)
                } else {
                    right
                };
                let start = if let Some(icon) = &entry.icon {
                    rows.label(y, 1..end, icon, color, spacing)
                        .saturating_add(1)
                } else {
                    1
                };
                let label = &entry.label;
                if let Some((index, ch)) = entry.mnemonic.and_then(|key| {
                    label
                        .char_indices()
                        .find(|(_, ch)| ch.eq_ignore_ascii_case(&key))
                }) {
                    let before = rows.label(y, start..end, &label[..index], color, spacing);
                    let after = rows.styled_label(
                        y,
                        before..end,
                        &label[index..index + ch.len_utf8()],
                        color,
                        spacing,
                        LabelStyle::Key,
                    );
                    rows.label(
                        y,
                        after..end,
                        &label[index + ch.len_utf8()..],
                        color,
                        spacing,
                    );
                } else {
                    rows.label(y, start..end, label, color, spacing);
                }
            }
            for (panel, frame) in level.panels.as_ref().unwrap().iter().zip([chrome, rows]) {
                panel.update(cx, |panel, cx| panel.set(frame, cx));
            }
        }
    }

    /// Expose the painted row cursor without leaking menu navigation ownership.
    pub(crate) fn cursor_viewport(&self) -> Option<MenuViewport<'_>> {
        let level = &self.levels[self.active];
        Some(MenuViewport {
            panel: &level.panels.as_ref()?[1],
            area: self.body(self.active, *self.painted_areas.get(self.active)?),
            scroll: level.scroll.y(), rows: self.items(self.active).len(),
        })
    }

    /// Layer all menus in order so each child paints and hit-tests above its parent.
    pub(crate) fn layers(
        &self,
        viewport: Rect,
        spacing: &TextSpacing,
        metrics: Metrics,
    ) -> Vec<GridLayer> {
        self.layers_over(Vec::new(), viewport, spacing, metrics)
    }

    /// Cut underlying text out of every popup, including ancestors covered by a flipped child.
    /// No opaque panel fill is introduced: the editor's window material stays continuous.
    pub(crate) fn layers_over(
        &self,
        mut underlay: Vec<GridLayer>,
        viewport: Rect,
        spacing: &TextSpacing,
        metrics: Metrics,
    ) -> Vec<GridLayer> {
        for (depth, area) in self.areas(viewport, spacing).into_iter().enumerate() {
            let level = &self.levels[depth];
            let Some(panels) = level.panels.as_ref() else {
                continue;
            };
            underlay = underlay
                .into_iter()
                .flat_map(|layer| layer.excluding(area.pixels(metrics)))
                .collect();
            underlay.extend([
                GridLayer {
                    panel: panels[0].clone(),
                    bounds: area.pixels(metrics),
                    clip: None,
                },
                GridLayer::scrolled(
                    &panels[1],
                    self.body(depth, area),
                    level.scroll.y().fraction(),
                    metrics,
                ),
            ]);
        }
        underlay
    }
}
