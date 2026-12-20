//! Crossfade a unique list selection in place. Keep text, editor selections and hit rows stationary.
use super::Frame;
use crate::ui::theme::SELECTION;
use gpui::{App, Window};
use nanobug::animation::transition::{Effect, Tween};
use std::time::Instant;

#[derive(Default)]
pub(super) struct SelectionMotion {
    row: Option<(usize, usize)>,
    weights: Vec<(usize, Tween)>,
    epoch: Option<Instant>,
}

fn selected(frame: &Frame) -> Option<usize> {
    if frame.document.is_some() || frame.terminal.is_some() {
        return None;
    }
    let mut rows = frame.rows.iter().enumerate().filter(|(_, r)| {
        r.cells
            .first()
            .is_some_and(|c| c.paint.background == SELECTION)
            && r.cells
                .last()
                .is_some_and(|c| c.paint.background == SELECTION)
    });
    let (row, _) = rows.next()?;
    rows.next().is_none().then_some(row)
}

impl SelectionMotion {
    pub(super) fn accept(&mut self, frame: &Frame, reduced: bool) {
        let next = selected(frame).map(|r| (frame.first_row, r));
        if next == self.row && !reduced {
            return;
        }
        let prev = self.row;
        self.row = next;
        if let Some((first, y)) = next
            && let Some((old, _)) = prev
            && first == old
            && !reduced
        {
            let now = Instant::now();
            let epoch = *self.epoch.get_or_insert(now);
            self.retarget(y, now.duration_since(epoch).as_secs_f64());
        } else {
            self.weights.clear();
            if let Some((_, row)) = next {
                self.weights.push((row, Tween::settled(1.)));
            }
        }
    }

    fn retarget(&mut self, row: usize, now: f64) {
        self.weights.retain(|(_, t)| t.at(now) > 0.);
        if !self.weights.iter().any(|(i, _)| *i == row) {
            self.weights.push((row, Tween::default()));
        }
        for (i, weight) in &mut self.weights {
            weight.retarget(
                if *i == row { 1. } else { 0. },
                now,
                Effect::Selection.duration(true),
            );
        }
    }

    pub(super) fn sample(&mut self, window: &Window, cx: &App) -> Vec<(usize, f32)> {
        let Some(epoch) = self.epoch else {
            return Vec::new();
        };
        let now = epoch.elapsed().as_secs_f64();
        if cx.reduce_motion() {
            for (_, weight) in &mut self.weights {
                *weight = Tween::settled(weight.target());
            }
        }
        if !self.weights.iter().any(|(_, weight)| weight.active(now)) {
            return Vec::new();
        }
        window.request_animation_frame();
        self.weights.iter().map(|(i, t)| (*i, t.at(now))).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn selection_fades_only_at_endpoints_in_the_same_viewport() {
        let mut s = SelectionMotion::default();
        let mut a = Frame::new(6, 4);
        a.tint(1, 0, 6, SELECTION);
        let mut b = Frame::new(6, 4);
        b.tint(3, 0, 6, SELECTION);
        s.accept(&a, false);
        s.accept(&b, false);
        let weights = |s: &SelectionMotion| {
            s.weights
                .iter()
                .map(|(i, t)| (*i, t.at(0.04)))
                .collect::<Vec<_>>()
        };
        let mid = weights(&s);
        assert_eq!(mid, vec![(1, 0.125), (3, 0.875)]);
        s.retarget(1, 0.04);
        assert_eq!(weights(&s), mid);
        b.first_row += 1;
        s.accept(&b, false);
        assert_eq!(weights(&s), vec![(3, 1.)]);
        b.tint(2, 0, 6, SELECTION);
        assert_eq!(selected(&b), None);
        s.accept(&a, true);
        assert_eq!(weights(&s), vec![(1, 1.)]);
    }
}
