//! Paint two independent form slots on the same highlighted frame row.

use super::Frame;
use crate::ui::{
    components::{grid_form_row::GridFormRow, grid_text_field::FieldLayout},
    text::TextSpacing,
};
use std::ops::Range;

pub(in crate::grid) struct FormSlot<'a> {
    frame: &'a mut Frame,
    y: usize,
    columns: Range<usize>,
    input: Range<usize>,
    spacing: &'a TextSpacing,
}

impl<'a> FormSlot<'a> {
    /// Show the beginning of a caption, preserving whole graphemes.
    pub(in crate::grid) fn text(self, text: &str, ink: u32) {
        let caption = self.spacing.ellipsize(text, self.columns.len());
        self.frame
            .label(self.y, self.columns, &caption, ink, self.spacing);
    }

    /// Keep the identifying end of a path or command visible on narrow rows.
    pub(in crate::grid) fn suffix(self, text: &str, ink: u32) {
        let caption = self.spacing.ellipsize_start(text, self.columns.len());
        self.frame
            .label(self.y, self.columns, &caption, ink, self.spacing);
    }

    pub(in crate::grid) fn field(self, layout: &FieldLayout<'_>) {
        self.frame
            .text_field(self.y, self.input, layout, self.spacing);
    }

    /// Custom controls may combine several runs or decorate their input.
    pub(in crate::grid) fn into_parts(self) -> (&'a mut Frame, Range<usize>) {
        (self.frame, self.columns)
    }
}

impl Frame {
    /// Tint the full row before the slots so a text selection can override the background.
    pub(in crate::grid) fn form_row(
        &mut self,
        y: usize,
        row: &GridFormRow,
        tint: Option<u32>,
        spacing: &TextSpacing,
        label: impl FnOnce(FormSlot<'_>),
        value: impl FnOnce(FormSlot<'_>),
    ) {
        if let Some(ink) = tint {
            self.tint(y, 0, self.row_columns(y), ink);
        }
        label(FormSlot {
            frame: self,
            y,
            columns: row.label(),
            input: row.label(),
            spacing,
        });
        value(FormSlot {
            frame: self,
            y,
            columns: row.value(),
            input: row.input(),
            spacing,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::{
        components::grid_text_field::GridTextField,
        ime::Composition,
        text::UNITS_PER_COLUMN,
        theme::{CURRENT, GOLD, SELECTION, TEXT},
    };
    use gpui::{FontId, NoopTextSystem};
    use std::sync::Arc;

    #[test]
    fn form_text_elides_opposite_ends_inside_each_slot() {
        let spacing = TextSpacing::new(Arc::new(NoopTextSystem::new()), FontId(0), 16., 8.);
        let row = GridFormRow::new(1..13, 6, 1);
        let mut frame = Frame::new(14, 1);
        frame.form_row(
            0,
            &row,
            None,
            &spacing,
            |label| label.text("a\u{301}bcdef", GOLD),
            |value| value.suffix("prefix.run.rs", TEXT),
        );
        assert_eq!(frame.label_ink("a\u{301}bc…"), Some((GOLD, false)));
        assert_eq!(frame.label_ink("…run.rs"), Some((TEXT, false)));
        assert_eq!(frame.labels[0][0].x, UNITS_PER_COLUMN);
        assert_eq!(frame.labels[0][1].x, 6 * UNITS_PER_COLUMN);
        assert_eq!(frame.cell_paint_at(0, 0).background, 0);
    }

    #[test]
    fn custom_form_content_and_selection_preserve_the_row_highlight() {
        let spacing = TextSpacing::new(Arc::new(NoopTextSystem::new()), FontId(0), 16., 8.);
        let row = GridFormRow::new(2..20, 10, 1).with_input_insets(1, 2);
        let mut frame = Frame::new(20, 2);
        let mut field = GridTextField::default();
        field.select_prefix("abc", 2);
        let composition = Composition::default();
        frame.form_row(
            0,
            &row,
            Some(CURRENT),
            &spacing,
            |label| {
                let (frame, columns) = label.into_parts();
                frame.text(columns.start, 0, "*", GOLD, columns.len());
            },
            |value| value.field(&row.layout(&field, "abc", &composition, &spacing)),
        );
        assert_eq!(frame.rows[0].cells[2].text, "*");
        assert_eq!(frame.labels[0][0].x, 11 * UNITS_PER_COLUMN);
        for column in 0..20 {
            let expected = if (11..13).contains(&column) {
                SELECTION
            } else {
                CURRENT
            };
            assert_eq!(frame.cell_paint_at(0, column).background, expected);
        }
        frame.form_row(
            1,
            &row,
            None,
            &spacing,
            |_| {},
            |value| {
                let (frame, columns) = value.into_parts();
                frame.text(columns.start, 1, "[x]", TEXT, columns.len());
            },
        );
        assert_eq!(frame.rows[1].cells[10].text, "[");
        assert!(frame.labels[1].is_empty());
    }
}
