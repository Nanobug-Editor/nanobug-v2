//! Grid allocation for the panel and its native action menu.
use super::*;
use crate::grid::render::PANE_COLUMN_GAP;

/// Reserve the row cursor's leading cell and up to two blank cells between independent columns.
pub(super) fn column_slots(
    columns: &[nanobug_plugin_sdk::panel::ListColumn],
    width: usize,
) -> Vec<std::ops::Range<usize>> {
    let count = columns.len();
    if count == 0 {
        return Vec::new();
    }
    let leading = width.min(1);
    let width = width - leading;
    let gap = if count > 1 {
        (width.saturating_sub(count * 2) / (count - 1)).min(2)
    } else {
        0
    };
    let available = width.saturating_sub(gap * count.saturating_sub(1));
    let minimum = (available / count).min(2);
    let flexible = available - minimum * count;
    let total = columns
        .iter()
        .map(|column| column.weight)
        .sum::<usize>()
        .max(1);
    let mut assigned_weight = 0;
    let mut start = leading;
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
    /// Preserve the ordinary editor frame geometry while excluding its interior action rows.
    pub(in crate::grid) fn editor_area(&self, id: &str) -> Option<Rect> {
        let mut area = self.pane_area(id)?;
        if let Some(footer) = self
            .footers
            .get(id)
            .and_then(|footer| self.pane_area(footer))
        {
            area.h = area.h.saturating_sub(footer.h);
        }
        Some(area)
    }

    /// Interior controls receive hits before the enclosing text window's complete border area.
    pub(super) fn pane_at(&self, x: usize, y: usize) -> Option<String> {
        self.footers
            .values()
            .find(|id| self.areas.get(*id).is_some_and(|area| area.contains(x, y)))
            .cloned()
            .or_else(|| {
                self.areas
                    .iter()
                    .find(|(_, area)| area.contains(x, y))
                    .map(|(id, _)| id.clone())
            })
    }

    /// Only painted borders participate in shared seams; containers cannot see invisible inline rows.
    pub(super) fn bordered_areas(&self) -> Vec<Rect> {
        self.frames
            .iter()
            .map(|frame| frame.area)
            .chain(self.frame.panes.iter().filter_map(|pane| {
                let area = self.pane_area(&pane.id)?;
                (!self.inline.contains(&pane.id)
                    && !matches!(pane.content, Content::Buttons { .. })
                    && (!matches!(pane.content, Content::Label { .. }) || area.h > 2))
                    .then_some(area)
            }))
            .filter(|area| area.w >= 2 && area.h >= 2)
            .collect()
    }

    /// Content rectangle for a declared pane; inline leaves do not reserve a second border.
    pub(super) fn content_area(&self, id: &str) -> Option<Rect> {
        let area = self.editor_area(id)?;
        Some(if self.inline.contains(id) {
            area
        } else {
            inset(area, 1, 1)
        })
    }

    /// Scrollable body excludes the fixed table heading shared by painting and hit testing.
    pub(super) fn body_area(&self, id: &str) -> Option<Rect> {
        let mut area = self.content_area(id)?;
        if self.frame.panes.iter().any(|pane| {
            pane.id == id
                && matches!(&pane.content, Content::List { header, .. } if !header.is_empty())
        }) {
            let heading = usize::from(area.h > 0);
            area.y += heading;
            area.h -= heading;
        }
        Some(area)
    }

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
    /// Menu rows share one inner clip for painting, scrolling and the animated cursor.
    pub(super) fn menu_body_area(&self) -> Rect {
        inset(self.menu_area(), 1, 1)
    }

    /// Recompute native split rectangles, clipping fixed children at tiny viewport sizes.
    pub(in crate::grid) fn layout(&mut self, area: Rect) {
        self.areas.clear();
        self.footers.clear();
        self.inline.clear();
        self.frames.clear();
        fn visit(
            layout: &Layout,
            area: Rect,
            output: &mut BTreeMap<String, Rect>,
            footers: &mut BTreeMap<String, String>,
            inline: &mut BTreeSet<String>,
            frames: &mut Vec<FrameArea>,
        ) {
            match layout {
                Layout::Pane { id } => {
                    output.insert(id.clone(), area);
                }
                Layout::PaneWithFooter { id, footer, rows } => {
                    output.insert(id.clone(), area);
                    let body = inset(area, 1, 1);
                    let height = (*rows).min(body.h);
                    output.insert(
                        footer.clone(),
                        Rect {
                            y: body.y + body.h.saturating_sub(height),
                            h: height,
                            ..body
                        },
                    );
                    footers.insert(id.clone(), footer.clone());
                    inline.insert(footer.clone());
                }
                Layout::Inline { id } => {
                    inline.insert(id.clone());
                    output.insert(id.clone(), area);
                }
                Layout::Frame { title, child } => {
                    frames.push(FrameArea {
                        title: title.clone(),
                        area,
                    });
                    // Keep side clearance while reserving only the title and bottom border rows.
                    visit(child, inset(area, 2, 1), output, footers, inline, frames);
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
                    let gap = match axis {
                        Axis::Horizontal => PANE_COLUMN_GAP,
                        Axis::Vertical => 0,
                    };
                    let gaps = gap * children.len().saturating_sub(1);
                    let available = total.saturating_sub(fixed.saturating_add(gaps));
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
                        visit(&child.node, bounds, output, footers, inline, frames);
                        used = (used + amount).saturating_add(gap).min(total);
                    }
                }
            }
        }
        visit(
            &self.frame.layout,
            area,
            &mut self.areas,
            &mut self.footers,
            &mut self.inline,
            &mut self.frames,
        );
    }
}

/// Saturating padding keeps tiny nested windows within their parent's allocation.
fn inset(area: Rect, columns: usize, rows: usize) -> Rect {
    Rect {
        x: area.x + columns.min(area.w),
        y: area.y + rows.min(area.h),
        w: area.w.saturating_sub(columns * 2),
        h: area.h.saturating_sub(rows * 2),
    }
}
