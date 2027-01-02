//! Native Vim, tree, button and menu input with semantic guest callbacks.
use super::*;
use crate::grid::windows::editor::file_surface::FileSurface;
enum EditorInput<'a> {
    Grammar(&'a Keystroke),
    Command(nanobug::vim::EditorCommand),
}

impl NativePanel {
    /// `focus` is the live input owner. The guest's requested focus may lag and
    /// prepare_action already cleared local_focus (the pending navigation intent).
    pub(in crate::grid) fn selected_checkbox(
        &self,
        pane: &str,
        action: &str,
        argument: &Value,
    ) -> bool {
        self.selected_row(pane, argument)
            && self.frame.panes.iter().any(|entry| {
                entry.id == pane
                    && entry
                        .bindings
                        .iter()
                        .any(|binding| binding.key == "Checkbox" && binding.action == action)
            })
    }

    /// Identify a standalone list cursor report, never an activation or a focus change.
    pub(in crate::grid) fn checkbox_cursor_report(
        &self,
        pane: &str,
        action: &str,
        argument: &Value,
    ) -> bool {
        if self.frame.closed || !self.selected_row(pane, argument) {
            return false;
        }
        let Some(entry) = self.frame.panes.iter().find(|entry| entry.id == pane) else {
            return false;
        };
        let Content::List { rows, .. } = &entry.content else {
            return false;
        };
        // Do not rescan every row on the input thread. Use the existing navigation index.
        nanobug::plugins::session::checkbox_cursor_callback(entry, action)
            && self.frame.list_snapshots.get(pane).is_some_and(|snapshot| {
                argument["rows_revision"].as_u64() == Some(snapshot.revision)
            })
            && self.panes.get(pane).is_some_and(|state| {
                let rows = state.visible_rows(rows);
                state
                    .selected_index(rows)
                    .and_then(|index| rows.get(index))
                    .is_some_and(|row| !row.disabled && argument["id"].as_str() == Some(&row.id))
            })
    }

    fn selected_row(&self, pane: &str, argument: &Value) -> bool {
        self.focus == pane
            && !self.menu_open()
            && !self.locked_panes.contains(pane)
            && self
                .areas
                .get(pane)
                .is_some_and(|area| area.w > 0 && area.h > 0)
            && !self.frame.selection_groups.contains_key(pane)
            && self
                .panes
                .get(pane)
                .and_then(|state| state.selected.as_deref())
                .is_some_and(|id| argument.get("id").and_then(Value::as_str) == Some(id))
    }

    /// Tab cycles in reading order. Directional keys stop at the edge of the layout.
    pub(in crate::grid) fn step_focus(
        &mut self,
        direction: &str,
        spacing: &TextSpacing,
    ) -> Vec<Effect> {
        let Some(destination) = self.focus_target(direction) else {
            return vec![];
        };
        if matches!(direction, "left" | "right") {
            self.transfer_comparison_caret(&destination, spacing);
        }
        self.focus_pane(destination)
    }

    fn focus_target(&self, token: &str) -> Option<String> {
        let visible = self
            .areas
            .iter()
            .filter(|(_, area)| area.w > 0 && area.h > 0)
            // A toolbar painted in a frame title is not a separate focus stop.
            .filter(|(id, _)| {
                !self
                    .frames
                    .iter()
                    .any(|frame| frame.toolbar.as_ref() == Some(*id))
            });
        let (dx, dy) = match token {
            "left" => (-1, 0),
            "right" => (1, 0),
            "down" => (0, 1),
            "up" => (0, -1),
            "next" | "previous" => {
                let mut panes = visible.collect::<Vec<_>>();
                if panes.is_empty() {
                    return None;
                }
                panes.sort_by_key(|(_, area)| (area.x, area.y));
                let index = panes
                    .iter()
                    .position(|(id, _)| *id == &self.focus)
                    .unwrap_or(0);
                let next = if token == "previous" {
                    (index + panes.len() - 1) % panes.len()
                } else {
                    (index + 1) % panes.len()
                };
                return Some(panes[next].0.clone());
            }
            _ => return None,
        };

        // The footer is inset inside its owner's frame. Give it a separate vertical span.
        let bounds = |id: &str, mut rect: Rect| {
            if dy != 0
                && let Some(footer) = self.footers.get(id).and_then(|id| self.areas.get(id))
                && footer.w > 0
                && footer.h > 0
            {
                rect.h = footer.y.saturating_sub(rect.y);
            }
            rect
        };
        let current = bounds(&self.focus, *self.areas.get(&self.focus)?);
        visible
            .filter_map(|(id, &rect)| Some((current.neighbor_score(bounds(id, rect), dx, dy)?, id)))
            .min()
            .map(|(_, id)| id.clone())
    }

