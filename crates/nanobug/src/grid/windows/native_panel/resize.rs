//! Local column resizing; guest layouts remain immutable and only small width preferences persist.

use super::{Axis, Layout, NativePanel, Rect};
use crate::grid::render::PANE_COLUMN_GAP;
use nanobug_plugin_sdk::panel::LayoutItem;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Match the ordinary editor's minimum framed width in character columns.
const MIN_COLUMNS: usize = 12;
/// Bound remembered layouts across changing plugin pages without retaining repository data.
const MAX_SAVED_SPLITS: usize = 64;

/// One split's primary leading-pane identities and preferred child widths in character columns.
#[derive(Clone, PartialEq, Eq, Deserialize, Serialize)]
pub(super) struct WidthSnapshot {
    /// Primary panes in the first child; titles, action footers and the opposite page may change.
    anchor: Vec<String>,
    /// All but the final child keep their preferred width; the final child takes remaining space.
    widths: Vec<usize>,
}

/// Current allocation used to find the nearest horizontal divider around the focused pane.
struct Split {
    /// Stable first-child identity, shared with the persisted preference.
    anchor: Vec<String>,
    /// Every focusable descendant, including interior button footers, grouped by split child.
    panes: Vec<Vec<String>>,
    /// Current allocated widths, already clipped to the panel viewport.
    widths: Vec<usize>,
    /// Minimum widths preserve nested pane borders and usable content where space permits.
    minimum: Vec<usize>,
}

/// Retained host preferences plus disposable preorder geometry for the current layout.
#[derive(Default)]
pub(super) struct Columns {
    /// Preferences never modify the plugin's declared Fixed/Flex sizes.
    saved: BTreeMap<Vec<String>, Vec<usize>>,
    /// Parent splits precede their descendants so reverse lookup selects the nearest divider.
    visible: Vec<Split>,
    /// Complete current panel bounds, reused immediately after a local width adjustment.
    area: Rect,
    /// Local geometry revision forces retained drawing layers to refresh on the same key event.
    revision: u64,
}

impl Columns {
    /// Start allocating `area`, keeping saved widths while replacing previous hit geometry.
    pub(super) fn begin(&mut self, area: Rect) {
        self.area = area;
        self.visible.clear();
    }

    /// Apply remembered widths to `defaults` for `children`, then index their focused descendants.
    pub(super) fn allocate(&mut self, children: &[LayoutItem], defaults: Vec<usize>) -> Vec<usize> {
        if children.len() < 2 {
            return defaults;
        }
        let anchor = pane_ids(&children[0].node, false);
        let minimum: Vec<_> = children
            .iter()
            .map(|child| minimum_columns(&child.node))
            .collect();
        let budget = defaults.iter().sum::<usize>();
        let mut widths = defaults;
        if let Some(preferred) = self
            .saved
            .get(&anchor)
            .filter(|value| value.len() == children.len())
            && budget >= minimum.iter().sum::<usize>()
        {
            let mut remaining = budget;
            let mut reserved = minimum.iter().sum::<usize>();
            for index in 0..widths.len() {
                reserved -= minimum[index];
                widths[index] = if index + 1 == widths.len() {
                    remaining
                } else {
                    preferred[index].clamp(minimum[index], remaining - reserved)
                };
                remaining -= widths[index];
            }
        }
        self.visible.push(Split {
            anchor,
            panes: children
                .iter()
                .map(|child| pane_ids(&child.node, true))
                .collect(),
            widths: widths.clone(),
            minimum,
        });
        widths
    }

