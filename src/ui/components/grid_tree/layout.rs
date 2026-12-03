//! Indentation and connector geometry for a single visible row.

use super::tree::GridTree;
use std::ops::Range;

/// A visible row borrows the same tree that supplies pointer and caret indices.
pub(crate) struct TreeRow<'a> {
    /// Hierarchy shared by painting, navigation and pointer hits.
    pub(super) tree: &'a GridTree,
    /// This row's index in the visible preorder.
    pub(super) index: usize,
}

impl TreeRow<'_> {
    /// Stable owner identifier for this visible row.
    pub(crate) fn id(&self) -> usize {
        self.tree.nodes[self.index].id
    }

    /// Preferred start of arbitrary row content, with one gutter cell and two per ancestor.
    pub(crate) fn content_column(&self) -> usize {
        1 + 2 * self.tree.nodes[self.index].depth
    }

    /// Fit the content slot before the frame-relative `right` edge, reducing indentation
    /// to reserve `min_width` cells when possible. An empty width yields an empty slot.
    pub(crate) fn content_columns(&self, right: usize, min_width: usize) -> Range<usize> {
        self.content_column().min(right.saturating_sub(min_width))..right
    }

    /// Call `paint` with each connector column, continuation flag and optional arm endpoint.
    /// Top-level rows have no connectors; descendants stop before the actual `content` column.
    pub(crate) fn guides(&self, content: usize, mut paint: impl FnMut(usize, bool, Option<usize>)) {
        let mut current = Some(self.index);
        while let Some(index) = current {
            let node = &self.tree.nodes[index];
            let level = node.depth;
            if level == 0 {
                break;
            }
            let column = 1 + 2 * (level - 1);
            let arm = (index == self.index).then_some(content);
            if column < content && (arm.is_some() || node.later_sibling) {
                paint(column, node.later_sibling, arm);
            }
            current = node.parent;
        }
    }
}
