//! Pixel geometry shared by pane painting and hit testing during a layout change.

use super::editor_splits::PaneId;
use gpui::{Bounds, Pixels, point};

/// Seconds taken to settle a layout change without overshooting its destination.
const DURATION: f64 = 0.120;

/// Stable identity of a visible pane within the current workspace scope.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum PaneKey {
    /// The file manager pane.
    Manager,
    /// An editor or terminal pane belonging to the active split tree.
    Editor(PaneId),
}

/// A rectangle's starting, currently displayed and destination pixel edges.
struct MotionBounds {
    /// Displayed geometry when the current transition started.
    from: Bounds<Pixels>,
    /// Geometry exposed to painting and input.
    current: Bounds<Pixels>,
    /// Exact geometry to expose when the transition finishes.
    target: Bounds<Pixels>,
}

impl MotionBounds {
    /// Create a settled rectangle at `bounds` in workspace-local pixels.
    fn settled(bounds: Bounds<Pixels>) -> Self {
        Self {
            from: bounds,
            current: bounds,
            target: bounds,
        }
    }

    /// Continue from the displayed rectangle toward the new `target`.
    fn retarget(&mut self, target: Bounds<Pixels>) {
        self.from = self.current;
        self.target = target;
    }

    /// Apply shared eased `progress` in `[0, 1]`, returning whether geometry changed.
    fn advance(&mut self, progress: f32) -> bool {
        let before = self.current;
        self.current = if progress >= 1. {
            self.target
        } else {
            // Interpolate edges identically so adjoining panes retain shared edges.
            Bounds::from_corners(
                point(
                    self.from.left() + (self.target.left() - self.from.left()) * progress,
                    self.from.top() + (self.target.top() - self.from.top()) * progress,
                ),
                point(
                    self.from.right() + (self.target.right() - self.from.right()) * progress,
                    self.from.bottom() + (self.target.bottom() - self.from.bottom()) * progress,
                ),
            )
        };
        before != self.current
    }
}

/// Transient pane geometry; logical layout targets remain owned by the workspace.
#[derive(Default)]
pub(super) struct LayoutMotion {
    /// Visible panes in the order supplied by the active layout.
    panes: Vec<(PaneKey, MotionBounds)>,
    /// Divider hit bands in the same order as their logical layout descriptors.
    dividers: Vec<MotionBounds>,
    /// Shared monotonic start timestamp in seconds.
    started_at: f64,
    /// Whether another frame is needed to reach the current targets.
    active: bool,
}

impl LayoutMotion {
    /// Adopt workspace-local pixel targets for `panes` and ordered `dividers` at
    /// monotonic seconds `now`. `immediate` bypasses motion, as does a changed pane
    /// key sequence or divider count. Repeated targets preserve the current deadline.
    pub(super) fn retarget(
        &mut self,
        panes: Vec<(PaneKey, Bounds<Pixels>)>,
        dividers: Vec<Bounds<Pixels>>,
        now: f64,
        immediate: bool,
    ) {
        self.advance(now);
        let same_topology = self.panes.len() == panes.len()
            && self.dividers.len() == dividers.len()
            && self
                .panes
                .iter()
                .zip(&panes)
                .all(|((old, _), (new, _))| old == new);
        if immediate || !same_topology {
            self.panes = panes
                .into_iter()
                .map(|(key, bounds)| (key, MotionBounds::settled(bounds)))
                .collect();
            self.dividers = dividers.into_iter().map(MotionBounds::settled).collect();
            self.started_at = now;
            self.active = false;
            return;
        }

        let same_targets = self
            .panes
            .iter()
            .zip(&panes)
            .all(|((_, old), (_, new))| old.target == *new)
            && self
                .dividers
                .iter()
                .zip(&dividers)
                .all(|(old, new)| old.target == *new);
        if same_targets {
            return;
        }

        for ((_, motion), (_, target)) in self.panes.iter_mut().zip(panes) {
            motion.retarget(target);
        }
        for (motion, target) in self.dividers.iter_mut().zip(dividers) {
            motion.retarget(target);
        }
        self.started_at = now;
        self.active = self
            .panes
            .iter()
            .map(|(_, bounds)| bounds)
            .chain(&self.dividers)
            .any(|bounds| bounds.current != bounds.target);
    }