    /// Resize `focus` by signed character `delta`, borrowing from the nearest usable sibling.
    fn resize(&mut self, focus: &str, delta: isize) -> bool {
        for split in self.visible.iter().rev() {
            let Some(index) = split
                .panes
                .iter()
                .position(|panes| panes.iter().any(|id| id == focus))
            else {
                continue;
            };
            if split
                .widths
                .iter()
                .zip(&split.minimum)
                .any(|(width, minimum)| width < minimum)
            {
                continue;
            }
            for neighbor in [
                index
                    .checked_add(1)
                    .filter(|next| *next < split.widths.len()),
                index.checked_sub(1),
            ]
            .into_iter()
            .flatten()
            {
                let donor = if delta > 0 { neighbor } else { index };
                let receiver = if delta > 0 { index } else { neighbor };
                let amount = delta
                    .unsigned_abs()
                    .min(split.widths[donor] - split.minimum[donor]);
                if amount == 0 {
                    continue;
                }
                let mut widths = split.widths.clone();
                widths[donor] -= amount;
                widths[receiver] += amount;
                if self.saved.len() == MAX_SAVED_SPLITS && !self.saved.contains_key(&split.anchor) {
                    self.saved.pop_first();
                }
                self.saved.insert(split.anchor.clone(), widths);
                self.revision = self.revision.wrapping_add(1);
                return true;
            }
        }
        false
    }

    /// Capture only stable pane identities and bounded widths, excluding transient geometry.
    pub(super) fn snapshot(&self) -> Vec<WidthSnapshot> {
        self.saved
            .iter()
            .map(|(anchor, widths)| WidthSnapshot {
                anchor: anchor.clone(),
                widths: widths.clone(),
            })
            .collect()
    }

    /// Restore valid width preferences from `saved`; older sessions supply an empty list.
    pub(super) fn restore(&mut self, saved: Vec<WidthSnapshot>) {
        self.saved = saved
            .into_iter()
            .take(MAX_SAVED_SPLITS)
            .filter(|value| {
                !value.anchor.is_empty()
                    && value.anchor.len() <= 64
                    && value
                        .anchor
                        .iter()
                        .all(|id| !id.is_empty() && id.len() <= 256)
                    && (2..=64).contains(&value.widths.len())
                    && value
                        .widths
                        .iter()
                        .all(|width| (1..=65_536).contains(width))
            })
            .map(|value| (value.anchor, value.widths))
            .collect();
    }
}

impl NativePanel {
    /// Change only the focused native pane's width by `delta`, relaying out before the next paint.
    pub(super) fn resize_columns(&mut self, delta: isize) -> bool {
        if !self.columns.resize(&self.focus, delta) {
            return false;
        }
        self.layout(self.columns.area);
        true
    }

    /// Both folding and width changes invalidate retained child scenes even when the caret stays put.
    #[cfg(test)]
    pub(super) fn presentation_revision(&self) -> (u64, u64) {
        (self.comparison_view_revision(), self.columns.revision)
    }
}

/// Collect stable primary pane IDs under `layout`, optionally including focusable footer controls.
fn pane_ids(layout: &Layout, footers: bool) -> Vec<String> {
    match layout {
        Layout::Pane { id } | Layout::Inline { id } => vec![id.clone()],
        Layout::PaneWithFooter { id, footer, .. } => {
            let mut ids = vec![id.clone()];
            if footers {
                ids.push(footer.clone());
            }
            ids
        }
        Layout::Split { children, .. } => children
            .iter()
            .flat_map(|child| pane_ids(&child.node, footers))
            .collect(),
        Layout::Frame { child, .. } => pane_ids(child, footers),
        Layout::ExpandedRow { row, next, child } => {
            let mut ids = vec![row.clone()];
            ids.extend(next.iter().cloned());
            ids.extend(pane_ids(child, footers));
            ids
        }
    }
}

/// Derive a usable minimum for `layout`, including nested horizontal windows and their gaps.
fn minimum_columns(layout: &Layout) -> usize {
    match layout {
        Layout::Pane { .. } | Layout::Inline { .. } | Layout::PaneWithFooter { .. } => MIN_COLUMNS,
        Layout::Frame { child, .. } => minimum_columns(child) + 2,
        Layout::ExpandedRow { child, .. } => minimum_columns(child).max(MIN_COLUMNS),
        Layout::Split { axis, children } => {
            let widths = children.iter().map(|child| minimum_columns(&child.node));
            match axis {
                Axis::Horizontal => {
                    widths.sum::<usize>() + PANE_COLUMN_GAP * children.len().saturating_sub(1)
                }
                Axis::Vertical => widths.max().unwrap_or(0),
            }
        }
    }
}

#[cfg(test)]
#[path = "resize_tests.rs"]
mod tests;
