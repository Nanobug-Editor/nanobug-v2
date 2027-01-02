//! Directory navigation and control editing share the same actions for pointer and keyboard.

use crate::ui::components::grid_view::GridView;

use super::*;
use crate::ui::components::grid_list::GridList;
use crate::{
    grid::render::{Metrics, Rect},
    ui::text::TextSpacing,
};
use gpui::{Pixels, Point};
use nanobug::animation::scroll::ScrollInput;
use serde_json::json;

/// Validate typed color overrides and numeric controls without lossy conversion.
fn parse_input(kind: &Kind, text: &str) -> Option<Result<Value, String>> {
    if matches!(kind, Kind::Color { .. }) {
        let value = text.trim();
        return Some(
            if value.is_empty()
                || value
                    .strip_prefix('#')
                    .is_some_and(|s| s.len() == 6 && s.bytes().all(|b| b.is_ascii_hexdigit()))
            {
                Ok(Value::from(value.to_ascii_lowercase()))
            } else {
                Err(i18n::text("settings_core.invalid_fg").into())
            },
        );
    }
    let (min, max, number) = match kind {
        Kind::OptionalNumber { .. } if text.trim().is_empty() => return Some(Ok(Value::Null)),
        Kind::Number { min, max } | Kind::OptionalNumber { min, max } => (
            min,
            max,
            text.trim()
                .parse::<i64>()
                .ok()
                .filter(|v| (*min..=*max).contains(v))
                .map(Value::from),
        ),
        Kind::Decimal { min, max } => (
            min,
            max,
            text.trim()
                .parse::<f64>()
                .ok()
                .filter(|v| ((*min as f64)..=(*max as f64)).contains(v))
                .map(Value::from),
        ),
        _ => return None,
    };
    Some(number.ok_or_else(|| i18n::format("settings.number_range", &[("min", min), ("max", max)])))
}

impl Settings {
    /// Native text is accepted only while a value editor has focus.
    pub(in crate::grid) fn accepts_text(&self) -> bool {
        matches!(
            self.editor,
            Some(Editor::Input { .. } | Editor::Code { .. })
        )
    }

    pub(in crate::grid) fn insert_text(&mut self, insert: &str) {
        if let Some(Editor::Code { text, field }) = &mut self.editor {
            field.insert(text, &insert.replace("\r\n", "\n").replace('\r', "\n"));
            self.composition.clear();
            self.reveal = true;
            return;
        }
        if let Some(Editor::Input { text, field }) = &mut self.editor {
            if insert.contains(['\n', '\r']) {
                self.error = i18n::text("settings.single_line").into();
            } else if field.insert(text, insert) {
                self.validate_input();
            }
            self.composition.clear();
        }
    }

    fn validate_input(&mut self) {
        let Some(Editor::Input { text, .. }) = &self.editor else {
            return;
        };
        self.error = self
            .field()
            .and_then(|field| parse_input(&field.kind, text))
            .and_then(Result::err)
            .unwrap_or_default();
    }

