use crate::ui::{
    components::grid_text_field::{FieldLayout, GridTextField},
    ime::Composition,
    text::TextSpacing,
};
use std::ops::Range;

/// Frame-local columns shared by all rows of a form. The owner supplies both slots.
pub(crate) struct GridFormRow {
    label: Range<usize>,
    value: Range<usize>,
    input: Range<usize>,
}

impl GridFormRow {
    /// Keep the value at `split` and leave `gap` cells before it. On very narrow
    /// rows, give the last available cell to the value before showing a label.
    pub(crate) fn new(columns: Range<usize>, split: usize, gap: usize) -> Self {
        let end = columns.end;
        let start = columns.start.min(end);
        let split = split.min(end.saturating_sub(1)).max(start);
        Self {
            label: start..split.saturating_sub(gap).max(start),
            value: split..end,
            input: split..end,
        }
    }

    /// Reserve decorations inside the value without shrinking its activation target.
    pub(crate) fn with_input_insets(mut self, left: usize, right: usize) -> Self {
        let start = self.value.start.saturating_add(left).min(self.value.end);
        self.input = start..self.value.end.saturating_sub(right).max(start);
        self
    }

    pub(crate) fn label(&self) -> Range<usize> {
        self.label.clone()
    }

    pub(crate) fn value(&self) -> Range<usize> {
        self.value.clone()
    }

    pub(crate) fn input(&self) -> Range<usize> {
        self.input.clone()
    }

    pub(crate) fn layout<'a>(
        &self,
        field: &GridTextField,
        draft: &'a str,
        composition: &'a Composition,
        spacing: &TextSpacing,
    ) -> FieldLayout<'a> {
        field.layout(draft, composition, self.input.len(), spacing)
    }

    /// Convert a fractional column in the row frame to a visible field offset.
    pub(crate) fn input_offset(&self, x: f32) -> f32 {
        (x - self.input.start as f32).max(0.)
    }

    pub(crate) fn caret_column(&self, layout: &FieldLayout<'_>) -> f32 {
        self.input.start as f32 + layout.caret_columns()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{FontId, NoopTextSystem};
    use std::sync::Arc;

    #[test]
    fn form_slots_stay_disjoint_when_margins_or_gap_consume_the_row() {
        let row = GridFormRow::new(2..24, 12, 2).with_input_insets(1, 2);
        assert_eq!(row.label(), 2..10);
        assert_eq!(row.value(), 12..24);
        assert_eq!(row.input(), 13..22);
        for end in 0..18 {
            for split in [0, 3, 10, usize::MAX] {
                let row = GridFormRow::new(2..end, split, 2).with_input_insets(1, 2);
                let (label, value, input) = (row.label(), row.value(), row.input());
                assert!(label.start <= label.end && label.end <= value.start);
                assert!(value.start <= input.start && input.start <= input.end);
                assert!(input.end <= value.end && value.end == end);
                assert_eq!(value.is_empty(), end <= 2);
            }
        }
    }

    #[test]
    fn decorated_input_maps_a_fractional_click_after_horizontal_scrolling() {
        let spacing = TextSpacing::new(Arc::new(NoopTextSystem::new()), FontId(0), 16., 8.);
        let row = GridFormRow::new(2..20, 11, 1).with_input_insets(1, 2);
        let mut field = GridTextField::default();
        let composition = Composition::default();
        let draft = "0123456789";
        let layout = row.layout(&field, draft, &composition, &spacing);
        assert_eq!(layout.text(), "56789");
        assert_eq!(row.caret_column(&layout), 17.);
        let byte = layout.byte_at(row.input_offset(13.75), &spacing);
        assert_eq!(byte, 7);
        field.place(draft, byte, false);
        let layout = row.layout(&field, draft, &composition, &spacing);
        assert_eq!(row.caret_column(&layout), 14.);
    }
}
