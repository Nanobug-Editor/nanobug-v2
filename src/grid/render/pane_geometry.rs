//! Shared spacing for docked editors and native plugin windows.

use super::{Metrics, Rect, solid_stroke_width};
use gpui::{Pixels, px};

/// Grid columns reserved between side-by-side framed windows; stacked windows share a row seam.
pub(in crate::grid) const PANE_COLUMN_GAP: usize = 1;
/// Clearance below the content viewport at an exterior bottom edge, in grid rows.
pub(in crate::grid) const PANE_BOTTOM_INSET_ROWS: f32 = 0.25;

/// Distances from a stacked seam to the top and bottom path centerlines.
/// The title edge gets half a stroke less, and the lower edge gets the same amount more.
pub(in crate::grid) fn stacked_path_insets(metrics: Metrics) -> (Pixels, Pixels) {
    let column = px(metrics.cw);
    let half_stroke = solid_stroke_width(metrics.font_size) * 0.5;
    (column - half_stroke, column + half_stroke)
}

/// Return signed vertical shifts of `area`'s paths at stacked seams and the exterior bottom.
pub(in crate::grid) fn pane_border_offsets(
    area: Rect,
    panes: &[Rect],
    metrics: Metrics,
) -> (Pixels, Pixels) {
    if area.w == 0 || area.h == 0 {
        return (px(0.), px(0.));
    }
    let mut offsets = (px(0.), px(metrics.lh * (PANE_BOTTOM_INSET_ROWS - 0.5)));
    let (top, bottom) = stacked_path_insets(metrics);
    let half_row = px(metrics.lh * 0.5);
    for neighbor in panes.iter().filter(|neighbor| {
        neighbor.w > 0
            && neighbor.h > 0
            && neighbor.x < area.x + area.w
            && area.x < neighbor.x + neighbor.w
    }) {
        if neighbor.y + neighbor.h == area.y {
            offsets.0 = top - half_row;
        }
        if area.y + area.h == neighbor.y {
            offsets.1 = half_row - bottom;
        }
    }
    offsets
}
