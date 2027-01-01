//! Lay out the current page's buffer labels for painting and pointer hit testing.

mod edges;
mod motion;
pub(super) use motion::HeaderMotion;

use super::EditorWindow;
use crate::ui::components::grid_tab_bar::{GridTabBar, TabAlign, TabGrowth, TabKind, TabOptions};
use crate::{
    grid::render::{BORDER_TITLE_SHIFT, Frame, Metrics, Rect},
    ui::{
        file_icons::EntryIcon,
        text::{TextSpacing, UNITS_PER_COLUMN},
        theme::{ACCENT, MUTED, TEXT},
    },
};
use gpui::{Pixels, Point, point, px};
use nanobug::i18n;
use std::{cell::Cell, ops::Range, path::Path};

/// Grid columns for the file icon and its padding.
const ICON_COLUMNS: usize = 2;
/// Blank columns beside each file label that also accept clicks.
const LABEL_HIT_PADDING: usize = 1;
/// Two columns hold a centered pipe without the footer separator's wider whitespace.
const SEPARATOR_COLUMNS: usize = 2;
/// Suffix for an edited buffer.
const MODIFIED: &str = " [+]";

/// Pointer actions associated with the visible labels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::grid) enum HeaderTarget {
    /// A file label, identified by its stable buffer ID.
    Buffer(u64),
    /// Close this buffer without first activating its tab.
    Close(u64),
    /// A buffer overflow indicator that jumps to the adjacent hidden buffer.
    Overflow(u64),
}

/// One buffer and its text before fitting the file list to the header.
struct Entry {
    /// File name displayed on the border.
    label: String,
    /// Stable identity of this buffer.
    id: u64,
    /// Optional file-type artwork.
    icon: Option<EntryIcon>,
    /// Whether this is the current buffer.
    active: bool,
    /// Whether the file should display a modified marker.
    modified: bool,
    close: bool,
}

impl Entry {
    /// Measure the complete label, including the icon and marker when present.
    fn width(&self, spacing: &TextSpacing) -> usize {
        spacing.columns(&self.label)
            + usize::from(self.close) * 2
            + usize::from(self.icon.is_some()) * ICON_COLUMNS
            + usize::from(self.modified) * spacing.columns(MODIFIED)
    }
}

/// One measured segment of the title, with its local hit interval if interactive.
#[derive(Clone)]
struct Segment {
    /// Local columns, including any icon and modifier.
    columns: Range<usize>,
    /// Visible text, fitted to the assigned columns.
    label: String,
    /// Pointer action and the local columns that accept it, including any blank padding.
    hit: Option<(HeaderTarget, Range<usize>)>,
    /// File icon if its required space fits.
    icon: Option<EntryIcon>,
    /// Whether this is the selected buffer.
    active: bool,
    /// Fractional-column placement during a scroll transition, in text spacing units.
    animated: Option<Range<usize>>,
    /// Stable identity of the buffer preceding an inert separator.
    separator_after: Option<u64>,
    /// Unclipped content origin in text units; left-edge captions may begin before the viewport.
    origin: isize,
    /// Interpolated content origin, independent of the clipped visible interval.
    animated_origin: Option<isize>,
    /// Adjacent caption exposed only partially, still counted by its overflow indicator.
    partial: bool,
    /// Column of the close glyph relative to the unclipped caption.
    close_column: Option<usize>,
}

/// Editor header geometry for one grid rectangle.
pub(in crate::grid) struct EditorHeader {
    /// Screen-relative title row in grid cells.
    title: Rect,
    /// File labels and their separators in left-to-right order.
    buffers: Vec<Segment>,
}

/// Retain a pane's visible title endpoints by buffer identity until its available width changes.
#[derive(Clone, Copy)]
pub(super) struct HeaderViewport {
    /// Stable identity of the first visible buffer title.
    first: u64,
    /// Stable identity of the last visible buffer title.
    last: u64,
    /// Available title columns; a width change allows the strip to fit afresh.
    width: usize,
    /// Actual selected buffer when this geometry was calculated.
    active: u64,
    /// Manual browsing anchor; it may differ from the selected buffer.
    browse: Option<u64>,
}

impl EditorWindow {
    /// Restore validated label identities and pins while retaining the live buffer contents.
    pub(in crate::grid) fn restore_tab_order(&mut self, order: &[(u64, u64, bool)], active: u64) {
        debug_assert_eq!(self.buffers.len(), order.len());
        self.buffers.sort_by_key(|b| {
            order
                .iter()
                .position(|(id, _, _)| *id == b.id)
                .expect("validated tab")
        });
        for (buffer, &(_, _, pinned)) in self.buffers.iter_mut().zip(order) {
            buffer.pinned = pinned;
        }
        self.active = self.buffer_index(active).expect("validated active tab");
        self.reset_header_browse();
    }

    /// Keep a contiguous pinned prefix and preserve both active and alternate identities.
    pub(in crate::grid) fn set_tab_pinned(&mut self, id: u64, pinned: bool) {
        let Some(index) = self.buffer_index(id) else {
            return;
        };
        if self.buffers[index].pinned == pinned {
            return;
        }
        let active = self.buffer().id;
        let mut buffer = self.buffers.remove(index);
        buffer.pinned = pinned;
        let boundary = self.buffers.partition_point(|buffer| buffer.pinned());
        self.buffers.insert(boundary, buffer);
        self.active = self.buffer_index(active).unwrap();
        self.reset_header_browse();
    }

    pub(in crate::grid) fn reset_header_browse(&self) {
        self.header_viewport.set(None);
        self.header_motion.borrow_mut().clear();
    }