    /// Advance all rectangles at monotonic seconds `now`; return whether any
    /// displayed geometry changed. The last frame uses the exact target edges.
    pub(super) fn advance(&mut self, now: f64) -> bool {
        if !self.active {
            return false;
        }
        let elapsed = if now >= self.started_at + DURATION {
            1.
        } else {
            ((now - self.started_at) / DURATION).clamp(0., 1.)
        };
        let progress = (1. - (1. - elapsed).powi(3)) as f32;
        let mut changed = false;
        for (_, bounds) in &mut self.panes {
            changed |= bounds.advance(progress);
        }
        for bounds in &mut self.dividers {
            changed |= bounds.advance(progress);
        }
        if elapsed >= 1. {
            self.active = false;
        }
        changed
    }

    /// Whether the current geometry still needs frames to reach its targets.
    pub(super) fn is_active(&self) -> bool {
        self.active
    }

    /// Return the currently displayed workspace-local pixel bounds of `key`.
    pub(super) fn pane(&self, key: PaneKey) -> Option<Bounds<Pixels>> {
        self.panes
            .iter()
            .find(|(candidate, _)| *candidate == key)
            .map(|(_, bounds)| bounds.current)
    }

    /// Return the displayed workspace-local hit band at divider `index`.
    pub(super) fn divider(&self, index: usize) -> Option<Bounds<Pixels>> {
        self.dividers.get(index).map(|bounds| bounds.current)
    }

