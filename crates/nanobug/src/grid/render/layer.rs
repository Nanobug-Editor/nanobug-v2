//! A retained panel positioned and clipped within the native grid surface.

use super::{Metrics, Panel, Rect};
use gpui::{Bounds, Entity, Pixels, point, px, size};

/// Placement of a retained workspace panel and its optional clip.
#[derive(Clone)]
pub(crate) struct GridLayer {
    /// Panel that owns the shaped content.
    pub panel: Entity<Panel>,
    /// Window-local bounds of the panel's content, including its scroll offset.
    pub bounds: Bounds<Pixels>,
    /// Fixed viewport for a scrollable body.
    pub clip: Option<Bounds<Pixels>>,
    /// Occlusion masks for the narrow strips underneath one or more popups.
    pub feather: crate::ui::components::grid_dialog::FeatherClip,
}

impl GridLayer {
    pub(in crate::grid) fn fit_popup(
        layers: &[Self],
        mask: super::PopupMask,
        cx: &gpui::App,
    ) -> super::PopupMask {
        layers.iter().fold(mask, |mask, layer| {
            layer
                .panel
                .read(cx)
                .fit_popup(layer.bounds, layer.clip, mask)
        })
    }

    /// Preserve retained content outside an overlay, exposing the existing window material.
    pub(crate) fn excluding(
        self,
        overlay: &super::PopupMask,
        scale: f32,
        cx: &gpui::App,
    ) -> Vec<Self> {
        self.outside(std::slice::from_ref(overlay), scale, cx)
    }

    /// The painted row origin moves with smooth scrolling. The viewport stays fixed.
    pub(in crate::grid) fn outside(
        &self,
        masks: &[super::PopupMask],
        scale: f32,
        cx: &gpui::App,
    ) -> Vec<Self> {
        let height = self.panel.read(cx).metrics().lh;
        let masks = masks
            .iter()
            .map(|m| m.align_rows(self.bounds.top(), height));
        super::PopupMask::visible_parts(self.clip.unwrap_or(self.bounds), masks, scale)
            .into_iter()
            .map(|part| Self {
                panel: self.panel.clone(),
                bounds: self.bounds,
                clip: Some(part.bounds),
                feather: self.feather.combined(&part.feather),
            })
            .collect()
    }

    /// Position `panel` in the `rect` viewport at `fraction` of a row, using `metrics`.
    /// The retained body includes one extra row just below the clip.
    pub(crate) fn scrolled(
        panel: &Entity<Panel>,
        rect: Rect,
        fraction: f32,
        metrics: Metrics,
    ) -> Self {
        Self::scrolled_bounds(panel, rect.pixels(metrics), fraction, metrics.lh)
    }

    /// Shift `panel` by `fraction` of `row_height` through the window-local `clip`.
    /// The panel retains one extra row below that viewport.
    pub(in crate::grid) fn scrolled_bounds(
        panel: &Entity<Panel>,
        clip: Bounds<Pixels>,
        fraction: f32,
        row_height: f32,
    ) -> Self {
        Self {
            panel: panel.clone(),
            bounds: Bounds::new(
                clip.origin - point(px(0.), px(fraction * row_height)),
                size(clip.size.width, clip.size.height + px(row_height)),
            ),
            clip: Some(clip),
            feather: Default::default(),
        }
    }
}