    pub(in crate::grid) fn set_tab_close_buttons(&self, show: bool) {
        if self.tab_close_buttons.replace(show) != show {
            self.header_viewport.set(None);
            self.header_motion.borrow_mut().clear();
        }
    }

    /// Fit the active page's file labels to the editor border in `area`.
    /// Measure labels with `spacing` and clip to the `visible_cols` edge.
    pub(in crate::grid) fn header(
        &self,
        area: Rect,
        spacing: &TextSpacing,
        visible_cols: usize,
    ) -> EditorHeader {
        let title = Self::grid_window(area).title();
        let visible = Rect {
            w: title.w.min(visible_cols.saturating_sub(title.x)),
            ..title
        };
        let columns = visible.border_title_columns(None);
        let active = self.buffer().id;
        if self
            .header_viewport
            .get()
            .is_some_and(|previous| previous.active != active || previous.width != columns.len())
        {
            self.header_motion.borrow_mut().clear();
        }
        let buffers = self.visible_buffers().map(|buffer| {
            let doc = &buffer.vim.doc;
            let path = doc.path.as_deref();
            let mut label = path
                .and_then(Path::file_name)
                .map_or_else(
                    || i18n::text("editor.untitled").into(),
                    |name| name.to_string_lossy().into_owned(),
                )
                .replace(['\r', '\n', '\t'], " ");
            if buffer.terminal.is_some() {
                label = i18n::text("terminal.title").into();
            } else if let Some((list, _)) = buffer.list_owner() {
                label = list.title().into();
            } else if buffer.vim.is_help() && path.is_none() {
                label = i18n::text("vim_g.help_title").into();
            }
            if buffer.pinned() {
                label.insert_str(0, "◆ ");
            }
            if doc.disk_missing() {
                label.push_str(i18n::text("file_sync.missing_marker"));
            } else if doc.has_disk_conflict() {
                label.push_str(i18n::text("file_sync.conflict_marker"));
            }
            let icon = EntryIcon::for_path(path.unwrap_or_else(|| Path::new("")), false, false);
            Entry {
                label,
                id: buffer.id,
                icon: buffer.terminal.is_none().then_some(icon),
                active: buffer.id == active,
                modified: doc.modified(),
                close: self.tab_close_buttons.get(),
            }
        });
        let buffers = fit_buffers(buffers, columns, spacing, &self.header_viewport);
        EditorHeader {
            title,
            buffers: self.header_motion.borrow().present(buffers),
        }
    }

    /// Browse `steps` adjacent hidden titles in `area`, retaining buffer selection and document scroll.
    /// `spacing` and `visible_cols` match drawing; `now` starts the shared scroll animation.
    pub(in crate::grid) fn scroll_header(
        &mut self,
        steps: isize,
        area: Rect,
        spacing: &TextSpacing,
        visible_cols: usize,
        now: f64,
    ) -> bool {
        let before = self.header(area, spacing, visible_cols).buffers;
        let mut changed = false;
        for _ in 0..steps.unsigned_abs().min(self.buffers.len()) {
            let Some(mut viewport) = self.header_viewport.get() else {
                break;
            };
            let target = if steps > 0 {
                self.buffer_index(viewport.last)
                    .and_then(|index| self.buffers.get(index + 1))
            } else {
                self.buffer_index(viewport.first)
                    .and_then(|index| index.checked_sub(1))
                    .and_then(|index| self.buffers.get(index))
            };
            let Some(target) = target else { break };
            viewport.browse = Some(target.id);
            self.header_viewport.set(Some(viewport));
            self.header(area, spacing, visible_cols);
            changed = true;
        }
        if changed {
            self.header_motion
                .borrow_mut()
                .start(before, steps > 0, now);
        }
        changed
    }

    /// Accumulate normalized wheel `notches`, forgetting opposite-direction partial input.
    pub(in crate::grid) fn header_wheel_steps(&mut self, notches: f32) -> isize {
        if self.header_wheel.signum() != notches.signum() {
            self.header_wheel = 0.;
        }
        self.header_wheel += notches;
        let steps = self.header_wheel.trunc() as isize;
        self.header_wheel -= steps as f32;
        steps
    }

    /// Advance header motion to `now`; report whether its retained paint geometry changed.
    pub(in crate::grid) fn advance_header_scroll(&mut self, now: f64) -> bool {
        self.header_motion.borrow_mut().advance(now)
    }

    /// Whether this pane's header needs another animation frame.
    pub(in crate::grid) fn header_scrolling(&self) -> bool {
        self.header_motion.borrow().is_active()
    }
}

impl EditorHeader {
    /// Anchor keyboard menus to the visible caption even during fractional scrolling.
    pub(in crate::grid) fn tab_anchor(&self, id: u64) -> Option<(usize, usize)> {
        self.buffers.iter().find_map(|item| {
            let (HeaderTarget::Buffer(buffer), _) = item.hit.as_ref()? else {
                return None;
            };
            (*buffer == id && !item.units().is_empty()).then(|| {
                (
                    self.title.x + item.units().start / UNITS_PER_COLUMN,
                    self.title.y + 1,
                )
            })
        })
    }

