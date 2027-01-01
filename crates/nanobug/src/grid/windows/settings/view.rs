//! Fit and draw the settings frame, independent smooth viewports, and value editors.

use crate::ui::components::grid_view::GridView;

use super::*;
use crate::grid::render::PANE_COLUMN_GAP;
use crate::ui::components::grid_window::GridWindow;
use crate::{
    grid::render::{Frame, GridLayer, LabelStyle, Metrics, OutlineStyle, Rect},
    ui::{
        text::TextSpacing,
        theme::{
            self, ACCENT, ACTIVE_FILE, CURRENT, ERROR_TEXT, GOLD, MUTED, SELECTION, TEXT,
            ThemeComponent,
        },
    },
};
use gpui::{App, Pixels, Point};
use nanobug::vim::HighlightStyle;
use nanobug_plugin_sdk::language::SyntaxKind;

#[derive(Default)]
pub(super) struct Layout {
    pub(super) form: Rect,
    pub(super) tree: Rect,
    pub(super) body: Rect,
    pub(super) buttons: Vec<ButtonSlot<Button>>,
    pub(super) navigation: Vec<ButtonSlot<Action>>,
}

const MIN_TREE_WIDTH: usize = 10;
// The longest localized button, including its brackets and the form's margins.
const MIN_FORM_WIDTH: usize = 21;

/// Very small or unmeasured surfaces cannot fit both columns and the fixed action bar.
fn fits_form(area: Rect) -> bool {
    area.w >= MIN_TREE_WIDTH + PANE_COLUMN_GAP + MIN_FORM_WIDTH && area.h >= 9
}

/// The preferred column count survives temporary reductions in window size.
#[derive(Clone, Copy, Default)]
pub(super) struct Split {
    preferred: Option<usize>,
}

impl Split {
    fn width(self, area: Rect) -> usize {
        self.preferred
            .unwrap_or_else(|| (area.w * 30 / 100).min(40))
            .clamp(MIN_TREE_WIDTH, area.w - PANE_COLUMN_GAP - MIN_FORM_WIDTH)
    }

    fn windows(self, area: Rect) -> (GridWindow, GridWindow) {
        if !fits_form(area) {
            return (
                GridWindow::new(area, 0, 0),
                GridWindow::new(Rect::default(), 0, 0),
            );
        }
        let width = self.width(area);
        let offset = width + PANE_COLUMN_GAP;
        let form = Rect {
            x: area.x + offset,
            w: area.w - offset,
            ..area
        };
        // Keep a status row above the five translated actions.
        let actions = match form.w {
            0..=23 => 5,
            24..=35 => 3,
            36..=67 => 2,
            _ => 1,
        };
        (
            GridWindow::new(Rect { w: width, ..area }, 0, 0),
            GridWindow::new(form, 0, actions + 1),
        )
    }

    pub(super) fn pane_bounds(self, area: Rect) -> (Rect, Rect) {
        if !fits_form(area) {
            return (Rect::default(), Rect::default());
        }
        let (tree, form) = self.windows(area);
        (tree.body(), form.body())
    }

    pub(super) fn layout(self, area: Rect, spacing: &TextSpacing, key: &Legend) -> Layout {
        if !fits_form(area) {
            return Layout::default();
        }
        let (tree, form) = self.windows(area);
        let body = form.body();
        let form = form.bounds();
        let buttons = buttons(key).trailing(1..form.w - 2, body.h + 2..form.h - 1, 1, spacing);
        Layout {
            form,
            tree: tree.body(),
            body,
            buttons,
            navigation: navigation(key).trailing(1..form.w - 2, body.h + 1..body.h + 2, 1, spacing),
        }
    }
}

impl Settings {
    pub(in crate::grid) fn preferred_tree_width(&self) -> Option<usize> {
        self.split.preferred
    }

    pub(in crate::grid) fn restore_tree_width(&mut self, width: Option<usize>) {
        self.split.preferred = width;
    }

    pub(in crate::grid) fn divider(&self, area: Rect) -> Option<Rect> {
        fits_form(area).then(|| Rect {
            x: area.x + self.split.width(area),
            w: PANE_COLUMN_GAP,
            ..area
        })
    }

    pub(in crate::grid) fn move_divider(&mut self, area: Rect, column: usize) -> bool {
        if !fits_form(area) {
            return false;
        }
        let requested = Split {
            preferred: Some(column.saturating_sub(area.x)),
        };
        let width = requested.width(area);
        if width == self.split.width(area) {
            return false;
        }
        self.split.preferred = Some(width);
        self.reveal = true;
        true
    }
}

