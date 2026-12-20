//! Character layout, shortcuts, pointer gestures and animated selection for the workspace tab strip.

mod caption;
#[cfg(all(test, windows))]
mod caption_tests;
mod pages;
#[cfg(windows)]
mod windows;

use super::{Workspace, layout::OUTER_INSET_Y, projects::WorkspaceTabs, view::positioned};
use crate::ui::components::grid_tab_bar::{GridTabBar, TabAlign, TabGrowth, TabKind, TabOptions};
use crate::{
    grid::render::{Frame, LabelStyle, Metrics, Panel, Rect},
    ui::{
        text::{TextSpacing, UNITS_PER_COLUMN},
        theme::{MUTED, TEXT, style},
    },
};
use gpui::{
    App, AppContext, Bounds, Context, Entity, Keystroke, ParentElement, Pixels, Point, Styled,
    Window, div, point, px, rgb,
};
use nanobug::{
    animation::cursor::Spring,
    i18n::{self, Locale},
};
use std::{
    collections::hash_map::DefaultHasher,
    hash::{Hash, Hasher},
    ops::Range,
    time::Instant,
};

/// Two thirds of a narrow column on each side of project and page labels, in text units.
const TAB_PADDING: usize = 2 * UNITS_PER_COLUMN / 3;
const CHEVRON: usize = 2 * UNITS_PER_COLUMN;
/// Width of the pipe separator between two tabs.
const TAB_SEPARATOR: usize = 1;
/// Corner radius shared by the selected tab and its dialog backdrop, in logical pixels.
const TAB_CORNER_RADIUS: f32 = 5.;
/// Time for the selection's edges to settle, in seconds.
const TAB_SETTLE: f64 = 0.24;
/// Logical pixel tolerance for a click with no native window movement.
#[cfg(windows)]
const TAB_CLICK_TOLERANCE: f64 = 4.;

/// Click destinations in the shared row, with zero-based indices.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum CaptionTarget {
    /// A top-level project or start page.
    Project(usize),
    /// A page within the selected project.
    Page(usize),
}

/// A click candidate recorded before Windows processes a caption press.
#[cfg(windows)]
#[derive(Clone, Copy)]
pub(super) struct TabPress {
    /// Initial pointer position in window-local pixels.
    position: Point<Pixels>,
    /// Visible label under the press.
    target: CaptionTarget,
    /// Tab revision that the index refers to.
    revision: u64,
    /// Page count and selection when the press was captured.
    pages: (usize, usize),
    /// Input owner and geometry shown when the press began, independent of the tab index.
    shell: super::ui_updates::ShellStamp,
}

/// Keyboard actions that operate on tab order without focusing the strip.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ProjectShortcut {
    /// Select the tab at a relative offset.
    Select(isize),
    /// Move the active tab by a relative offset.
    Move(isize),
    /// Move the active tab to the first position.
    First,
    /// Move the active tab to the last position.
    Last,
}

impl ProjectShortcut {
    /// Match only the project chords in `key`, leaving other modifier combinations to the panes.
    pub(super) fn resolve(key: &Keystroke) -> Option<Self> {
        use nanobug::shortcuts::global::*;
        Some(match crate::ui::keys::chord(key).as_ref() {
            PREVIOUS | PREVIOUS_ALT => Self::Select(-1),
            NEXT | NEXT_ALT => Self::Select(1),
            MOVE_LEFT | MOVE_LEFT_ALT => Self::Move(-1),
            MOVE_RIGHT | MOVE_RIGHT_ALT => Self::Move(1),
            FIRST => Self::First,
            LAST => Self::Last,
            _ => return None,
        })
    }
}

impl Workspace {
    /// Project shortcuts still work from the launcher, even though it has no caption labels.
    pub(super) fn show_project_caption(&self) -> bool {
        !self.screen_fullscreen() && self.projects.active_project().is_some()
    }

