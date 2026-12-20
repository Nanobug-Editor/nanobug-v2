//! Sticky ancestor placement, scrolling and hit testing in one shared row coordinate system.

use crate::ui::components::grid_view::GridView;

use super::{GridTree, TreeRow, tree::TreeHit};
use nanobug::animation::scroll::ScrollInput;

/// One viewport sample, expressed in rows relative to the complete tree's content origin.
pub(crate) struct TreeViewport<'a> {
    /// Current visible hierarchy, independent of filesystem or window ownership.
    tree: &'a GridTree,
    /// Continuous scroll displacement in whole-tree row coordinates.
    scroll: f32,
    /// Total viewport height, including fixed and scrolling rows.
    height: usize,
    /// Visible-preorder indices, ordered from the highest ancestor to the deepest pinned node.
    pinned: Vec<usize>,
}

impl GridTree {
    /// Lay out `height` rows at continuous `scroll`, pinning eligible ancestors within their subtree.
    /// Always keep one scrolling row; a zero/one-row viewport falls back to ordinary scrolling.
    pub(crate) fn viewport(&self, scroll: f32, height: usize) -> TreeViewport<'_> {
        let scroll = scroll.max(0.);
        let mut pinned: Vec<usize> = Vec::new();
        let limit = height.saturating_sub(1);
        while pinned.len() < limit {
            let top = scroll + pinned.len() as f32;
            let anchor = top.floor() as usize;
            if anchor >= self.nodes.len() {
                break;
            }
            let mut chain = Vec::new();
            let mut current = Some(anchor);
            while let Some(index) = current {
                chain.push(index);
                current = self.nodes[index].parent;
            }
            let next = chain.into_iter().rev().find(|&index| {
                self.nodes[index].sticky
                    && pinned
                        .last()
                        .is_none_or(|&parent| index > parent && index < self.nodes[parent].end)
            });
            let Some(index) = next else { break };
            pinned.push(index);
        }
        TreeViewport {
            tree: self,
            scroll,
            height,
            pinned,
        }
    }

    /// Advance the caller-owned `scroll` using `input`, keeping `selected` below sticky rows.
    /// Return the selected owner ID and its visual displacement in rows at monotonic `now`.
    pub(crate) fn track_scroll(
        &self,
        scroll: &mut GridView,
        input: ScrollInput,
        selected: Option<usize>,
        height: usize,
        now: f64,
    ) -> (Option<usize>, f32) {
        let before = self.viewport(scroll.y().position(), height);
        let previous = selected;
        let previous_y = selected.and_then(|id| before.row_y(id));
        let target = self.viewport(scroll.y().target() as f32, height);
        let pinned = target.pinned_count();
        let caret = selected
            .filter(|&id| !target.is_pinned(id))
            .and_then(|id| self.position(id))
            .map(|row| row.saturating_sub(pinned));
        let (moved, _) = scroll.y_mut().track_rows(
            input,
            caret,
            height.saturating_sub(pinned),
            self.len().saturating_sub(pinned),
            now,
        );
        let selected = if caret.is_some() {
            moved.and_then(|row| self.nodes.get(row + pinned).map(|node| node.id))
        } else {
            selected
        };
        // Navigation can enter a branch with more pinned ancestors than the old destination.
        // Wheel selection follows the animated position, so reconciling it against the future
        // target would cancel fast scrolling and discard the shared fourth-row margin.
        if matches!(input, ScrollInput::Reveal)
            && let Some(id) = selected
            && let Some(row) = self.position(id)
        {
            for _ in 0..height {
                let target = self.viewport(scroll.y().target() as f32, height);
                let inset = target.pinned_count();
                if target.is_pinned(id)
                    || row >= scroll.y().target() + inset && row < scroll.y().target() + height
                {
                    break;
                }
                let first = if row < scroll.y().target() + inset {
                    row.saturating_sub(inset)
                } else {
                    row.saturating_sub(height.saturating_sub(1))
                };
                scroll.y_mut().track_rows(
                    ScrollInput::Position(first),
                    Some(row.saturating_sub(inset)),
                    height.saturating_sub(inset),
                    self.len().saturating_sub(inset),
                    now,
                );
            }
        }
        let after = self.viewport(scroll.y().position(), height);
        let delta = if previous == selected {
            previous_y
                .zip(selected.and_then(|id| after.row_y(id)))
                .map_or(scroll.y().position() - before.scroll, |(before, after)| {
                    before - after
                })
        } else {
            scroll.y().position() - before.scroll
        };
        (selected, delta)
    }
}

impl<'a> TreeViewport<'a> {
    /// Rows reserved above the scrolling content, also the body's top clipping inset.
    pub(crate) fn pinned_count(&self) -> usize {
        self.pinned.len()
    }

    /// Whether owner `id` is displayed in this sample's fixed strip.
    pub(crate) fn is_pinned(&self, id: usize) -> bool {
        self.pinned
            .iter()
            .any(|&index| self.tree.nodes[index].id == id)
    }

    /// Fixed strip rows and their original tree identities, retaining indentation and guides.
    pub(crate) fn pinned_rows(&self) -> impl Iterator<Item = (usize, TreeRow<'a>)> + '_ {
        self.pinned.iter().enumerate().map(|(y, &index)| {
            (
                y,
                TreeRow {
                    tree: self.tree,
                    index,
                },
            )
        })
    }

    /// Retained scrolling rows relative to `floor(scroll)`; clip them below `pinned_count()`.
    pub(crate) fn scrolling_rows(&self) -> impl Iterator<Item = (usize, TreeRow<'a>)> + '_ {
        self.tree
            .visible_rows(self.scroll.floor() as usize, self.height)
            .filter(|(_, row)| !self.is_pinned(row.id()))
    }

    /// Displayed row position for owner `id`, or `None` when clipped out of this viewport.
    pub(crate) fn row_y(&self, id: usize) -> Option<f32> {
        if let Some(y) = self
            .pinned
            .iter()
            .position(|&index| self.tree.nodes[index].id == id)
        {
            return Some(y as f32);
        }
        let y = self.tree.position(id)? as f32 - self.scroll;
        (y + 1. > self.pinned_count() as f32 && y < self.height as f32).then_some(y)
    }

    /// Hit-test `y` in viewport-relative rows, prioritizing the fixed strip over its covered content.
    pub(crate) fn hit(&self, y: f32) -> Option<TreeHit> {
        if y < 0. || y >= self.height as f32 {
            return None;
        }
        if let Some(&index) = self.pinned.get(y.floor() as usize) {
            return Some(TreeHit {
                id: self.tree.nodes[index].id,
                aligned_first: self.scroll.floor() as usize,
                pinned: true,
            });
        }
        let index = (y + self.scroll).floor() as usize;
        Some(TreeHit {
            id: self.tree.nodes.get(index)?.id,
            aligned_first: index.saturating_sub(y.floor() as usize),
            pinned: false,
        })
    }
}
