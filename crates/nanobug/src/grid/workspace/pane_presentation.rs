//! Keep animated pane pixels aligned with retained layers, pointer input and native caret UI.

#[cfg(all(test, windows))]
mod tests;

use super::{Workspace, editor_splits::SplitAxis, layout::divider_bounds, layout_motion::PaneKey};
use crate::grid::render::{GridLayer, Rect};
use gpui::{Bounds, Context, Pixels, Point, point, px};
use std::path::PathBuf;

/// Identity of a layout whose panes can interpolate without crossing into another page or grid.
#[derive(PartialEq)]
pub(super) struct PaneMotionScope {
    /// Project session owning the panes.
    root: PathBuf,
    /// Selected tabpage within the session.
    page: usize,
    /// Explorer split axis and ordering.
    arrangement: (bool, bool),
    /// Glyph metrics; font changes settle immediately rather than stretching text.
    cells: (f32, f32),
}

impl Workspace {
    /// Retarget the pixel presentation from the authoritative grid layout through `cx`.
    pub(super) fn sync_pane_motion(&mut self, cx: &Context<Self>) {
        let Some(project) = self.projects.active_project() else {
            self.layout_motion.clear();
            self.pane_motion_scope = None;
            self.last_cursor_pane_origin = None;
            return;
        };
        let scope = PaneMotionScope {
            root: project.root.clone(),
            page: project.active_page(),
            arrangement: (project.stacked, project.editor_first),
            cells: (self.metrics.cw, self.metrics.lh),
        };
        let scope_changed = self.pane_motion_scope.as_ref() != Some(&scope);
        if scope_changed {
            self.last_cursor_pane_origin = None;
        }
        let immediate =
            cx.reduce_motion() || self.modal_open() || self.pane_resize.is_some() || scope_changed;
        let mut panes = Vec::new();
        if self.layout.tree.w > 0 && self.layout.tree.h > 0 {
            panes.push((PaneKey::Manager, self.layout.tree.pixels(self.metrics)));
        }
        panes.extend(
            self.editor_rects()
                .into_iter()
                .map(|(id, area)| (PaneKey::Editor(id), area.pixels(self.metrics))),
        );
        let dividers = self
            .editor_dividers()
            .into_iter()
            .chain(self.explorer_divider())
            .map(|(axis, seam)| divider_bounds(axis, seam, self.metrics))
            .collect();
        self.layout_motion.retarget(
            panes,
            dividers,
            self.scroll_epoch.elapsed().as_secs_f64(),
            immediate,
        );
        self.pane_motion_scope = Some(scope);
    }

    /// The target grid allocation associated with `key`.
    fn pane_target(&self, key: PaneKey) -> Option<Bounds<Pixels>> {
        let area = match key {
            PaneKey::Manager => self.layout.tree,
            PaneKey::Editor(id) => {
                self.editor_rects()
                    .into_iter()
                    .find(|(pane, _)| *pane == id)?
                    .1
            }
        };
        Some(area.pixels(self.metrics))
    }

    /// Pixel displacement of `key` from its retained frame's logical origin.
    pub(super) fn pane_translation(&self, key: PaneKey) -> Point<Pixels> {
        self.layout_motion
            .pane(key)
            .zip(self.pane_target(key))
            .map_or(point(px(0.), px(0.)), |(visual, target)| {
                visual.origin - target.origin
            })
    }

    /// Move `bounds` with `key`, adjusting its trailing edges when the corresponding flags are set.
    pub(super) fn animate_pane_bounds(
        &self,
        key: PaneKey,
        mut bounds: Bounds<Pixels>,
        width: bool,
        height: bool,
    ) -> Bounds<Pixels> {
        if let Some((visual, target)) = self.layout_motion.pane(key).zip(self.pane_target(key)) {
            bounds.origin += visual.origin - target.origin;
            if width {
                bounds.size.width =
                    (bounds.size.width + visual.size.width - target.size.width).max(px(0.));
            }
            if height {
                bounds.size.height =
                    (bounds.size.height + visual.size.height - target.size.height).max(px(0.));
            }
        }
        bounds
    }

    /// Place `layer` inside animated `key`; width/height flags keep fixed gutters unscaled.
    pub(super) fn animate_pane_layer(
        &self,
        key: PaneKey,
        mut layer: GridLayer,
        width: bool,
        height: bool,
    ) -> GridLayer {
        layer.bounds = self.animate_pane_bounds(key, layer.bounds, width, height);
        layer.clip = layer
            .clip
            .map(|clip| self.animate_pane_bounds(key, clip, width, height));
        if self.layout_motion.is_active()
            && let Some(pane) = self.layout_motion.pane(key)
        {
            layer.clip = Some(layer.clip.unwrap_or(layer.bounds).intersect(&pane));
        }
        layer
    }

    /// Current six-pixel band for divider `index`, falling back to its grid `axis` and `seam`.
    pub(super) fn animated_divider_bounds(
        &self,
        index: usize,
        axis: SplitAxis,
        seam: Rect,
    ) -> Bounds<Pixels> {
        self.layout_motion
            .divider(index)
            .unwrap_or_else(|| divider_bounds(axis, seam, self.metrics))
    }

    /// Map a visible pane's `position` back to the retained frame without scaling text coordinates.
    pub(super) fn pane_pointer_position(&self, position: Point<Pixels>) -> Point<Pixels> {
        if self.modal_open() || !self.layout_motion.is_active() {
            return position;
        }
        for key in std::iter::once(PaneKey::Manager).chain(
            self.editor_rects()
                .into_iter()
                .map(|(id, _)| PaneKey::Editor(id)),
        ) {
            if let Some((visual, target)) = self.layout_motion.pane(key).zip(self.pane_target(key))
                && visual.contains(&position)
            {
                let logical = position - (visual.origin - target.origin);
                return point(
                    logical.x.clamp(target.left(), target.right() - px(0.001)),
                    logical.y.clamp(target.top(), target.bottom() - px(0.001)),
                );
            }
        }
        position
    }

    /// Update retained panels' absolute glyph clips after a layout sample through `cx`.
    pub(super) fn sync_pane_translations(&self, cx: &mut Context<Self>) {
        let offset = self.pane_translation(PaneKey::Manager);
        for panel in [
            &self.manager_chrome,
            &self.manager_body,
            &self.manager_pinned,
            &self.tree_name_preview,
        ] {
            panel.update(cx, |panel, cx| panel.set_layout_translation(offset, cx));
        }
        if let Some(project) = self.projects.active_project() {
            let offset = self.pane_translation(PaneKey::Editor(project.active_editor_id()));
            for panel in self.editor_panels.all() {
                panel.update(cx, |panel, cx| panel.set_layout_translation(offset, cx));
            }
            for entry in &self.inactive_editor_panels {
                let offset = self.pane_translation(PaneKey::Editor(entry.pane));
                for panel in entry.layers.all() {
                    panel.update(cx, |panel, cx| panel.set_layout_translation(offset, cx));
                }
            }
        }
    }
}