    pub(super) fn caption_enabled(&self) -> bool {
        if self.file_history.window.is_some() {
            return self.can_switch_activity();
        }
        !self.modal_open()
            || (self.docked_plugins() || self.settings.is_some()) && self.can_switch_activity()
    }

    /// Full height of the controls, excluding the extra native drag area below them.
    pub(super) fn caption_height(&self) -> Pixels {
        px(self.metrics.lh + OUTER_INSET_Y)
    }

    /// Center the label row on the same axis as the menu and window icons.
    pub(super) fn tab_metrics(&self) -> Metrics {
        Metrics {
            origin: point(
                self.caption_menu_bounds().right(),
                (self.caption_height() - px(self.metrics.lh)) / 2.,
            ),
            ..self.metrics
        }
    }

    /// Exact start of the fitted caption text, including its fractional-column padding.
    pub(super) fn project_name_left(&self) -> Pixels {
        self.tab_metrics()
            .at(
                self.tabs.current_units.start as f32 / UNITS_PER_COLUMN as f32,
                0.,
            )
            .x
    }

    /// Capture the tab at window-local `position` before the native caption handles the press.
    #[cfg(windows)]
    pub(super) fn caption_tab_press(&self, position: Point<Pixels>) -> Option<TabPress> {
        if !self.caption_enabled() || !self.show_project_caption() {
            return None;
        }
        let target = self.tabs.tab_at(position, self.tab_metrics())?;
        let pages = self.tabpage_selection();
        if target == CaptionTarget::Project(self.projects.selected)
            || target == CaptionTarget::Page(pages.1)
        {
            return None;
        }
        Some(TabPress {
            shell: self.shell_stamp(),
            position,
            target,
            revision: self.projects.revision,
            pages,
        })
    }

    /// Switch a caption `press` released at `position` over the same tab in `window` through `cx`.
    #[cfg(windows)]
    pub(super) fn finish_caption_tab_click(
        &mut self,
        press: TabPress,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.shell_action_is_current(&press.shell)
            && press.revision == self.projects.revision
            && press.pages == self.tabpage_selection()
            && (position - press.position).magnitude() <= TAB_CLICK_TOLERANCE
            && self.tabs.tab_at(position, self.tab_metrics()) == Some(press.target)
        {
            self.activate_caption_target(press.target, window, cx);
        }
    }

    /// Activate a caption `target` in `window` through `cx` using its existing command path.
    pub(super) fn activate_caption_target(
        &mut self,
        target: CaptionTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.settings.is_some()
            && (target == CaptionTarget::Project(self.projects.selected)
                || target == CaptionTarget::Page(self.tabpage_selection().1)
                || !self.leave_settings(window, cx))
        {
            return;
        }
        match target {
            CaptionTarget::Project(index) => self.activate_project_tab(index, window, cx),
            CaptionTarget::Page(index) => self.select_editor_page(index, window, cx),
        }
    }

    /// Return the active project's ordered page count and selected index.
    fn tabpage_selection(&self) -> (usize, usize) {
        self.projects.active_project().map_or((0, 0), |project| {
            (project.page_count(), project.active_page())
        })
    }

    /// Activate the tab at `index` in `window` and refresh its layout through `cx`.
    pub(super) fn activate_project_tab(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.caption_enabled() && self.select_tab(index, window, cx) {
            self.sync(window, cx);
        }
    }

    /// Apply the already-routed `shortcut` in `window`, resetting help on tab switches.
    pub(super) fn project_shortcut(
        &mut self,
        shortcut: ProjectShortcut,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let current = self.projects.selected;
        let last = self.projects.len() - 1;
        let target = match shortcut {
            ProjectShortcut::Select(offset) => {
                let target = current.saturating_add_signed(offset).min(last);
                if target != current
                    && self.leave_settings(window, cx)
                    && self.select_tab(target, window, cx)
                {
                    self.sync(window, cx);
                }
                return;
            }
            ProjectShortcut::Move(offset) => current.saturating_add_signed(offset).min(last),
            ProjectShortcut::First => 0,
            ProjectShortcut::Last => last,
        };
        if target != current {
            self.projects.move_selected(target);
            self.refresh_tab_bar(cx);
            cx.notify();
        }
    }

