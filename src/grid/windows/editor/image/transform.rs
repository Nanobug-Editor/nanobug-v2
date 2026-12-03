//! Image-space scale and translation, animated with the workspace's scroll model.

use crate::ui::components::grid_view::{GridView, ScrollMode};
use nanobug::animation::scroll::GridScroll;

/// Translate signed pixel offsets into the scroll model's nonnegative coordinates.
const PAN_ORIGIN: usize = 1_000_000;
/// Subpixel scale precision, independent of image dimensions and display zoom.
const SCALE_UNITS: f32 = 100_000.;
/// Smallest and largest permitted zoom factors relative to source pixels.
const SCALE_RANGE: std::ops::RangeInclusive<f32> = 0.00001..=256.;

/// One pane's image geometry; shared files never share these mutable controls.
pub(super) struct Transform {
    /// Source dimensions in pixels, set once decoding completes.
    source: [f32; 2],
    /// Available image area in logical pixels, excluding the shortcut row.
    viewport: [f32; 2],
    /// Plugin's preferred shortest edge for small images.
    minimum: f32,
    /// Fit mode recomputes the initial scale when the pane changes size.
    fitting: bool,
    /// Animated scale in SCALE_UNITS units.
    scale: GridScroll,
    /// Animated image-center displacement in pixels around PAN_ORIGIN.
    pan: GridView,
    /// Pointer position and displacement captured on the last drag press.
    drag: Option<([f32; 2], [f32; 2])>,
}

impl Default for Transform {
    fn default() -> Self {
        let mut view = Self {
            source: [0.; 2],
            viewport: [0.; 2],
            minimum: 240.,
            fitting: true,
            scale: GridScroll::default(),
            pan: GridView::default()
                .scroll_x(ScrollMode::Scroll)
                .scroll_y(ScrollMode::Scroll),
            drag: None,
        };
        view.scale.snap(SCALE_UNITS as usize, 0.);
        for axis in view.pan.axes_mut() {
            axis.snap(PAN_ORIGIN, 0.);
        }
        view
    }
}

impl Transform {
    /// Copy the displayed view into a new pane at `now`, without carrying a pointer capture.
    pub(super) fn copy(&self, now: f64) -> Self {
        let mut copy = Self {
            source: self.source,
            viewport: self.viewport,
            minimum: self.minimum,
            fitting: self.fitting,
            ..Self::default()
        };
        copy.scale.snap(self.scale.target(), now);
        for (target, source) in copy
            .pan
            .axes_mut()
            .into_iter()
            .zip([self.pan.x(), self.pan.y()])
        {
            target.snap(source.target(), now);
        }
        copy
    }

    /// Adopt decoded `source`, current `viewport`, and the plugin's `minimum` at `now`.
    pub(super) fn layout(&mut self, source: [f32; 2], viewport: [f32; 2], minimum: f32, now: f64) {
        let first = self.source != source;
        let resized = self.viewport != viewport || self.minimum != minimum;
        self.source = source;
        self.viewport = viewport;
        self.minimum = minimum;
        if first || resized && self.fitting {
            self.set_scale(self.initial_scale(), now, first);
            if first {
                self.center(now, true);
            }
        }
        self.advance(now);
    }

    /// Original size unless a short edge needs enlarging; complete visibility takes priority.
    fn initial_scale(&self) -> f32 {
        if self.source.iter().any(|&v| v <= 0.) || self.viewport.iter().any(|&v| v <= 0.) {
            return 1.;
        }
        let preferred = (self.minimum / self.source[0].min(self.source[1])).max(1.);
        preferred
            .min(self.viewport[0] / self.source[0])
            .min(self.viewport[1] / self.source[1])
    }

    /// Return the displayed scale and center displacement in logical pixels.
    pub(super) fn geometry(&self) -> (f32, [f32; 2]) {
        (
            self.scale.position() / SCALE_UNITS,
            [self.pan.x(), self.pan.y()].map(|axis| axis.position() - PAN_ORIGIN as f32),
        )
    }

