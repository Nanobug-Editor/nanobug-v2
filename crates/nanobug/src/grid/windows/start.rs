//! Read-only start page with a launcher and a recent-project picker.

mod projects;
mod remove_project;

pub(in crate::grid) use projects::{ProjectLayout, ProjectPicker, ProjectPickerAction};
pub(in crate::grid) use remove_project::RemoveProject;

use crate::{
    grid::render::{CursorCell, Frame, Metrics, Rect},
    ui::{
        icons::Icon,
        text::{TextSpacing, UNITS_PER_COLUMN},
        theme::{GOLD, TEXT},
    },
};
use gpui::{Bounds, point, px, size};
use nanobug::i18n;

/// Width-to-height ratio of the wordmark and mascot in the SVG view box.
const LOGO_ASPECT: f32 = 5.;
/// Pixel-art wordmark and mascot on the workspace material.
const LOGO: Icon = Icon::new(
    include_bytes!(concat!(
        env!("NANOBUG_WORKSPACE_DIR"),
        "/assets/icons/start-logo.svg"
    )),
    LOGO_ASPECT,
);
/// Maximum width of the centered wordmark and mascot, in grid columns.
const LOGO_COLUMNS: usize = 75;
/// Maximum height of the artwork in start-page rows.
const LOGO_ROWS: usize = 8;
/// Blank row separating the artwork from the first command.
const MENU_GAP: usize = 1;
/// Menu width and line pitch, matching the reference's 600-pixel span at 100% scale.
const MENU_COLUMNS: usize = 60;
const ROW_HEIGHT: f32 = 20.;
const MENU_STEP: usize = 2;
/// Start of the caption column, after the icon and its gutter.
const CAPTION_COLUMN: usize = 3;

/// A launcher command and the three fields displayed on its row.
struct LauncherItem {
    /// Command invoked by the row, key or Enter.
    action: StartAction,
    /// Direct shortcut shown at the right edge.
    key: &'static str,
    /// Localized caption shown after the icon.
    caption: &'static str,
    /// Leftmost pictogram.
    icon: Icon,
}

/// Launcher rows in display order.
const ACTIONS: [LauncherItem; 4] = [
    LauncherItem {
        action: StartAction::Projects,
        key: "p",
        caption: "start.projects",
        icon: Icon::new(
            include_bytes!(concat!(
                env!("NANOBUG_WORKSPACE_DIR"),
                "/assets/icons/start/projects.svg"
            )),
            1.,
        ),
    },
    LauncherItem {
        action: StartAction::Open,
        key: "o",
        caption: "start.open",
        icon: Icon::new(
            include_bytes!(concat!(
                env!("NANOBUG_WORKSPACE_DIR"),
                "/assets/icons/start/open-project.svg"
            )),
            1.,
        ),
    },
    LauncherItem {
        action: StartAction::Config,
        key: "c",
        caption: "start.config",
        icon: Icon::new(
            include_bytes!(concat!(
                env!("NANOBUG_WORKSPACE_DIR"),
                "/assets/icons/start/config.svg"
            )),
            1.,
        ),
    },
    LauncherItem {
        action: StartAction::Quit,
        key: "q",
        caption: "start.quit",
        icon: Icon::new(
            include_bytes!(concat!(
                env!("NANOBUG_WORKSPACE_DIR"),
                "/assets/icons/start/quit.svg"
            )),
            1.,
        ),
    },
];

/// Command chosen from the start menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::grid) enum StartAction {
    /// Show projects that have been opened before.
    Projects,
    /// Browse for a project directory or file in the file picker.
    Open,
    /// Report the availability of global configuration.
    Config,
    /// Close this start page.
    Quit,
}

impl StartAction {
    /// Match a resolved ASCII `character`, treating uppercase bindings as case-sensitive.
    pub(in crate::grid) fn from_key(character: &str) -> Option<Self> {
        ACTIONS
            .iter()
            .find(|item| match item.key.as_bytes() {
                [b'a'..=b'z'] => item.key.eq_ignore_ascii_case(character),
                _ => item.key == character,
            })
            .map(|item| item.action)
    }
}