    /// Forget all geometry when the workspace changes layout scope.
    pub(super) fn clear(&mut self) {
        *self = Self::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::px;

    /// Build a rectangle from the supplied logical pixel edges.
    fn rect(left: f32, top: f32, right: f32, bottom: f32) -> Bounds<Pixels> {
        Bounds::from_corners(point(px(left), px(top)), point(px(right), px(bottom)))
    }

    /// Supply two panes sharing `edge`, plus a six-pixel divider around that edge.
    fn split(edge: f32) -> (Vec<(PaneKey, Bounds<Pixels>)>, Vec<Bounds<Pixels>>) {
        (
            vec![
                (PaneKey::Manager, rect(0., 0., edge, 200.)),
                (PaneKey::Editor(1), rect(edge, 0., 400., 200.)),
            ],
            vec![rect(edge - 3., 0., edge + 3., 200.)],
        )
    }

    /// Retarget `motion` to a split at `edge` at monotonic seconds `now`.
    fn target_split(motion: &mut LayoutMotion, edge: f32, now: f64) {
        let (panes, dividers) = split(edge);
        motion.retarget(panes, dividers, now, false);
    }

    #[test]
    fn layout_motion_eases_shared_edges_and_settles_exactly() {
        let mut motion = LayoutMotion::default();
        assert_eq!(motion.pane(PaneKey::Manager), None);
        assert_eq!(motion.divider(0), None);
        target_split(&mut motion, 100., 0.);
        assert!(!motion.is_active());
        target_split(&mut motion, 200., 0.);
        assert!(motion.is_active());
        assert!(!motion.advance(0.));
        assert!(motion.advance(0.060));
        assert_eq!(motion.pane(PaneKey::Manager).unwrap().right(), px(187.5));
        assert_eq!(motion.pane(PaneKey::Editor(1)).unwrap().left(), px(187.5));
        assert_eq!(motion.divider(0), Some(rect(184.5, 0., 190.5, 200.)));
        assert!(motion.advance(0.120));
        assert_eq!(
            motion.pane(PaneKey::Manager),
            Some(rect(0., 0., 200., 200.))
        );
        assert_eq!(motion.divider(0), Some(rect(197., 0., 203., 200.)));
        assert!(!motion.is_active());
        assert!(!motion.advance(1.));
    }

    #[test]
    fn layout_motion_reversal_continues_from_the_displayed_geometry() {
        let mut motion = LayoutMotion::default();
        target_split(&mut motion, 100., 0.);
        target_split(&mut motion, 200., 0.);
        // Retarget itself advances the old transition before choosing its start.
        target_split(&mut motion, 80., 0.060);
        assert_eq!(motion.pane(PaneKey::Manager).unwrap().right(), px(187.5));
        assert!(!motion.advance(0.060));
        assert!(motion.advance(0.120));
        let edge = motion.pane(PaneKey::Manager).unwrap().right();
        assert_eq!(edge, px(93.4375));
        assert_eq!(motion.pane(PaneKey::Editor(1)).unwrap().left(), edge);
        assert_eq!(motion.divider(0).unwrap().size.width, px(6.));
        assert!(motion.advance(0.060 + DURATION));
        assert_eq!(motion.pane(PaneKey::Manager).unwrap().right(), px(80.));
        assert!(!motion.is_active());
    }

    #[test]
    fn layout_motion_interpolates_both_dimensions_in_local_pixels() {
        let mut motion = LayoutMotion::default();
        motion.retarget(
            vec![(PaneKey::Editor(1), rect(10., 20., 110., 220.))],
            vec![],
            0.,
            false,
        );
        motion.retarget(
            vec![(PaneKey::Editor(1), rect(20., 40., 220., 440.))],
            vec![],
            0.,
            false,
        );
        assert!(motion.advance(0.060));
        assert_eq!(
            motion.pane(PaneKey::Editor(1)),
            Some(rect(18.75, 37.5, 206.25, 412.5))
        );
    }

    #[test]
    fn layout_motion_repeated_target_keeps_the_original_deadline() {
        let mut motion = LayoutMotion::default();
        target_split(&mut motion, 100., 0.);
        target_split(&mut motion, 200., 0.);
        target_split(&mut motion, 200., 0.060);
        assert_eq!(motion.pane(PaneKey::Manager).unwrap().right(), px(187.5));
        assert!(motion.advance(0.120));
        assert_eq!(motion.pane(PaneKey::Manager).unwrap().right(), px(200.));
        assert!(!motion.is_active());
    }

    #[test]
    fn layout_motion_topology_changes_and_immediate_updates_snap() {
        let mut motion = LayoutMotion::default();
        target_split(&mut motion, 100., 0.);
        target_split(&mut motion, 200., 0.);
        let (mut panes, dividers) = split(150.);
        panes.reverse();
        motion.retarget(panes, dividers, 0.030, false);
        assert_eq!(motion.pane(PaneKey::Manager).unwrap().right(), px(150.));
        assert!(!motion.is_active());

        let (mut panes, _) = split(175.);
        panes.reverse();
        motion.retarget(panes, vec![], 0.060, false);
        assert_eq!(motion.pane(PaneKey::Manager).unwrap().right(), px(175.));
        assert_eq!(motion.divider(0), None);
        assert!(!motion.is_active());

        target_split(&mut motion, 100., 0.090);
        target_split(&mut motion, 200., 0.090);
        let (panes, dividers) = split(125.);
        motion.retarget(panes, dividers, 0.100, true);
        assert_eq!(motion.pane(PaneKey::Manager).unwrap().right(), px(125.));
        assert_eq!(motion.divider(0), Some(rect(122., 0., 128., 200.)));
        assert!(!motion.is_active());
        motion.clear();
        assert_eq!(motion.pane(PaneKey::Manager), None);
        assert_eq!(motion.divider(0), None);
        assert!(!motion.is_active());
    }
}