    /// Local focus moves independently from the guest's selected accordion section.
    pub(super) fn focus_pane(&mut self, id: String) -> Vec<Effect> {
        if self.focus == id {
            return Vec::new();
        }
        self.list_press = None;
        if let Some(editor) = self.editor_mut() {
            editor.composition_mut().clear();
        }
        self.focus = id.clone();
        self.local_focus = Some(id.clone());
        self.frame
            .panes
            .iter()
            .find(|pane| pane.id == id)
            .and_then(|pane| pane.on_focus.clone())
            .map(|action| {
                vec![Effect::Action {
                    pane: id.clone(),
                    action,
                    argument: json!({"pane":id}),
                }]
            })
            .unwrap_or_default()
    }

    /// A host-owned panel can route its own shortcuts and retain only the editor's input grammar.
    pub(in crate::grid) fn editor_input(
        &mut self,
        key: &Keystroke,
        spacing: &TextSpacing,
        directory: &Path,
        now: f64,
    ) -> Vec<Effect> {
        self.apply_editor_input(EditorInput::Grammar(key), spacing, directory, now)
    }

    pub(in crate::grid) fn editor_command(
        &mut self,
        command: nanobug::vim::EditorCommand,
        spacing: &TextSpacing,
        directory: &Path,
        now: f64,
    ) -> Vec<Effect> {
        self.apply_editor_input(EditorInput::Command(command), spacing, directory, now)
    }

    fn apply_editor_input(
        &mut self,
        input: EditorInput<'_>,
        spacing: &TextSpacing,
        directory: &Path,
        now: f64,
    ) -> Vec<Effect> {
        self.list_press = None;
        if self.menu_open() || self.locked_panes.contains(&self.focus) {
            return vec![];
        }
        let area = self.editor_area(&self.focus).unwrap_or_default();
        if let Some(editor) = self
            .panes
            .get_mut(&self.focus)
            .and_then(|state| state.editor.as_mut())
        {
            let revision = editor.vim().doc.revision;
            let yank = editor.register().yank_revision();
            let result = match input {
                EditorInput::Grammar(key) => editor.key(key, area, spacing, directory, false),
                EditorInput::Command(command) => {
                    Some(editor.execute_vim_command(command, area, spacing, directory))
                }
            };
            let save = result.as_ref().is_some_and(|result| {
                matches!(
                    result.edit.action,
                    nanobug::vim::Action::Save(None)
                        | nanobug::vim::Action::WriteFile {
                            name: None,
                            force: false,
                            close: false
                        }
                )
            });
            let rows = result
                .as_ref()
                .and_then(|result| result.view_top)
                .map_or(ScrollInput::Reveal, ScrollInput::Position);
            let columns = result
                .as_ref()
                .and_then(|result| result.view_left)
                .map_or(ScrollInput::Reveal, ScrollInput::Position);
            let clipboard =
                (editor.register().yank_revision() != yank).then(|| editor.register().text.clone());
            let mut effects = self.changed_effects(revision);
            if save && self.writable_binding().is_some() {
                effects.push(Effect::Save);
            }
            if let Some(text) = clipboard {
                effects.push(Effect::Clipboard(text));
            }
            self.synchronize_comparison_folds();
            self.advance(spacing, rows, columns, now);
            return effects;
        }
        vec![]
    }

    pub(super) fn context_action(&self, action: &str) -> bool {
        self.frame
            .panes
            .iter()
            .find(|pane| pane.id == self.focus)
            .is_some_and(|pane| {
                pane.bindings
                    .iter()
                    .any(|binding| binding.key == "ContextMenu" && binding.action == action)
            })
    }

