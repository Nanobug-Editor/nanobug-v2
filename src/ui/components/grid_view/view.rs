use super::{ScrollMode, ViewRows};
use nanobug::animation::scroll::{GridScroll, ScrollViewport};

/// Retained viewport for editors, lists, trees and popups. Each independent view owns one.
/// Default properties are `scroll_x: none`, `scroll_y: auto`; no scrollbar is painted.
pub(crate) struct GridView {
    /// Built-in motion and input policy; content selection belongs to the enclosing view.
    viewport: ScrollViewport,
}

impl Default for GridView {
    fn default() -> Self {
        let mut viewport = ScrollViewport::default();
        viewport.set_scroll_x(ScrollMode::None, 0.);
        Self { viewport }
    }
}

impl GridView {
    /// Set the `scroll_x` property when constructing a view.
    pub(crate) fn scroll_x(mut self, mode: ScrollMode) -> Self {
        self.set_scroll_x(mode, 0.);
        self
    }

    /// Set the `scroll_y` property when constructing a view.
    pub(crate) fn scroll_y(mut self, mode: ScrollMode) -> Self {
        self.set_scroll_y(mode, 0.);
        self
    }

    /// Change horizontal capability at monotonic `now`, resetting a disabled offset.
    pub(crate) fn set_scroll_x(&mut self, mode: ScrollMode, now: f64) {
        self.viewport.set_scroll_x(mode, now);
    }

    /// Change vertical capability at monotonic `now`, resetting a disabled offset.
    pub(crate) fn set_scroll_y(&mut self, mode: ScrollMode, now: f64) {
        self.viewport.set_scroll_y(mode, now);
    }

    /// Inspect the horizontal axis for painting, hit testing or session snapshots.
    pub(crate) fn x(&self) -> &GridScroll {
        self.viewport.x()
    }
    /// Update horizontal motion through the built-in policy and bounds checks.
    pub(crate) fn x_mut(&mut self) -> &mut GridScroll {
        self.viewport.x_mut()
    }
    /// Inspect the vertical axis for painting, hit testing or session snapshots.
    pub(crate) fn y(&self) -> &GridScroll {
        self.viewport.y()
    }
    /// Update vertical motion through the built-in policy and bounds checks.
    pub(crate) fn y_mut(&mut self) -> &mut GridScroll {
        self.viewport.y_mut()
    }

    /// Update both independent axes in horizontal/vertical order.
    pub(crate) fn axes_mut(&mut self) -> [&mut GridScroll; 2] {
        self.viewport.axes_mut()
    }

    /// Whether this view requires another workspace animation frame.
    pub(crate) fn is_active(&self) -> bool {
        self.viewport.is_active()
    }

    /// Capture the visible rows and pointer mapping for `count` rows in `height` cells.
    pub(crate) fn rows(&self, count: usize, height: usize) -> ViewRows {
        ViewRows::new(count, height, self.y().position())
    }
}
