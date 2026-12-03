use std::ops::Range;

/// One clipped row sample used by painting and hit testing, including fractional overscan.
#[derive(Clone, Copy, Debug)]
pub(crate) struct ViewRows {
    /// Number of content rows after folding or filtering.
    count: usize,
    /// Visible height, excluding borders, headings and pinned rows.
    height: usize,
    /// Continuous first row, clamped to actual content.
    position: f32,
}

impl ViewRows {
    /// Bound `position` to `count` content rows within a `height`-row viewport.
    pub(crate) fn new(count: usize, height: usize, position: f32) -> Self {
        Self {
            count,
            height,
            position: position.max(0.).min(count.saturating_sub(height) as f32),
        }
    }
    /// Content indices intersecting this viewport; an empty viewport yields no rows.
    pub(crate) fn range(self) -> Range<usize> {
        let first = self.position.floor() as usize;
        first..if self.height == 0 {
            first
        } else {
            (self.position.ceil() as usize)
                .saturating_add(self.height)
                .min(self.count)
        }
    }
    /// Map viewport-local `row` to content, rejecting points outside the clip.
    pub(crate) fn hit(self, row: f32) -> Option<usize> {
        if !(0.0..self.height as f32).contains(&row) {
            return None;
        }
        let index = (row + self.position).floor() as usize;
        (index < self.count).then_some(index)
    }
    /// Continuous first visible row.
    pub(crate) fn position(self) -> f32 {
        self.position
    }
    /// Available visible rows.
    pub(crate) fn height(self) -> usize {
        self.height
    }
    /// Reuse the same extents at a new animated `position`.
    pub(crate) fn at(self, position: f32) -> Self {
        Self::new(self.count, self.height, position)
    }
}
