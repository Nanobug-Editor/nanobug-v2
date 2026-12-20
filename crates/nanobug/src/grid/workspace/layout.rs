//! Pane focus, cell rectangles, popup placement and close button geometry.

use super::{Workspace, editor_splits::SplitAxis};
pub(super) use crate::grid::render::pane_border_offsets;
use crate::grid::render::{
    Metrics, PANE_BOTTOM_INSET_ROWS, PANE_COLUMN_GAP, Rect, solid_stroke_width, stacked_path_insets,
};
use crate::ui::components::grid_dialog::GridDialog;
use gpui::{Bounds, Context, Pixels, Point, Window, point, px};
use std::ops::Range;

/// Extra pointer tolerance around the corner controls, in logical pixels.
const CORNER_HOVER_SLOP: f32 = 3.;
/// Fixed logical-pixel thickness of every pane's mouse resize target.
const DIVIDER_HIT_SIZE: f32 = 6.;
/// Outer inset for the footer and the horizontal edges of the workspace chrome.
pub(super) const OUTER_INSET_Y: f32 = 5.;
/// Minimum horizontal inset of the pane grid before sharing unused fractional columns.
pub(super) const PANE_INSET_X: f32 = 14.;
/// Maximum caption drag area below the project tabs, in logical pixels.
#[cfg(windows)]
const CAPTION_EXTRA_Y: f32 = 4.;
/// Minimum visible gap on each side of the pane grid, in grid rows.
const MIN_PANE_OUTER_GAP_ROWS: f32 = 0.25;
/// The workspace's shared status and command row.
pub(super) const FOOTER_ROWS: usize = 1;
/// Space above and below the status badge fills within the row, in logical pixels.
pub(super) const FOOTER_BADGE_INSET_Y: f32 = 1.5;
/// Horizontal padding inside each status badge, in columns.
pub(super) const FOOTER_CHIP_PAD: usize = 1;
/// Space between status groups, in columns.
pub(super) const FOOTER_LABEL_GAP: usize = 2;
/// Encoding displayed for the active document.
pub(super) const FOOTER_ENCODING: &str = "UTF-8";
/// Decimal columns reserved before the percent sign.
pub(super) const FOOTER_PROGRESS_DIGITS: usize = 3;
/// Decimal columns reserved for the line number.
pub(super) const FOOTER_LINE_DIGITS: usize = 4;
/// Decimal columns reserved for the column number.
pub(super) const FOOTER_COLUMN_DIGITS: usize = 3;
/// Margin on each side of the position label, including the chevron at the left.
const FOOTER_POSITION_PADDING: usize = 2;

/// Pane that owns input when shortcut help is closed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
pub(super) enum Focus {
    /// Arrow/Enter filesystem navigation.
    Manager,
    /// The active buffer's native Vim state machine.
    Editor,
}

impl Focus {
    /// Return the other pane in the two-pane workspace.
    pub(super) fn other(self) -> Self {
        match self {
            Self::Manager => Self::Editor,
            Self::Editor => Self::Manager,
        }
    }
}

/// Split `available` cells between Explorer and the editor, clamping `manager` to their minima.
fn split_sizes(available: usize, manager: usize, minimum: (usize, usize)) -> (usize, usize) {
    let first = manager.clamp(
        minimum.0,
        available.saturating_sub(minimum.1).max(minimum.0),
    );
    (first, available - first)
}

/// Position Explorer and the editor inside `area`. `stacked` chooses the split axis,
/// `editor_first` chooses the order, and the preferred sizes apply to Explorer on each axis.
pub(super) fn split_panes(
    area: Rect,
    stacked: bool,
    editor_first: bool,
    sidebar: usize,
    manager_height: Option<usize>,
) -> (Rect, Rect) {
    let (manager, editor) = if stacked {
        let available = area.h;
        let minimum = (available / 2).min(4);
        let (manager, editor) = split_sizes(
            available,
            manager_height.unwrap_or(available / 2),
            (minimum, minimum),
        );
        (Rect { h: manager, ..area }, Rect { h: editor, ..area })
    } else {
        let (manager, editor) = split_sizes(area.w - PANE_COLUMN_GAP, sidebar, (16, 29));
        (Rect { w: manager, ..area }, Rect { w: editor, ..area })
    };
    let (first, mut second) = if editor_first {
        (editor, manager)
    } else {
        (manager, editor)
    };
    if stacked {
        second.y += first.h;
    } else {
        second.x += first.w + PANE_COLUMN_GAP;
    }
    if editor_first {
        (second, first)
    } else {
        (first, second)
    }
}

