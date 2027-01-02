use super::{ConfirmLayout, ConfirmRow};
use crate::ui::{
    components::{grid_button_row::GridButtonRow, grid_shortcut::GridShortcut},
    grid_geometry::Rect,
    text::TextSpacing,
};

/// Ordered answers with their active captions. The window owns the decision.
pub(crate) struct GridConfirm<A>(pub(super) GridButtonRow<A>);

impl<A: Copy> GridConfirm<A> {
    /// Pair each action in `choices` with its current binding in display order.
    pub(crate) fn new(choices: impl IntoIterator<Item = (A, GridShortcut<'static>)>) -> Self {
        Self(GridButtonRow::new(choices))
    }

    /// Fit the choices into `row` of `area` using the same `spacing` as the frame.
    pub(crate) fn layout(
        &self,
        area: Rect,
        row: ConfirmRow,
        spacing: &TextSpacing,
    ) -> ConfirmLayout<A> {
        let mut layout = ConfirmLayout::new(area);
        layout.add(self, row, spacing);
        layout
    }

    /// Match a caption in tests. The running application resolves keys through its command map.
    #[cfg(test)]
    pub(crate) fn key(&self, key: &str) -> Option<A> {
        self.0.key(key)
    }
}

impl GridConfirm<bool> {
    /// Use the default Enter and Escape captions for acceptance and cancellation.
    pub(crate) fn enter_escape() -> Self {
        Self(GridButtonRow::enter_escape())
    }
}
