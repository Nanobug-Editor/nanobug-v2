//! Retained topology strokes and nodes, clipped independently of neighboring list text.

use super::{Frame, Metrics, Rect};
use crate::ui::path::{Path, PathBuilder};
use gpui::{Bounds, Pixels, Point, point, px};
use std::{f32::consts::TAU, ops::Range};

/// A graph decoration in integer half-cell coordinates so unchanged frames remain comparable.
#[derive(Clone, PartialEq, Eq)]
pub(super) struct GraphPrimitive {
    /// Start point; a node uses this as its center.
    from: (usize, usize),
    /// A segment's end; absent for a filled circular node.
    to: Option<(usize, usize)>,
    /// Independent frame-local graph clip, excluding adjacent text columns.
    clip: Rect,
    /// Retained RGB palette role resolved for the currently selected theme.
    pub color: u32,
}

impl GraphPrimitive {
    /// Derive this decoration's viewport from frame `origin` and current font `metrics`.
    pub fn clip(&self, origin: Point<Pixels>, metrics: Metrics) -> Bounds<Pixels> {
        self.clip.pixels(Metrics { origin, ..metrics })
    }

    /// Tessellate the same path for native painting and backdrop raster capture.
    pub fn path(&self, origin: Point<Pixels>, metrics: Metrics) -> Option<Path> {
        let at = |(x, y): (usize, usize)| {
            origin
                + point(
                    px(x as f32 * metrics.cw * 0.5),
                    px(y as f32 * metrics.lh * 0.5),
                )
        };
        let start = at(self.from);
        let builder = if let Some(to) = self.to {
            let mut builder = PathBuilder::stroke(px((metrics.font_size * 0.09).max(1.)));
            builder.move_to(start);
            builder.line_to(at(to));
            builder
        } else {
            let radius = (metrics.cw * 0.29).min(metrics.lh * 0.18).max(1.5);
            let points: Vec<_> = (0..24)
                .map(|step| {
                    let angle = step as f32 * TAU / 24.;
                    start + point(px(radius * angle.cos()), px(radius * angle.sin()))
                })
                .collect();
            let mut builder = PathBuilder::fill();
            builder.add_polygon(&points, true);
            builder
        };
        builder.build().ok()
    }
}

#[cfg(test)]
type GraphGeometry = ((usize, usize), Option<(usize, usize)>, Rect);

impl Frame {
    /// Inspect actual retained geometry in layout regressions without exposing mutable primitives.
    #[cfg(test)]
    pub(in crate::grid) fn graph_geometry(&self) -> Vec<GraphGeometry> {
        self.graphs
            .iter()
            .map(|graph| (graph.from, graph.to, graph.clip))
            .collect()
    }

    /// Add a colored `from`→`to` stroke in half-cell coordinates, clipped to `columns` on `row`.
    pub(in crate::grid) fn graph_line(
        &mut self,
        row: usize,
        columns: Range<usize>,
        from: (usize, usize),
        to: (usize, usize),
        color: u32,
    ) {
        if columns.is_empty() || from == to {
            return;
        }
        self.graphs.push(GraphPrimitive {
            from,
            to: Some(to),
            color,
            clip: Rect {
                x: columns.start,
                y: row,
                w: columns.len(),
                h: 1,
            },
        });
    }

    /// Add a filled node centered at half-cell `center`, clipped to `columns` on `row`.
    pub(in crate::grid) fn graph_node(
        &mut self,
        row: usize,
        columns: Range<usize>,
        center: (usize, usize),
        color: u32,
    ) {
        if columns.is_empty() {
            return;
        }
        self.graphs.push(GraphPrimitive {
            from: center,
            to: None,
            color,
            clip: Rect {
                x: columns.start,
                y: row,
                w: columns.len(),
                h: 1,
            },
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Adjacent half-row endpoints stay identical at fractional font sizes and translated origins.
    #[test]
    fn topology_geometry_stays_in_its_own_clip() {
        let mut frame = Frame::new(30, 3);
        frame.graph_line(0, 1..6, (5, 1), (9, 2), 0xabcdef);
        frame.graph_line(1, 1..6, (9, 2), (9, 3), 0xabcdef);
        frame.graph_node(1, 1..6, (9, 3), 0xabcdef);
        let metrics = Metrics {
            cw: 9.5,
            lh: 21.5,
            font_size: 15.,
            origin: point(px(0.), px(0.)),
        };
        let origin = point(px(43.25), px(-5.375));
        let first = &frame.graphs[0];
        let next = &frame.graphs[1];
        assert_eq!(first.to, Some(next.from));
        assert_eq!(
            first.clip(origin, metrics).bottom(),
            next.clip(origin, metrics).top()
        );
        for primitive in &frame.graphs {
            assert_eq!(
                primitive.clip(origin, metrics).left(),
                origin.x + px(metrics.cw)
            );
            assert_eq!(
                primitive.clip(origin, metrics).right(),
                origin.x + px(6. * metrics.cw)
            );
            assert!(primitive.path(origin, metrics).is_some());
        }
    }
}