    /// Refresh the strip from the current grid and open tabs in `cx`.
    pub(super) fn refresh_tab_bar(&mut self, cx: &mut Context<Self>) {
        let pages = self.tabpage_selection();
        let width = (self.layout.viewport_size.width
            - self.tab_metrics().origin.x
            - self.control_width() * 3.
            - px(OUTER_INSET_Y))
        .max(px(0.));
        let cols = (f32::from(width) / self.metrics.cw).floor() as usize;
        self.tabs.update(
            cols,
            width - px(cols as f32 * self.metrics.cw),
            &self.projects,
            pages,
            &self.spacing,
            cx,
        );
    }
}

/// Plain project labels and a right-aligned page-number layer with animated selection.
pub(super) struct TabBar {
    /// Width, project revision, page state, selected standalone buffer and locale at the last layout.
    layout: Option<(usize, u64, (usize, usize), Option<u64>, Locale)>,
    /// Destinations of visible project tabs and overflow arrows, in fixed-point text units.
    targets: Vec<(usize, Range<usize>)>,
    /// Page labels with adjacent padding and overflow targets, in fixed-point text units.
    page_targets: Vec<(usize, Range<usize>)>,
    /// Fractional-column remainder used to anchor page numbers to the right shell inset.
    page_offset: Pixels,
    /// Width available for project names, excluding page numbers.
    project_cols: usize,
    /// Current project's text start and right edge after the chevron, in text units.
    current_units: Range<usize>,
    /// Normal project-label text layer.
    labels: Entity<Panel>,
    /// Page numbers translated with their pointer targets to the right window edge.
    page_labels: Entity<Panel>,
    /// Dark page-number text revealed by the animated page selection block.
    page_covered: Entity<Panel>,
    /// Active page's padded slot in caption columns, absent when page numbers are hidden.
    page_target: Option<[f64; 2]>,
    /// Animated page-block edges in caption columns.
    page_edges: [Spring; 2],
    /// Monotonic timestamp of the last animation sample or retarget.
    sampled_at: Instant,
}

impl TabBar {
    fn current_width(&self, metrics: Metrics) -> Pixels {
        px(self.current_units.end as f32 * metrics.cw / UNITS_PER_COLUMN as f32)
    }

    /// Layout depends on measured glyph positions as well as the number of columns.
    pub(super) fn set_metrics(&mut self, metrics: Metrics, geometry_changed: bool, cx: &mut App) {
        if geometry_changed {
            self.layout = None;
        }
        for panel in [&self.labels, &self.page_labels, &self.page_covered] {
            panel.update(cx, |panel, cx| panel.set_appearance(metrics, cx));
        }
    }

    /// Create the retained strip at the workspace's `metrics` in `cx`.
    pub(super) fn new(metrics: Metrics, cx: &mut App) -> Self {
        Self {
            layout: None,
            targets: Vec::new(),
            page_targets: Vec::new(),
            page_offset: px(0.),
            project_cols: 0,
            current_units: 0..0,
            labels: cx.new(|_| Panel::new(metrics)),
            page_labels: cx.new(|_| Panel::new(metrics)),
            page_covered: cx.new(|_| Panel::new(metrics)),
            page_target: None,
            page_edges: [Spring::default(); 2],
            sampled_at: Instant::now(),
        }
    }