/// An item selected with the pointer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::grid) enum StartHit {
    /// Launcher command.
    Menu(StartAction),
    /// Row index within the filtered project list.
    Project(usize),
    /// Filter prompt in the project list.
    Filter,
}

/// The region of the start page that owns the shared cursor.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::grid) enum StartFocus {
    /// Block cursor covering the first glyph of the selected launcher caption.
    Menu,
    /// Half-width cursor at the first column of the selected project or empty list.
    Projects,
    /// Thin cursor at the end of the visible project filter.
    Filter,
    /// Directory preview with no cursor or text input.
    Preview,
}

/// Per-tab navigation and feedback for the start page.
#[derive(Default)]
pub(in crate::grid) struct StartPage {
    /// Index of the launcher row with the block selection.
    menu_selection: usize,
    /// Picker shown in place of the launcher, with its own query and selection.
    pub(in crate::grid) picker: Option<Box<ProjectPicker>>,
    /// A picker opened from a project returns directly to that project on dismissal.
    pub(in crate::grid) temporary_picker: bool,
    /// Last message from a launcher or project action.
    pub(in crate::grid) status: String,
}

/// Placement of the current start-page view.
#[derive(Clone, Copy)]
pub(in crate::grid) enum StartLayout {
    /// Centered logo and launcher.
    Menu {
        /// Complete frame in the workspace grid.
        area: Rect,
        /// Menu and status rows relative to the frame, centered below the wider logo.
        actions: Rect,
    },
    /// Full-height project list and directory preview.
    Projects(ProjectLayout),
}

impl StartPage {
    /// Use `grid`'s font and columns with the start page's shorter rows.
    pub(in crate::grid) fn content_metrics(grid: Metrics) -> Metrics {
        Metrics {
            lh: ROW_HEIGHT,
            ..grid
        }
    }

    /// Return the launcher command selected by the block caret.
    pub(in crate::grid) fn selected_action(&self) -> StartAction {
        ACTIONS[self.menu_selection].action
    }

    /// Move the launcher selection by `offset` within the displayed rows.
    pub(in crate::grid) fn move_menu(&mut self, offset: isize) {
        self.menu_selection = self
            .menu_selection
            .saturating_add_signed(offset)
            .min(ACTIONS.len() - 1);
    }

    /// Remember the launcher row activated by a shortcut or click.
    pub(in crate::grid) fn select_action(&mut self, action: StartAction) {
        self.menu_selection = ACTIONS
            .iter()
            .position(|item| item.action == action)
            .expect("launcher action has a row");
    }

    /// Identify the active cursor region for the launcher or picker input mode.
    pub(in crate::grid) fn cursor_focus(&self) -> StartFocus {
        match &self.picker {
            Some(picker) if picker.filter_focused() => StartFocus::Filter,
            Some(picker) if !picker.shows_list() => StartFocus::Preview,
            Some(_) => StartFocus::Projects,
            None => StartFocus::Menu,
        }
    }

    /// Return the target cell in `layout` and its width in columns, measured with `spacing`.
    /// `metrics` are the start page's grid metrics and give the target's window position.
    pub(in crate::grid) fn caret(
        &self,
        layout: StartLayout,
        metrics: Metrics,
        spacing: &TextSpacing,
    ) -> (CursorCell, f32) {
        let area = layout.area();
        let (column, row, fraction, width) = match layout {
            StartLayout::Menu { actions, .. } => {
                let caption = i18n::text(ACTIONS[self.menu_selection].caption);
                let width = spacing
                    .cells(caption)
                    .next()
                    .map_or(1., |cell| cell.end as f32 / UNITS_PER_COLUMN as f32);
                (
                    (actions.x + CAPTION_COLUMN) as f32,
                    actions.y + self.menu_selection * MENU_STEP,
                    0.,
                    width,
                )
            }
            StartLayout::Projects(layout) => {
                let picker = self
                    .picker
                    .as_ref()
                    .expect("project layout belongs to the picker");
                let (column, row) = picker.caret(layout, spacing);
                (column, row, picker.list_fraction(), 1.)
            }
        };
        (
            CursorCell {
                row,
                column,
                origin: metrics.at(area.x as f32 + column, (area.y + row) as f32 - fraction),
            },
            width,
        )
    }

