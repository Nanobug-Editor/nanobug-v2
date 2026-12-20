//! Framed single-line fields share the same text slot for paint, pointer input and IME.

use super::{FieldLayout, GridTextField};
use crate::ui::{grid_geometry::Rect, icons::Icon, ime::Composition, text::TextSpacing};

/// The owner keeps its committed value separate from an active editing session.
pub(crate) enum FieldContent<'a> {
    Value(&'a str),
    Editing(FieldLayout<'a>),
}

/// A single text row with a rounded border and optional leading icon.
pub(crate) struct BorderedField {
    bounds: Rect,
    text: Rect,
    icon: Option<Icon>,
}

impl BorderedField {
    pub(crate) const ROWS: usize = 3;

    /// Fit within a frame-local allocation, falling back to plain text in a short viewport.
    pub(crate) fn new(mut bounds: Rect, icon: Option<Icon>) -> Self {
        let framed = bounds.h >= Self::ROWS && bounds.w >= 4;
        bounds.h = if framed { Self::ROWS } else { bounds.h.min(1) };
        let inset = usize::from(framed);
        let width = bounds.w - 2 * inset;
        let icon = icon.filter(|_| width >= 4 && bounds.h > 0);
        let prefix = 2 * usize::from(icon.is_some());
        let text = Rect {
            x: bounds.x + inset + prefix,
            y: bounds.y + inset,
            w: width - prefix,
            h: bounds.h.min(1),
        };
        Self { bounds, text, icon }
    }

    /// The complete focus target, including the border and the icon.
    pub(crate) fn bounds(&self) -> Rect {
        self.bounds
    }

    pub(crate) fn text_area(&self) -> Rect {
        self.text
    }

    pub(crate) fn leading_icon(&self) -> Option<(usize, &Icon)> {
        self.icon.as_ref().map(|icon| (self.text.x - 2, icon))
    }

    pub(crate) fn layout<'a>(
        &self,
        field: &GridTextField,
        draft: &'a str,
        composition: &'a Composition,
        spacing: &TextSpacing,
    ) -> FieldLayout<'a> {
        field.layout(draft, composition, self.text.w, spacing)
    }

    /// Convert a frame-local pointer column to a grapheme boundary in the visible draft.
    pub(crate) fn byte_at(&self, layout: &FieldLayout<'_>, x: f32, spacing: &TextSpacing) -> usize {
        layout.byte_at(x - self.text.x as f32, spacing)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bordered_field_hides_the_icon_before_sacrificing_the_text_slot() {
        let icon = Icon::new(
            include_bytes!(concat!(
                env!("NANOBUG_WORKSPACE_DIR"),
                "/assets/icons/search.svg"
            )),
            1.,
        );
        for w in 0..32 {
            for h in 0..6 {
                let area = Rect { x: 3, y: 7, w, h };
                let field = BorderedField::new(area, Some(icon.clone()));
                let text = field.text_area();
                let inset = usize::from(w >= 4 && h >= BorderedField::ROWS);
                assert!(field.bounds().h <= h);
                assert_eq!(text.y, area.y + inset);
                assert_eq!(text.x + text.w, area.x + w - inset);
                assert_eq!(text.h, h.min(1));
                if let Some((column, _)) = field.leading_icon() {
                    assert_eq!(column + 2, text.x);
                    assert!(text.w >= 2 && h > 0);
                } else {
                    assert_eq!(text.x, area.x + inset);
                }
            }
        }
    }
}