/// One selectable window inside the editor shell.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum ShellWindow {
    /// The file manager or editor pane.
    Pane(Focus),
    /// The three-column file picker.
    FilePicker,
    /// The shortcut help popup.
    ShortcutHelp,
}

impl ShellWindow {
    /// Check the sole selected window, prioritizing open help over the remembered `pane`.
    pub(super) fn is_selected(self, pane: Focus, help_open: bool) -> bool {
        let selected = if help_open {
            Self::ShortcutHelp
        } else {
            Self::Pane(pane)
        };
        self == selected
    }
}

/// Derived workspace layout, including the vertical alignment of the panes and footer.
#[derive(Clone, Copy, Default, PartialEq)]
pub(super) struct Layout {
    /// Full native client size, before pane margins and whole-cell rounding.
    pub(super) viewport_size: gpui::Size<Pixels>,
    /// Total grid columns.
    pub(super) cols: usize,
    /// Total grid rows.
    pub(super) rows: usize,
    /// Whole columns that fit the native client area, before the pane minimum.
    pub(super) visible_cols: usize,
    /// Whole rows that fit below the native client area's grid origin.
    pub(super) visible_rows: usize,
    /// Window-local x coordinate of the horizontally centered whole-column pane grid.
    grid_origin_x: Pixels,
    /// Window-local y coordinate of grid row zero, with the panes centered below it.
    grid_origin_y: Pixels,
    /// Pixel width available between the five-pixel shell insets.
    pub(super) chrome_width: Pixels,
    /// Whole columns available to the independently positioned footer and caption.
    pub(super) footer_cols: usize,
    /// Window-local y coordinate of the footer text row.
    footer_top: Pixels,
    /// Manager viewport, excluding global chrome.
    pub(super) tree: Rect,
    /// Editing viewport, excluding global chrome.
    pub(super) editor: Rect,
    /// Complete-display presentation has no reserved tab or footer rows.
    pub(super) screen_fullscreen: bool,
    /// Fullscreen command/search entry temporarily reserves the bottom row.
    fullscreen_footer: bool,
}

impl Layout {
    /// Full pane allocation between the workspace header and footer.
    pub(super) fn pane_area(self) -> Rect {
        if self.screen_fullscreen {
            return Rect {
                x: 0,
                y: 0,
                w: self.cols,
                h: self.rows.saturating_sub(usize::from(self.fullscreen_footer)),
            };
        }
        Rect {
            x: 0,
            y: 1,
            w: self.cols,
            h: self.rows.saturating_sub(1 + FOOTER_ROWS),
        }
    }

    /// Clip a rectangle to whole cells within the native viewport.
    pub(super) fn visible_region(self, area: Rect) -> Rect {
        Rect {
            w: area.w.min(self.visible_cols.saturating_sub(area.x)),
            h: area.h.min(self.visible_rows.saturating_sub(area.y)),
            ..area
        }
    }
}

/// Nonoverlapping text slots in the footer, shared with command caret measurement.
pub(super) struct FooterSlots {
    /// Mode and file path, operation feedback, or command input.
    pub(super) left: Range<usize>,
    /// Encoding label, inset within its badge.
    pub(super) details: Range<usize>,
    /// Column occupied by the leading tip of the details badge.
    pub(super) details_tip: usize,
    /// Progress and line:column label, inset within their shared badge.
    pub(super) position: Range<usize>,
    /// Column occupied by the position tip on top of the details badge.
    pub(super) position_tip: usize,
}