    /// Fit the current view to `cols` by `rows` using the start page's cell `metrics`.
    pub(in crate::grid) fn layout(
        &self,
        cols: usize,
        rows: usize,
        metrics: Metrics,
    ) -> StartLayout {
        if let Some(picker) = &self.picker {
            return StartLayout::Projects(picker.layout(cols, rows));
        }
        let w = cols.min(LOGO_COLUMNS);
        let menu_width = w.min(MENU_COLUMNS);
        let menu_rows = ACTIONS.len() * MENU_STEP + 1;
        // Keep the commands visible first, then fit the artwork between the outer margins.
        let natural_rows = (w as f32 * metrics.cw / (LOGO_ASPECT * metrics.lh)).ceil() as usize;
        let logo_rows = natural_rows
            .min(LOGO_ROWS)
            .min(rows.saturating_sub(menu_rows + MENU_GAP + 2));
        let actions = Rect {
            x: (w - menu_width) / 2,
            y: logo_rows + MENU_GAP,
            w: menu_width,
            h: menu_rows,
        };
        let h = actions.y + actions.h;
        StartLayout::Menu {
            area: Rect {
                x: (cols - w) / 2,
                y: 1 + rows.saturating_sub(h + 2) / 2,
                w,
                h,
            },
            actions,
        }
    }

    /// Draw the page at `layout`, with `preview` for the selected project and optional history feedback.
    pub(in crate::grid) fn frame(
        &self,
        layout: StartLayout,
        history_error: Option<&str>,
        metrics: Metrics,
        spacing: &TextSpacing,
    ) -> Frame {
        match layout {
            StartLayout::Menu { area, actions } => self.menu_frame(area, actions, metrics, spacing),
            StartLayout::Projects(area) => {
                let picker = self
                    .picker
                    .as_ref()
                    .expect("project layout belongs to the picker");
                picker.frame(area, &self.status, history_error, spacing)
            }
        }
    }

    /// Draw the logo in `area` and the local `actions` with the page's `metrics` and text `spacing`.
    fn menu_frame(
        &self,
        area: Rect,
        actions: Rect,
        metrics: Metrics,
        spacing: &TextSpacing,
    ) -> Frame {
        let mut frame = Frame::new(area.w, area.h);
        let logo_rows = actions.y - MENU_GAP;
        if logo_rows > 0 {
            frame.image(
                0,
                0,
                LOGO,
                Bounds::new(
                    point(px(0.), px(-metrics.lh / 2.)),
                    size(
                        px(area.w as f32 * metrics.cw),
                        px(logo_rows as f32 * metrics.lh),
                    ),
                ),
            );
        }
        let right = actions.x + actions.w;
        for (index, item) in ACTIONS.iter().enumerate() {
            let row = actions.y + index * MENU_STEP;
            frame.icon(actions.x, row, item.icon.clone());
            let caption = format!(
                "{:width$}{}",
                "",
                i18n::text(item.caption),
                width = actions.x + CAPTION_COLUMN
            );
            frame.viewport_line(
                row,
                spacing.cells(&caption),
                0..right.saturating_sub(2),
                0,
                |_| (TEXT, 0, false),
            );
            frame.right_label(row, right, item.key, GOLD, spacing);
        }
        frame.label(area.h - 1, actions.x..right, &self.status, GOLD, spacing);
        frame
    }
}

impl StartLayout {
    /// Return the menu or bordered pane bounds in start-page cells.
    pub(in crate::grid) fn area(self) -> Rect {
        match self {
            Self::Menu { area, .. } => area,
            Self::Projects(layout) => layout.area,
        }
    }

