//! Local button positions and workspace hit testing for the same visible choices.

use super::GridConfirm;
use crate::ui::{
    components::grid_button_row::{ButtonAlign, ButtonSlot, GridButtonRow},
    grid_geometry::Rect,
    text::TextSpacing,
};
use std::ops::Range;

/// Anchor inside the frame, before empty or out-of-bounds rows are discarded.
enum Anchor {
    /// Zero-based row from the top.
    At(usize),
    /// Number of rows to leave below the buttons.
    Bottom(usize),
}

/// A confirmation row defaults to two columns of side padding and two between actions.
pub(crate) struct ConfirmRow {
    /// Vertical placement relative to the enclosing frame.
    anchor: Anchor,
    /// Optional frame-local columns overriding the standard side padding.
    columns: Option<Range<usize>>,
    /// Alignment of the group within the available columns.
    align: ButtonAlign,
    /// Blank cells between neighboring actions.
    gap: usize,
}

impl ConfirmRow {
    /// Place buttons on the frame-local `row` of an inline prompt or section.
    pub(crate) fn at(row: usize) -> Self {
        Self {
            anchor: Anchor::At(row),
            columns: None,
            align: ButtonAlign::Start,
            gap: 2,
        }
    }

    /// Leave `below` rows free, including any border or key hints below the buttons.
    pub(crate) fn bottom(below: usize) -> Self {
        Self {
            anchor: Anchor::Bottom(below),
            ..Self::at(0)
        }
    }

    /// Limit the row to these half-open local `columns`, clipped to the frame.
    pub(crate) fn columns(mut self, columns: Range<usize>) -> Self {
        self.columns = Some(columns);
        self
    }

    /// Center the entire group including the spaces between buttons.
    pub(crate) fn centered(mut self) -> Self {
        self.align = ButtonAlign::Center;
        self
    }

    /// Reserve `gap` columns between adjacent buttons.
    pub(crate) fn gap(mut self, gap: usize) -> Self {
        self.gap = gap;
        self
    }
}

/// A frame's visible confirmation buttons, in paint order.
pub(crate) struct ConfirmLayout<A> {
    /// Workspace bounds used to translate a pointer into local cells.
    area: Rect,
    /// Measured slots with the actual row used by the painter.
    buttons: Vec<ButtonSlot<A>>,
}

impl<A: Copy> ConfirmLayout<A> {
    /// Start an empty layout for one or more groups in `area`.
    pub(crate) fn new(area: Rect) -> Self {
        Self {
            area,
            buttons: Vec::new(),
        }
    }

    /// Add the visible parts of `choices` on `row` measured with the frame's `spacing`.
    pub(crate) fn add(&mut self, choices: &GridConfirm<A>, row: ConfirmRow, spacing: &TextSpacing) {
        let area = self.area;
        let y = match row.anchor {
            Anchor::At(index) => index,
            Anchor::Bottom(below) if below < area.h => area.h - 1 - below,
            Anchor::Bottom(_) => return,
        };
        let mut columns = row.columns.unwrap_or(2..area.w.saturating_sub(2));
        columns.end = columns.end.min(area.w);
        if y >= area.h || columns.is_empty() {
            return;
        }
        let mut slots = choices.0.slots(columns, row.align, row.gap, spacing);
        slots.retain_mut(|slot| {
            slot.row = y;
            !slot.columns.is_empty()
        });
        if self.buttons.is_empty() {
            self.buttons = slots;
        } else {
            self.buttons.extend(slots);
        }
    }

    /// Local rows and columns for painting, excluding fully clipped answers.
    pub(crate) fn buttons(&self) -> &[ButtonSlot<A>] {
        &self.buttons
    }

    /// Resolve a workspace `cell` to its visible action, excluding margins and gaps.
    pub(crate) fn hit(&self, (x, y): (usize, usize)) -> Option<A> {
        if !self.area.contains(x, y) {
            return None;
        }
        GridButtonRow::hit_at(&self.buttons, x - self.area.x, y - self.area.y)
    }

    /// Accept only the first press at `cell` so a repeated click cannot answer a new prompt.
    pub(crate) fn click(&self, cell: (usize, usize), click_count: usize) -> Option<A> {
        if click_count != 1 {
            return None;
        }
        self.hit(cell)
    }
}