    /// Fit `projects` and `pages` into `cols`; `page_offset` absorbs the unused pixel remainder.
    /// Measure labels with `spacing`.
    /// Publish the normal and selected text panels through `cx`.
    fn update(
        &mut self,
        cols: usize,
        page_offset: Pixels,
        projects: &WorkspaceTabs,
        pages: (usize, usize),
        spacing: &TextSpacing,
        cx: &mut App,
    ) {
        self.page_offset = page_offset;
        let standalone_buffer = projects
            .active_project()
            .filter(|project| project.manager.is_none())
            .map(|project| project.editor.buffer().id);
        let key = (
            cols,
            projects.revision,
            pages,
            standalone_buffer,
            i18n::locale(),
        );
        if self.layout == Some(key) {
            return;
        }
        let names: Vec<_> = projects.names().collect();
        // Pin the current name next to the menu without mutating keyboard/MRU order.
        let indices: Vec<_> = std::iter::once(projects.selected)
            .chain((0..names.len()).filter(|&index| index != projects.selected))
            .collect();
        let widths: Vec<_> = indices
            .iter()
            .map(|&index| {
                spacing
                    .cells(&names[index])
                    .last()
                    .map_or(0, |cell| cell.end)
                    + if index == projects.selected {
                        CHEVRON
                    } else {
                        0
                    }
            })
            .collect();
        let mut labels = Frame::new(cols, 1);
        let mut page_labels = Frame::new(cols, 1);
        let mut page_covered = Frame::new(cols, 1);
        labels.center_label_ink();
        page_labels.center_label_ink();
        page_covered.center_label_ink();
        let page_layout = pages::draw(
            &mut page_labels,
            &mut page_covered,
            cols,
            pages.0,
            pages.1,
            spacing,
        );
        let page_target = page_layout.selection.map(|slot| {
            [
                slot.start as f64 / UNITS_PER_COLUMN as f64,
                slot.end as f64 / UNITS_PER_COLUMN as f64,
            ]
        });
        if self.layout.is_none() || self.page_target.is_none() {
            for (edge, goal) in self
                .page_edges
                .iter_mut()
                .zip(page_target.unwrap_or([0.; 2]))
            {
                edge.snap(goal);
            }
        }
        if self.page_target != page_target {
            self.page_target = page_target;
            self.sampled_at = Instant::now();
        }
        let cols = page_layout.project_cols;
        self.page_targets = page_layout.targets;
        self.project_cols = cols;
        let bar = project_tabs(&widths, cols, 0, 0);
        self.current_units = 0..0;
        self.targets.clear();
        let mut label = |slot: Range<usize>, text: &str, color| {
            let slot = slot.start..slot.end.min(cols * UNITS_PER_COLUMN);
            let Some(last) = spacing.fitting_cells(text, slot.len()).last() else {
                return 0;
            };
            // Fit the text and its chevron using the same fractional-column geometry.
            let text = &text[..last.byte + last.text.len()];
            let inset = slot.start % UNITS_PER_COLUMN;
            let cells = slot.start / UNITS_PER_COLUMN..slot.end.div_ceil(UNITS_PER_COLUMN);
            labels.inset_label(0, cells, inset, text, color, spacing, LabelStyle::Text);
            last.end
        };
        for slot in bar.slots {
            let cells = slot.columns.clone();
            if let Some(index) = slot.target() {
                self.targets.push((indices[index], slot.hit));
            }
            match slot.kind {
                TabKind::Gap => {
                    label(cells, "|", MUTED);
                }
                TabKind::Before { count, .. } => {
                    label(
                        cells.start..cells.end - UNITS_PER_COLUMN,
                        &format!("←{count}"),
                        MUTED,
                    );
                }
                TabKind::After { count, .. } => {
                    label(
                        cells.start + UNITS_PER_COLUMN..cells.end,
                        &format!("{count}→"),
                        MUTED,
                    );
                }
                TabKind::Tab(index) => {
                    let index = indices[index];
                    // Reserve a visible name cell even when the entire project slot is narrower than its padding.
                    let padding = TAB_PADDING.min(cells.len().saturating_sub(UNITS_PER_COLUMN) / 2);
                    let start = cells.start + padding;
                    let end = cells.end.saturating_sub(padding);
                    let arrow = if index == projects.selected {
                        CHEVRON.min(end.saturating_sub(start))
                    } else {
                        0
                    };
                    let units = label(start..end - arrow, &names[index], TEXT);
                    if index == projects.selected {
                        self.current_units = start..start + padding + units + arrow;
                    }
                }
            }
        }
        self.layout = Some(key);
        self.labels.update(cx, |panel, cx| panel.set(labels, cx));
        self.page_labels
            .update(cx, |panel, cx| panel.set(page_labels, cx));
        self.page_covered
            .update(cx, |panel, cx| panel.set(page_covered, cx));
    }