/// Distance from the first pane row's start to the top of its centered title icon.
fn pane_title_inset(line_height: f32, font_size: f32) -> f32 {
    (line_height - font_size.min(line_height)) * 0.5
}

/// Fit whole columns of `cell_width` into `width` and share the remainder around `inset`.
fn horizontal_geometry(width: Pixels, cell_width: f32, inset: f32) -> (usize, Pixels) {
    let columns = ((f32::from(width) - 2. * inset).max(0.) / cell_width).floor() as usize;
    (columns, (width - px(columns as f32 * cell_width)) / 2.)
}

/// Keep the controls, native hit areas and pane layout on the same caption boundary.
fn caption_row_height(metrics: Metrics) -> f32 {
    // Half a grid column above and below the text row.
    metrics.lh + metrics.cw
}

/// Reserve both outer gaps, then fit whole pane rows of `line_height` and share the remaining `height`.
/// `font_size` determines the title height and bottom stroke width.
/// Return the total row count and the window-local origins of the grid and footer.
fn vertical_geometry(height: Pixels, metrics: Metrics) -> (usize, Pixels, Pixels) {
    let line_height = metrics.lh;
    let font_size = metrics.font_size;
    let tab_bottom = caption_row_height(metrics);
    let footer_top = f32::from(height) - OUTER_INSET_Y - line_height + FOOTER_BADGE_INSET_Y;
    let badge_top = footer_top + FOOTER_BADGE_INSET_Y;
    let title_inset = pane_title_inset(line_height, font_size);
    let bottom_inset = line_height * (1. - PANE_BOTTOM_INSET_ROWS)
        - f32::from(solid_stroke_width(font_size)) * 0.5;
    let min_gap = line_height * MIN_PANE_OUTER_GAP_ROWS;
    let available = badge_top - tab_bottom + title_inset + bottom_inset - 2. * min_gap;
    // Reserve room for the picker contents even during transient, undersized viewports.
    let pane_rows = ((available / line_height).floor() as usize).max(6);
    let gap = min_gap + (available - pane_rows as f32 * line_height).max(0.) * 0.5;
    let grid_origin_y = tab_bottom + gap - title_inset - line_height;
    (
        1 + pane_rows + FOOTER_ROWS,
        px(grid_origin_y),
        px(footer_top),
    )
}

/// Convert `axis` and logical `seam` to the same six-pixel target for dragging and cursors.
/// `metrics` centers vertical targets between the painted borders; horizontal targets
/// start immediately below the upper pane's bottom stroke.
pub(super) fn divider_bounds(axis: SplitAxis, seam: Rect, metrics: Metrics) -> Bounds<Pixels> {
    let bounds = seam.pixels(metrics);
    match axis {
        SplitAxis::Columns => {
            let center = bounds.center().x;
            let half = px(DIVIDER_HIT_SIZE * 0.5);
            Bounds::from_corners(
                point(center - half, bounds.top()),
                point(center + half, bounds.bottom()),
            )
        }
        SplitAxis::Rows => {
            let (_, bottom) = stacked_path_insets(metrics);
            let top = bounds.top() - bottom + solid_stroke_width(metrics.font_size) * 0.5;
            Bounds::from_corners(
                point(bounds.left(), top),
                point(bounds.right(), top + px(DIVIDER_HIT_SIZE)),
            )
        }
    }
}

impl Workspace {
    /// Both pointer capture and cursor placement use the same settings gap.
    pub(super) fn settings_divider(&self) -> Option<(usize, Bounds<Pixels>)> {
        let seam = self.settings.as_ref()?.divider(self.settings_area())?;
        Some((seam.x, divider_bounds(SplitAxis::Columns, seam, self.metrics)))
    }