/// Use the animated pixel position rather than simply the integer target row for clicks.
pub(super) fn hit_row(
    point: Point<Pixels>,
    area: Rect,
    metrics: Metrics,
    scroll: &GridView,
) -> usize {
    let offset = f32::from(point.y - area.pixels(metrics).origin.y) / metrics.lh;
    (offset + scroll.y().position()).floor().max(0.) as usize
}

pub(super) fn value_column(width: usize) -> usize {
    width.saturating_mul(56) / 100
}
pub(super) fn input_width(width: usize) -> usize {
    width.saturating_sub(value_column(width) + 3).max(1)
}

/// 路径操作放在字段下一行，窄窗口也保留完整路径输入宽度。
pub(super) fn executable_slots(
    width: usize,
    spacing: &TextSpacing,
    key: &Legend,
) -> Vec<ButtonSlot<Action>> {
    executable_buttons(key).slots(
        2..width,
        crate::ui::components::grid_button_row::ButtonAlign::Start,
        2,
        spacing,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    fn spacing() -> TextSpacing {
        TextSpacing::new(
            Arc::new(gpui::NoopTextSystem::new()),
            gpui::FontId(0),
            16.,
            8.,
        )
    }

    #[test]
    fn toggle_caption_marks_the_current_draft() {
        let field = Field {
            id: "number".into(),
            label: "行号".into(),
            kind: Kind::Toggle,
            value: Value::Bool(true),
            default: Value::Bool(false),
        };
        for (on, prefix) in [(true, "[ ✓ ] "), (false, "[ × ] ")] {
            let caption = control_caption(&field, &Value::Bool(on), false, 24, &spacing());
            assert!(caption.starts_with(prefix));
        }
    }

    #[test]
    fn split_clamps_for_narrow_windows_and_restores_the_preferred_width() {
        let split = Split {
            preferred: Some(55),
        };
        let spacing = spacing();
        let area = Rect {
            x: 2,
            y: 1,
            w: 120,
            h: 9,
        };
        for (width, tree_width) in [(120, 55), (32, 10), (65, 43), (120, 55)] {
            let area = Rect { w: width, ..area };
            let layout = split.layout(area, &spacing, &|_| None);
            assert_eq!(layout.tree.w + 2, tree_width);
            assert_eq!(layout.buttons.len(), BUTTONS.len());
            assert!(layout.buttons.iter().all(|slot| !slot.columns.is_empty()));
            assert!(layout.body.h > 0);
        }
        let tiny = split.layout(Rect { w: 31, ..area }, &spacing, &|_| None);
        assert!(tiny.buttons.is_empty() && tiny.tree.w == 0 && tiny.body.w == 0);
    }

    #[test]
    fn footer_slots_stay_inside_the_form_beside_the_full_height_tree() {
        let spacing = spacing();
        for w in 0..82 {
            for h in 0..24 {
                let area = Rect { x: 19, y: 8, w, h };
                let split = Split::default();
                let layout = split.layout(area, &spacing, &|_| None);
                let (tree, form) = split.windows(area);
                if fits_form(area) {
                    assert_eq!(
                        tree.bounds().x + tree.bounds().w + PANE_COLUMN_GAP,
                        form.bounds().x
                    );
                    assert_eq!(layout.tree.h, h - 2);
                    assert_eq!(form.bounds().x + form.bounds().w, area.x + w);
                    assert!(layout.body.h > 0);
                }
                for button in &layout.buttons {
                    let slot = Rect {
                        x: form.bounds().x + button.columns.start,
                        y: area.y + button.row,
                        w: button.columns.len(),
                        h: 1,
                    };
                    assert!(area.contains(slot.x, slot.y) && slot.x + slot.w <= area.x + area.w);
                    assert!(slot.y >= layout.body.y + layout.body.h);
                    assert!(form.footer().contains(slot.x, slot.y));
                }
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum BodyRow {
    Notice(usize, usize),
    Field(usize),
    ExecutableActions(usize),
    Invalid,
    Space,
    PreviewTitle,
    PreviewLine(usize),
    ValueInfo,
    Empty,
}

impl Settings {
    /// Logical form rows stay fixed while a selector covers part of their viewport.
    pub(super) fn body_rows(&self) -> Vec<BodyRow> {
        let form = &self.forms[self.page];
        let mut rows = Vec::new();
        for (row, field) in form.page.fields.iter().enumerate() {
            if matches!(field.kind, Kind::Notice | Kind::Info) {
                let count = field.value.as_str().map_or(0, |s| s.lines().count());
                rows.extend((0..count).map(|line| BodyRow::Notice(row, line)));
                continue;
            }
            rows.push(BodyRow::Field(row));
            if matches!(field.kind, Kind::Executable(_)) {
                rows.push(BodyRow::ExecutableActions(row));
            }
            if self.row == row && self.accepts_text() && !self.error.is_empty() {
                rows.push(BodyRow::Invalid);
            }
        }
        if rows.is_empty() {
            rows.push(BodyRow::Empty);
            return rows;
        }
        if form
            .page
            .fields
            .iter()
            .any(|field| matches!(field.kind, Kind::Code))
            || form
                .page
                .fields
                .iter()
                .all(|field| matches!(field.kind, Kind::Notice | Kind::Info))
        {
            return rows;
        }
        rows.push(BodyRow::Space);
        let preview = if form.page.id == "core.vim.indent" {
            3
        } else if form.page.id.starts_with("core.highlight.") {
            1
        } else {
            0
        };
        if preview > 0 {
            rows.push(BodyRow::PreviewTitle);
            rows.extend((0..preview).map(BodyRow::PreviewLine));
            rows.push(BodyRow::Space);
        }
        if !matches!(self.field().map(|field| &field.kind), Some(Kind::Code)) {
            rows.push(BodyRow::ValueInfo);
        }
        rows
    }

    /// The code field uses all remaining form space; source length never moves its border.
    pub(in crate::grid) fn code_window(&self, area: Rect) -> Option<(usize, GridWindow)> {
        self.code_layout(self.split.pane_bounds(area).1)
    }

    fn code_layout(&self, body: Rect) -> Option<(usize, GridWindow)> {
        let index = self.forms[self.page]
            .page
            .fields
            .iter()
            .position(|field| matches!(field.kind, Kind::Code))?;
        let top = self
            .body_rows()
            .iter()
            .position(|row| *row == BodyRow::Field(index))?;
        let remaining = body.h.saturating_sub(top);
        if body.w < 2 || remaining < 2 {
            return None;
        }
        Some((
            index,
            GridWindow::new(
                Rect {
                    y: body.y + top,
                    h: remaining,
                    ..body
                },
                0,
                0,
            ),
        ))
    }

    pub(in crate::grid) fn set_appearance(&self, metrics: Metrics, cx: &mut App) {
        for panel in self.panels.iter().chain([&self.form_chrome]) {
            panel.update(cx, |panel, cx| panel.set_appearance(metrics, cx));
        }
    }

    pub(in crate::grid) fn hint_label(&self) -> &'static str {
        if self.cleanup.is_some() {
            return "file_history.settings_prompt_hints";
        }
        match &self.editor {
            Some(Editor::List { .. })
                if matches!(self.field().map(|f| &f.kind), Some(Kind::Multi(_))) =>
            {
                "settings.hint_multi"
            }
            Some(Editor::List { .. }) => "settings.hint_select",
            Some(Editor::Input { .. }) => "settings.hint_text",
            Some(Editor::Code { .. }) => "settings.hint_code",
            None if self.executable_field().is_some() => "settings.hint_executable",
            None => "settings.hint",
        }
    }

    /// Draw fixed chrome separately from the cropped, translated rows to keep text off the border.
    pub(in crate::grid) fn refresh(
        &self,
        area: Rect,
        spacing: &TextSpacing,
        metrics: Metrics,
        key: &Legend,
        cx: &mut App,
    ) {
        self.refresh_confirmation(area, spacing, key, cx);
        let layout = self.split.layout(area, spacing, key);
        let (tree_window, form_window) = self.split.windows(area);
        let mut categories = Frame::grid_window(
            tree_window,
            ThemeComponent::Explorer,
            self.pane == Pane::Tree,
            |frame, columns, ink| {
                Some(frame.label(0, columns, i18n::text("settings.title"), ink, spacing))
            },
        );
        categories.align_pane_bottom(metrics);
        categories.hide_theme_background();
        if !fits_form(area) {
            if area.h > 2 && area.w > 2 {
                categories.label(
                    1,
                    1..area.w - 1,
                    i18n::text("settings.enlarge"),
                    MUTED,
                    spacing,
                );
            }
            self.panels[0].update(cx, |panel, cx| panel.set(categories, cx));
            return;
        }
        let area = form_window.bounds();
        let path = &self.forms[self.page].page.path;
        let title = path.join(" / ");
        let mut chrome = Frame::grid_window(
            form_window,
            ThemeComponent::Editor,
            self.pane == Pane::Form && !self.code_focused(),
            |frame, columns, ink| {
                let label = if spacing.columns(&title) > columns.len() {
                    path.last().map_or(title.as_str(), String::as_str)
                } else {
                    &title
                };
                Some(frame.label(0, columns, label, ink, spacing))
            },
        );
        chrome.align_pane_bottom(metrics);
        chrome.hide_theme_background();
        let right = area.w.saturating_sub(2);
        let status_row = form_window.footer().y - area.y;
        let mut status_end = right;
        for link in &layout.navigation {
            chrome.button(link.row, link, TEXT, spacing);
            status_end = status_end.min(link.columns.start.saturating_sub(1));
        }
        if self.error.is_empty() && !self.notice.is_empty() {
            chrome.label(status_row, 2..status_end, &self.notice, ACCENT, spacing);
        } else if !self.error.is_empty() && !self.accepts_text() {
            chrome.label(status_row, 2..status_end, &self.error, ERROR_TEXT, spacing);
        }
        let edit = self.editing_value().and_then(Result::ok);
        let controls = self.publish_controls(edit.as_ref(), layout.body.h);
        let pending = controls.pending;
        let earliest = layout
            .buttons
            .iter()
            .filter(|b| b.row == area.h.saturating_sub(2))
            .map(|b| b.columns.start)
            .min()
            .unwrap_or(right);
        if pending > 0 {
            chrome.label(
                area.h.saturating_sub(2),
                2..earliest.saturating_sub(1),
                &i18n::format("settings.pending", &[("count", &pending)]),
                GOLD,
                spacing,
            );
        }
        for button in &layout.buttons {
            chrome.button(
                button.row,
                button,
                if matches!(button.action, Button::Confirm) {
                    ACCENT
                } else {
                    TEXT
                },
                spacing,
            );
        }
        let tree = self.tree_frame(layout.tree, spacing);
        let body = self.form_frame(key, layout.body, spacing, edit.as_ref(), &controls.dirty);
        self.form_chrome
            .update(cx, |panel, cx| panel.set(chrome, cx));
        for (panel, frame) in self.panels.iter().zip([categories, tree, body]) {
            panel.update(cx, |panel, cx| panel.set(frame, cx));
        }
        self.refresh_selector(layout.body, spacing, cx);
        self.refresh_code(layout.body, spacing, cx);
    }

    fn tree_frame(&self, bounds: Rect, spacing: &TextSpacing) -> Frame {
        let height = bounds.h + 1;
        let mut frame = Frame::new(bounds.w, height);
        frame.hide_theme_background();
        for (y, row) in self
            .visible
            .visible_rows(self.tree_scroll.y().first_cell(), bounds.h)
        {
            let slot = row.content_columns(bounds.w, 0);
            frame.tree_row(y, &row, slot, |frame, slot| {
                let id = row.id();
                let n = &self.nodes[id];
                let x = slot.start;
                let active = id == self.tree_row;
                if active {
                    frame.tint(
                        y,
                        0,
                        bounds.w,
                        if self.pane == Pane::Tree {
                            SELECTION
                        } else {
                            ACTIVE_FILE
                        },
                    );
                }
                if n.branch {
                    frame.text(
                        x,
                        y,
                        if self.expanded.contains(&id) {
                            "▾"
                        } else {
                            "▸"
                        },
                        MUTED,
                        1,
                    );
                }
                frame.label(
                    y,
                    (x + 2).min(slot.end)..slot.end,
                    n.path.last().map(String::as_str).unwrap_or(""),
                    if active { ACCENT } else { TEXT },
                    spacing,
                );
            });
        }
        frame
    }

    fn form_frame(
        &self,
        key: &Legend,
        bounds: Rect,
        spacing: &TextSpacing,
        edit: Option<&Value>,
        dirty: &[bool],
    ) -> Frame {
        let height = bounds.h + 1;
        let mut frame = Frame::new(bounds.w, height);
        frame.hide_theme_background();
        let form = &self.forms[self.page];
        let col = value_column(bounds.w);
        let id_col = form
            .page
            .fields
            .iter()
            .map(|field| spacing.columns(&field.label) + 4)
            .max()
            .unwrap_or(0);
        let body_rows = self.body_rows();
        for (y, row) in body_rows
            .iter()
            .skip(self.form_scroll.y().first_cell())
            .take(height)
            .enumerate()
        {
            match *row {
                BodyRow::ExecutableActions(_) => {
                    for button in executable_slots(bounds.w, spacing, key) {
                        frame.button(y, &button, TEXT, spacing);
                    }
                }
                BodyRow::Notice(index, line) => {
                    if let Some(message) = form.page.fields[index]
                        .value
                        .as_str()
                        .and_then(|s| s.lines().nth(line))
                    {
                        frame.label(
                            y,
                            1..bounds.w,
                            message,
                            if line == 0 && matches!(form.page.fields[index].kind, Kind::Notice) {
                                ERROR_TEXT
                            } else {
                                MUTED
                            },
                            spacing,
                        );
                    }
                }
                BodyRow::Field(i) => {
                    let f = &form.page.fields[i];
                    if matches!(f.kind, Kind::Code) {
                        continue;
                    }
                    let active = i == self.row && self.pane == Pane::Form;
                    if active {
                        frame.tint(
                            y,
                            0,
                            bounds.w,
                            if self.editor.is_none() {
                                SELECTION
                            } else {
                                CURRENT
                            },
                        );
                    }
                    if dirty[i] {
                        frame.text(0, y, "*", GOLD, 1);
                    }
                    frame.label(y, 2..col.saturating_sub(1), &f.label, TEXT, spacing);
                    // Stable technical option names fit beside their translated caption on wide windows.
                    if f.id.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
                        && id_col + spacing.columns(&f.id) < col
                    {
                        frame.styled_label(
                            y,
                            id_col..col,
                            &f.id,
                            MUTED,
                            spacing,
                            LabelStyle::Dimmed,
                        );
                    }
                    if active && let Some(Editor::Input { text, field }) = &self.editor {
                        let text_layout =
                            field.layout(text, &self.composition, input_width(bounds.w), spacing);
                        frame.text(col, y, "[", ACCENT, 1);
                        frame.text_field(
                            y,
                            col + 1..bounds.w.saturating_sub(1),
                            &text_layout,
                            spacing,
                        );
                        frame.text(bounds.w.saturating_sub(1), y, "]", ACCENT, 1);
                    } else {
                        let list = active
                            .then_some(&self.editor)
                            .and_then(|e| e.as_ref())
                            .and_then(|e| {
                                if let Editor::List { value, .. } = e {
                                    Some(value)
                                } else {
                                    None
                                }
                            });
                        let value = list.unwrap_or(&form.draft[i]);
                        let caption = control_caption(
                            f,
                            value,
                            list.is_some(),
                            bounds.w.saturating_sub(col),
                            spacing,
                        );
                        frame.label(
                            y,
                            col..bounds.w,
                            &caption,
                            if active { ACCENT } else { TEXT },
                            spacing,
                        );
                    }
                }
                BodyRow::Invalid => {
                    frame.label(y, 2..bounds.w, &self.error, ERROR_TEXT, spacing);
                }
                BodyRow::PreviewTitle => {
                    let end = frame.label(
                        y,
                        4..bounds.w,
                        i18n::text("settings.preview"),
                        MUTED,
                        spacing,
                    );
                    let lines = body_rows
                        .iter()
                        .skip(self.form_scroll.y().first_cell() + y + 1)
                        .take_while(|row| matches!(row, BodyRow::PreviewLine(_)))
                        .count();
                    frame.outline_title(
                        Rect {
                            x: 0,
                            y,
                            w: bounds.w,
                            h: lines + 2,
                        },
                        MUTED,
                        OutlineStyle::Dashed,
                        4..end,
                    );
                }
                BodyRow::PreviewLine(line) => {
                    paint_preview(&mut frame, y, bounds.w, self, line, edit)
                }
                BodyRow::ValueInfo => {
                    if let Some(f) = self.field() {
                        let initial = display_value(&f.kind, &f.value);
                        let default = display_value(&f.kind, &f.default);
                        frame.styled_label(
                            y,
                            1..bounds.w,
                            &i18n::format(
                                "settings.values",
                                &[("initial", &initial), ("default", &default)],
                            ),
                            MUTED,
                            spacing,
                            LabelStyle::Dimmed,
                        );
                    }
                }
                BodyRow::Empty => {
                    frame.label(y, 1..bounds.w, i18n::text("settings.empty"), MUTED, spacing);
                }
                BodyRow::Space => {}
            }
        }
        frame
    }

    /// Keep chrome fixed while source rows, selection and preedit move inside one shared body clip.
    fn refresh_code(&self, body: Rect, spacing: &TextSpacing, cx: &mut App) {
        let Some((index, window)) = self.code_layout(body) else {
            return;
        };
        let active = self.code_focused();
        let mut chrome = Frame::grid_window(
            window,
            ThemeComponent::Editor,
            active,
            |frame, columns, ink| Some(frame.label(0, columns, "JavaScript", ink, spacing)),
        );
        chrome.hide_theme_background();
        let body = window.body();
        let mut frame = Frame::new(body.w, body.h + 1);
        frame.hide_theme_background();
        let field = if active && let Some(Editor::Code { field, .. }) = &self.editor {
            Some(field)
        } else {
            None
        };
        let first = self.code_scroll.y().first_cell();
        let end = (first + body.h + 1).min(self.code_line_count(index));
        for line in first..end {
            let y = line - first;
            let display = code::line(self.code_text(index), field, &self.composition, line);
            let layout = display.layout(body.w, spacing);
            if active && self.code_caret_line() == Some(line) {
                frame.tint(y, 0, body.w, CURRENT);
            }
            frame.text_field(y, 0..body.w, &layout, spacing);
        }
        self.panels[5].update(cx, |panel, cx| panel.set(chrome, cx));
        self.panels[6].update(cx, |panel, cx| panel.set(frame, cx));
    }

    pub(in crate::grid) fn layers(&self, area: Rect, metrics: Metrics) -> Vec<GridLayer> {
        let (tree, body) = self.split.pane_bounds(area);
        if area.w == 0 || area.h == 0 {
            return vec![];
        }
        let (categories, form) = self.split.windows(area);
        let chrome = GridLayer {
            panel: self.panels[0].clone(),
            bounds: categories.bounds().pixels(metrics),
            clip: None,
            feather: Default::default(),
        };
        if !fits_form(area) {
            return vec![chrome];
        }
        let mut layers = vec![
            chrome,
            GridLayer {
                panel: self.form_chrome.clone(),
                bounds: form.bounds().pixels(metrics),
                clip: None,
                feather: Default::default(),
            },
            GridLayer::scrolled(
                &self.panels[1],
                tree,
                self.tree_scroll.y().fraction(),
                metrics,
            ),
            GridLayer::scrolled(
                &self.panels[2],
                body,
                self.form_scroll.y().fraction(),
                metrics,
            ),
        ];
        if let Some((_, window)) = self.code_layout(body) {
            layers.push(GridLayer {
                panel: self.panels[5].clone(),
                bounds: window.bounds().pixels(metrics),
                clip: None,
                feather: Default::default(),
            });
            layers.push(GridLayer::scrolled(
                &self.panels[6],
                window.body(),
                self.code_scroll.y().fraction(),
                metrics,
            ));
        }
        layers
    }
}

pub(super) fn display_value(kind: &Kind, value: &Value) -> String {
    match kind {
        Kind::Code => "JavaScript".into(),
        Kind::Executable(_) => nanobug::filesystem::display_path(std::path::Path::new(
            value.as_str().unwrap_or_default(),
        ))
        .into_owned(),
        Kind::Color { .. } if value.as_str() == Some("") => {
            i18n::text("settings_cursor.inherit").into()
        }
        Kind::OptionalNumber { .. } if value.is_null() => {
            i18n::text("settings_cursor.inherit").into()
        }
        Kind::Toggle => i18n::text(if value.as_bool() == Some(true) {
            "settings.on"
        } else {
            "settings.off"
        })
        .into(),
        Kind::Select(choices) => choices
            .iter()
            .find(|c| value == &c.id)
            .map(|c| c.label.clone())
            .unwrap_or_else(|| value.as_str().unwrap_or("").into()),
        Kind::Multi(choices) => {
            let names: Vec<_> = choices
                .iter()
                .filter(|c| {
                    value
                        .as_array()
                        .is_some_and(|v| v.iter().any(|i| i == &c.id))
                })
                .map(|c| c.label.as_str())
                .collect();
            if names.is_empty() {
                i18n::text("settings.none").into()
            } else {
                names.join(i18n::text("settings.separator"))
            }
        }
        _ => value
            .as_str()
            .map(str::to_owned)
            .unwrap_or_else(|| value.to_string()),
    }
}

fn control_caption(
    field: &Field,
    value: &Value,
    open: bool,
    width: usize,
    spacing: &TextSpacing,
) -> String {
    let mut label = display_value(&field.kind, value);
    match &field.kind {
        Kind::Color {
            inherited: Some(rgb),
        } if value.as_str() == Some("") => format!("[ {label} #{rgb:06x} ]"),
        Kind::Toggle => format!(
            "[ {} ] {label}",
            if value.as_bool() == Some(true) {
                "✓"
            } else {
                "×"
            }
        ),
        Kind::Select(_) | Kind::Multi(_) => {
            if let Some(values) = value.as_array()
                && spacing.columns(&label) + 6 > width
            {
                label = i18n::format("settings.selected", &[("count", &values.len())]);
            }
            format!("[ {label} {} ]", if open { "▴" } else { "▾" })
        }
        _ => {
            let unit = match field.id.as_str() {
                "tabstop" | "shiftwidth" => i18n::text("settings.columns"),
                "zoom" => "%",
                "font_size" => "px",
                "duration_ms" | "insert_ms" | "response_ms" if !value.is_null() => "ms",
                _ => "",
            };
            format!("[ {label} ] {unit}")
        }
    }
}

/// Render a real draft's indent width or combined syntax style without committing it.
fn paint_preview(
    frame: &mut Frame,
    y: usize,
    width: usize,
    settings: &Settings,
    line: usize,
    editing_value: Option<&Value>,
) {
    let form = &settings.forms[settings.page];
    let value = |id: &str| {
        form.page.fields.iter().position(|f| f.id == id).map(|i| {
            if i == settings.row {
                editing_value.unwrap_or(&form.draft[i])
            } else {
                &form.draft[i]
            }
        })
    };
    if form.page.id == "core.vim.indent" {
        let indent = value("shiftwidth")
            .and_then(Value::as_i64)
            .filter(|i| *i > 0)
            .or_else(|| value("tabstop").and_then(Value::as_i64))
            .unwrap_or(4)
            .clamp(0, 80) as usize;
        frame.text(1, y, &(line + 1).to_string(), MUTED, 2);
        let (x, text, color) = match line {
            0 => (4, "fn main() {", theme::syntax_color(SyntaxKind::Keyword)),
            1 => (
                4 + indent,
                "println!(\"Nanobug\");",
                theme::syntax_color(SyntaxKind::Function),
            ),
            _ => (4, "}", TEXT),
        };
        frame.text(x, y, text, color, width.saturating_sub(x));
    } else {
        let mut style = HighlightStyle::default();
        let a = &mut style.attributes;
        a.reverse = value("reverse").and_then(Value::as_bool) == Some(true);
        let underline = value("underline").and_then(Value::as_str);
        a.underline = underline == Some("underline");
        a.undercurl = underline == Some("undercurl");
        a.underdotted = underline == Some("underdotted");
        a.underdashed = underline == Some("underdashed");
        a.underdouble = underline == Some("underdouble");
        let decorations = value("decorations").and_then(Value::as_array);
        let contains = |s: &str| decorations.is_some_and(|v| v.iter().any(|d| d == s));
        a.bold = contains("bold");
        a.italic = contains("italic");
        a.strikethrough = contains("strikethrough");
        a.overline = contains("overline");
        let Some(kind) = nanobug::syntax::registry::roles()
            .iter()
            .copied()
            .find(|k| form.page.id.strip_prefix("core.highlight.") == Some(k.group()))
        else {
            return;
        };
        let (_, text) = theme::syntax_example(kind);
        style.foreground = form.page.fields.iter().find_map(|field| match field.kind {
            Kind::Color { inherited } => inherited,
            _ => None,
        });
        if let Some(hex) = value("foreground")
            .and_then(Value::as_str)
            .and_then(|v| v.strip_prefix('#'))
            .filter(|s| s.len() == 6)
            && let Ok(color) = u32::from_str_radix(hex, 16)
        {
            style.foreground = Some(color);
        }
        frame.highlighted_text(
            2,
            y,
            text,
            theme::syntax_color(kind),
            width.saturating_sub(2),
            Some(style),
        );
    }
}