    /// Hit the entire symmetric title strip, including its padding and unused space, at `position`.
    pub(in crate::grid) fn contains_position(
        &self,
        position: Point<Pixels>,
        metrics: Metrics,
    ) -> bool {
        if !self.title.pixels(metrics).contains(&position) {
            return false;
        }
        let columns = self.title.border_title_columns(None);
        let column = f32::from(position.x - self.title.pixels(metrics).left()) / metrics.cw;
        let shift = BORDER_TITLE_SHIFT as f32 / UNITS_PER_COLUMN as f32;
        column >= columns.start as f32 + shift - LABEL_HIT_PADDING as f32
            && column < columns.end as f32 + shift + LABEL_HIT_PADDING as f32
    }
    /// Resolve window-local `position` using `metrics`, undoing the painted title offset before rounding.
    /// The caller removes any vertical pane-border offset; icon and label padding share the same target.
    pub(in crate::grid) fn target_at_position(
        &self,
        position: Point<Pixels>,
        metrics: Metrics,
    ) -> Option<HeaderTarget> {
        if !self.title.pixels(metrics).contains(&position) {
            return None;
        }
        let shift = BORDER_TITLE_SHIFT as f32 * metrics.cw / UNITS_PER_COLUMN as f32;
        let position = position - point(px(shift), px(0.));
        let column = f32::from(position.x - self.title.pixels(metrics).left()) / metrics.cw;
        for (index, segment) in self.buffers.iter().enumerate() {
            if segment.hit.is_some()
                || column < segment.units().start as f32 / UNITS_PER_COLUMN as f32
                || column >= segment.units().end as f32 / UNITS_PER_COLUMN as f32
            {
                continue;
            }
            // Blank space belongs to the neighboring tab; only the pipe's thin stroke stays inert.
            let units = segment.units();
            let center = (units.start + units.end) as f32 * 0.5 / UNITS_PER_COLUMN as f32;
            let distance = (column - center) * metrics.cw;
            let half_stroke = (metrics.font_size * 0.06).max(1.);
            let neighbor = if distance < -half_stroke {
                index.checked_sub(1)
            } else if distance > half_stroke {
                Some(index + 1)
            } else {
                None
            };
            return neighbor.and_then(|index| {
                self.buffers
                    .get(index)?
                    .hit
                    .as_ref()
                    .map(|(target, _)| *target)
            });
        }
        self.target_at_units(column * UNITS_PER_COLUMN as f32)
    }

    /// Return the action for the screen-relative title cell (`x`, `y`), including label padding.
    #[cfg(test)]
    pub(in crate::grid) fn target_at(&self, x: usize, y: usize) -> Option<HeaderTarget> {
        if !self.title.contains(x, y) {
            return None;
        }
        self.target_at_units(((x - self.title.x) * UNITS_PER_COLUMN) as f32)
    }

    /// Resolve a title-local horizontal `position` in text spacing units.
    fn target_at_units(&self, position: f32) -> Option<HeaderTarget> {
        self.buffers.iter().find_map(|item| {
            let (target, columns) = item.hit.as_ref()?;
            let hit = if item.partial {
                item.units()
            } else {
                item.animated
                    .clone()
                    .unwrap_or(columns.start * UNITS_PER_COLUMN..columns.end * UNITS_PER_COLUMN)
            };
            if let (HeaderTarget::Buffer(id), Some(column)) = (target, item.close_column) {
                let start = item.content_origin() + (column * UNITS_PER_COLUMN) as isize;
                let end = start + UNITS_PER_COLUMN as isize;
                let visible = item.units();
                if start >= visible.start as isize
                    && end <= visible.end as isize
                    && (start as f32..end as f32).contains(&position)
                {
                    return Some(HeaderTarget::Close(*id));
                }
            }
            (position >= hit.start as f32 && position < hit.end as f32).then_some(*target)
        })
    }

    /// Draw the fitted labels into `frame` using `spacing`, returning the end column for the border gap.
    pub(super) fn paint(
        &self,
        frame: &mut Frame,
        spacing: &TextSpacing,
        hovered_close: Option<u64>,
        status: impl Fn(u64) -> Option<nanobug_plugin_sdk::panel::FileStatus>,
    ) -> Option<usize> {
        // Keep the standard border-title offset stable while the first caption is moving.
        if let Some(start) = self.buffers.iter().map(|item| item.columns.start).min() {
            frame.label(0, start..start + 1, " ", TEXT, spacing);
        }
        for item in &self.buffers {
            let units = item.units();
            if units.is_empty() {
                continue;
            }
            if item.hit.is_none() {
                let origin = item.content_origin()
                    + ((SEPARATOR_COLUMNS - 1) * UNITS_PER_COLUMN / 2) as isize;
                frame.clipped_label(0, origin, units, "|", MUTED, spacing);
                continue;
            }
            let mut origin = item.content_origin();
            if let Some(column) = item.close_column {
                let x = origin + (column * UNITS_PER_COLUMN) as isize;
                if x >= units.start as isize && x + UNITS_PER_COLUMN as isize <= units.end as isize
                {
                    let hovered = matches!(&item.hit, Some((HeaderTarget::Buffer(id), _)) if Some(*id) == hovered_close);
                    let (symbol, color) = if hovered {
                        ("×", 0xe81123)
                    } else if item.active {
                        ("●", ACCENT)
                    } else {
                        ("×", MUTED)
                    };
                    frame.clipped_label(0, x, units.clone(), symbol, color, spacing);
                }
            }
            if let Some(icon) = item.icon {
                if origin < units.end as isize
                    && origin + (ICON_COLUMNS * UNITS_PER_COLUMN) as isize > units.start as isize
                {
                    frame.clipped_icon(0, origin, units.clone(), icon.image());
                }
                origin += (ICON_COLUMNS * UNITS_PER_COLUMN) as isize;
            }
            let color = if item.active { ACCENT } else { TEXT };
            if let Some((HeaderTarget::Overflow(_), _)) = &item.hit {
                let split = item.label.find('←').unwrap_or(" →".len());
                let (first, second) = item.label.split_at(split);
                frame.clipped_label(0, origin, units.clone(), first, color, spacing);
                let advance = spacing.cells(first).last().unwrap().end + UNITS_PER_COLUMN / 2;
                frame.clipped_label(0, origin + advance as isize, units, second, color, spacing);
                continue;
            }
            let state = match &item.hit {
                Some((HeaderTarget::Buffer(id), _)) => status(*id),
                _ => None,
            };
            let (ink, dim) = crate::ui::components::grid_file_row::name_ink(state, color);
            let paint = crate::grid::render::CellPaint::new(ink, 0, dim);
            frame.clipped_painted_label(0, origin, units, &item.label, paint, spacing);
        }
        self.buffers.iter().map(|item| item.columns.end).max()
    }
}

