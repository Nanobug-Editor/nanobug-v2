//! Draft text and preedit belong to this one field and never enter the editor's input history.
use crate::ui::{
    components::grid_text_field::{FieldEdit, FieldLayout, GridTextField},
    ime::Composition,
    text::TextSpacing,
};
use unicode_segmentation::UnicodeSegmentation;
use zeroize::{Zeroize, Zeroizing};

const BULLET: &str = "•";

pub(super) struct Draft {
    pub(super) value: Zeroizing<String>,
    pub(super) composition: Composition,
    pub(super) sensitive: bool,
    field: GridTextField,
}

impl Draft {
    pub(super) fn new(sensitive: bool) -> Self {
        let limit = if sensitive { 2048 } else { 64 * 1024 };
        Self {
            value: Zeroizing::new(String::with_capacity(if sensitive { limit } else { 0 })),
            composition: Composition::default(),
            sensitive,
            field: GridTextField::with_limit(limit),
        }
    }

    pub(super) fn insert(&mut self, text: &str) -> bool {
        self.composition.text.zeroize();
        self.composition.clear();
        !text.chars().any(char::is_control) && self.field.insert(&mut self.value, text)
    }

    pub(super) fn edit(&mut self, action: FieldEdit, extend: bool) {
        self.field.apply(&mut self.value, action, extend);
    }

    /// Shape only bullets. The committed text, selection and preedit use grapheme coordinates.
    pub(super) fn layout<T>(
        &self,
        columns: usize,
        spacing: &TextSpacing,
        use_layout: impl FnOnce(FieldLayout<'_>) -> T,
    ) -> T {
        if !self.sensitive {
            return use_layout(
                self.field
                    .layout(&self.value, &self.composition, columns, spacing),
            );
        }
        let masked = BULLET.repeat(self.value.graphemes(true).count());
        let position = |byte| self.value[..byte].graphemes(true).count() * BULLET.len();
        let mut field = GridTextField::default();
        let caret = self.field.caret(&self.value);
        let selected = self.field.selection(&self.value);
        let anchor = if caret == selected.start {
            selected.end
        } else {
            selected.start
        };
        field.place(&masked, position(anchor), false);
        field.place(&masked, position(caret), true);
        let preedit = BULLET.repeat(self.composition.text.graphemes(true).count());
        let end = preedit.chars().count();
        let composition = Composition {
            text: preedit,
            selection: end..end,
        };
        use_layout(field.layout(&masked, &composition, columns, spacing))
    }

    pub(super) fn place(&mut self, x: f32, columns: usize, spacing: &TextSpacing, extend: bool) {
        if !self.composition.is_empty() {
            return;
        }
        let byte = self.layout(columns, spacing, |layout| {
            layout.byte_at(x.max(0.), spacing)
        });
        let byte = if self.sensitive {
            self.value
                .grapheme_indices(true)
                .nth(byte / BULLET.len())
                .map_or(self.value.len(), |(offset, _)| offset)
        } else {
            byte
        };
        self.field.place(&self.value, byte, extend);
    }
}

impl Drop for Draft {
    fn drop(&mut self) {
        self.composition.text.zeroize();
    }
}