    pub(in crate::grid) fn mode(&self) -> &'static str {
        if self.cleanup.is_some() {
            return "cleanup";
        }
        match self.editor {
            Some(Editor::List { .. }) => "list",
            Some(Editor::Code { .. }) => "code",
            Some(Editor::Input { .. }) => "input",
            None => "browse",
        }
    }

    /// The shortcut context already tracks the editor mode. Within it only the
    /// focused control or choice matters, independent of scroll and caret position.
    pub(in crate::grid) fn shortcut_target(&self) -> impl Eq + use<> {
        let choice = match self.editor {
            Some(Editor::List { cursor, .. }) => Some(cursor),
            _ => None,
        };
        (self.pane, self.tree_row, self.row, choice)
    }

    fn editable(&self, index: usize) -> bool {
        self.forms[self.page]
            .page
            .fields
            .get(index)
            .is_some_and(|field| match &field.kind {
                Kind::Notice | Kind::Info => false,
                Kind::Select(items) | Kind::Multi(items) => !items.is_empty(),
                _ => true,
            })
    }

    /// Reject stale selection, hidden choices and controls that do not own this editor.
    pub(in crate::grid) fn available(&self, intent: Intent, area: Rect) -> bool {
        if self.cleanup.is_some() {
            return matches!(
                intent,
                Intent::Host(Action::AcceptCleanup | Action::DismissCleanup)
            );
        }
        match intent {
            Intent::Host(Action::DismissCleanup | Action::AcceptCleanup) => false,
            Intent::Host(Action::BrowseExecutable | Action::DetectExecutable) => {
                self.executable_field().is_some()
            }
            Intent::Host(Action::Shortcuts) => !self.has_draft(),
            Intent::Host(_) => false,
            Intent::Button(_) => true,
            Intent::Move(_) => !self.accepts_text(),
            Intent::Activate => {
                self.editor.is_none() && (self.pane == Pane::Tree || self.editable(self.row))
            }
            Intent::SwapPane => self.editor.is_none(),
            Intent::Expand | Intent::Collapse => self.editor.is_none() && self.pane == Pane::Tree,
            Intent::Choose(index) => {
                matches!(self.editor, Some(Editor::List { .. }))
                    && index.is_none_or(|i| i < self.choices().len())
            }
            Intent::Discard | Intent::Finish => self.editor.is_some(),
            Intent::Text(..) | Intent::Paste => self.accepts_text() && self.composition.is_empty(),
            Intent::Copy | Intent::Cut => {
                self.selected_text().is_some() && self.composition.is_empty()
            }
            Intent::Line(..) => {
                matches!(self.editor, Some(Editor::Code { .. })) && self.composition.is_empty()
            }
            Intent::Node(index) => self.visible.position(index).is_some(),
            Intent::Field(index, edit) => {
                self.forms[self.page].page.fields.get(index).is_some()
                    && (!edit || self.editable(index))
            }
            Intent::Executable(index, _) => self.forms[self.page]
                .page
                .fields
                .get(index)
                .is_some_and(|field| matches!(field.kind, Kind::Executable(_))),
            Intent::Caret(index, Some(_), x) => {
                x.is_finite() && self.code_window(area).is_some_and(|(i, _)| i == index)
            }
            Intent::Caret(index, None, x) => {
                x.is_finite() && index == self.row && self.accepts_text()
            }
            Intent::Scroll(region, rows) => {
                rows.is_finite() && self.scroll_extent(region, area).is_some()
            }
        }
    }

    /// Both pointer and keyboard enter here after matching the live control.
    pub(in crate::grid) fn operate(
        &mut self,
        intent: Intent,
        area: Rect,
        spacing: &TextSpacing,
        now: f64,
    ) -> Option<Action> {
        self.reveal = true;
        match intent {
            Intent::Button(button) => return self.press(button),
            Intent::Host(action) => return Some(action),
            Intent::SwapPane => {
                self.pane = if self.pane == Pane::Tree {
                    Pane::Form
                } else {
                    Pane::Tree
                }
            }
            Intent::Activate => {
                if self.pane == Pane::Tree {
                    self.activate_node(self.tree_row);
                } else {
                    self.start_editor();
                }
            }
            Intent::Expand => {
                if self
                    .nodes
                    .get(self.tree_row)
                    .is_some_and(|node| node.branch)
                {
                    if !self.set_expanded(self.tree_row, true) {
                        self.move_row(1);
                    }
                } else {
                    self.pane = Pane::Form;
                }
            }
            Intent::Collapse => {
                if !self.set_expanded(self.tree_row, false)
                    && let Some(parent) = self.nodes.get(self.tree_row).and_then(|node| node.parent)
                {
                    self.select_node(parent);
                }
            }
            Intent::Move(direction) => {
                if matches!(self.editor, Some(Editor::List { .. })) {
                    let count = self.choices().len();
                    let step = self
                        .selector_layout(self.split.pane_bounds(area).1)
                        .map_or(1, |menu| menu.rows.h);
                    if let Some(Editor::List { cursor, .. }) = &mut self.editor {
                        *cursor = GridList::moved(*cursor, direction.delta(step as isize), count);
                    }
                } else {
                    self.move_row(direction.delta(5));
                }
            }
            Intent::Choose(index) => {
                if let Some(index) = index
                    && let Some(Editor::List { cursor, .. }) = &mut self.editor
                {
                    *cursor = index;
                }
                self.choose();
            }
            Intent::Discard => self.clear_editor(),
            Intent::Finish => {
                self.finish_editor();
            }
            Intent::Text(..) | Intent::Line(..) => match &mut self.editor {
                Some(Editor::Code { text, field }) => code::edit(text, field, intent),
                Some(Editor::Input { text, field }) => {
                    if let Intent::Text(edit, extend) = intent
                        && field.apply(text, edit, extend)
                    {
                        self.validate_input();
                    }
                }
                _ => {}
            },
            Intent::Node(index) => {
                if self.finish_editor() {
                    self.pane = Pane::Tree;
                    if self.nodes[index].branch {
                        self.activate_node(index);
                    } else {
                        self.select_node(index);
                    }
                }
            }
            Intent::Field(index, edit) => {
                if self.row == index && self.editor.is_some() {
                    self.finish_editor();
                } else if self.finish_editor() {
                    self.row = index;
                    self.pane = Pane::Form;
                    if edit {
                        self.start_editor();
                    }
                }
            }
            Intent::Executable(index, action) => {
                if self.finish_editor() {
                    self.pane = Pane::Form;
                    self.row = index;
                    return Some(action);
                }
            }
            Intent::Caret(index, line, x) => {
                if let Some(line) = line {
                    let (_, window) = self.code_window(area)?;
                    if self.row != index || !matches!(self.editor, Some(Editor::Code { .. })) {
                        if !self.finish_editor() {
                            return None;
                        }
                        self.pane = Pane::Form;
                        self.row = index;
                        self.start_editor();
                    }
                    if self.composition.is_empty()
                        && let Some(Editor::Code { text, field }) = &mut self.editor
                    {
                        code::place(text, field, line, x, window.body().w, spacing);
                    }
                } else if self.composition.is_empty()
                    && let Some(Editor::Input { text, field }) = &mut self.editor
                {
                    let form = view::form_row(self.split.pane_bounds(area).1.w);
                    let byte = form
                        .layout(field, text, &self.composition, spacing)
                        .byte_at(x, spacing);
                    field.place(text, byte, false);
                }
            }
            Intent::Scroll(region, rows) => self.scroll(region, rows, area, now),
            Intent::Copy | Intent::Cut | Intent::Paste => {}
        }
        None
    }

    fn move_row(&mut self, delta: isize) {
        if self.pane == Pane::Tree {
            let current = self.visible.position(self.tree_row).unwrap_or(0);
            if let Some(id) = self.visible.offset(current, delta) {
                self.select_node(id);
            }
        } else {
            self.row = self
                .row
                .saturating_add_signed(delta)
                .min(self.forms[self.page].page.fields.len().saturating_sub(1));
        }
    }

    /// Reveal a settings page requested by a contextual action.
    pub(in crate::grid) fn focus_page(&mut self, key: &str) {
        let Some(index) = self.forms.iter().position(|f| f.page.id == key) else {
            return;
        };
        let Some(id) = self.nodes.iter().position(|node| node.page == Some(index)) else {
            return;
        };
        let mut parent = self.nodes[id].parent;
        while let Some(node) = parent {
            self.set_expanded(node, true);
            parent = self.nodes[node].parent;
        }
        self.activate_node(id);
    }

    fn select_node(&mut self, id: usize) {
        self.tree_row = id;
        if let Some(index) = self.nodes.get(id).and_then(|node| node.page)
            && index != self.page
        {
            self.page = index;
            self.row = 0;
            self.clear_editor();
            self.code_scroll = GridView::default();
            self.wheel_remainder[3] = 0.;
        }
        self.reveal = true;
    }

    fn activate_node(&mut self, id: usize) {
        self.select_node(id);
        if self.nodes.get(id).is_some_and(|node| node.branch) {
            self.set_expanded(id, !self.expanded.contains(&id));
        } else {
            self.pane = Pane::Form;
        }
    }

    fn start_editor(&mut self) {
        let Some(control) = self.field() else { return };
        let value = &self.forms[self.page].draft[self.row];
        self.editor = match &control.kind {
            Kind::Notice | Kind::Info => return,
            Kind::Toggle => {
                let next = json!(!value.as_bool().unwrap_or(false));
                self.forms[self.page].draft.edit().expect("settings write")[self.row] = next;
                None
            }
            Kind::Select(choices) | Kind::Multi(choices) => {
                if choices.is_empty() {
                    return;
                }
                let cursor = choices
                    .iter()
                    .position(|c| value == &c.id)
                    .unwrap_or_default();
                Some(Editor::List {
                    cursor,
                    value: value.clone(),
                })
            }
            Kind::Text
            | Kind::Executable(_)
            | Kind::Color { .. }
            | Kind::Number { .. }
            | Kind::OptionalNumber { .. }
            | Kind::Decimal { .. } => {
                let text = if matches!(control.kind, Kind::Executable(_)) {
                    super::view::display_value(&control.kind, value)
                } else if value.is_null() {
                    String::new()
                } else {
                    value
                        .as_str()
                        .map(str::to_owned)
                        .unwrap_or_else(|| value.to_string())
                };
                let mut field = GridTextField::default();
                field.place(&text, 0, false);
                field.place(&text, text.len(), true);
                Some(Editor::Input { text, field })
            }
            Kind::Code => {
                let text = value
                    .as_str()
                    .unwrap_or_default()
                    .replace("\r\n", "\n")
                    .replace('\r', "\n");
                let mut field = GridTextField::with_limit(128 * 1024);
                field.place(&text, 0, false);
                Some(Editor::Code { text, field })
            }
        };
        self.error.clear();
        self.reveal = true;
    }

    pub(super) fn choices(&self) -> &[Choice] {
        match self.field().map(|field| &field.kind) {
            Some(Kind::Select(choices) | Kind::Multi(choices)) => choices,
            _ => &[],
        }
    }

    /// Toggle the pointed checklist item without dismissing the menu; single choice finishes immediately.
    fn choose(&mut self) {
        let Some(Editor::List { cursor, .. }) = self.editor.as_ref() else {
            return;
        };
        let Some(choice) = self.choices().get(*cursor).map(|choice| json!(choice.id)) else {
            return;
        };
        if matches!(self.field().map(|f| &f.kind), Some(Kind::Multi(_))) {
            if let Some(Editor::List { value, .. }) = &mut self.editor
                && let Some(list) = value.as_array_mut()
            {
                if let Some(i) = list.iter().position(|v| v == &choice) {
                    list.remove(i);
                } else {
                    list.push(choice);
                }
            }
        } else {
            self.finish_editor();
        }
    }

    /// Resolve an active editor once for the dirty indicator, preview and eventual commit.
    pub(super) fn editing_value(&self) -> Option<Result<Value, String>> {
        let editor = self.editor.as_ref()?;
        let field = self.field()?;
        let next = match (editor, &field.kind) {
            (Editor::Input { text, .. }, Kind::Executable(_)) => {
                let original = &self.forms[self.page].draft[self.row];
                if *text == super::view::display_value(&field.kind, original) {
                    original.clone()
                } else {
                    json!(text)
                }
            }
            (Editor::Input { text, .. }, kind) => {
                return Some(parse_input(kind, text).unwrap_or_else(|| Ok(json!(text))));
            }
            (Editor::Code { text, .. }, Kind::Code) => json!(text),
            (Editor::List { cursor, .. }, Kind::Select(choices)) => {
                json!(choices.get(*cursor)?.id)
            }
            (Editor::List { value, .. }, Kind::Multi(choices)) => {
                let selected = value.as_array().map(Vec::as_slice).unwrap_or_default();
                Value::Array(
                    choices
                        .iter()
                        .filter(|choice| selected.iter().any(|s| s == &choice.id))
                        .map(|choice| json!(choice.id))
                        .collect(),
                )
            }
            _ => return None,
        };
        Some(Ok(next))
    }

    /// Commit the active control into the page draft. Invalid numeric input keeps focus.
    pub(in crate::grid) fn invalid_input(&self) -> bool {
        self.editing_value().is_some_and(|value| value.is_err())
    }

    fn finish_editor(&mut self) -> bool {
        let next = match self.editing_value() {
            Some(Ok(value)) => value,
            Some(Err(error)) => {
                self.error = error;
                return false;
            }
            None => return self.editor.is_none(),
        };
        self.forms[self.page].draft.edit().expect("settings write")[self.row] = next;
        self.clear_editor();
        self.reveal = true;
        true
    }

    fn press(&mut self, button: Button) -> Option<Action> {
        match button {
            Button::Cancel => {
                self.clear_editor();
                Some(Action::Cancel)
            }
            Button::Reset | Button::Restore => {
                self.clear_editor();
                let form = &mut self.forms[self.page];
                for (field, draft) in form
                    .page
                    .fields
                    .iter()
                    .zip(form.draft.edit().expect("settings write").iter_mut())
                {
                    draft.clone_from(if matches!(button, Button::Reset) {
                        &field.default
                    } else {
                        &field.value
                    });
                }
                None
            }
            Button::Apply | Button::Confirm if self.finish_editor() => {
                Some(if matches!(button, Button::Apply) {
                    Action::Apply
                } else {
                    Action::Confirm
                })
            }
            _ => None,
        }
    }

    /// Resolve visible buttons and rows without changing the form.
    pub(in crate::grid) fn hit(
        &self,
        point: Point<Pixels>,
        area: Rect,
        metrics: Metrics,
        spacing: &TextSpacing,
        key: &Legend,
    ) -> Option<Intent> {
        let (col, row) = metrics.cell(point);
        if self.confirming_cleanup() {
            return self
                .confirmation_click(area, col, row, spacing, key)
                .map(Intent::Host);
        }
        if !area.contains(col, row) {
            return None;
        }
        let layout = self.split.layout(area, spacing, key);
        if let Some(menu) = self.selector_layout(layout.body)
            && menu.contains(point, metrics)
        {
            return menu
                .hit(point, metrics, self.selector_scroll.y().position())
                .map(|index| Intent::Choose(Some(index)));
        }
        if layout.form.contains(col, row) {
            if let Some(action) =
                GridButtonRow::hit_at(&layout.navigation, col - layout.form.x, row - layout.form.y)
            {
                return Some(Intent::Host(action));
            }
            if let Some(button) =
                GridButtonRow::hit_at(&layout.buttons, col - layout.form.x, row - layout.form.y)
            {
                return Some(Intent::Button(button));
            }
        }
        if layout.tree.contains(col, row) {
            return self
                .visible
                .hit(
                    layout.tree.pixels(metrics),
                    point,
                    metrics.lh,
                    self.tree_scroll.y().position(),
                )
                .map(|hit| Intent::Node(hit.id));
        }
        if !layout.body.contains(col, row) {
            return None;
        }
        if let Some((index, window)) = self.code_window(area)
            && window.bounds().contains(col, row)
        {
            let body = window.body();
            if !body.contains(col, row) {
                return Some(Intent::Field(index, false));
            }
            let line = view::hit_row(point, body, metrics, &self.code_scroll);
            let x = f32::from(point.x - body.pixels(metrics).origin.x) / metrics.cw;
            return Some(Intent::Caret(index, Some(line), x));
        }
        let index = view::hit_row(point, layout.body, metrics, &self.form_scroll);
        match self.body_rows().get(index) {
            Some(view::BodyRow::ExecutableActions(field)) => {
                let slots = view::executable_slots(layout.body.w, spacing, key);
                Some(
                    GridButtonRow::hit(&slots, col - layout.body.x)
                        .map(|action| Intent::Executable(*field, action))
                        .unwrap_or(Intent::Field(*field, false)),
                )
            }
            Some(view::BodyRow::Field(field)) => {
                let form = view::form_row(layout.body.w);
                let column = col - layout.body.x;
                if *field == self.row && self.accepts_text() {
                    if column < form.input().start {
                        return None;
                    }
                    let x = f32::from(point.x - layout.body.pixels(metrics).origin.x) / metrics.cw;
                    Some(Intent::Caret(*field, None, form.input_offset(x)))
                } else {
                    Some(Intent::Field(
                        *field,
                        form.value().contains(&column) && self.editable(*field),
                    ))
                }
            }
            _ => self.editor.is_some().then_some(Intent::Finish),
        }
    }

    pub(in crate::grid) fn wheel_target(
        &self,
        point: Point<Pixels>,
        area: Rect,
        metrics: Metrics,
    ) -> Option<Region> {
        let (col, row) = metrics.cell(point);
        let (tree, body) = self.split.pane_bounds(area);
        if self
            .selector_layout(body)
            .is_some_and(|menu| menu.contains(point, metrics))
        {
            Some(Region::Selector)
        } else if tree.contains(col, row) {
            Some(Region::Tree)
        } else if self
            .code_window(area)
            .is_some_and(|(_, window)| window.bounds().contains(col, row))
        {
            Some(Region::Code)
        } else if body.contains(col, row) {
            Some(Region::Form)
        } else {
            None
        }
    }

    fn scroll_extent(&self, region: Region, area: Rect) -> Option<(usize, usize, usize)> {
        let (tree, body) = self.split.pane_bounds(area);
        Some(match region {
            Region::Tree => (0, tree.h, self.visible.len()),
            Region::Form => (1, body.h, self.body_rows().len()),
            Region::Selector => (2, self.selector_layout(body)?.rows.h, self.choices().len()),
            Region::Code => {
                let (index, window) = self.code_window(area)?;
                (3, window.body().h, self.code_line_count(index))
            }
        })
    }

    fn scroll(&mut self, region: Region, rows: f32, area: Rect, now: f64) {
        let Some((side, height, count)) = self.scroll_extent(region, area) else {
            return;
        };
        self.wheel_remainder[side] += rows;
        let whole = self.wheel_remainder[side].trunc() as isize;
        self.wheel_remainder[side] -= whole as f32;
        self.reveal = false;
        let scroll = match side {
            0 => &mut self.tree_scroll,
            1 => &mut self.form_scroll,
            2 => &mut self.selector_scroll,
            _ => &mut self.code_scroll,
        };
        scroll
            .y_mut()
            .track_rows(ScrollInput::Wheel(whole), None, height, count, now);
    }

    pub(in crate::grid) fn scrolling(&self) -> bool {
        self.tree_scroll.is_active()
            || self.form_scroll.is_active()
            || self.selector_scroll.is_active()
            || self.code_scroll.is_active()
    }

    /// Keep the focused row in view after navigation, advancing the selector within its own clip.
    pub(in crate::grid) fn advance(&mut self, area: Rect, now: f64) {
        let (tree, body) = self.split.pane_bounds(area);
        let tree_at = self.visible.position(self.tree_row).unwrap_or(0);
        let body_rows = self.body_rows();
        let form_at = body_rows
            .iter()
            .position(|item| *item == view::BodyRow::Field(self.row))
            .unwrap_or(0);
        let code = self.code_window(area).map(|(index, window)| {
            (
                self.code_caret_line()
                    .unwrap_or(self.code_scroll.y().target()),
                window.body().h,
                self.code_line_count(index),
            )
        });
        let track = |scroll: &mut GridView, at: usize, height: usize, len: usize| {
            let input = if self.reveal {
                ScrollInput::Reveal
            } else {
                ScrollInput::Advance
            };
            scroll
                .y_mut()
                .track_rows(input, self.reveal.then_some(at), height, len, now);
        };
        track(&mut self.tree_scroll, tree_at, tree.h, self.visible.len());
        track(&mut self.form_scroll, form_at, body.h, body_rows.len());
        if let Some((at, height, count)) = code {
            track(&mut self.code_scroll, at, height, count);
        }
        if let Some(Editor::List { cursor, .. }) = self.editor {
            if let Some(menu) = self.selector_layout(body) {
                let count = self.choices().len();
                track(&mut self.selector_scroll, cursor, menu.rows.h, count);
            } else {
                // The anchor may temporarily be offscreen. A manual form scroll keeps the
                // selection intact, and a keyboard reveal resumes when the field comes into view.
                self.selector_scroll.y_mut().advance(now);
                self.reveal &= self.form_scroll.is_active();
                return;
            }
        }
        self.reveal = false;
    }
}
