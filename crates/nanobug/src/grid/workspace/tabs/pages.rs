//! Fit and draw the numbered pages beside the project tabs in the window caption.

use crate::ui::components::grid_tab_bar::{GridTabBar, TabAlign, TabGrowth, TabKind, TabOptions};
use crate::{
    grid::render::{Frame, LabelStyle},
    ui::{
        text::{TextSpacing, UNITS_PER_COLUMN},
        theme::{CURSOR_TEXT, MUTED, TEXT},
    },
};
use std::ops::Range;

use super::{TAB_PADDING, TAB_SEPARATOR};

/// Minimum number of blank columns between project tabs and page numbers.
const PAGE_GAP: usize = 2;

/// Geometry shared by page-number painting, selection animation and pointer routing.
pub(super) struct PageLayout {
    /// Columns left for project names, excluding the gap before page numbers.
    pub(super) project_cols: usize,
    /// Visible page and overflow destinations in text units, including each number's padding.
    pub(super) targets: Vec<(usize, Range<usize>)>,
    /// Padded active slot in text units, absent while the page strip is hidden.
    pub(super) selection: Option<Range<usize>>,
}

/// Draw `count` one-based labels into `frame` and their selected text into `covered` using `spacing`.
/// Fit the right half of a `cols`-column row and return the active slot and pointer targets.
/// `active` is the zero-based page index.
pub(super) fn draw(
    frame: &mut Frame,
    covered: &mut Frame,
    cols: usize,
    count: usize,
    active: usize,
    spacing: &TextSpacing,
) -> PageLayout {
    let mut layout = PageLayout {
        project_cols: cols,
        targets: Vec::new(),
        selection: None,
    };
    if count < 2 {
        return layout;
    }
    // Keep at least half the caption available for project names.
    let budget = (cols / 2) * UNITS_PER_COLUMN;
    let width = |index: usize| (index.saturating_add(1).ilog10() as usize + 1) * UNITS_PER_COLUMN;
    if width(active) > budget {
        return layout;
    }
    let bar = GridTabBar::fit_in_units(
        count,
        |index| width(index) + 2 * TAB_PADDING,
        active,
        cols * UNITS_PER_COLUMN - budget..cols * UNITS_PER_COLUMN,
        TabOptions {
            gap: TAB_SEPARATOR * UNITS_PER_COLUMN,
            hit_padding: 0,
            minimum: width(active),
            growth: TabGrowth::LeftFirst,
            align: TabAlign::End,
        },
        UNITS_PER_COLUMN,
    );
    layout.project_cols = bar.slots.first().map_or(cols, |slot| {
        (slot.columns.start / UNITS_PER_COLUMN).saturating_sub(PAGE_GAP)
    });
    for slot in bar.slots {
        let mut columns = slot.columns.clone();
        let (text, ink) = match slot.kind {
            TabKind::Gap => ("|".to_owned(), MUTED),
            TabKind::Before { count, .. } => (format!("{count}← "), MUTED),
            TabKind::After { count, .. } => (format!(" →{count}"), MUTED),
            TabKind::Tab(index) => {
                if index == active {
                    layout.selection = Some(columns.clone());
                }
                let padding = TAB_PADDING.min(columns.len().saturating_sub(width(index)) / 2);
                columns.start += padding;
                columns.end -= padding;
                ((index + 1).to_string(), TEXT)
            }
        };
        if let Some(index) = slot.target() {
            layout.targets.push((index, slot.hit));
        }
        let inset = columns.start % UNITS_PER_COLUMN;
        let cells = columns.start / UNITS_PER_COLUMN..columns.end.div_ceil(UNITS_PER_COLUMN);
        frame.inset_label(
            0,
            cells.clone(),
            inset,
            &text,
            ink,
            spacing,
            LabelStyle::Text,
        );
        covered.inset_label(
            0,
            cells,
            inset,
            &text,
            CURSOR_TEXT,
            spacing,
            LabelStyle::Text,
        );
    }
    layout
}