    /// Build callback context without confusing cursor selection and persistent checks.
    pub(super) fn argument(&self, action: &str, supplied: Value) -> Value {
        let mut argument = self.callback_argument(
            supplied,
            !self.frame.metadata_actions.iter().any(|id| id == action),
        );
        if self.context_action(action) {
            self.attach_selection(&mut argument);
        }
        argument
    }

    /// Include source text only for content actions; read-only navigation needs bounded metadata.
    pub(super) fn callback_argument(&self, supplied: Value, include_text: bool) -> Value {
        let mut argument = supplied.as_object().cloned().unwrap_or_default();
        argument.insert("pane".into(), self.focus.clone().into());
        argument.insert("focus".into(), self.focus().into());
        argument.insert("focus_revision".into(), self.frame.focus_revision.into());
        if let Some(state) = self.panes.get(&self.focus) {
            if let Some(snapshot) = self.frame.list_snapshots.get(&self.focus) {
                argument.insert("rows_revision".into(), snapshot.revision.into());
            }
            if let Some(id) = &state.selected {
                argument.insert("selected".into(), id.clone().into());
                argument.insert("id".into(), id.clone().into());
            }
            if let Some(editor) = &state.editor {
                let vim = editor.vim();
                argument.insert(
                    "document".into(),
                    state.document.as_ref().map(|(id, _)| id.clone()).into(),
                );
                argument.insert(
                    "document_id".into(),
                    state.document.as_ref().map(|(id, _)| id.clone()).into(),
                );
                argument.insert("document_revision".into(), vim.doc.revision.into());
                if include_text {
                    argument.insert("text".into(), vim.doc.text.clone().into());
                }
                {
                    let selection = vim
                        .selection()
                        .unwrap_or(vim.doc.cursor..vim.doc.cursor.saturating_add(1));
                    let first = vim.doc.location(selection.start).0;
                    let last = vim
                        .doc
                        .location(selection.end.saturating_sub(1).max(selection.start))
                        .0
                        + 1;
                    argument.insert("lines".into(), json!([first, last]));
                    // A comparison fold header represents many rows, never an invented source line.
                    argument.insert("fold_placeholder".into(), json!(self.frame.panes.iter().any(|pane|
                        pane.id==self.focus&&matches!(&pane.content,Content::Text{document}
                            if document.presentation.unchanged_folding.is_some()&&vim.doc.folded_end_row(first).is_some()))));
                }
            }
        }
        Value::Object(argument)
    }

    pub(in crate::grid) fn focused_surface(&self) -> Option<&FileSurface> {
        if self.menu_open()
            || self.locked_panes.contains(&self.focus)
            || self.content_area(&self.focus).is_none()
        {
            return None;
        }
        self.panes.get(&self.focus)?.surface.as_ref()
    }

    pub(in crate::grid) fn focused_surface_mut(&mut self) -> Option<&mut FileSurface> {
        self.focused_surface()?;
        self.panes.get_mut(&self.focus)?.surface.as_mut()
    }

    /// Only v1 providers without command declarations receive raw keys.
    pub(in crate::grid) fn forward_image_key(&mut self, key: &Keystroke) -> bool {
        if self.menu_open()
            || self.locked_panes.contains(&self.focus)
            || key.modifiers.control
            || key.modifiers.alt
            || key.modifiers.platform
        {
            return false;
        }
        let Some(surface) = self
            .panes
            .get_mut(&self.focus)
            .and_then(|state| state.surface.as_mut())
        else {
            return false;
        };
        surface.legacy_key(normal_character(key).as_deref().unwrap_or(&key.key));
        true
    }

    /// Send confirmed text through native Vim and expose only actual document changes.
    pub(in crate::grid) fn text(&mut self, text: &str) -> Vec<Effect> {
        self.insert_text(text, false)
    }

    /// Clipboard text bypasses typed mappings while retaining the editor's native paste semantics.
    pub(in crate::grid) fn paste(&mut self, text: &str) -> Vec<Effect> {
        self.insert_text(text, true)
    }

    fn insert_text(&mut self, text: &str, paste: bool) -> Vec<Effect> {
        if self.locked_panes.contains(&self.focus) {
            return Vec::new();
        }
        let Some(editor) = self
            .editor_mut()
            .filter(|editor| editor.vim().accepts_text())
        else {
            return Vec::new();
        };
        let revision = editor.vim().doc.revision;
        editor.composition_mut().clear();
        editor.edit(|vim, register| {
            let text = text.replace("\r\n", "\n");
            if paste {
                vim.paste_text(&text, register)
            } else {
                vim.commit_text(&text, register)
            }
        });
        self.synchronize_comparison_folds();
        self.changed_effects(revision)
    }