    /// Requested scale, used for repeated keys and the percentage label.
    pub(super) fn target_scale(&self) -> f32 {
        self.scale.target() as f32 / SCALE_UNITS
    }

    /// Adjust scale by `factor` around viewport-local `anchor`, preserving its image point at `now`.
    pub(super) fn zoom(&mut self, factor: f32, anchor: [f32; 2], now: f64) {
        if !factor.is_finite() || factor <= 0. {
            return;
        }
        let before = self.target_scale();
        let after = (before * factor).clamp(*SCALE_RANGE.start(), *SCALE_RANGE.end());
        let ratio = after / before;
        let offset =
            [self.pan.x(), self.pan.y()].map(|axis| axis.target() as f32 - PAN_ORIGIN as f32);
        self.fitting = false;
        self.set_scale(after, now, false);
        self.set_pan(
            std::array::from_fn(|i| {
                let pivot = anchor[i] - self.viewport[i] / 2.;
                pivot - (pivot - offset[i]) * ratio
            }),
            now,
            false,
        );
    }

    /// Scale by `factor` at `now` without changing the image's center or pending pan.
    pub(super) fn zoom_center(&mut self, factor: f32, now: f64) {
        if !factor.is_finite() || factor <= 0. {
            return;
        }
        self.fitting = false;
        self.set_scale(self.target_scale() * factor, now, false);
    }

    /// Handle one preview `key` at `now`; return whether it belongs to the image viewer.
    pub(super) fn key(&mut self, key: &str, now: f64) -> bool {
        match key {
            "-" => self.zoom(1. / 1.2, self.viewport.map(|v| v / 2.), now),
            "=" | "+" => self.zoom(1.2, self.viewport.map(|v| v / 2.), now),
            "w" | "s" | "a" | "d" => {
                let delta = match key {
                    "w" => [0., -40.],
                    "s" => [0., 40.],
                    "a" => [-40., 0.],
                    _ => [40., 0.],
                };
                let target = std::array::from_fn(|i| {
                    [self.pan.x(), self.pan.y()][i].target() as f32 - PAN_ORIGIN as f32 + delta[i]
                });
                self.set_pan(target, now, false);
            }
            "r" => {
                self.fitting = true;
                self.set_scale(self.initial_scale(), now, false);
            }
            "o" => {
                self.fitting = false;
                self.set_scale(1., now, false);
            }
            "c" => self.center(now, false),
            _ => return false,
        }
        true
    }

    /// Start dragging at viewport-local `position`; freeze any in-flight translation at `now`.
    pub(super) fn press(&mut self, position: [f32; 2], now: f64) {
        self.advance(now);
        let (_, pan) = self.geometry();
        self.set_pan(pan, now, true);
        self.drag = Some((position, pan));
    }

    /// Follow the pressed pointer at `position` without lag; return whether a capture exists.
    pub(super) fn drag(&mut self, position: [f32; 2], now: f64) -> bool {
        let Some((start, pan)) = self.drag else {
            return false;
        };
        self.set_pan(
            std::array::from_fn(|i| pan[i] + position[i] - start[i]),
            now,
            true,
        );
        true
    }

    /// Release a drag and report whether it was captured.
    pub(super) fn release(&mut self) -> bool {
        self.drag.take().is_some()
    }

    /// Whether this pane owns the ongoing pointer drag.
    pub(super) fn dragging(&self) -> bool {
        self.drag.is_some()
    }

    /// Advance all three spring axes to the monotonic `now`.
    pub(super) fn advance(&mut self, now: f64) {
        self.scale.advance(now);
        for axis in self.pan.axes_mut() {
            axis.advance(now);
        }
    }

    /// Whether a new workspace animation frame is needed.
    pub(super) fn active(&self) -> bool {
        self.scale.is_active() || self.pan.is_active()
    }

    /// Recenter without changing scale, optionally applying immediately at `now`.
    fn center(&mut self, now: f64, immediate: bool) {
        self.set_pan([0.; 2], now, immediate);
    }

