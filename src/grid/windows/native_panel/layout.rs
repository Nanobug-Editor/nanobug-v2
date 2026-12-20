//! Grid allocation for the panel and its native action menu.

use super::*;
use crate::grid::render::PANE_COLUMN_GAP;
use crate::ui::components::grid_view::GridView;

/// Shared graph/header/body slots; a narrow viewport clips lanes instead of moving their centers.
pub(super) struct ListSlots {
    /// Leading graph clip after the row cursor; empty for ordinary lists or very narrow windows.
    pub graph: std::ops::Range<usize>,
    /// Independently clipped text columns after the graph and the shared column gap.
    pub columns: Vec<std::ops::Range<usize>>,
    /// First ordinary text column, also used by rows without explicit columns.
    pub text_start: usize,
}

/// Allocate `lanes` before `columns` within `width`, preserving at least sixteen text cells.
pub(super) fn list_slots(
    columns: &[nanobug_plugin_sdk::panel::ListColumn],
    width: usize,
    lanes: usize,
) -> ListSlots {
    // The full graph has half-cell end margins; one cursor cell precedes the graph and text.
    let graph_width = lanes
        .saturating_mul(2)
        .saturating_sub(1)
        .min(width / 3)
        .min(width.saturating_sub(17));
    let gap = column_gap(
        width.saturating_sub(1 + graph_width),
        columns.len().max(1),
        true,
    );
    let graph_width = graph_width.min(width.saturating_sub(17 + gap));
    if graph_width == 0 {
        return ListSlots {
            graph: width.min(1)..width.min(1),
            columns: column_slots(columns, width),
            text_start: width.min(1),
        };
    }
    let offset = graph_width + gap;
    ListSlots {
        graph: width.min(1)..width.min(1) + graph_width,
        columns: column_slots_with_gap(columns, width - offset, gap)
            .into_iter()
            .map(|slot| slot.start + offset..slot.end + offset)
            .collect(),
        text_start: (1 + offset).min(width),
    }
}

/// Fit `count` text columns in `width`: topology tables use one-cell gaps, other tables up to two.
fn column_gap(width: usize, count: usize, after_graph: bool) -> usize {
    let gaps = count.saturating_sub(1) + usize::from(after_graph);
    let preferred = if after_graph { 1 } else { 2 };
    if gaps == 0 {
        0
    } else {
        (width.saturating_sub(count * 2) / gaps).min(preferred)
    }
}

/// Reserve the row cursor's leading cell and up to two blank cells between independent columns.
pub(super) fn column_slots(
    columns: &[nanobug_plugin_sdk::panel::ListColumn],
    width: usize,
) -> Vec<std::ops::Range<usize>> {
    column_slots_with_gap(
        columns,
        width,
        column_gap(width.saturating_sub(1), columns.len(), false),
    )
}

/// Recognize equally weighted comparison columns, including panes with internal action footers.
/// Unrelated or deliberately unequal splits retain the ordinary remainder distribution.
fn equal_comparison_columns(
    children: &[nanobug_plugin_sdk::panel::LayoutItem],
    panel: &Panel,
) -> bool {
    if children.len() < 2 {
        return false;
    }
    let Some(Size::Flex(weight)) = children.first().map(|child| &child.size) else {
        return false;
    };
    let mut group = None;
    for child in children {
        if !matches!(child.size, Size::Flex(value) if value == *weight) {
            return false;
        }
        let id = match &child.node {
            Layout::Pane { id } | Layout::PaneWithFooter { id, .. } => id,
            _ => return false,
        };
        let Some(pane) = panel.panes.iter().find(|pane| &pane.id == id) else {
            return false;
        };
        let Content::Text { document } = &pane.content else {
            return false;
        };
        let Some(current) = document.presentation.scroll_group.as_deref() else {
            return false;
        };
        if group.is_some_and(|group| group != current) {
            return false;
        }
        group = Some(current);
    }
    true
}