    /// Return the Explorer/editor seam only while both panes accept pointer resizing.
    pub(super) fn explorer_divider(&self) -> Option<(SplitAxis, Rect)> {
        let project = self.projects.active_project()?;
        if self.modal_open()
            || self.fullscreen_editor().is_some()
            || project.manager.is_none()
            || project.hidden_pane.is_some()
        {
            return None;
        }
        let first = if project.editor_first {
            self.layout.editor
        } else {
            self.layout.tree
        };
        if first.w == 0 || first.h == 0 {
            return None;
        }
        Some(if project.stacked {
            (
                SplitAxis::Rows,
                Rect {
                    y: first.y + first.h,
                    h: 1,
                    ..first
                },
            )
        } else {
            (
                SplitAxis::Columns,
                Rect {
                    x: first.x + first.w,
                    w: 1,
                    ..first
                },
            )
        })
    }

    /// The currently visible docked windows used to find shared exterior edges.
    pub(super) fn workspace_pane_areas(&self) -> Vec<Rect> {
        std::iter::once(self.layout.tree)
            .chain(self.editor_rects().into_iter().map(|(_, area)| area))
            .collect()
    }

    /// Full height of the controls, excluding the extra native drag area below them.
    pub(super) fn caption_height(&self) -> Pixels {
        px(caption_row_height(self.metrics))
    }

    /// Bottom edge of the Windows caption strip, stopping at the first visible pane title.
    #[cfg(windows)]
    pub(super) fn native_caption_height(&self) -> Pixels {
        if self.screen_fullscreen() {
            return px(0.);
        }
        let tab_bottom = self.caption_height();
        let limit = tab_bottom + px(CAPTION_EXTRA_Y);
        if self.projects.active_project().is_none() {
            return limit;
        }
        let title_top = self.metrics.at(0., 1.).y
            + px(pane_title_inset(self.metrics.lh, self.metrics.font_size));
        title_top.max(tab_bottom).min(limit)
    }

    /// Apply `window`'s logical geometry and retarget its displayed panes through `cx` together.
    pub(super) fn update_layout(&mut self, window: &Window, cx: &mut Context<Self>) {
        self.sync_fullscreen(window);
        let previous_x = self.metrics.origin.x;
        self.layout = self.derive_layout(window);
        let area = self.visible_editor_region();
        if self.fullscreen_editor().is_none()
            && let Some(project) = self.projects.active_project_mut()
        {
            project.remember_terminal_rows(area);
        }
        self.metrics.origin = point(self.layout.grid_origin_x, self.layout.grid_origin_y);
        if self.metrics.origin.x != previous_x {
            self.refresh_grid_appearance(window, cx, false);
        }
        // Explorer input may repaint directly, so it must not retain a hidden pane's old bounds.
        self.sync_pane_motion(cx);
    }

    /// Resolve `window` dimensions and the active project's split to the pane rectangles.
    pub(super) fn derive_layout(&self, window: &Window) -> Layout {
        let size = window.viewport_size();
        // Only the pane grid moves. Caption and status row keep the full client width.
        let rail = px(self.activity_width());
        let (visible_cols, inset) =
            horizontal_geometry(size.width - rail, self.metrics.cw, PANE_INSET_X);
        let grid_origin_x = super::activity::pane_origin(rail, inset);
        let (footer_cols, _) = horizontal_geometry(size.width, self.metrics.cw, OUTER_INSET_Y);
        let (mut rows, mut grid_origin_y, footer_top) =
            vertical_geometry(size.height, self.metrics);
        if self.screen_fullscreen() {
            rows = ((f32::from(size.height) - 2. * OUTER_INSET_Y).max(0.) / self.metrics.lh)
                .floor() as usize;
            grid_origin_y = (size.height - px(rows as f32 * self.metrics.lh)) / 2.;
        }
        let visible_rows =
            (f32::from(size.height - grid_origin_y) / self.metrics.lh).floor() as usize;
        let cols = visible_cols.max(60);
        let mut layout = Layout {
            viewport_size: size,
            cols,
            rows,
            visible_cols,
            visible_rows,
            grid_origin_x,
            grid_origin_y,
            chrome_width: (size.width - px(2. * OUTER_INSET_Y)).max(px(0.)),
            footer_cols,
            footer_top,
            screen_fullscreen: self.screen_fullscreen(),
            fullscreen_footer: self.screen_fullscreen() && self.show_workspace_footer(),
            ..Layout::default()
        };
        if let Some(project) = self.projects.active_project() {
            (layout.tree, layout.editor) =
                project.pane_regions_for_tabpage(project.active_page(), layout);
        }
        if self.fullscreen_editor().is_some() {
            layout.editor = layout.pane_area();
            layout.tree = Rect { w: 0, h: 0, ..layout.editor };
        }
        layout
    }

