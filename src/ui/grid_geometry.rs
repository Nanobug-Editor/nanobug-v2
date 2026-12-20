//! Character-cell coordinates shared by UI components and the grid renderer.

/// Half-open rectangle in character cells.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Rect {
    /// First column.
    pub x: usize,
    /// First row.
    pub y: usize,
    /// Width in cells.
    pub w: usize,
    /// Height in cells.
    pub h: usize,
}

impl Rect {
    /// Rank neighbors sharing a cross-axis span by edge gap, then twice the center distance.
    pub(crate) fn neighbor_score(self, rect: Self, dx: isize, dy: isize) -> Option<(usize, usize)> {
        if self.w == 0 || self.h == 0 || rect.w == 0 || rect.h == 0 {
            return None;
        }
        let (gap, first, second) = match (dx.signum(), dy.signum()) {
            (-1, 0) => (
                self.x.checked_sub(rect.x + rect.w),
                (self.y, self.h),
                (rect.y, rect.h),
            ),
            (1, 0) => (
                rect.x.checked_sub(self.x + self.w),
                (self.y, self.h),
                (rect.y, rect.h),
            ),
            (0, -1) => (
                self.y.checked_sub(rect.y + rect.h),
                (self.x, self.w),
                (rect.x, rect.w),
            ),
            (0, 1) => (
                rect.y.checked_sub(self.y + self.h),
                (self.x, self.w),
                (rect.x, rect.w),
            ),
            _ => return None,
        };
        if first.0 >= second.0 + second.1 || second.0 >= first.0 + first.1 {
            return None;
        }
        let center_distance = (2 * first.0 + first.1).abs_diff(2 * second.0 + second.1);
        Some((gap?, center_distance))
    }

    /// Fit `area` to this viewport by clipping its size and shifting its origin inside.
    pub(super) fn fit(self, area: Rect) -> Rect {
        let w = area.w.min(self.w);
        let h = area.h.min(self.h);
        Rect {
            x: area.x.clamp(self.x, self.x + (self.w - w)),
            y: area.y.clamp(self.y, self.y + (self.h - h)),
            w,
            h,
        }
    }

    /// Anchor a rectangle at the lower-right corner in workspace grid coordinates.
    pub(super) fn bottom_right(self, w: usize, h: usize) -> Rect {
        self.fit(Rect {
            x: self.x + self.w.saturating_sub(w),
            y: self.y + self.h.saturating_sub(h),
            w,
            h,
        })
    }

    /// Center a rectangle horizontally, keeping its top as close as possible to workspace `row`.
    pub(super) fn centered_on_row(self, row: usize, w: usize, h: usize) -> Rect {
        self.fit(Rect {
            x: self.x + self.w.saturating_sub(w) / 2,
            y: row,
            w,
            h,
        })
    }

    /// Whether the cell at `(x, y)` lies inside this rectangle.
    pub(crate) fn contains(self, x: usize, y: usize) -> bool {
        x >= self.x && y >= self.y && x - self.x < self.w && y - self.y < self.h
    }
}
