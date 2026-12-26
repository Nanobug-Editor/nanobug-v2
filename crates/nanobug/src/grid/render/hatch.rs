//! Viewport-bounded diagonal hatching shared by live painting and backdrop capture.

use super::{Frame, Metrics};
use crate::ui::path::{Path, PathBuilder};
use gpui::{Bounds, Pixels, Point, point, px};
#[cfg(test)]
use std::ops::Range;

/// 35% theme text ink keeps gaps legible on dark material while remaining translucent.
pub(super) const OPACITY: u32 = 0x59;

impl Frame {
    /// Mark a visible alignment `row`; neighboring rows share one clipped path at paint time.
    pub(in crate::grid) fn hatch_row(&mut self, row: usize) {
        if row >= self.rows.len() {
            return;
        }
        if let Some(last) = self.hatches.last_mut() {
            if last.contains(&row) {
                return;
            }
            if last.end == row {
                last.end += 1;
                return;
            }
        }
        self.hatches.push(row..row + 1);
    }

    /// Retained visible gaps for tests that distinguish spacers from real empty source lines.
    #[cfg(test)]
    pub(in crate::grid) fn hatched_rows(&self) -> &[Range<usize>] {
        &self.hatches
    }

    /// Tessellate only visible gaps; horizontal scrolling leaves the full viewport covered.
    pub(super) fn hatch_paths(
        &self,
        origin: Point<Pixels>,
        metrics: Metrics,
        viewport: Bounds<Pixels>,
    ) -> impl Iterator<Item = (Path, Bounds<Pixels>)> + '_ {
        self.hatches.iter().filter_map(move |rows| {
            let area = Bounds::from_corners(
                point(
                    viewport.left(),
                    origin.y + px(rows.start as f32 * metrics.lh),
                ),
                point(
                    viewport.right(),
                    origin.y + px(rows.end as f32 * metrics.lh),
                ),
            )
            .intersect(&viewport);
            if area.size.width <= px(0.) || area.size.height <= px(0.) {
                return None;
            }
            // Anchor phase to content rows, including fractional scroll, so viewport rebasing
            // or coalescing adjacent gaps cannot make the diagonals jump between frames.
            let step = metrics.cw.max(4.);
            let content_y =
                self.first_row as f64 * metrics.lh as f64 + f32::from(area.top() - origin.y) as f64;
            let phase = (-content_y).rem_euclid(step as f64) as f32;
            let mut builder = PathBuilder::stroke(px(1.));
            for (start, end) in segments(area, step, phase) {
                builder.move_to(start);
                builder.line_to(end);
            }
            builder.build().ok().map(|path| (path, area))
        })
    }
}

/// Clip parallel 45-degree lines to `area` before tessellation; work scales with viewport size.
fn segments(
    area: Bounds<Pixels>,
    step: f32,
    phase: f32,
) -> impl Iterator<Item = (Point<Pixels>, Point<Pixels>)> {
    let width = f32::from(area.size.width);
    let height = f32::from(area.size.height);
    let count = ((width + height - phase) / step).ceil().max(0.) as usize;
    (0..count)
        .map(move |index| {
            let offset = index as f32 * step + phase;
            (
                area.origin + point(px(offset.min(width)), px((offset - width).max(0.))),
                area.origin + point(px((offset - height).max(0.)), px(offset.min(height))),
            )
        })
        .filter(|(start, end)| start != end)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Diagonals stay inside text bounds at fractional font sizes and viewport offsets.
    #[test]
    fn hatches_clip_without_gutter_or_neighbor_row_bleed() {
        let area = Bounds::from_corners(point(px(17.5), px(13.25)), point(px(213.75), px(84.5)));
        for (start, end) in segments(area, 9.5, 2.75) {
            for at in [start, end] {
                assert!(area.left() <= at.x && at.x <= area.right());
                assert!(area.top() <= at.y && at.y <= area.bottom());
            }
            assert!((f32::from(start.x - end.x) - f32::from(end.y - start.y)).abs() < 0.001);
        }
    }

    /// Thousands of source gaps retain only visible ranges and a bounded number of diagonal strokes.
    #[test]
    fn visible_gaps_coalesce_and_omit_rows_beyond_the_frame() {
        let mut frame = Frame::viewport(100, 40, 80_000);
        for row in 0..100_000 {
            frame.hatch_row(row);
        }
        assert_eq!(frame.hatched_rows(), std::slice::from_ref(&(0..40)));
        let metrics = Metrics {
            origin: point(px(0.), px(0.)),
            cw: 9.5,
            lh: 21.5,
            font_size: 16.,
        };
        let viewport = Bounds::from_corners(point(px(30.), px(20.)), point(px(980.), px(880.)));
        let paths: Vec<_> = frame
            .hatch_paths(point(px(-40.), px(16.5)), metrics, viewport)
            .collect();
        assert_eq!(paths.len(), 1);
        assert_eq!(paths[0].1.left(), viewport.left());
        assert_eq!(paths[0].1.right(), viewport.right());
        assert_eq!(paths[0].1.top(), viewport.top());
        assert!(paths[0].1.bottom() <= viewport.bottom());
    }
}