    /// Change scale to `value`, optionally applying immediately at `now`.
    fn set_scale(&mut self, value: f32, now: f64, immediate: bool) {
        let target =
            (value.clamp(*SCALE_RANGE.start(), *SCALE_RANGE.end()) * SCALE_UNITS).round() as usize;
        if immediate {
            self.scale.snap(target, now);
        } else {
            self.scale
                .request(target, (*SCALE_RANGE.end() * SCALE_UNITS) as usize, now);
        }
    }

    /// Change signed pixel `offset`, retaining a bounded finite translation at `now`.
    fn set_pan(&mut self, offset: [f32; 2], now: f64, immediate: bool) {
        for (axis, value) in self.pan.axes_mut().into_iter().zip(offset) {
            let target = (value + PAN_ORIGIN as f32)
                .clamp(0., 2. * PAN_ORIGIN as f32)
                .round() as usize;
            if immediate {
                axis.snap(target, now);
            } else {
                axis.request(target, 2 * PAN_ORIGIN, now);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn center_zoom_preserves_center_through_animation_and_reversal() {
        for offset in [[0., 0.], [137., -83.]] {
            let mut view = Transform::default();
            view.layout([640., 480.], [1000., 800.], 240., 0.);
            view.set_pan(offset, 0., true);
            view.zoom_center(2., 0.);
            for now in [0.01, 0.05, 0.1, 2.] {
                view.advance(now);
                assert_eq!(view.geometry().1, offset);
            }
            assert_eq!(view.target_scale(), 2.);
            view.zoom_center(0.5, 2.);
            view.advance(4.);
            assert_eq!(view.geometry(), (1., offset));
        }
    }

    #[test]
    fn initial_size_preserves_native_pixels_and_fits_small_and_large_images() {
        let mut view = Transform::default();
        for (source, viewport, expected) in [
            ([640., 480.], [1000., 800.], 1.),
            ([4000., 2000.], [1000., 800.], 0.25),
            ([32., 16.], [1000., 800.], 15.),
            ([32., 16.], [200., 100.], 6.25),
            ([10000., 1.], [1000., 800.], 0.1),
        ] {
            view.layout(source, viewport, 240., 0.);
            assert!((view.target_scale() - expected).abs() < 0.0001);
        }
    }

    #[test]
    fn reset_size_original_and_center_are_independent() {
        let mut view = Transform::default();
        view.layout([32., 16.], [1000., 800.], 240., 0.);
        view.key("d", 0.);
        view.key("o", 0.);
        view.advance(2.);
        assert_eq!(view.geometry(), (1., [40., 0.]));
        view.key("r", 2.);
        view.advance(4.);
        assert_eq!(view.geometry(), (15., [40., 0.]));
        view.key("c", 4.);
        view.advance(6.);
        assert_eq!(view.geometry(), (15., [0., 0.]));
        assert!(!view.active());
    }

    #[test]
    fn pointer_zoom_preserves_anchor_and_split_drag_is_independent() {
        let mut view = Transform::default();
        view.layout([640., 480.], [1000., 800.], 240., 0.);
        view.zoom(2., [600., 500.], 0.);
        view.advance(2.);
        assert_eq!(view.geometry(), (2., [-100., -100.]));
        let mut split = view.copy(2.);
        split.press([10., 20.], 2.);
        split.drag([35., 5.], 2.);
        assert_eq!(split.geometry(), (2., [-75., -115.]));
        assert_eq!(view.geometry(), (2., [-100., -100.]));
        assert!(split.release());
        assert!(!split.drag([0.; 2], 3.));
    }

    #[test]
    fn resize_recomputes_fit_but_preserves_explicit_zoom_and_reversal_settles() {
        let mut view = Transform::default();
        view.layout([2000., 1000.], [1000., 800.], 240., 0.);
        view.layout([2000., 1000.], [500., 400.], 240., 1.);
        assert_eq!(view.target_scale(), 0.25);
        view.key("o", 1.);
        view.layout([2000., 1000.], [250., 200.], 240., 2.);
        assert_eq!(view.target_scale(), 1.);
        view.key("w", 2.);
        view.key("s", 2.05);
        view.advance(5.);
        assert_eq!(view.geometry().1, [0., 0.]);
        assert!(!view.active());
    }
}
