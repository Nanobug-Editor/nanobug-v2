//! Built-in two-axis scrolling, independent of native windows and content models.

use super::GridScroll;

/// Whether one axis accepts scroll operations; neither mode requests a scrollbar.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ScrollMode {
    /// Clip content at the origin and reject scrolling, including caret reveal.
    None,
    /// Accept scrolling while content overflows the measured viewport.
    #[default]
    Auto,
    /// Accept scrolling even without overflow, still bounded by content.
    Scroll,
}

/// Independent horizontal and vertical motion for one retained content viewport.
/// Callers map their own text, tree or list selection into display-cell coordinates.
#[derive(Default, serde::Serialize, serde::Deserialize)]
pub struct ScrollViewport {
    /// Display columns; horizontal wheel movement never changes a logical caret.
    x: GridScroll,
    /// Display rows; the owner decides whether to apply a suggested caret row.
    y: GridScroll,
}

impl ScrollViewport {
    /// Configure the horizontal policy, clearing disabled motion at monotonic `now`.
    pub fn set_scroll_x(&mut self, mode: ScrollMode, now: f64) {
        self.x.set_mode(mode, now);
    }

    /// Configure the vertical policy, clearing disabled motion at monotonic `now`.
    pub fn set_scroll_y(&mut self, mode: ScrollMode, now: f64) {
        self.y.set_mode(mode, now);
    }

    /// Read horizontal motion in display columns.
    pub fn x(&self) -> &GridScroll {
        &self.x
    }
    /// Update horizontal motion; the configured policy remains enforced by the axis.
    pub fn x_mut(&mut self) -> &mut GridScroll {
        &mut self.x
    }
    /// Read vertical motion in display rows.
    pub fn y(&self) -> &GridScroll {
        &self.y
    }
    /// Update vertical motion; the configured policy remains enforced by the axis.
    pub fn y_mut(&mut self) -> &mut GridScroll {
        &mut self.y
    }

    /// Borrow both independent axes for coordinated restore or pixel-space panning.
    pub fn axes_mut(&mut self) -> [&mut GridScroll; 2] {
        [&mut self.x, &mut self.y]
    }

    /// Whether either axis needs another animation frame.
    pub fn is_active(&self) -> bool {
        self.x.is_active() || self.y.is_active()
    }
}
