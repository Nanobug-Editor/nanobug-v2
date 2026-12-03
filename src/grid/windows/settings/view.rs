//! Fit and draw the settings frame, independent smooth viewports, and value editors.

use crate::ui::components::grid_view::GridView;

use super::*;
use crate::ui::components::grid_dialog::GridDialog;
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

pub(super) struct Layout {
    pub(super) tree: Rect,
    pub(super) body: Rect,
    pub(super) buttons: Vec<ButtonSlot<Button>>,
}

/// Very small or unmeasured surfaces cannot fit both columns and the fixed action bar.
fn fits_form(area: Rect) -> bool {
    area.w >= 32 && area.h >= 9
}

/// Reserve a second button row on narrow grids while keeping the final action at bottom right.
fn footer_rows(width: usize) -> usize {
    if width < 68 { 5 } else { 4 }
}

pub(super) fn pane_bounds(area: Rect) -> (Rect, Rect) {
    if !fits_form(area) {
        let empty = Rect {
            x: area.x,
            y: area.y,
            w: 0,
            h: 0,
        };
        return (empty, empty);
    }
    let split = (area.w * 30 / 100).max(12).min(area.w.saturating_sub(10));
    let top = 1;
    let body_top = if area.h >= 13 { 4 } else { 2 };
    let bottom = area.h.saturating_sub(footer_rows(area.w));
    (
        Rect {
            x: area.x + 1,
            y: area.y + top,
            w: split.saturating_sub(1),
            h: bottom.saturating_sub(top),
        },
        Rect {
            x: area.x + split + 1,
            y: area.y + body_top,
            w: area.w.saturating_sub(split + 3),
            h: bottom.saturating_sub(body_top),
        },
    )
}