/// Fit a contiguous slice of `entries` into `columns`, with overflow indicators.
/// `spacing` measures header glyphs; `viewport` retains the visible range across buffer navigation.
fn fit_buffers(
    entries: impl Iterator<Item = Entry>,
    columns: Range<usize>,
    spacing: &TextSpacing,
    viewport: &Cell<Option<HeaderViewport>>,
) -> Vec<Segment> {
    if columns.is_empty() {
        return Vec::new();
    }
    let entries: Vec<_> = entries.collect();
    if entries.is_empty() {
        return Vec::new();
    }
    let selected = entries.iter().position(|item| item.active).unwrap_or(0);
    let browse = viewport
        .get()
        .filter(|previous| previous.active == entries[selected].id)
        .and_then(|previous| previous.browse)
        .filter(|id| entries.iter().any(|entry| entry.id == *id));
    let active = browse
        .and_then(|id| entries.iter().position(|entry| entry.id == id))
        .unwrap_or(selected);
    let retained = viewport
        .get()
        .filter(|previous| previous.width == columns.len())
        .and_then(|previous| {
            let first = entries
                .iter()
                .position(|entry| entry.id == previous.first)?;
            let last = entries.iter().position(|entry| entry.id == previous.last)?;
            (first <= last).then_some(first..last + 1)
        });
    let widths: Vec<_> = entries.iter().map(|item| item.width(spacing)).collect();
    let width = columns.len();
    let bar = GridTabBar::fit_with_counter(
        entries.len(),
        |index| widths[index],
        active,
        columns.clone(),
        TabOptions {
            gap: SEPARATOR_COLUMNS,
            hit_padding: LABEL_HIT_PADDING,
            minimum: 1 + usize::from(entries[active].icon.is_some()) * ICON_COLUMNS,
            growth: retained.map_or(TabGrowth::Narrowest, TabGrowth::RetainRange),
            align: TabAlign::Fill,
        },
        1,
        |count| {
            if count == 0 {
                0
            } else {
                (spacing.cells(&format!("{count}← ")).last().unwrap().end + UNITS_PER_COLUMN / 2)
                    .div_ceil(UNITS_PER_COLUMN)
            }
        },
    );
    viewport.set(Some(HeaderViewport {
        first: entries[bar.visible.start].id,
        last: entries[bar.visible.end - 1].id,
        width,
        active: entries[selected].id,
        browse,
    }));
    let mut previous = None;
    let mut segments: Vec<_> = bar
        .slots
        .into_iter()
        .map(|slot| {
            let columns = slot.columns;
            let mut close_column = None;
            let (label, target, icon, active) = match slot.kind {
                TabKind::Gap => (String::new(), None, None, false),
                TabKind::Before { count, target } => (
                    format!("{count}← "),
                    Some(HeaderTarget::Overflow(entries[target].id)),
                    None,
                    false,
                ),
                TabKind::After { count, target } => (
                    format!(" →{count}"),
                    Some(HeaderTarget::Overflow(entries[target].id)),
                    None,
                    false,
                ),
                TabKind::Tab(index) => {
                    let item = &entries[index];
                    let mut width = columns.len();
                    if item.close && width >= 3 {
                        close_column = Some(width - 1);
                        width -= 2;
                    }
                    let icon = item.icon.filter(|_| width > ICON_COLUMNS);
                    let width = width - usize::from(icon.is_some()) * ICON_COLUMNS;
                    let marker_width = spacing.columns(MODIFIED);
                    let marker = item.modified && width > marker_width;
                    let mut label = spacing
                        .ellipsize(&item.label, width - usize::from(marker) * marker_width)
                        .into_owned();
                    if marker {
                        label.push_str(MODIFIED);
                    }
                    (
                        label,
                        Some(HeaderTarget::Buffer(item.id)),
                        icon,
                        item.active,
                    )
                }
            };
            let separator_after = target.is_none().then_some(previous).flatten();
            if let Some(HeaderTarget::Buffer(id)) = target {
                previous = Some(id);
            }
            Segment {
                origin: (columns.start * UNITS_PER_COLUMN) as isize,
                columns,
                label,
                hit: target.map(|target| (target, slot.hit)),
                icon,
                active,
                animated: None,
                separator_after,
                animated_origin: None,
                partial: false,
                close_column,
            }
        })
        .collect();
    edges::expose(&entries, bar.visible, columns, spacing, &mut segments);
    segments
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{FontId, NoopTextSystem};
    use std::sync::Arc;

    /// Build font measurements with fixed narrow-cell advances for header geometry.
    fn spacing() -> TextSpacing {
        TextSpacing::new(Arc::new(NoopTextSystem::new()), FontId(0), 16., 9.)
    }

    /// Overflow counters occupy symmetric edges and use arrows without ellipses.
    #[test]
    fn buffer_title_overflow_uses_symmetric_edges_without_ellipses() {
        let mut editor = EditorWindow::new(nanobug::document::Document::new(""));
        for index in 0..15 {
            let mut doc = nanobug::document::Document::new("");
            doc.path = Some(format!("buffer-{index:02}.rs").into());
            editor.retain_document(doc);
        }
        editor.select_buffer(editor.buffers()[7].id, 0.);
        let area = Rect {
            x: 6,
            y: 3,
            w: 96,
            h: 12,
        };
        let header = editor.header(area, &spacing(), 120);
        let left = header.buffers.first().unwrap();
        let right = header.buffers.last().unwrap();
        assert!(left.label.ends_with("← "), "{}", left.label);
        assert!(right.label.starts_with(" →"), "{}", right.label);
        let shift = BORDER_TITLE_SHIFT as f32 / UNITS_PER_COLUMN as f32;
        let inset = left.columns.start as f32 + shift - LABEL_HIT_PADDING as f32;
        let end = right.columns.end as f32 + shift + LABEL_HIT_PADDING as f32;
        assert_eq!(inset, area.w as f32 - end);
    }

    /// Model the named file at `id` with an icon and its `active` status.
    fn buffer(id: u64, name: &str, active: bool) -> Entry {
        Entry {
            label: name.to_owned(),
            id,
            icon: Some(EntryIcon::for_path(Path::new(name), false, false)),
            active,
            modified: false,
            close: false,
        }
    }

    /// Both clipped neighbors occupy spare width and resolve clicks to their actual buffers.
    #[test]
    fn clipped_neighbors_preserve_suffix_prefix_icons_and_click_targets() {
        let entries = [
            buffer(1, "left-buffer-name.rs", false),
            buffer(2, "active.rs", true),
            buffer(3, "right-buffer-name.rs", false),
        ];
        let viewport = Cell::new(Some(HeaderViewport {
            first: 2,
            last: 2,
            width: 36,
            active: 2,
            browse: None,
        }));
        let header = EditorHeader {
            title: Rect {
                x: 0,
                y: 0,
                w: 44,
                h: 1,
            },
            buffers: fit_buffers(entries.into_iter(), 4..40, &spacing(), &viewport),
        };
        let clipped: Vec<_> = header.buffers.iter().filter(|item| item.partial).collect();
        assert_eq!(clipped.len(), 2);
        let left = clipped[0];
        let right = clipped[1];
        assert!(left.origin < left.units().start as isize);
        assert_eq!(right.origin, right.units().start as isize);
        assert_eq!(left.label, "left-buffer-name.rs");
        assert_eq!(right.label, "right-buffer-name.rs");
        assert!(left.icon.is_some() && right.icon.is_some());
        assert_eq!(left.columns.start, header.buffers[0].columns.end);
        assert_eq!(
            right.columns.end,
            header.buffers.last().unwrap().columns.start
        );
        let metrics = Metrics {
            cw: 9.,
            lh: 22.,
            font_size: 16.,
            origin: point(px(0.), px(0.)),
        };
        for (item, id) in [(left, 1), (right, 3)] {
            for x in [
                item.columns.start as f32 + 0.05,
                item.columns.end as f32 - 0.05,
            ] {
                assert_eq!(
                    header.target_at_position(metrics.at(x - 0.5, 0.5), metrics),
                    Some(HeaderTarget::Buffer(id))
                );
            }
        }
        assert_eq!(header.buffers[0].label, "1← ");
        assert_eq!(header.buffers.last().unwrap().label, " →1");
        // Choosing a partially exposed title promotes it into the full navigation range.
        let mut entries = [
            buffer(1, "left-buffer-name.rs", false),
            buffer(2, "active.rs", false),
            buffer(3, "right-buffer-name.rs", true),
        ];
        entries[2].active = true;
        let promoted = fit_buffers(entries.into_iter(), 4..40, &spacing(), &viewport);
        assert!(promoted.iter().any(|item| !item.partial && item.active));
        assert_eq!(viewport.get().unwrap().last, 3);
    }

    /// Navigate mixed-width titles through both overflow targets and the actual bracket-key actions.
    #[test]
    fn buffer_header_navigation_reveals_one_hidden_title_at_a_time() {
        use nanobug::{document::Document, vim::Action};

        let spacing = spacing();
        let area = Rect {
            x: 0,
            y: 0,
            w: 68,
            h: 10,
        };
        let document = |index| {
            let mut doc = Document::new("");
            let name = if index < 4 {
                format!("long-buffer-{index:02}.rs")
            } else {
                format!("{index:02}.rs")
            };
            doc.path = Some(name.into());
            doc
        };
        let visible = |editor: &EditorWindow| {
            let header = editor.header(area, &spacing, area.w);
            let indices: Vec<_> = header
                .buffers
                .iter()
                .filter(|segment| !segment.partial)
                .filter_map(|segment| {
                    let (HeaderTarget::Buffer(id), _) = segment.hit.as_ref()? else {
                        return None;
                    };
                    editor.buffer_index(*id)
                })
                .collect();
            *indices.first().unwrap()..indices.last().unwrap() + 1
        };
        for pointer in [true, false] {
            let mut editor = EditorWindow::new(document(0));
            for index in 1..12 {
                editor.retain_document(document(index));
            }
            for forward in [true, false] {
                let mut previous = visible(&editor);
                loop {
                    let target = if forward {
                        if previous.end == editor.buffers().len() {
                            break;
                        }
                        previous.end
                    } else {
                        let Some(index) = previous.start.checked_sub(1) else {
                            break;
                        };
                        index
                    };
                    if pointer {
                        let id = editor.buffers()[target].id;
                        let header = editor.header(area, &spacing, area.w);
                        let column = (area.x..area.x + area.w)
                            .find(|&column| {
                                header.target_at(column, area.y) == Some(HeaderTarget::Overflow(id))
                            })
                            .expect("adjacent hidden buffer must have a clickable counter");
                        let Some(HeaderTarget::Overflow(id)) = header.target_at(column, area.y)
                        else {
                            unreachable!()
                        };
                        assert!(editor.select_buffer(id, 0.));
                    } else {
                        let edge = if forward {
                            previous.end - 1
                        } else {
                            previous.start
                        };
                        editor.select_buffer(editor.buffers()[edge].id, 0.);
                        assert_eq!(
                            visible(&editor),
                            previous,
                            "visible selection must not rearrange titles"
                        );
                        for key in [if forward { "]" } else { "[" }, "b"] {
                            let action = editor
                                .key(
                                    &gpui::Keystroke::parse(key).unwrap(),
                                    area,
                                    &spacing,
                                    Path::new("."),
                                    false,
                                )
                                .unwrap()
                                .edit
                                .action;
                            if let Action::BracketBuffer {
                                forward,
                                edge,
                                count,
                            } = action
                            {
                                assert!(editor.navigate_buffers(forward, edge, count));
                            }
                        }
                    }
                    assert_eq!(editor.active_index(), target);
                    let next = visible(&editor);
                    assert!(next.contains(&target));
                    if forward {
                        assert_eq!(
                            next.end,
                            previous.end + 1,
                            "one right action must reveal one title: {previous:?} -> {next:?}"
                        );
                    } else {
                        assert_eq!(
                            next.start + 1,
                            previous.start,
                            "one left action must reveal one title: {previous:?} -> {next:?}"
                        );
                    }
                    assert_eq!(
                        visible(&editor),
                        next,
                        "redrawing must retain the visible range"
                    );
                    previous = next;
                }
            }
        }
    }

    /// Reindexing buffers keeps the same visible identities, while resizing refits the strip.
    #[test]
    fn retained_buffer_header_handles_close_and_resize() {
        use nanobug::document::Document;

        let document = |index| {
            let mut doc = Document::new("");
            doc.path = Some(format!("buffer-{index:02}.rs").into());
            doc
        };
        let mut editor = EditorWindow::new(document(0));
        for index in 1..10 {
            editor.retain_document(document(index));
        }
        let last = editor.buffers().last().unwrap().id;
        editor.select_buffer(last, 0.);
        let spacing = spacing();
        let area = Rect {
            x: 0,
            y: 0,
            w: 62,
            h: 10,
        };
        let ids = |header: EditorHeader| {
            header
                .buffers
                .iter()
                .filter_map(|segment| {
                    if let Some((HeaderTarget::Buffer(id), _)) = segment.hit.as_ref() {
                        Some(*id)
                    } else {
                        None
                    }
                })
                .collect::<Vec<_>>()
        };
        let before = ids(editor.header(area, &spacing, area.w));
        assert!(before.len() > 1 && before.len() < editor.buffers().len());
        let first = editor.buffers()[0].id;
        assert!(editor.remove_buffer_tab(first, 0.));
        assert_eq!(ids(editor.header(area, &spacing, area.w)), before);
        assert!(editor.remove_buffer_tab(before[0], 0.));
        assert!(ids(editor.header(area, &spacing, area.w)).contains(&last));
        let wide = Rect { w: 250, ..area };
        assert_eq!(
            ids(editor.header(wide, &spacing, wide.w)).len(),
            editor.buffers().len()
        );
        let narrow = Rect { w: 16, ..area };
        assert_eq!(ids(editor.header(narrow, &spacing, narrow.w)), [last]);
        assert_eq!(ids(editor.header(narrow, &spacing, narrow.w)), [last]);
    }

    /// Manual browsing stays independent of selection and shares fractional paint/hit geometry.
    #[test]
    fn header_wheel_reverses_smoothly_and_stops_at_both_edges() {
        use nanobug::document::Document;
        let document = |index| {
            let mut doc = Document::new("line\n");
            doc.path = Some(format!("buffer-{index:02}.rs").into());
            doc
        };
        let mut editor = EditorWindow::new(document(0));
        for index in 1..16 {
            editor.retain_document(document(index));
        }
        let selected = editor.buffer().id;
        let spacing = spacing();
        let area = Rect {
            x: 0,
            y: 0,
            w: 93,
            h: 10,
        };
        let metrics = Metrics {
            cw: 9.,
            lh: 22.,
            font_size: 16.,
            origin: point(px(0.), px(0.)),
        };
        editor.header(area, &spacing, area.w);
        assert_eq!(editor.header_wheel_steps(0.5), 0);
        assert_eq!(editor.header_wheel_steps(0.5), 1);
        assert!(editor.scroll_header(1, area, &spacing, area.w, 1.));
        assert!(editor.header_scrolling());
        editor.advance_header_scroll(1.06);
        let header = editor.header(area, &spacing, area.w);
        assert!(
            header
                .buffers
                .iter()
                .any(|item| item.units().start % UNITS_PER_COLUMN != 0)
        );
        for item in &header.buffers {
            let Some((HeaderTarget::Buffer(id), _)) = item.hit else {
                continue;
            };
            let units = item.units();
            if units.len() < UNITS_PER_COLUMN {
                continue;
            }
            let x = (units.start + units.end) as f32 * 0.5 / UNITS_PER_COLUMN as f32 - 0.5;
            assert_eq!(
                header.target_at_position(metrics.at(x, 0.5), metrics),
                Some(HeaderTarget::Buffer(id))
            );
        }
        assert_eq!(editor.header_wheel_steps(0.5), 0);
        assert_eq!(editor.header_wheel_steps(-0.5), 0);
        assert_eq!(editor.header_wheel_steps(-0.5), -1);
        assert!(editor.scroll_header(-1, area, &spacing, area.w, 1.06));
        editor.advance_header_scroll(2.);
        assert!(!editor.header_scrolling());
        assert!(!editor.scroll_header(-1, area, &spacing, area.w, 2.));
        assert!(editor.scroll_header(100, area, &spacing, area.w, 2.));
        editor.advance_header_scroll(3.);
        assert!(!editor.scroll_header(1, area, &spacing, area.w, 3.));
        assert!(editor.scroll_header(-100, area, &spacing, area.w, 3.));
        editor.advance_header_scroll(4.);
        assert!(!editor.scroll_header(-1, area, &spacing, area.w, 4.));
        assert_eq!(editor.buffer().id, selected);
        assert_eq!(editor.buffer().scroll.y().target(), 0);
        assert_eq!(editor.buffer().scroll.x().target(), 0);
        assert!(editor.select_buffer(editor.buffers()[15].id, 4.));
        let header = editor.header(area, &spacing, area.w);
        assert!(header.buffers.iter().any(|item| item.active));
        assert!(editor.header_viewport.get().unwrap().browse.is_none());
    }

    /// Hidden counts use adjacent buffer IDs, and hit testing uses the measured display columns.
    #[test]
    fn header_hits_active_file_and_both_overflow_counters() {
        let spacing = spacing();
        let entries = [
            buffer(1, "very_long.rs", false),
            buffer(2, "wide.md", false),
            buffer(3, "active.rs", true),
            buffer(4, "next.rs", false),
        ];
        let header = EditorHeader {
            title: EditorWindow::grid_window(Rect {
                x: 5,
                y: 7,
                w: 24,
                h: 8,
            })
            .title(),
            buffers: fit_buffers(entries.into_iter(), 3..21, &spacing, &Cell::default()),
        };
        let labels: Vec<_> = header
            .buffers
            .iter()
            .map(|item| item.label.as_str())
            .collect();
        assert_eq!(labels, ["2← ", "active.…", " →1"]);
        assert_eq!(header.target_at(8, 7), Some(HeaderTarget::Overflow(2)));
        assert_eq!(header.target_at(10, 7), Some(HeaderTarget::Overflow(2)));
        assert_eq!(header.target_at(15, 7), Some(HeaderTarget::Buffer(3)));
        assert_eq!(header.target_at(22, 7), Some(HeaderTarget::Overflow(4)));
        assert_eq!(header.target_at(24, 7), Some(HeaderTarget::Overflow(4)));
        assert_eq!(header.target_at(15, 8), None);
    }

    /// Outer padding accepts clicks while the full centered separator slot stays inert.
    #[test]
    fn header_hits_padding_but_leaves_the_separator_inert() {
        let entries = [buffer(1, "a.rs", true), buffer(2, "b.rs", false)];
        let header = EditorHeader {
            title: Rect {
                x: 5,
                y: 7,
                w: 30,
                h: 1,
            },
            buffers: fit_buffers(entries.into_iter(), 3..27, &spacing(), &Cell::default()),
        };
        for x in [7, 8, 13] {
            assert_eq!(header.target_at(x, 7), Some(HeaderTarget::Buffer(1)));
        }
        for x in [16, 17, 22] {
            assert_eq!(header.target_at(x, 7), Some(HeaderTarget::Buffer(2)));
        }
        for x in [6, 14, 15, 23] {
            assert_eq!(header.target_at(x, 7), None);
        }
        let metrics = Metrics {
            cw: 9.,
            lh: 22.,
            font_size: 16.,
            origin: point(px(5.), px(7.)),
        };
        for segment in &header.buffers {
            for column in segment.columns.clone() {
                for fraction in [0.01, 0.49, 0.51, 0.99] {
                    let position = metrics.at(
                        (header.title.x + column) as f32 - 0.5 + fraction,
                        header.title.y as f32 + 0.5,
                    );
                    if segment.hit.is_some() {
                        assert_eq!(
                            header.target_at_position(position, metrics),
                            segment.hit.as_ref().map(|(target, _)| *target)
                        );
                    }
                }
            }
        }
    }

    /// Separator whitespace selects its adjacent tab while the pipe itself has no action.
    #[test]
    fn header_separator_whitespace_selects_adjacent_tabs() {
        let header = EditorHeader {
            title: Rect {
                x: 5,
                y: 7,
                w: 30,
                h: 1,
            },
            buffers: fit_buffers(
                [buffer(1, "a.rs", true), buffer(2, "b.rs", false)].into_iter(),
                3..27,
                &spacing(),
                &Cell::default(),
            ),
        };
        let metrics = Metrics {
            cw: 9.,
            lh: 22.,
            font_size: 16.,
            origin: point(px(5.), px(7.)),
        };
        let gap = header
            .buffers
            .iter()
            .find(|segment| segment.hit.is_none())
            .unwrap();
        let center = (gap.columns.start + gap.columns.end) as f32 * 0.5;
        for (offset, target) in [
            (-0.75, Some(HeaderTarget::Buffer(1))),
            (-0.25, Some(HeaderTarget::Buffer(1))),
            (0., None),
            (0.25, Some(HeaderTarget::Buffer(2))),
            (0.75, Some(HeaderTarget::Buffer(2))),
        ] {
            let position = metrics.at(
                header.title.x as f32 + center - 0.5 + offset,
                header.title.y as f32 + 0.5,
            );
            assert_eq!(
                header.target_at_position(position, metrics),
                target,
                "separator offset {offset}"
            );
        }
    }

    /// Preserve an active dirty file's icon and marker when its full Unicode basename is too wide.
    #[test]
    fn active_buffer_ellipsizes_without_cutting_a_grapheme() {
        let spacing = spacing();
        let mut entry = buffer(1, "long-file-名字.rs", true);
        entry.modified = true;
        let items = fit_buffers(std::iter::once(entry), 3..13, &spacing, &Cell::default());
        assert_eq!(items[0].label, "lon… [+]");
        assert!(items[0].icon.is_some());
        assert!(items[0].active);
    }

    #[test]
    fn file_status_colors_and_title_positions_survive_switching() {
        use crate::ui::theme::{DIFF_ADDED, DIFF_DELETED, DIFF_MODIFIED};
        use nanobug_plugin_sdk::panel::FileStatus;
        let spacing = spacing();
        let mut previous = None;
        for first_active in [true, false] {
            let entries = [
                buffer(1, "main.rs", first_active),
                buffer(2, "测试.rs", !first_active),
            ];
            let header = EditorHeader {
                title: EditorWindow::grid_window(Rect {
                    x: 0,
                    y: 0,
                    w: 120,
                    h: 9,
                })
                .title(),
                buffers: fit_buffers(entries.into_iter(), 3..117, &spacing, &Cell::default()),
            };
            let columns: Vec<_> = header
                .buffers
                .iter()
                .map(|item| item.columns.clone())
                .collect();
            if let Some(before) = previous.replace(columns.clone()) {
                assert_eq!(before, columns);
            }
            for (status, ink, dim) in [
                (None, None, false),
                (Some(FileStatus::Added), Some(DIFF_ADDED), false),
                (Some(FileStatus::Modified), Some(DIFF_MODIFIED), false),
                (Some(FileStatus::Deleted), Some(DIFF_DELETED), true),
            ] {
                let mut frame = Frame::viewport(120, 1, 0);
                header.paint(&mut frame, &spacing, None, |_| status);
                for (name, active) in [("main.rs", first_active), ("测试.rs", !first_active)] {
                    let color = ink.unwrap_or(if active { ACCENT } else { TEXT });
                    assert_eq!(frame.label_ink(name), Some((color, dim)));
                }
            }
        }
    }

    #[test]
    fn close_buttons_follow_buffer_identity_and_can_be_hidden() {
        use nanobug::document::Document;
        let mut editor = EditorWindow::new(Document::new(""));
        editor.retain_document(Document::new("second"));
        let area = Rect {
            x: 3,
            y: 2,
            w: 120,
            h: 8,
        };
        let spacing = spacing();
        let header = editor.header(area, &spacing, 130);
        let paint = |hover| {
            let mut frame = Frame::viewport(area.w, 1, 0);
            header.paint(&mut frame, &spacing, hover, |_| None);
            frame
        };
        let resting = paint(None);
        assert_eq!(spacing.columns("●"), spacing.columns("×"));
        assert_eq!(resting.label_ink("●"), Some((ACCENT, false)));
        assert_eq!(resting.label_ink("×"), Some((MUTED, false)));
        let mut previous = None;
        let mut count = 0;
        for item in &header.buffers {
            let Some((HeaderTarget::Buffer(id), _)) = item.hit else {
                continue;
            };
            count += 1;
            let hovered = paint(Some(id));
            assert_eq!(
                hovered.label_ink("●"),
                (!item.active).then_some((ACCENT, false))
            );
            if !item.active {
                assert_eq!(hovered.label_ink("×"), Some((0xe81123, false)));
            }
            assert!(hovered != resting);
            assert!(previous.as_ref() != Some(&hovered));
            previous = Some(hovered);
            let x = area.x + item.columns.end - 1;
            assert_eq!(header.target_at(x, area.y), Some(HeaderTarget::Close(id)));
            assert_eq!(
                header.target_at(x - 1, area.y),
                Some(HeaderTarget::Buffer(id))
            );
        }
        assert_eq!(count, 2);
        assert!(paint(None) == resting);
        editor.set_tab_close_buttons(false);
        let hidden = editor.header(area, &spacing, 130);
        let mut frame = Frame::viewport(area.w, 1, 0);
        hidden.paint(&mut frame, &spacing, None, |_| None);
        assert_eq!(frame.label_ink("●"), None);
        assert_eq!(frame.label_ink("×"), None);
        assert!(
            hidden
                .buffers
                .iter()
                .all(|item| item.close_column.is_none())
        );
        assert_eq!(
            hidden.buffers[0].columns.len() + 2,
            header.buffers[0].columns.len()
        );
        editor.set_tab_close_buttons(true);
        assert!(
            editor.header(area, &spacing, 130).buffers[0]
                .close_column
                .is_some()
        );
    }

    /// The file list uses the full visible part of its editor border.
    #[test]
    fn file_list_uses_the_full_visible_editor_border() {
        let mut doc = nanobug::document::Document::new("");
        doc.path = Some(Path::new("long-current-file.rs").into());
        let editor = EditorWindow::new(doc);
        let area = Rect {
            x: 16,
            y: 4,
            w: 44,
            h: 8,
        };
        let spacing = spacing();
        let header = editor.header(area, &spacing, 40);
        assert_eq!(header.buffers.len(), 1);
        assert_eq!(header.buffers[0].columns.end, 21);
        assert_eq!(
            header.target_at(36, 4),
            Some(HeaderTarget::Close(editor.buffer().id))
        );
        assert_eq!(
            header.target_at(37, 4),
            Some(HeaderTarget::Buffer(editor.buffer().id))
        );
        assert_eq!(header.target_at(38, 4), None);
        let collapsed = editor.header(Rect { h: 1, ..area }, &spacing, 40);
        assert!(collapsed.buffers.is_empty());
        assert_eq!(collapsed.target_at(36, 4), None);
    }
}
