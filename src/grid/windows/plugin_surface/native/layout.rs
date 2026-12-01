//! Grid allocation for the panel and its native action menu.
use super::*;

/// Allocate clips before measuring text so a long value never consumes another column's share.
pub(super) fn column_slots(
    columns: &[nanobug_plugin_sdk::panel::ListColumn],
    width: usize,
) -> Vec<std::ops::Range<usize>> {
    let count = columns.len();
    if count == 0 {
        return Vec::new();
    }
    let gap = usize::from(width >= count * 2 + count.saturating_sub(1));
    let available = width.saturating_sub(gap * count.saturating_sub(1));
    let minimum = (available / count).min(2);
    let flexible = available - minimum * count;
    let total = columns
        .iter()
        .map(|column| column.weight)
        .sum::<usize>()
        .max(1);
    let mut assigned_weight = 0;
    let mut start = 0;
    columns
        .iter()
        .map(|column| {
            let before = flexible * assigned_weight / total;
            assigned_weight += column.weight;
            let end = start + minimum + flexible * assigned_weight / total - before;
            let slot = start..end;
            start = end + gap;
            slot
        })
        .collect()
}

impl NativePanel {
    /// Center a bounded native action popup in the current complete panel allocation.
    pub(super) fn menu_area(&self) -> Rect {
        let left = self.areas.values().map(|area| area.x).min().unwrap_or(0);
        let top = self.areas.values().map(|area| area.y).min().unwrap_or(0);
        let right = self
            .areas
            .values()
            .map(|area| area.x + area.w)
            .max()
            .unwrap_or(0);
        let bottom = self
            .areas
            .values()
            .map(|area| area.y + area.h)
            .max()
            .unwrap_or(0);
        let width = 64.min(right.saturating_sub(left));
        let height = self
            .frame
            .menu
            .as_ref()
            .map_or(2, |menu| menu.items.len() + 2)
            .min(bottom.saturating_sub(top));
        Rect {
            x: left + (right - left - width) / 2,
            y: top + (bottom - top - height) / 2,
            w: width,
            h: height,
        }
    }
    /// Recompute native split rectangles, clipping fixed children at tiny viewport sizes.
    pub(in crate::grid) fn layout(&mut self, area: Rect) {
        self.areas.clear();
        fn visit(layout: &Layout, area: Rect, output: &mut BTreeMap<String, Rect>) {
            match layout {
                Layout::Pane { id } => {
                    output.insert(id.clone(), area);
                }
                Layout::Split { axis, children } => {
                    let total = match axis {
                        Axis::Horizontal => area.w,
                        Axis::Vertical => area.h,
                    };
                    let fixed = children
                        .iter()
                        .map(|child| match child.size {
                            Size::Fixed(size) => size,
                            _ => 0,
                        })
                        .sum::<usize>();
                    let weight = children
                        .iter()
                        .map(|child| match child.size {
                            Size::Flex(weight) => weight,
                            _ => 0,
                        })
                        .sum::<usize>()
                        .max(1);
                    let available = total.saturating_sub(fixed);
                    let mut used = 0;
                    let mut allocated_weight = 0;
                    for child in children {
                        let amount = match child.size {
                            Size::Fixed(size) => size,
                            Size::Flex(size) => {
                                let before = available * allocated_weight / weight;
                                allocated_weight += size;
                                available * allocated_weight / weight - before
                            }
                        }
                        .min(total.saturating_sub(used));
                        let bounds = match axis {
                            Axis::Horizontal => Rect {
                                x: area.x + used,
                                w: amount,
                                ..area
                            },
                            Axis::Vertical => Rect {
                                y: area.y + used,
                                h: amount,
                                ..area
                            },
                        };
                        visit(&child.node, bounds, output);
                        used += amount;
                    }
                }
            }
        }
        visit(&self.frame.layout, area, &mut self.areas);
    }
}