impl Layout {
    pub(super) fn new(area: Rect, spacing: &TextSpacing) -> Self {
        let (tree, body) = pane_bounds(area);
        let bottom = area.h.saturating_sub(2);
        let buttons = if fits_form(area) {
            buttons().trailing(
                1..area.w.saturating_sub(2),
                area.h.saturating_sub(footer_rows(area.w))..bottom,
                1,
                spacing,
            )
        } else {
            Vec::new()
        };
        Self {
            tree,
            body,
            buttons,
        }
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
pub(super) fn executable_slots(width: usize, spacing: &TextSpacing) -> Vec<ButtonSlot<Action>> {
    executable_buttons().slots(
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
    fn every_footer_slot_is_within_the_dialog_at_small_measured_and_unmeasured_sizes() {
        let spacing = spacing();
        for w in 0..82 {
            for h in 0..24 {
                let area = Rect { x: 19, y: 8, w, h };
                let layout = Layout::new(area, &spacing);
                for button in &layout.buttons {
                    let slot = Rect {
                        x: area.x + button.columns.start,
                        y: area.y + button.row,
                        w: button.columns.len(),
                        h: 1,
                    };
                    assert!(area.contains(slot.x, slot.y) && slot.x + slot.w <= area.x + area.w);
                    assert!(slot.y >= layout.tree.y + layout.tree.h);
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
    /// Leave a narrow rim of the editor visible, expanding toward the edges on smaller grids.
    pub(in crate::grid) fn area(viewport: Rect) -> Rect {
        let mx = if viewport.w >= 76 { viewport.w / 18 } else { 0 };
        let my = if viewport.h >= 20 { viewport.h / 15 } else { 0 };
        GridDialog::new(viewport).centered(
            viewport.w.saturating_sub(2 * mx),
            viewport.h.saturating_sub(2 * my),
        )
    }

    /// Logical form rows stay fixed while a selector covers part of their viewport.
    pub(super) fn body_rows(&self) -> Vec<BodyRow> {
        let form = &self.forms[self.page];
        let mut rows = Vec::new();
        for row in 0..form.page.fields.len() {
            if matches!(form.page.fields[row].kind, Kind::Notice) {
                let count = form.page.fields[row]
                    .value
                    .as_str()
                    .map_or(0, |s| s.lines().count());
                rows.extend((0..count).map(|line| BodyRow::Notice(row, line)));
                continue;
            }
            rows.push(BodyRow::Field(row));
            if matches!(form.page.fields[row].kind, Kind::Executable(_)) {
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
                .all(|field| matches!(field.kind, Kind::Notice))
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
        self.code_layout(pane_bounds(area).1)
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
        for panel in &self.panels {
            panel.update(cx, |panel, cx| panel.set_appearance(metrics, cx));
        }
    }

    /// Draw fixed chrome separately from the cropped, translated rows to keep text off the border.
    pub(in crate::grid) fn refresh(&self, area: Rect, spacing: &TextSpacing, cx: &mut App) {
        let layout = Layout::new(area, spacing);
        let mut chrome = Frame::grid_window(
            GridWindow::new(area, 0, 0),
            ThemeComponent::Editor,
            !self.code_focused(),
            |frame, columns, ink| {
                Some(frame.label(0, columns, i18n::text("settings.title"), ink, spacing))
            },
        );
        chrome.hide_theme_background();
        if !fits_form(area) {
            if area.h > 2 {
                chrome.label(
                    1,
                    1..area.w.saturating_sub(1),
                    i18n::text("settings.enlarge"),
                    MUTED,
                    spacing,
                );
            }
            self.panels[0].update(cx, |panel, cx| panel.set(chrome, cx));
            return;
        }
        let split = layout.tree.w + 1;
        for y in 1..area.h.saturating_sub(footer_rows(area.w)) {
            chrome.vertical_rule(split, y, MUTED);
        }
        let left = layout.body.x - area.x + 1;
        let right = area.w.saturating_sub(2);
        let page = &self.forms[self.page].page;
        if area.h >= 13 {
            chrome.label(1, left..right, &page.path.join(" / "), MUTED, spacing);
            let title = page.path.last().map(String::as_str).unwrap_or("");
            let end = chrome.label(3, left..right, title, ACCENT, spacing);
            chrome.text(
                end + 1,
                3,
                &"─".repeat(right.saturating_sub(end + 1)),
                MUTED,
                right.saturating_sub(end + 1),
            );
        }
        let status_row = area.h.saturating_sub(footer_rows(area.w));
        chrome.text(
            1,
            status_row,
            &"─".repeat(area.w.saturating_sub(2)),
            MUTED,
            area.w.saturating_sub(2),
        );
        let edit = self.editing_value().and_then(Result::ok);
        let dirty = |page: usize, row: usize| {
            let form = &self.forms[page];
            let value = if page == self.page && row == self.row {
                edit.as_ref().unwrap_or(&form.draft[row])
            } else {
                &form.draft[row]
            };
            value != &form.applied[row]
        };
        let pending = self
            .forms
            .iter()
            .enumerate()
            .map(|(page, form)| {
                (0..form.draft.len())
                    .filter(|&row| dirty(page, row))
                    .count()
            })
            .sum::<usize>();
        let earliest = layout
            .buttons
            .iter()
            .filter(|b| b.row == area.h.saturating_sub(3))
            .map(|b| b.columns.start)
            .min()
            .unwrap_or(right);
        if pending > 0 {
            chrome.label(
                area.h.saturating_sub(3),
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
        let hint = match &self.editor {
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
        };
        if self.error.is_empty() && !self.notice.is_empty() {
            chrome.label(
                area.h.saturating_sub(2),
                2..right,
                &self.notice,
                ACCENT,
                spacing,
            );
        } else if self.error.is_empty() || self.accepts_text() {
            chrome.styled_label(
                area.h.saturating_sub(2),
                2..right,
                i18n::text(hint),
                MUTED,
                spacing,
                LabelStyle::Dimmed,
            );
        } else {
            chrome.label(
                area.h.saturating_sub(2),
                2..right,
                &self.error,
                ERROR_TEXT,
                spacing,
            );
        }
        let tree = self.tree_frame(layout.tree, spacing);
        let body = self.form_frame(layout.body, spacing, edit.as_ref());
        for (panel, frame) in self.panels.iter().zip([chrome, tree, body]) {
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

    fn form_frame(&self, bounds: Rect, spacing: &TextSpacing, edit: Option<&Value>) -> Frame {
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
                    for button in executable_slots(bounds.w, spacing) {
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
                            if line == 0 { ERROR_TEXT } else { MUTED },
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
                    let displayed = if i == self.row {
                        edit.unwrap_or(&form.draft[i])
                    } else {
                        &form.draft[i]
                    };
                    if &form.applied[i] != displayed {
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
        let (tree, body) = pane_bounds(area);
        if area.w == 0 || area.h == 0 {
            return vec![];
        }
        let chrome = GridLayer {
            panel: self.panels[0].clone(),
            bounds: area.pixels(metrics),
            clip: None,
        };
        if !fits_form(area) {
            return vec![chrome];
        }
        let mut layers = vec![
            chrome,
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

fn display_value(kind: &Kind, value: &Value) -> String {
    match kind {
        Kind::Code => "JavaScript".into(),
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
        let Some(kind) = SyntaxKind::ALL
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
        {
            if let Ok(color) = u32::from_str_radix(hex, 16) {
                style.foreground = Some(color);
            }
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
