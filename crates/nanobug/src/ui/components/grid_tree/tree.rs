//! Visible preorder and native pointer hit testing for an already expanded tree.

use super::layout::TreeRow;
use gpui::{Bounds, Pixels, Point};
use std::collections::HashSet;

/// Visible nodes form a preorder; parent links here index rows rather than domain nodes.
pub(super) struct Node {
    pub(super) id: usize,
    pub(super) depth: usize,
    pub(super) parent: Option<usize>,
    pub(super) later_sibling: bool,
    /// Exclusive end of this node's visible subtree.
    pub(super) end: usize,
    /// Whether this node can stick above its scrolling descendants.
    pub(super) sticky: bool,
}

/// Content-independent tree geometry retained until the owner's hierarchy or expansion changes.
pub(crate) struct GridTree {
    /// Visible hierarchy only; row content and interaction state stay with the owner.
    pub(super) nodes: Vec<Node>,
}

/// Node under the pointer and the integer scroll offset that leaves it on the clicked row.
pub(crate) struct TreeHit {
    pub(crate) id: usize,
    pub(crate) aligned_first: usize,
    /// Fixed rows keep the current fractional scroll position when selected.
    pub(crate) pinned: bool,
}

impl GridTree {
    /// Return the owner's parent ID for a visible preorder index in constant time.
    /// The owner still decides whether selecting that parent also folds its descendants.
    pub(crate) fn parent(&self, index: usize) -> Option<usize> {
        self.nodes
            .get(index)?
            .parent
            .map(|parent| self.nodes[parent].id)
    }

    /// Index `rows` as visible (node ID, depth) pairs in preorder. Roots have depth zero,
    /// without incoming connectors; each child follows its parent or a sibling's subtree.
    pub(crate) fn from_preorder(rows: impl IntoIterator<Item = (usize, usize)>) -> Self {
        Self::from_preorder_with_sticky(rows, [])
    }

    /// Set sticky rows by owner ID while indexing, without a second walk over the tree.
    pub(crate) fn from_preorder_with_sticky(
        rows: impl IntoIterator<Item = (usize, usize)>,
        ids: impl IntoIterator<Item = usize>,
    ) -> Self {
        let sticky: HashSet<_> = ids.into_iter().collect();
        let rows = rows.into_iter();
        let mut nodes: Vec<Node> = Vec::with_capacity(rows.size_hint().0);
        let mut ancestors: Vec<usize> = Vec::new();
        for (id, depth) in rows {
            debug_assert!(depth <= ancestors.len());
            if let Some(&previous) = ancestors.get(depth) {
                nodes[previous].later_sibling = true;
            }
            while ancestors.len() > depth {
                nodes[ancestors.pop().unwrap()].end = nodes.len();
            }
            let parent = ancestors.last().copied();
            ancestors.push(nodes.len());
            nodes.push(Node {
                id,
                depth,
                parent,
                later_sibling: false,
                end: 0,
                sticky: sticky.contains(&id),
            });
        }
        for index in ancestors {
            nodes[index].end = nodes.len();
        }
        Self { nodes }
    }

    /// Flatten `nodes` as (parent ID, expanded) pairs in sibling insertion order. IDs are input
    /// indices and parents precede children, including when separate subtrees interleave.
    pub(crate) fn from_parents(nodes: impl IntoIterator<Item = (Option<usize>, bool)>) -> Self {
        Self::from_parents_with_sticky(nodes, [])
    }

    /// Apply the same sticky IDs when flattening a parent-indexed hierarchy.
    pub(crate) fn from_parents_with_sticky(
        nodes: impl IntoIterator<Item = (Option<usize>, bool)>,
        ids: impl IntoIterator<Item = usize>,
    ) -> Self {
        let mut children: Vec<(bool, Vec<usize>)> = Vec::new();
        let mut top = Vec::new();
        for (id, (parent, open)) in nodes.into_iter().enumerate() {
            if let Some(parent) = parent {
                children[parent].1.push(id);
            } else {
                top.push(id);
            }
            children.push((open, Vec::new()));
        }
        let mut pending: Vec<_> = top.into_iter().rev().map(|id| (id, 0)).collect();
        let preorder = std::iter::from_fn(|| {
            let (id, depth) = pending.pop()?;
            let (open, descendants) = &children[id];
            if *open {
                pending.extend(descendants.iter().rev().map(|&child| (child, depth + 1)));
            }
            Some((id, depth))
        });
        Self::from_preorder_with_sticky(preorder, ids)
    }

    /// Number of rows contributing to the scroll range.
    pub(crate) fn len(&self) -> usize {
        self.nodes.len()
    }

    /// Find a visible row by its owner's ID, for navigation, caret placement and scroll reveal.
    pub(crate) fn position(&self, id: usize) -> Option<usize> {
        self.nodes.iter().position(|node| node.id == id)
    }

    /// Move from a visible row by a signed offset, stopping at the first or last visible node.
    pub(crate) fn offset(&self, row: usize, delta: isize) -> Option<usize> {
        self.id_at(
            row.saturating_add_signed(delta)
                .min(self.len().saturating_sub(1)),
        )
    }

    /// Return the owner ID of a logical row.
    fn id_at(&self, index: usize) -> Option<usize> {
        self.nodes.get(index).map(|node| node.id)
    }

    /// Yield frame-relative rows, including the partial last row needed by smooth scrolling.
    pub(crate) fn visible_rows(
        &self,
        first: usize,
        height: usize,
    ) -> impl Iterator<Item = (usize, TreeRow<'_>)> {
        let end = first
            .saturating_add(height)
            .saturating_add(usize::from(height > 0))
            .min(self.len());
        (first..end)
            .enumerate()
            .map(|(y, index)| (y, TreeRow { tree: self, index }))
    }

    /// Hit-test the half-open pixel viewport using the current animated offset in rows.
    pub(crate) fn hit(
        &self,
        viewport: Bounds<Pixels>,
        point: Point<Pixels>,
        line_height: f32,
        scroll: f32,
    ) -> Option<TreeHit> {
        if point.x < viewport.left()
            || point.x >= viewport.right()
            || point.y < viewport.top()
            || point.y >= viewport.bottom()
        {
            return None;
        }
        let height = (f32::from(viewport.size.height) / line_height).round() as usize;
        self.viewport(scroll, height)
            .hit(f32::from(point.y - viewport.top()) / line_height)
    }
}