    /// Return the painted bounds including any row below the picker panes.
    pub(in crate::grid) fn frame_area(self) -> Rect {
        match self {
            Self::Menu { area, .. } => area,
            Self::Projects(layout) => layout.frame_area(),
        }
    }

    /// Identify the visible item pressed at `(x, y)` in `page`'s current view.
    pub(in crate::grid) fn hit(
        self,
        page: &StartPage,
        x: usize,
        visual_y: f32,
    ) -> Option<StartHit> {
        let area = self.area();
        let y = visual_y.floor() as usize;
        if !area.contains(x, y) {
            return None;
        }
        match self {
            Self::Projects(layout) if layout.over_filter(x, y) => Some(StartHit::Filter),
            Self::Projects(layout) => page
                .picker
                .as_ref()?
                .hit(layout, x, visual_y)
                .map(StartHit::Project),
            Self::Menu { actions, .. } => {
                if !actions.contains(x - area.x, y - area.y) {
                    return None;
                }
                let item = y - area.y - actions.y;
                if !item.is_multiple_of(MENU_STEP) {
                    return None;
                }
                ACTIONS
                    .get(item / MENU_STEP)
                    .map(|row| StartHit::Menu(row.action))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::keys::normal_character;
    use gpui::{FontId, Keystroke, NoopTextSystem};
    use std::sync::Arc;

    /// Clickable rows and ASCII shortcuts follow the same launcher order.
    #[test]
    fn menu_rows_follow_their_displayed_shortcuts() {
        let mut page = StartPage::default();
        let metrics = Metrics {
            cw: 10.,
            lh: ROW_HEIGHT,
            font_size: 16.,
            origin: point(px(0.), px(0.)),
        };
        let spacing = TextSpacing::new(Arc::new(NoopTextSystem::new()), FontId(0), 16., 10.);
        assert_eq!(page.selected_action(), StartAction::Projects);
        assert_eq!(StartAction::from_key("f"), None);
        assert_eq!(StartAction::from_key("n"), None);
        assert_eq!(StartAction::from_key("q"), Some(StartAction::Quit));
        for (binding, text, expected) in [
            ("q", "Q", Some(StartAction::Quit)),
            ("shift-q", "q", Some(StartAction::Quit)),
            ("x", "X", None),
            ("shift-x", "x", None),
        ] {
            let mut key = Keystroke::parse(binding).unwrap();
            key.key_char = Some(text.into());
            assert_eq!(
                normal_character(&key)
                    .as_deref()
                    .and_then(StartAction::from_key),
                expected
            );
        }
        let caption = match i18n::locale() {
            i18n::Locale::English => "Open a project / file",
            i18n::Locale::SimplifiedChinese => "打开项目 / 文件",
        };
        assert_eq!(ACTIONS[0].action, StartAction::Projects);
        assert_eq!(i18n::text(ACTIONS[1].caption), caption);
        for item in &ACTIONS {
            assert_eq!(StartAction::from_key(item.key), Some(item.action));
            assert_eq!(
                StartAction::from_key(&item.key.to_ascii_uppercase()),
                Some(item.action)
            );
        }
        // Exercise the full-size logo and both width- and height-constrained launchers.
        for (cols, rows) in [(160, 48), (90, 24), (120, 18), (48, 20)] {
            let layout = page.layout(cols, rows, metrics);
            let area = layout.area();
            let frame = page.frame(layout, None, metrics, &spacing);
            assert!(area.x + area.w <= cols && area.y + area.h <= rows);
            for item in &ACTIONS {
                page.select_action(item.action);
                let (caret, _) = page.caret(layout, metrics, &spacing);
                let (x, y) = metrics.cell(caret.origin);
                let text = frame.row_text(caret.row);
                assert!(text[x - area.x..].starts_with(&i18n::text(item.caption)));
                assert_eq!(
                    layout.hit(&page, x, y as f32),
                    Some(StartHit::Menu(item.action))
                );
                if cols > MENU_COLUMNS {
                    assert_eq!(layout.hit(&page, area.x, y as f32), None);
                }
            }
        }
    }
}
