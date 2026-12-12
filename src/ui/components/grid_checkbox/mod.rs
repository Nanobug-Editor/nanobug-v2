//! Compact, theme-aware checkbox geometry for the shared grid Canvas.

use crate::ui::path::{Path, PathBuilder};
use crate::ui::theme::{ACCENT, MUTED};
use gpui::{Bounds, Pixels, point, px};

/// Aggregate selection owned by the caller, independent of cursor or keyboard focus.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CheckState {
    /// No descendant is selected.
    Unchecked,
    /// Every selectable descendant is fully selected.
    Checked,
    /// Only some descendants or changes within a file are selected.
    Mixed,
}

/// Stateless compact control; the owner supplies selection and input handling.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct GridCheckbox {
    /// Current aggregate selection, never inferred from row focus.
    pub(crate) state: CheckState,
    /// Disabled controls remain visible at half opacity and must not receive owner actions.
    pub(crate) enabled: bool,
}

impl GridCheckbox {
    /// Two grid columns retain an accessible hit target around the compact square.
    pub(crate) const COLUMNS: usize = 2;

    /// Theme foreground role for the outline and the check or partial-selection dash.
    pub(crate) fn ink(self) -> u32 {
        if self.state == CheckState::Unchecked {
            MUTED
        } else {
            ACCENT
        }
    }

    /// Alpha byte shared by live Canvas painting and backdrop capture.
    pub(crate) fn alpha(self) -> u32 {
        if self.enabled { 0xff } else { 0x80 }
    }

    /// Center a square at two thirds of `font_size` in `slot`, keeping its stroke inside the slot.
    pub(crate) fn path(self, slot: Bounds<Pixels>, font_size: f32) -> Option<Path> {
        let side = font_size
            .min(f32::from(slot.size.width))
            .min(f32::from(slot.size.height))
            * (2. / 3.);
        if side < 3. {
            return None;
        }
        let stroke = (side * 0.08).clamp(0.8, 1.2);
        let origin = slot.center() - point(px(side / 2.), px(side / 2.));
        let at = |x: f32, y: f32| origin + point(px(side * x), px(side * y));
        // Include the stroke itself in the requested height instead of shrinking the outline.
        let inset = stroke / (2. * side);
        let mut path = PathBuilder::stroke(px(stroke));
        path.move_to(at(inset, inset));
        path.line_to(at(1. - inset, inset));
        path.line_to(at(1. - inset, 1. - inset));
        path.line_to(at(inset, 1. - inset));
        path.close();
        match self.state {
            CheckState::Unchecked => {}
            CheckState::Mixed => {
                path.move_to(at(0.25, 0.5));
                path.line_to(at(0.75, 0.5));
            }
            CheckState::Checked => {
                path.move_to(at(0.23, 0.48));
                path.line_to(at(0.43, 0.7));
                path.line_to(at(0.78, 0.29));
            }
        }
        path.build().ok()
    }
}