    /// Preserve the draft in the existing Session store before notifying the guest.
    pub(in crate::grid) fn finish_editor_command(&mut self, previous: u64) -> Vec<Effect> {
        self.synchronize_comparison_folds();
        self.changed_effects(previous)
    }

    fn changed_effects(&mut self, previous: u64) -> Vec<Effect> {
        if self
            .editor()
            .is_none_or(|editor| editor.vim().doc.revision == previous)
        {
            return Vec::new();
        }
        self.refresh_edited_projection();
        let editor = self.editor().expect("edited native document");
        let Some(pane) = self.frame.panes.iter().find(|pane| pane.id == self.focus) else {
            return Vec::new();
        };
        let Content::Text { document } = &pane.content else {
            return Vec::new();
        };
        let mut effects = Vec::new();
        if document.draft {
            effects.push(Effect::Draft(editor.vim().doc.text.clone()));
        }
        if let Some(action) = &document.on_change {
            effects.push(Effect::Action {
                pane: pane.id.clone(),
                action: action.clone(),
                argument: self.callback_argument(Value::Null, true),
            });
        }
        effects
    }

    /// Hit-test native rectangles, preserving a double click's first row across reflow or scrolling.
    pub(in crate::grid) fn press(
        &mut self,
        position: Point<Pixels>,
        click_count: usize,
        metrics: Metrics,
        spacing: &TextSpacing,
        now: f64,
    ) -> Vec<Effect> {
        if let Some(effects) = self.relocated_double_click(position, click_count, metrics) {
            return effects;
        }
        let (x, y) = metrics.cell(position);
        if self.context_open() {
            return self.context_press(position, metrics, spacing);
        }
        if self.menu_open() {
            let area = self.menu_area();
            if area.contains(x, y) && y > area.y && y < area.y + area.h - 1 {
                let row = (f32::from(position.y)
                    - f32::from(metrics.at(0., (area.y + 1) as f32).y))
                    / metrics.lh;
                let index = GridList::scrolled(
                    self.frame.menu.as_ref().map_or(0, |menu| menu.items.len()),
                    area.h.saturating_sub(2),
                    self.menu_scroll.y().position(),
                )
                .hit(row);
                if let Some(item) = self
                    .frame
                    .menu
                    .as_ref()
                    .and_then(|menu| menu.items.get(index?))
                    .filter(|item| !item.disabled)
                {
                    let effect = Effect::Action {
                        pane: "@menu".into(),
                        action: item.action.clone(),
                        argument: self.argument(&item.action, item.argument.clone()),
                    };
                    self.menu_dismissed = true;
                    return vec![effect];
                }
            }
            return Vec::new();
        }
        let Some(id) = self.pane_at(x, y) else {
            return Vec::new();
        };
        let area = self.pane_area(&id).unwrap();
        let editor_area = self.editor_area(&id).unwrap_or(area);
        // Clicking the stroke beside a title action must not steal focus from the list.
        let mut effects = if self.frame.frame_toolbars.contains_key(&id) {
            Vec::new()
        } else {
            self.focus_pane(id.clone())
        };
        let body = self.body_area(&id).unwrap_or_default();
        let pane = self.frame.panes.iter().find(|pane| pane.id == id).unwrap();
        if let Content::Buttons { items } = &pane.content {
            if !body.contains(x, y) {
                return effects;
            }
            let slots =
                buttons(items, &self.assigned_keys).trailing(0..body.w, 0..body.h, 1, spacing);
            if let Some(index) = BorrowedButtonRow::hit_at(&slots, x - body.x, y - body.y)
                .filter(|index| !items[*index].disabled)
            {
                effects.push(Effect::Action {
                    pane: id,
                    action: items[index].action.clone(),
                    argument: self.argument(&items[index].action, items[index].argument.clone()),
                });
            }
            return effects;
        }
        // A collapsed bordered pane can gain focus, but has no text hit target yet.
        if area.h <= 2 && !self.inline.contains(&id) {
            return effects;
        }
        let bounds = self.content_area(&id).map(|area| area.pixels(metrics));
        let state = self.panes.get_mut(&id).unwrap();
        if let Some(surface) = &mut state.surface {
            if let Some(bounds) =
                bounds.filter(|b| b.contains(&position) && surface.matches_painted_bounds(*b))
            {
                let local = position - bounds.origin;
                surface.press([local.x.into(), local.y.into()]);
            }
            return effects;
        }
        if body.contains(x, y)
            && let Some(editor) = &mut state.editor
        {
            editor.press(position, editor_area, metrics, spacing);
        }
        if let Content::List {
            rows, on_select, ..
        } = &pane.content
        {
            if !body.contains(x, y) {
                return effects;
            }
            let rows = state.visible_rows(rows);
            let hit = if let Some(tree) = &state.tree {
                tree.hit(
                    body.pixels(metrics),
                    position,
                    metrics.lh,
                    state.scroll.y().position(),
                )
                .map(|hit| hit.id)
            } else {
                let list = GridList::scrolled(rows.len(), body.h, state.scroll.y().position());
                let row = (f32::from(position.y) - f32::from(metrics.at(0., body.y as f32).y))
                    / metrics.lh;
                list.hit(row)
            };
            if let Some(index) = hit.filter(|index| *index < rows.len()) {
                let same_row = state.selected.as_deref() == Some(rows[index].id.as_str());
                state.selected = Some(rows[index].id.clone());
                let checkbox_hit = state
                    .tree
                    .as_ref()
                    .and_then(|tree| tree.visible_rows(index, 1).next())
                    .and_then(|(_, tree)| checkbox::columns(body.w, &rows[index], &tree, spacing))
                    .is_some_and(|columns| columns.contains(&x.saturating_sub(body.x)));
                if checkbox_hit {
                    self.list_press = None;
                    GridList::follow(&mut state.scroll, rows.len(), body.h, index, now);
                    // A control click must not also expand a directory or activate a file.
                    if click_count == 1
                        && !rows[index].disabled
                        && let Some(binding) = pane
                            .bindings
                            .iter()
                            .find(|binding| binding.key == "Checkbox")
                    {
                        effects.push(Effect::Action {
                            pane: id,
                            action: binding.action.clone(),
                            argument: self.argument(&binding.action, binding.argument.clone()),
                        });
                    }
                    return effects;
                }
                if click_count == 1 && !rows[index].disabled {
                    self.list_press = pane
                        .bindings
                        .iter()
                        .find(|binding| binding.key == "DoubleClick")
                        .map(|binding| {
                            click::ListPress::new(
                                &id,
                                &rows[index].id,
                                position,
                                body,
                                state.scroll.y().position(),
                                binding,
                            )
                        });
                }
                GridList::follow(&mut state.scroll, rows.len(), body.h, index, now);
                let binding = (click_count == 2 && same_row)
                    .then(|| {
                        pane.bindings
                            .iter()
                            .find(|binding| binding.key == "DoubleClick")
                    })
                    .flatten()
                    .or_else(|| pane.bindings.iter().find(|binding| binding.key == "Click"));
                if !rows[index].disabled
                    && let Some(action) = binding
                        .map(|binding| &binding.action)
                        .or(on_select.as_ref())
                {
                    effects.push(Effect::Action {
                        pane: id,
                        action: action.clone(),
                        argument: self.argument(
                            action,
                            binding.map_or(Value::Null, |binding| binding.argument.clone()),
                        ),
                    });
                }
            }
        }
        effects
    }
}
/// Adjacent differently coloured lines belong to one navigable change block.
pub(super) fn difference_starts(marks: &[nanobug_plugin_sdk::panel::LineMark]) -> Vec<usize> {
    let mut ranges = marks
        .iter()
        .filter(|mark| mark.start < mark.end)
        .map(|mark| (mark.start, mark.end))
        .collect::<Vec<_>>();
    ranges.sort_unstable();
    let mut starts = Vec::new();
    let mut end = None;
    for (start, next) in ranges {
        if end.is_none_or(|previous| start > previous) {
            starts.push(start);
        }
        end = Some(end.unwrap_or(0).max(next));
    }
    starts
}
