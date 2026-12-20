use super::GridShortcut;
use crate::{
    grid::render::Frame,
    ui::{
        text::{LabelStyle, TextSpacing, UNITS_PER_COLUMN},
        theme::GOLD,
    },
};
use std::ops::Range;

impl GridShortcut<'_> {
    pub(crate) fn spans(&self) -> [(&str, LabelStyle); 6] {
        use LabelStyle::*;
        [
            (if self.bracketed { "[" } else { "" }, Text),
            (self.symbol, Symbol),
            (self.prefix, Text),
            (&self.legend, if self.raised { Superscript } else { Key }),
            (self.suffix, Text),
            (if self.bracketed { "]" } else { "" }, Text),
        ]
    }

    pub(crate) fn columns(&self, spacing: &TextSpacing) -> usize {
        self.spans()
            .into_iter()
            .map(|(s, _)| spacing.cells(s).last().map_or(0, |cell| cell.end))
            .sum::<usize>()
            .div_ceil(UNITS_PER_COLUMN)
    }

    pub(crate) fn draw(
        &self,
        frame: &mut Frame,
        y: usize,
        slot: Range<usize>,
        ink: u32,
        spacing: &TextSpacing,
    ) -> usize {
        self.draw_enabled(frame, y, slot, ink, spacing, true)
    }

    /// Only the outer slot is grid-aligned. Keep the key and, when possible,
    /// both brackets visible even when a caption has to be clipped.
    pub(crate) fn draw_enabled(
        &self,
        frame: &mut Frame,
        y: usize,
        slot: Range<usize>,
        ink: u32,
        spacing: &TextSpacing,
        enabled: bool,
    ) -> usize {
        let key_width = spacing
            .cells(&self.legend)
            .last()
            .map_or(0, |cell| cell.end);
        let mut x = slot.start * UNITS_PER_COLUMN;
        let right = slot.end * UNITS_PER_COLUMN;
        let brackets =
            self.bracketed && right.saturating_sub(x) >= key_width + 2 * UNITS_PER_COLUMN;
        let content_end = right.saturating_sub(usize::from(brackets) * UNITS_PER_COLUMN);
        for (index, (text, style)) in self.spans().into_iter().enumerate() {
            if text.is_empty() || (!brackets && matches!(index, 0 | 5)) {
                continue;
            }
            let end = match index {
                0..=2 => content_end.saturating_sub(key_width),
                5 => right,
                _ => content_end,
            };
            if end > x {
                let accent = matches!(style, LabelStyle::Key | LabelStyle::Superscript)
                    && self.native.is_none();
                x = frame.styled_label_units(
                    y,
                    x..end,
                    text,
                    if accent { GOLD } else { ink },
                    spacing,
                    style,
                    !enabled,
                );
            }
        }
        x.div_ceil(UNITS_PER_COLUMN)
    }
}