    /// Return the visible project or page hit by `position` in the caption row's `metrics`.
    #[cfg(windows)]
    fn tab_at(&self, position: Point<Pixels>, metrics: Metrics) -> Option<CaptionTarget> {
        self.click_targets(metrics)
            .find(|(_, bounds)| bounds.contains(&position))
            .map(|(index, _)| index)
    }

    /// Iterate visible project and page hit bounds using the caption row's `metrics`.
    pub(super) fn click_targets(
        &self,
        metrics: Metrics,
    ) -> impl Iterator<Item = (CaptionTarget, Bounds<Pixels>)> + '_ {
        self.targets
            .iter()
            .map(|(index, target)| (CaptionTarget::Project(*index), target))
            .chain(
                self.page_targets
                    .iter()
                    .map(|(index, target)| (CaptionTarget::Page(*index), target)),
            )
            .filter(|(_, target)| !target.is_empty())
            .map(move |(target, range)| {
                let column = |unit| unit as f32 / UNITS_PER_COLUMN as f32;
                let offset = point(
                    if matches!(target, CaptionTarget::Page(_)) {
                        self.page_offset
                    } else {
                        px(0.)
                    },
                    px(0.),
                );
                let bounds = Bounds::from_corners(
                    metrics.at(column(range.start), 0.) + offset,
                    metrics.at(column(range.end), 1.) + offset,
                );
                (target, bounds)
            })
    }

    /// Fingerprint retained panels, strip geometry and selection through `cx` for backdrop reuse.
    pub(super) fn backdrop_revision(&self, cx: &App) -> u64 {
        let mut hash = DefaultHasher::new();
        self.labels.read(cx).backdrop_revision().hash(&mut hash);
        self.page_labels
            .read(cx)
            .backdrop_revision()
            .hash(&mut hash);
        self.page_covered
            .read(cx)
            .backdrop_revision()
            .hash(&mut hash);
        f32::from(self.page_offset).to_bits().hash(&mut hash);
        self.layout.map(|layout| layout.0).hash(&mut hash);
        self.project_cols.hash(&mut hash);
        for edge in &self.page_edges {
            edge.value.to_bits().hash(&mut hash);
        }
        self.page_target.is_some().hash(&mut hash);
        for target in self.page_target.into_iter().flatten() {
            target.to_bits().hash(&mut hash);
        }
        style(cx).cursor().hash(&mut hash);
        hash.finish()
    }

    /// Only numbered pages have a selection block, shared by normal and backdrop painting.
    fn page_selection(&self, metrics: Metrics, bounds: Bounds<Pixels>) -> Option<Bounds<Pixels>> {
        self.page_target?;
        let cols = self.layout?.0 as f64;
        let left = self.page_edges[0]
            .value
            .clamp(self.project_cols as f64, cols);
        let right = self.page_edges[1].value.clamp(left, cols);
        let block = Bounds::from_corners(
            bounds.origin + point(px(left as f32 * metrics.cw), px(0.)),
            bounds.origin + point(px(right as f32 * metrics.cw), px(metrics.lh)),
        )
        .intersect(&bounds);
        (!block.is_empty()).then_some(block)
    }

    /// Stamp the retained labels and current selection at `metrics` into `raster`.
    /// `window` and `cx` supply the same glyphs and palette as normal painting; animation stays sampled.
    pub(super) fn stamp_backdrop(
        &self,
        metrics: Metrics,
        raster: &mut crate::ui::backdrop::BackdropRaster<'_>,
        window: &Window,
        cx: &App,
    ) {
        let header = Rect {
            x: 0,
            y: 0,
            w: self.layout.map_or(0, |layout| layout.0),
            h: 1,
        }
        .pixels(metrics);
        if header.is_empty() {
            return;
        }
        self.labels
            .read(cx)
            .stamp_backdrop(header, header, raster, window, cx);
        let page_bounds = Bounds::new(header.origin + point(self.page_offset, px(0.)), header.size);
        self.page_labels
            .read(cx)
            .stamp_backdrop(page_bounds, page_bounds, raster, window, cx);
        if let Some(block) = self.page_selection(metrics, page_bounds) {
            raster.rounded_fill(
                block,
                px(TAB_CORNER_RADIUS),
                page_bounds,
                (style(cx).cursor() << 8) | 0xff,
            );
            self.page_covered
                .read(cx)
                .stamp_backdrop(page_bounds, block, raster, window, cx);
        }
    }

    /// Draw the block and masked text at `metrics`, advancing animation in `window` through `cx`.
    pub(super) fn element(
        &mut self,
        metrics: Metrics,
        window: &Window,
        cx: &App,
    ) -> impl gpui::IntoElement {
        let cols = self.layout.map_or(0, |layout| layout.0);
        let now = Instant::now();
        let elapsed = now.duration_since(self.sampled_at).as_secs_f64();
        self.sampled_at = now;
        let mut animating = false;
        for (edge, goal) in self
            .page_edges
            .iter_mut()
            .zip(self.page_target.unwrap_or([0.; 2]))
        {
            edge.advance(goal, elapsed, TAB_SETTLE, 1.);
            if cx.reduce_motion()
                || ((edge.value - goal).abs() < 0.002 && edge.velocity.abs() < 0.02)
            {
                edge.snap(goal);
            } else {
                animating = true;
            }
        }
        if animating {
            window.request_animation_frame();
        }

        let header = Rect {
            x: 0,
            y: 0,
            w: cols,
            h: 1,
        }
        .pixels(metrics);
        let page_bounds = Bounds::new(header.origin + point(self.page_offset, px(0.)), header.size);
        div()
            .absolute()
            .left_0()
            .top_0()
            .w_full()
            .h(header.bottom())
            .child(self.labels.clone().cached(positioned(header)))
            .child(self.page_labels.clone().cached(positioned(page_bounds)))
            .children(self.page_selection(metrics, page_bounds).map(|block| {
                let masked = Bounds::new(page_bounds.origin - block.origin, page_bounds.size);
                div()
                    .absolute()
                    .left(block.origin.x)
                    .top(block.origin.y)
                    .w(block.size.width)
                    .h(block.size.height)
                    .rounded(px(TAB_CORNER_RADIUS))
                    .bg(rgb(style(cx).cursor()))
                    .overflow_hidden()
                    .child(self.page_covered.clone().cached(positioned(masked)))
            }))
    }
}

/// Fit measured `widths` in text units into `cols` whole columns, retaining `first` until `active` needs room.
fn project_tabs(widths: &[usize], cols: usize, first: usize, active: usize) -> GridTabBar {
    GridTabBar::fit_in_units(
        widths.len(),
        |i| widths[i] + 2 * TAB_PADDING,
        active,
        0..cols * UNITS_PER_COLUMN,
        TabOptions {
            gap: TAB_SEPARATOR * UNITS_PER_COLUMN,
            hit_padding: 0,
            minimum: UNITS_PER_COLUMN,
            growth: TabGrowth::Retain(first),
            align: TabAlign::Fill,
        },
        UNITS_PER_COLUMN,
    )
}

#[cfg(test)]
mod tests;
