use super::state::GridMenu;
use crate::{
    grid::render::Rect,
    ui::{
        components::{grid_popup::GridPopup, grid_shortcut::GridShortcut},
        text::TextSpacing,
    },
};
use gpui::{Bounds, Pixels, Point};

impl GridMenu {
    /// Logical caret geometry is available before retained text entities are first allocated.
    pub(crate) fn row_position(
        &self,
        viewport: Rect,
        spacing: &TextSpacing,
    ) -> Option<(Rect, usize, f32)> {
        let level = self.levels.get(self.active)?;
        let area = self.areas(viewport, spacing).get(self.active).copied()?;
        Some((
            self.body(self.active, area),
            level.selected?,
            level.scroll.y().position(),
        ))
    }

    /// Compute every menu rectangle together, preserving root anchoring and side flipping.
    pub(crate) fn areas(&self, viewport: Rect, spacing: &TextSpacing) -> Vec<Rect> {
        if viewport.w < 4 || viewport.h < 3 {
            return Vec::new();
        }
        let mut areas: Vec<Rect> = Vec::with_capacity(self.levels.len());
        for depth in 0..self.levels.len() {
            let items = self.items(depth);
            // A longer hint may use free space, but never displace a child
            // that would otherwise fit next to the parent.
            let right_edge = viewport.x + viewport.w;
            let hint_space = if let Some(parent) = areas.last() {
                let right = right_edge.saturating_sub(parent.x + parent.w);
                if right >= 16 {
                    right
                } else {
                    parent.x.saturating_sub(viewport.x)
                }
            } else if self.tree.levels.len() > 1 {
                right_edge.saturating_sub(self.anchor.0) / 2
            } else {
                viewport.w
            };
            let width = items
                .iter()
                .map(|entry| {
                    (GridShortcut::menu(&entry.label, entry.mnemonic).columns(spacing)
                        + 5
                        + usize::from(entry.icon.is_some()) * 2
                        + entry
                            .shortcut
                            .as_ref()
                            .map_or(0, |s| spacing.columns(s) + 2))
                    .max(
                        entry
                            .tooltip
                            .as_ref()
                            .map_or(0, |tip| spacing.columns(tip) + 4),
                    )
                })
                .max()
                .unwrap_or(16)
                .max(16)
                .max((spacing.columns(&self.hint) + 6).min(hint_space))
                .min(viewport.w);
            let height =
                (items.len().clamp(1, 18) + 2 + usize::from(self.has_tips(depth))).min(viewport.h);
            let (x, y) = if depth == 0 {
                self.anchor
            } else {
                let parent = areas[depth - 1];
                let parent_state = &self.levels[depth - 1];
                let row = parent_state
                    .selected
                    .unwrap_or(0)
                    .saturating_sub(parent_state.scroll.y().first_cell());
                let right = parent.x + parent.w;
                let x = if right + width <= viewport.x + viewport.w {
                    right
                } else {
                    parent.x.saturating_sub(width)
                };
                (x, parent.y + row.min(parent.h.saturating_sub(2)))
            };
            areas.push(GridPopup::new(viewport).at(Rect {
                x,
                y,
                w: width,
                h: height,
            }));
        }
        areas
    }

    /// Current keyboard level rectangle, used for page size and focus-local anchors.
    pub(crate) fn area(&self, viewport: Rect, spacing: &TextSpacing) -> Option<Rect> {
        self.areas(viewport, spacing).get(self.active).copied()
    }

    pub(super) fn has_tips(&self, depth: usize) -> bool {
        self.items(depth)
            .iter()
            .any(|entry| entry.tooltip.is_some() || entry.disabled_reason.is_some())
    }

    pub(super) fn body(&self, depth: usize, area: Rect) -> Rect {
        Rect {
            x: area.x + 1,
            y: area.y + 1,
            w: area.w.saturating_sub(2),
            h: area
                .h
                .saturating_sub(2 + usize::from(area.h >= 4 && self.has_tips(depth))),
        }
    }
}

/// A short triangular corridor allows diagonal travel from a parent item to its child.
pub(super) fn in_corridor(
    origin: Point<Pixels>,
    point: Point<Pixels>,
    child: Bounds<Pixels>,
) -> bool {
    let (ox, oy) = (f32::from(origin.x), f32::from(origin.y));
    let (x, y) = (f32::from(point.x), f32::from(point.y));
    let left = f32::from(child.origin.x);
    let right = left + f32::from(child.size.width);
    let edge = if ox < left {
        left
    } else if ox > right {
        right
    } else {
        return false;
    };
    let progress = (x - ox) / (edge - ox);
    if !(0.0..1.0).contains(&progress) {
        return false;
    }
    let top = f32::from(child.origin.y) - 4.;
    let bottom = top + f32::from(child.size.height) + 8.;
    y >= oy + (top - oy) * progress && y <= oy + (bottom - oy) * progress
}
