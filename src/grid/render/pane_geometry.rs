//! Shared spacing for docked grid windows.

use super::{Frame, Metrics, Rect, solid_stroke_width};
use gpui::{Pixels, px};

/// Grid columns reserved between side-by-side framed windows; stacked windows share a row seam.
pub(in crate::grid) const PANE_COLUMN_GAP: usize = 1;
/// Clearance below the content viewport at an exterior bottom edge, in grid rows.
pub(in crate::grid) const PANE_BOTTOM_INSET_ROWS: f32 = 0.25;

/// Move the stroke from the last row's center to the exterior pane edge.
fn exterior_bottom_offset(metrics: Metrics) -> Pixels {
    px(metrics.lh * (PANE_BOTTOM_INSET_ROWS - 0.5))
}

impl Frame {
    /// Align every section touching the bottom of a docked frame, leaving inner borders in place.
    pub(in crate::grid) fn align_pane_bottom(&mut self, metrics: Metrics) {
        let offset = exterior_bottom_offset(metrics);
        for outline in &mut self.outlines {
            if outline.area.y + outline.area.h == self.rows.len() {
                outline.bottom_offset = offset;
            }
        }
    }
}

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
    let mut offsets = (px(0.), exterior_bottom_offset(metrics));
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn docked_sections_match_the_editor_bottom_without_moving_inner_borders() {
        for (rows, lh) in [(9, 16.), (24, 22.4), (37, 36.)] {
            let metrics = Metrics {
                cw: lh * 0.45,
                lh,
                font_size: lh * 0.75,
                origin: gpui::point(px(0.), px(0.)),
            };
            let pane = Rect {
                w: 90,
                h: rows,
                ..Rect::default()
            };
            let (_, bottom) = pane_border_offsets(pane, &[pane], metrics);
            let mut frame = Frame::new(pane.w, pane.h);
            let left = Rect { w: 29, ..pane };
            let summary = Rect {
                x: 30,
                y: 0,
                w: 60,
                h: 5,
            };
            let details = Rect {
                y: 5,
                h: rows - 5,
                ..summary
            };
            let search = Rect {
                x: 1,
                y: 1,
                w: 27,
                h: 3,
            };
            for area in [left, summary, details, search] {
                frame.section_border(area, 0, |_, slot| slot.start);
            }
            frame.align_pane_bottom(metrics);
            let offsets: Vec<_> = frame
                .outlines
                .iter()
                .map(|edge| edge.bottom_offset)
                .collect();
            assert_eq!(offsets, [bottom, px(0.), bottom, px(0.)]);
        }
    }
}