/// Allocate weighted `columns` within `width`, reserving the cursor cell and shared `gap`.
fn column_slots_with_gap(
    columns: &[nanobug_plugin_sdk::panel::ListColumn],
    width: usize,
    gap: usize,
) -> Vec<std::ops::Range<usize>> {
    let count = columns.len();
    if count == 0 {
        return Vec::new();
    }
    let leading = width.min(1);
    let width = width - leading;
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
    /// Only an inline pane's nearest frame owns its focus border; bordered children own theirs.
    pub(super) fn focused_frame(&self) -> Option<usize> {
        if !self.inline.contains(&self.focus)
            || self.footers.values().any(|footer| footer == &self.focus)
        {
            return None;
        }
        let focused = self
            .areas
            .get(&self.focus)
            .filter(|area| area.w > 0 && area.h > 0)?;
        self.frames
            .iter()
            .rposition(|frame| frame.area.contains(focused.x, focused.y))
    }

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
        // Legacy packages use one/two-row Pane button bars without an Inline declaration.
        let compact_buttons = area.h <= 2 && self.frame.panes.iter().any(|pane|
            pane.id == id && matches!(pane.content, Content::Buttons { .. }));
        Some(if self.inline.contains(id) || compact_buttons {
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
        self.columns.begin(area);
        self.areas.clear();
        self.footers.clear();
        self.inline.clear();
        self.frames.clear();
        self.graph_bridges.clear();
        let mut fixed_panes = BTreeMap::new();
        fn visit(
            layout: &Layout,
            area: Rect,
            panel: &Panel,
            output: &mut BTreeMap<String, Rect>,
            footers: &mut BTreeMap<String, String>,
            inline: &mut BTreeSet<String>,
            fixed_panes: &mut BTreeMap<String, (usize, Option<local_graph::Rows>)>,
            frames: &mut Vec<FrameArea>,
            bridges: &mut Vec<expanded::Bridge>,
            graph_cache: &mut BTreeMap<String, local_graph::Cache>,
            columns: &mut resize::Columns,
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
                    // Keep the declared one-row layout on tiny frames. Otherwise the
                    // flexible child receives the whole interior, including its header.
                    let mut content = child.as_ref();
                    let mut toolbar = None;
                    if area.w >= 30 && area.h >= 2
                        && let Layout::Split { axis: Axis::Vertical, children } = content
                        && let [bar, body] = children.as_slice()
                        && bar.size == Size::Fixed(1) && matches!(body.size, Size::Flex(_))
                        && let Layout::Inline { id } = &bar.node
                        && panel.frame_toolbars.contains_key(id)
                    {
                        let slot = area.border_title_columns(None);
                        let start = slot.start + 10;
                        output.insert(id.clone(), Rect {
                            x: area.x + start, y: area.y, w: slot.end - start, h: 1,
                        });
                        inline.insert(id.clone());
                        toolbar = Some(id.clone());
                        content = &body.node;
                    }
                    frames.push(FrameArea {
                        toolbar,
                        title: title.clone(),
                        area,
                    });
                    // Border strokes sit at cell centers, leaving half-cell side clearance.
                    visit(
                        content,
                        inset(area, 1, 1),
                        panel,
                        output,
                        footers,
                        inline,
                        fixed_panes,
                        frames,
                        bridges,
                        graph_cache,
                        columns,
                    );
                }
                Layout::ExpandedRow { row, next, child } => {
                    let allocation = expanded::allocate(
                        panel,
                        area,
                        row,
                        next.as_deref(),
                        graph_cache.entry(row.clone()).or_default(),
                    );
                    output.insert(row.clone(), allocation.top);
                    inline.insert(row.clone());
                    fixed_panes.insert(
                        row.clone(),
                        (
                            allocation.graph_lanes,
                            allocation
                                .projection
                                .as_ref()
                                .map(|projection| local_graph::Rows {
                                    projection: projection.clone(),
                                    first: 0,
                                }),
                        ),
                    );
                    if let (Some(next), Some(bounds)) = (next, allocation.next) {
                        output.insert(next.clone(), bounds);
                        inline.insert(next.clone());
                        fixed_panes.insert(
                            next.clone(),
                            (
                                allocation.graph_lanes,
                                allocation.projection.as_ref().map(|projection| {
                                    local_graph::Rows {
                                        projection: projection.clone(),
                                        first: 1,
                                    }
                                }),
                            ),
                        );
                    }
                    if let Some(bridge) = allocation.bridge {
                        bridges.push(bridge);
                    }
                    visit(
                        child,
                        allocation.details,
                        panel,
                        output,
                        footers,
                        inline,
                        fixed_panes,
                        frames,
                        bridges,
                        graph_cache,
                        columns,
                    );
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
                    // A remainder must not turn the right comparison into a wider text viewport.
                    // Keep fewer than one cell per column at the outside edge of this split.
                    let available = if matches!(axis, Axis::Horizontal)
                        && equal_comparison_columns(children, panel)
                    {
                        available / children.len() * children.len()
                    } else {
                        available
                    };
                    let mut used = 0;
                    let mut allocated_weight = 0;
                    let mut widths = Vec::with_capacity(children.len());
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
                        widths.push(amount);
                        used = (used + amount).saturating_add(gap).min(total);
                    }
                    let widths = if matches!(axis, Axis::Horizontal) {
                        columns.allocate(children, widths)
                    } else { widths };
                    used = 0;
                    for (child, amount) in children.iter().zip(widths) {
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
                        visit(
                            &child.node,
                            bounds,
                            panel,
                            output,
                            footers,
                            inline,
                            fixed_panes,
                            frames,
                            bridges,
                            graph_cache,
                            columns,
                        );
                        used = (used + amount).saturating_add(gap).min(total);
                    }
                }
            }
        }
        let fullscreen = self.fullscreen_layout();
        visit(
            fullscreen.as_ref().unwrap_or(&self.frame.layout),
            area,
            &self.frame,
            &mut self.areas,
            &mut self.footers,
            &mut self.inline,
            &mut fixed_panes,
            &mut self.frames,
            &mut self.graph_bridges,
            &mut self.local_graph_cache,
            &mut self.columns,
        );
        self.local_graph_cache
            .retain(|id, _| fixed_panes.contains_key(id));
        // Clipped boundaries must keep their first graph row attached to the neighboring lane.
        for pane in &self.frame.panes {
            let limit = fixed_panes
                .contains_key(&pane.id)
                .then(|| self.body_area(&pane.id).unwrap_or_default().h);
            let Some(state) = self.panes.get_mut(&pane.id) else {
                continue;
            };
            state.fixed_rows = limit;
            state.fixed_graph_lanes = fixed_panes.get(&pane.id).map(|fixed| fixed.0);
            state.local_graph = fixed_panes.get(&pane.id).and_then(|fixed| fixed.1.clone());
            if limit.is_some()
                && let Content::List { rows, .. } = &pane.content
            {
                let selected = state.selected_index(rows).unwrap_or(0);
                let rows = state.visible_rows(rows);
                state.selected = rows
                    .get(selected.min(rows.len().saturating_sub(1)))
                    .map(|row| row.id.clone());
                state.scroll = GridView::default();
            }
        }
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
