//! Interpolate title geometry without changing the selected buffer or the surrounding border.

use super::{HeaderTarget, Segment, UNITS_PER_COLUMN};
use nanobug::animation::scroll::GridScroll;
use std::ops::Range;

impl Segment {
    /// Original content anchor before the visible slice is applied, in fractional-column units.
    pub(super) fn content_origin(&self) -> isize {
        self.animated_origin.unwrap_or(self.origin)
    }

    /// Current local placement in fractional-column text units.
    pub(super) fn units(&self) -> Range<usize> {
        self.animated
            .clone()
            .unwrap_or(self.columns.start * UNITS_PER_COLUMN..self.columns.end * UNITS_PER_COLUMN)
    }

    /// Match a moving caption or divider across layouts; overflow counters stay fixed.
    fn motion_key(&self) -> Option<(u64, bool)> {
        match self.hit.as_ref().map(|(target, _)| target) {
            Some(HeaderTarget::Buffer(id)) => Some((*id, false)),
            Some(HeaderTarget::Overflow(_) | HeaderTarget::Close(_)) => None,
            None => self.separator_after.map(|id| (id, true)),
        }
    }
}

/// One smooth transition between consecutive title ranges, driven by the shared scroll spring.
#[derive(Default)]
pub(in crate::grid::windows::editor) struct HeaderMotion {
    /// Geometry actually visible when the latest wheel input arrived.
    from: Vec<Segment>,
    /// Spring progress from zero to one column of text units.
    progress: GridScroll,
    /// Whether new captions enter from the right edge.
    forward: bool,
}

impl HeaderMotion {
    /// Start from visible `from` geometry in `forward` direction at monotonic `now`.
    pub(super) fn start(&mut self, from: Vec<Segment>, forward: bool, now: f64) {
        self.from = from;
        self.forward = forward;
        self.progress.snap(0, now);
        self.progress
            .request(UNITS_PER_COLUMN, UNITS_PER_COLUMN, now);
    }

    /// Stop an obsolete transition after selection or available width changes.
    pub(super) fn clear(&mut self) {
        self.from.clear();
        self.progress.snap(UNITS_PER_COLUMN, 0.);
    }

    /// Advance to `now`, returning whether another title frame must be published.
    pub(super) fn advance(&mut self, now: f64) -> bool {
        let changed = self.is_active();
        self.progress.advance(now);
        if !self.is_active() {
            self.from.clear();
        }
        changed
    }

    /// Whether the shared scheduler should continue producing title frames.
    pub(super) fn is_active(&self) -> bool {
        self.progress.is_active()
    }

    /// Place `target` captions between the fixed counters, sharing geometry with pointer hit tests.
    pub(super) fn present(&self, target: Vec<Segment>) -> Vec<Segment> {
        if !self.is_active() || target.is_empty() {
            return target;
        }
        let left = target.first().unwrap();
        let right = target.last().unwrap();
        let counter =
            |segment: &Segment| matches!(segment.hit, Some((HeaderTarget::Overflow(_), _)));
        let clip = (if counter(left) {
            left.columns.end
        } else {
            left.columns.start
        }) * UNITS_PER_COLUMN..(if counter(right) {
            right.columns.start
        } else {
            right.columns.end
        }) * UNITS_PER_COLUMN;
        let progress = (self.progress.position() / UNITS_PER_COLUMN as f32).clamp(0., 1.);
        let blend_origin = |from: isize, to: isize| {
            (from as f32 + (to as f32 - from as f32) * progress).round() as isize
        };
        let interpolate = |from: Range<usize>, to: Range<usize>| {
            let blend = |a: usize, b: usize| {
                ((a as f32 + (b as f32 - a as f32) * progress).round() as usize)
                    .clamp(clip.start, clip.end)
            };
            blend(from.start, to.start)..blend(from.end, to.end)
        };
        let mut result = Vec::new();
        for mut item in target.iter().cloned() {
            if let Some(key) = item.motion_key() {
                let edge = if self.forward { clip.end } else { clip.start };
                let old = self.from.iter().find(|old| old.motion_key() == Some(key));
                let from = old.map_or(edge..edge, Segment::units);
                let origin = old.map_or_else(
                    || {
                        if self.forward {
                            edge as isize
                        } else {
                            edge as isize - item.units().len() as isize
                        }
                    },
                    Segment::content_origin,
                );
                item.animated = Some(interpolate(from, item.units()));
                item.animated_origin = Some(blend_origin(origin, item.content_origin()));
            }
            result.push(item);
        }
        for old in &self.from {
            let Some(key) = old.motion_key() else {
                continue;
            };
            if target.iter().any(|item| item.motion_key() == Some(key)) {
                continue;
            }
            let edge = if self.forward { clip.start } else { clip.end };
            let mut item = old.clone();
            item.animated = Some(interpolate(old.units(), edge..edge));
            let origin = if self.forward {
                edge as isize - (old.units().end as isize - old.content_origin())
            } else {
                edge as isize
            };
            item.animated_origin = Some(blend_origin(old.content_origin(), origin));
            result.push(item);
        }
        result.sort_by_key(|item| item.units().start);
        result
    }
}