    /// Reserve fixed-width status badges and their tips, leaving the left side for input.
    pub(super) fn footer_slots(&self) -> FooterSlots {
        // Reserve one column each for the percent sign, separating space, and colon.
        let position_width = FOOTER_PROGRESS_DIGITS + FOOTER_LINE_DIGITS + FOOTER_COLUMN_DIGITS + 3;
        let position_end = self
            .layout
            .footer_cols
            .saturating_sub(FOOTER_POSITION_PADDING);
        let position_start = position_end.saturating_sub(position_width);
        let position_tip = position_start.saturating_sub(FOOTER_POSITION_PADDING);
        let details_end = position_tip.saturating_sub(FOOTER_CHIP_PAD);
        let details_start = details_end.saturating_sub(FOOTER_ENCODING.len());
        let details_tip = details_start.saturating_sub(FOOTER_CHIP_PAD + 1);
        let left_end = details_tip
            .saturating_sub(FOOTER_LABEL_GAP)
            .max(FOOTER_CHIP_PAD);
        FooterSlots {
            left: FOOTER_CHIP_PAD..left_end,
            details: details_start..details_end,
            details_tip,
            position: position_start..position_end,
            position_tip,
        }
    }

    /// Locate the open popup within the current workspace grid.
    pub(super) fn help_layout(&self) -> Rect {
        self.help.layout(self.layout.cols, self.layout.rows)
    }

    /// Place a `width` by `height` dialog above the lower-right status line.
    pub(super) fn corner_dialog(&self, width: usize, height: usize) -> Rect {
        GridDialog::new(Rect {
            w: self.layout.cols.saturating_sub(1),
            h: self.layout.rows.saturating_sub(FOOTER_ROWS + 1),
            ..Rect::default()
        })
        .bottom_right(width, height)
    }

    /// Center the footer between the narrow shell insets, independently of the pane grid.
    pub(super) fn footer_bounds(&self) -> Bounds<Pixels> {
        let mut bounds = Rect {
            x: 0,
            y: 0,
            w: self.layout.footer_cols,
            h: FOOTER_ROWS,
        }
        .pixels(self.metrics);
        bounds.origin = point(
            px(OUTER_INSET_Y) + (self.layout.chrome_width - bounds.size.width) / 2.,
            self.layout.footer_top,
        );
        bounds
    }

    /// Convert a footer-local `column` into the workspace coordinates used by carets and IME.
    pub(super) fn footer_caret_position(&self, column: f32) -> (f32, f32) {
        let origin = self.footer_bounds().origin - self.metrics.origin;
        (
            column + f32::from(origin.x) / self.metrics.cw,
            f32::from(origin.y) / self.metrics.lh,
        )
    }
}

/// Test `position` near `area`'s controls, adding the help target when `include_help` is true.
/// `metrics` converts the grid slots to window-local pixels.
pub(super) fn near_corner_controls(
    area: Rect,
    include_help: bool,
    metrics: Metrics,
    position: Point<Pixels>,
) -> bool {
    area.corner_controls(include_help).is_some_and(|controls| {
        let bounds = controls.area().pixels(metrics);
        let slop = point(px(CORNER_HOVER_SLOP), px(CORNER_HOVER_SLOP));
        Bounds::from_corners(bounds.origin - slop, bounds.bottom_right() + slop).contains(&position)
    })
}

#[cfg(test)]
mod tests;
