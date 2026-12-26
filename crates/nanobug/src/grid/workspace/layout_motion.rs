//! Pixel geometry shared by pane painting and hit testing during a layout change.

use super::editor_splits::PaneId;
use gpui::{Bounds, Pixels};
use nanobug::animation::transition::Tween;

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

/// Apply the layout atomically to painting and input. Only opacity is animated.
#[derive(Default)]
pub(super) struct LayoutMotion {
    panes: Vec<(PaneKey, Bounds<Pixels>)>,
    dividers: Vec<Bounds<Pixels>>,
    fade: Tween,
    opacity: Option<f32>,
    active: bool,
}

impl LayoutMotion {
    pub(super) fn retarget(
        &mut self,
        panes: Vec<(PaneKey, Bounds<Pixels>)>,
        dividers: Vec<Bounds<Pixels>>,
        now: f64,
        immediate: bool,
    ) {
        self.advance(now);
        if immediate || self.panes.is_empty() {
            self.fade = Tween::settled(1.);
            self.opacity = None;
            self.active = false;
        } else if !self.active && (self.panes != panes || self.dividers != dividers) {
            // Keep a readable first frame and never restart the fade during rapid changes.
            self.fade = Tween::settled(0.55);
            self.fade.retarget(1., now, DURATION);
            self.active = true;
            self.advance(now);
        }
        self.panes = panes;
        self.dividers = dividers;
    }

    pub(super) fn opacity(&self) -> f32 {
        self.opacity.unwrap_or(1.)
    }

    pub(super) fn advance(&mut self, now: f64) -> bool {
        if !self.active {
            return false;
        }
        let previous = self.opacity();
        self.opacity = Some(self.fade.at(now));
        self.active = self.fade.active(now);
        previous != self.opacity()
    }

    pub(super) fn is_active(&self) -> bool {
        self.active
    }

    pub(super) fn pane(&self, key: PaneKey) -> Option<Bounds<Pixels>> {
        self.panes
            .iter()
            .find(|(candidate, _)| *candidate == key)
            .map(|(_, bounds)| *bounds)
    }

    pub(super) fn divider(&self, index: usize) -> Option<Bounds<Pixels>> {
        self.dividers.get(index).copied()
    }

    pub(super) fn clear(&mut self) {
        *self = Self::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{point, px};

    /// Build a rectangle from the supplied logical pixel edges.
    fn rect(left: f32, top: f32, right: f32, bottom: f32) -> Bounds<Pixels> {
        Bounds::from_corners(point(px(left), px(top)), point(px(right), px(bottom)))
    }

    type TestPanes = Vec<(PaneKey, Bounds<Pixels>)>;

    /// Supply two panes sharing `edge`, plus a six-pixel divider around that edge.
    fn split(edge: f32) -> (TestPanes, Vec<Bounds<Pixels>>) {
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
    fn layout_motion_fades_at_target_edges_without_intermediate_sizes() {
        let mut motion = LayoutMotion::default();
        target_split(&mut motion, 100., 0.);
        assert_eq!(motion.opacity(), 1.);
        target_split(&mut motion, 200., 0.);
        let start = motion.opacity();
        assert!(start < 1.);
        assert!(motion.advance(0.06));
        let mid = motion.opacity();
        assert!(mid > start && mid < 1.);
        assert_eq!(motion.pane(PaneKey::Manager).unwrap().right(), px(200.));
        assert_eq!(motion.pane(PaneKey::Editor(1)).unwrap().left(), px(200.));
        assert_eq!(motion.divider(0).unwrap().center().x, px(200.));
        target_split(&mut motion, 80., 0.06);
        assert_eq!(motion.opacity(), mid);
        assert_eq!(motion.pane(PaneKey::Manager).unwrap().right(), px(80.));
        assert!(motion.advance(DURATION));
        assert_eq!(motion.opacity(), 1.);
    }

    #[test]
    fn layout_motion_repeated_target_keeps_the_original_deadline() {
        let mut motion = LayoutMotion::default();
        target_split(&mut motion, 100., 0.);
        target_split(&mut motion, 200., 0.);
        target_split(&mut motion, 200., 0.060);
        assert_eq!(motion.pane(PaneKey::Manager).unwrap().right(), px(200.));
        assert!(motion.advance(0.120));
        assert_eq!(motion.pane(PaneKey::Manager).unwrap().right(), px(200.));
        assert!(!motion.is_active());
    }

    #[test]
    fn layout_motion_topology_changes_fade_and_immediate_updates_snap() {
        let mut motion = LayoutMotion::default();
        target_split(&mut motion, 100., 0.);
        target_split(&mut motion, 200., 0.);
        let (mut panes, dividers) = split(150.);
        panes.reverse();
        motion.retarget(panes, dividers, 0.030, false);
        assert_eq!(motion.pane(PaneKey::Manager).unwrap().right(), px(150.));
        assert!(motion.is_active());

        let (mut panes, _) = split(175.);
        panes.reverse();
        motion.retarget(panes, vec![], 0.060, false);
        assert_eq!(motion.pane(PaneKey::Manager).unwrap().right(), px(175.));
        assert_eq!(motion.divider(0), None);
        assert!(motion.is_active());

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
