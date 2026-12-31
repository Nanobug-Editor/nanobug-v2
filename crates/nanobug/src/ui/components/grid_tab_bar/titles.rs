use crate::ui::components::grid_shortcut::GridShortcut;
use crate::ui::components::grid_window::title_hit_columns;
use crate::ui::text::{TextSpacing, UNITS_PER_COLUMN};
use std::ops::Range;

/// Measured title tabs whose labels and adjacent blank cells share a pointer target.
pub(crate) struct TitleTabs<const N: usize> {
    /// Captions in stable tab order. Empty labels hide their slot.
    captions: [&'static str; N],
    /// Painted columns in the containing frame.
    slots: [Range<usize>; N],
    /// Width of the centered pipe's noninteractive slot between visible captions.
    separator_columns: usize,
    shortcuts: Option<[Option<GridShortcut<'static>>; N]>,
}

impl<const N: usize> TitleTabs<N> {
    /// Fit `captions` into the label `columns` with `spacing`. Leave a blank cell
    /// outside each end of that range. `compact` reserves one separator column instead of two.
    pub(crate) fn new(
        columns: Range<usize>,
        captions: [&'static str; N],
        compact: bool,
        spacing: &TextSpacing,
    ) -> Self {
        Self::measure(columns, captions, compact, spacing, None)
    }

    /// Measure the same assignment that will be painted. Hidden slots retain their indices.
    pub(crate) fn assigned(
        columns: Range<usize>,
        captions: [&'static str; N],
        compact: bool,
        spacing: &TextSpacing,
        keys: &[Option<String>; N],
    ) -> Self {
        let shortcuts = std::array::from_fn(|index| {
            let caption = captions[index];
            (!caption.is_empty()).then(|| {
                let key = keys[index].as_deref();
                if let Some([digit @ b'0'..=b'9']) = key.map(str::as_bytes) {
                    GridShortcut::numbered(caption, usize::from(*digit - b'0'))
                } else {
                    GridShortcut::assigned(caption, keys[index].clone())
                }
            })
        });
        Self::measure(columns, captions, compact, spacing, Some(shortcuts))
    }

    pub(crate) fn shortcut(&self, index: usize) -> Option<GridShortcut<'static>> {
        self.shortcuts.as_ref()?[index].clone()
    }

    fn measure(
        columns: Range<usize>,
        captions: [&'static str; N],
        compact: bool,
        spacing: &TextSpacing,
        shortcuts: Option<[Option<GridShortcut<'static>>; N]>,
    ) -> Self {
        let separator_columns = if compact { 1 } else { 2 };
        let mut start = columns.start;
        let slots = std::array::from_fn(|index| {
            let available = columns.end.saturating_sub(start);
            let width = if let Some(shortcut) =
                shortcuts.as_ref().and_then(|items| items[index].as_ref())
            {
                shortcut.columns(spacing).min(available)
            } else {
                spacing
                    .fitting_cells(captions[index], available * UNITS_PER_COLUMN)
                    .last()
                    .map_or(0, |cell| cell.end.div_ceil(UNITS_PER_COLUMN))
            };
            let slot = start..start + width;
            if !slot.is_empty() {
                start = (slot.end + separator_columns).min(columns.end);
            }
            slot
        });
        Self {
            captions,
            slots,
            separator_columns,
            shortcuts,
        }
    }

    /// Grid width reserved for the centered pipe between visible tabs.
    pub(crate) fn separator_columns(&self) -> usize {
        self.separator_columns
    }

    /// Yield visible captions with their original index and measured columns.
    pub(crate) fn visible(&self) -> impl Iterator<Item = (usize, &'static str, Range<usize>)> + '_ {
        self.captions
            .into_iter()
            .zip(&self.slots)
            .enumerate()
            .filter(|(_, (_, columns))| !columns.is_empty())
            .map(|(index, (caption, columns))| (index, caption, columns.clone()))
    }

    /// Pointer columns of the tab at `index`, keeping the separator slot inert.
    pub(crate) fn hit_columns(&self, index: usize) -> Range<usize> {
        let slot = &self.slots[index];
        let mut hit = title_hit_columns(slot.clone());
        if !slot.is_empty() {
            if self.slots[..index].iter().any(|slot| !slot.is_empty()) {
                hit.start = slot.start;
            }
            if self.slots[index + 1..].iter().any(|slot| !slot.is_empty()) {
                hit.end = slot.end;
            }
        }
        hit
    }

    /// Resolve `column` to its visible tab index, including the caption's padding.
    pub(crate) fn tab_at(&self, column: usize) -> Option<usize> {
        (0..N).find(|&index| self.hit_columns(index).contains(&column))
    }
}
