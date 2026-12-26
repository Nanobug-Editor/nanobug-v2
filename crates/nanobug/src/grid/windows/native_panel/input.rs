//! Native Vim, tree, button and menu input with semantic guest callbacks.
use super::*;
impl NativePanel {
    /// Tab cycles in reading order. Directional keys stop at the edge of the layout.
    fn focus_target(&self, token: &str) -> Option<String> {
        let visible = self.areas.iter()
            .filter(|(_, area)| area.w > 0 && area.h > 0)
            // A toolbar painted in a frame title is not a separate focus stop.
            .filter(|(id, _)| !self.frames.iter().any(|frame| frame.toolbar.as_ref() == Some(*id)));
        let (dx, dy) = match token {
            "Ctrl+h" => (-1, 0),
            "Ctrl+l" => (1, 0),
            "Ctrl+j" => (0, 1),
            "Ctrl+k" => (0, -1),
            "Tab" | "Shift+Tab" => {
                let mut panes = visible.collect::<Vec<_>>();
                if panes.is_empty() {
                    return None;
                }
                panes.sort_by_key(|(_, area)| (area.x, area.y));
                let index = panes.iter().position(|(id, _)| *id == &self.focus).unwrap_or(0);
                let next = if token == "Shift+Tab" {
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
                && footer.w > 0 && footer.h > 0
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
    fn focus_pane(&mut self, id: String) -> Vec<Effect> {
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

    /// Build callback context without confusing cursor selection and persistent checks.
    pub(super) fn argument(&self, action: &str, supplied: Value) -> Value {
        let mut argument=self.callback_argument(supplied, !self.frame.metadata_actions.iter().any(|id| id == action));
        if self.frame.panes.iter().find(|pane|pane.id==self.focus).is_some_and(|pane|
            pane.bindings.iter().any(|binding|binding.key=="ContextMenu" && binding.action==action)) {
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
                    let selection=vim.selection().unwrap_or(vim.doc.cursor..vim.doc.cursor.saturating_add(1));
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

    /// Handle native pane keys; editor modal commands run before pane commands where applicable.
    pub(super) fn key_inner(
        &mut self,
        key: &Keystroke,
        spacing: &TextSpacing,
        directory: &Path,
        now: f64,
    ) -> Vec<Effect> {
        self.list_press = None;
        let token = key_token(key);
        if token=="Ctrl+s" && self.panes.get(&self.focus).is_some_and(|state|state.bound_handle.is_some())
            && self.frame.panes.iter().any(|pane|pane.id==self.focus && matches!(&pane.content,Content::Text{document} if !document.read_only)) {
            if self.locked_panes.contains(&self.focus) { return Vec::new(); }
            let result=self.editor_mut().map(|editor|editor.save(0,None,false));
            if let Some(Err(error))=result {self.error=Some(format!("保存失败：{error:#}"));}
            return Vec::new();
        }
        if self.context_open() { return self.context_key(&token, spacing, now); }
        if self.menu_open() {
            let menu = self.frame.menu.as_ref().unwrap();
            if let Some(item) = menu.items.iter().find(|item| {
                !item.disabled && GridShortcut::localized_button(&item.label).matches(&token)
            }) {
                let effect = Effect::Action {
                    pane: "@menu".into(),
                    action: item.action.clone(),
                    argument: self.argument(&item.action, item.argument.clone()),
                };
                self.menu_dismissed = true;
                return vec![effect];
            }
            match token.as_str() {
                "j" | "Down" => {
                    self.menu_selected =
                        (self.menu_selected + 1).min(menu.items.len().saturating_sub(1))
                }
                "k" | "Up" => self.menu_selected = self.menu_selected.saturating_sub(1),
                "Home" => self.menu_selected = 0,
                "End" => self.menu_selected = menu.items.len().saturating_sub(1),
                "Escape" => {
                    self.menu_dismissed = true;
                    return menu
                        .on_close
                        .as_ref()
                        .map(|action| {
                            vec![Effect::Action {
                                pane: "@menu".into(),
                                action: action.clone(),
                                argument: Value::Null,
                            }]
                        })
                        .unwrap_or_default();
                }
                "Enter" => {
                    if let Some(item) = menu
                        .items
                        .get(self.menu_selected)
                        .filter(|item| !item.disabled)
                    {
                        self.menu_dismissed = true;
                        return vec![Effect::Action {
                            pane: "@menu".into(),
                            action: item.action.clone(),
                            argument: self.argument(&item.action, item.argument.clone()),
                        }];
                    }
                }
                _ => {}
            }
            let area = self.menu_area();
            GridList::follow(
                &mut self.menu_scroll,
                self.frame.menu.as_ref().map_or(0, |menu| menu.items.len()),
                area.h.saturating_sub(2),
                self.menu_selected,
                now,
            );
            return Vec::new();
        }
        let locked = self.locked_panes.contains(&self.focus);
        if !locked && self.comparison_fold_key(&token, spacing, now) { return Vec::new(); }
        let normal = locked
            || self.editor().is_none_or(|editor| {
                matches!(
                    editor.vim().mode,
                    Mode::Normal | Mode::Visual | Mode::VisualLine
                )
            });
        // A pane can opt out of default navigation without a guest round trip.
        if normal && self.frame.panes.iter().find(|pane| pane.id == self.focus)
            .is_some_and(|pane| pane.bindings.iter().any(|binding|
                binding.action == "@ignore" && binding.key == token))
        {
            return Vec::new();
        }
        // Match ordinary editor resizing only in browsing/Normal mode, before Vim consumes arrows.
        if self.editor().is_none_or(|editor| editor.vim().mode == Mode::Normal)
            && key.modifiers.control && !key.modifiers.shift && !key.modifiers.alt
            && !key.modifiers.platform && !key.modifiers.function
            && matches!(key.key.as_str(), "left" | "right")
        {
            self.difference_prefix = None;
            if self.resize_columns(if key.key == "right" { 2 } else { -2 }) {
                self.advance(spacing, ScrollInput::Advance, ScrollInput::Reveal, now);
            }
            return Vec::new();
        }
        if normal
            && matches!(
                token.as_str(),
                "Tab" | "Shift+Tab" | "Ctrl+h" | "Ctrl+l" | "Ctrl+j" | "Ctrl+k"
            )
        {
            let Some(destination) = self.focus_target(&token) else {
                return Vec::new();
            };
            if matches!(token.as_str(), "Ctrl+h" | "Ctrl+l") {
                self.transfer_comparison_caret(&destination, spacing);
            }
            return self.focus_pane(destination);
        }
        let Some(pane) = self.frame.panes.iter().find(|pane| pane.id == self.focus) else {
            return Vec::new();
        };
        if normal && self.panes.get(&pane.id).is_some_and(|state| state.editor.is_some())
            && let Content::Text { document } = &pane.content
            && !document.presentation.marks.is_empty()
        {
            if let Some(prefix) = self.difference_prefix.take() {
                if token == "c" {
                    let editor = self
                        .panes
                        .get_mut(&pane.id)
                        .and_then(|state| state.editor.as_mut())
                        .unwrap();
                    let row = editor.vim().doc.location(editor.vim().doc.cursor).0;
                    let starts = difference_starts(&document.presentation.marks);
                    let destination = if prefix == ']' {
                        starts.into_iter().find(|line| *line > row)
                    } else {
                        starts.into_iter().rev().find(|line| *line < row)
                    };
                    if let Some(line) = destination
                        && let Some(offset) = editor.vim().doc.starts.get(line).copied()
                    {
                        editor.jump_to(offset);
                    }
                    self.advance(spacing, ScrollInput::Reveal, ScrollInput::Reveal, now);
                    return Vec::new();
                }
                if let Ok(previous) = Keystroke::parse(if prefix == '[' { "[" } else { "]" }) {
                    let area = self.editor_area(&pane.id).unwrap_or_default();
                    if let Some(editor) = self
                        .panes
                        .get_mut(&pane.id)
                        .and_then(|state| state.editor.as_mut())
                    {
                        editor.key(&previous, area, spacing, directory, false);
                    }
                }
            } else if matches!(token.as_str(), "[" | "]") {
                self.difference_prefix = token.chars().next();
                return Vec::new();
            }
        }
        if normal
            && let Content::Buttons { items } = &pane.content
            && let Some(index) = buttons(items)
                .key(&token)
                .filter(|index| !items[*index].disabled)
        {
            return vec![Effect::Action {
                pane: pane.id.clone(),
                action: items[index].action.clone(),
                argument: self.argument(&items[index].action, items[index].argument.clone()),
            }];
        }
        if normal {
            let mut binding = pane.bindings.iter().find(|binding| binding.key == token);
            // Only the source's declared bindings participate. Do not capture Vim counts
            // or case-fold unrelated commands such as s/S.
            if token.len() == 1
                && let Some(candidate) = binding.or_else(|| {
                    pane.bindings.iter().find(|b| b.key.eq_ignore_ascii_case(&token))
                })
                && let Some(target) = self.frame.panes.iter().find(|target| {
                    title_shortcut(target).is_some_and(|(key, declared)| {
                        key.matches(&token) && declared == candidate
                    })
                })
            {
                if self.areas.get(&target.id).is_some_and(|area| area.w > 0 && area.h > 0) {
                    return self.focus_pane(target.id.clone());
                }
                // A retained pane in another layout must first be shown by the guest.
                self.local_focus = None;
                binding = Some(candidate);
            }
            if let Some(binding) = binding {
                if binding.action=="@comparison-append" {self.apply_nearest_hunk(true);return Vec::new();}
                return vec![Effect::Action {
                    pane: pane.id.clone(),
                    action: binding.action.clone(),
                    argument: self.argument(&binding.action, binding.argument.clone()),
                }];
            }
        }
        let area = self.editor_area(&self.focus).unwrap_or_default();
        let body = self.body_area(&self.focus).unwrap_or_default();
        if locked && token != "Escape" {
            return Vec::new();
        }
        if token != "Escape" && !key.modifiers.control && !key.modifiers.alt && !key.modifiers.platform
            && let Some(surface) = self.panes.get_mut(&self.focus).and_then(|state| state.surface.as_mut())
        {
            surface.key(normal_character(key).as_deref().unwrap_or(&key.key));
            return Vec::new();
        }
        if let Some(editor) = self
            .panes
            .get_mut(&self.focus)
            .and_then(|state| state.editor.as_mut())
        {
            if token != "Escape" || editor.vim().mode != Mode::Normal || editor.vim().awaiting_key()
            {
                let revision = editor.vim().doc.revision;
                let yank = editor.register().yank_revision();
                let result = editor.key(key, area, spacing, directory, false);
                if self.frame.panes.iter().any(|pane| {
                    pane.id == self.focus
                        && matches!(&pane.content, Content::Text { document }
                            if document.binding.is_some() && !document.read_only)
                }) && result.as_ref().is_some_and(|result| {
                    matches!(result.edit.action, nanobug::vim::Action::Save(None))
                }) && let Err(error) = editor.save(0, None, false)
                {
                    self.error = Some(format!("保存失败：{error:#}"));
                }
                let rows = result
                    .as_ref()
                    .and_then(|result| result.view_top)
                    .map_or(ScrollInput::Reveal, ScrollInput::Position);
                let columns = result
                    .as_ref()
                    .and_then(|result| result.view_left)
                    .map_or(ScrollInput::Reveal, ScrollInput::Position);
                let clipboard = (editor.register().yank_revision() != yank)
                    .then(|| editor.register().text.clone());
                let mut effects = self.changed_effects(revision);
                if let Some(text) = clipboard {
                    effects.push(Effect::Clipboard(text));
                }
                self.synchronize_comparison_folds();
                self.advance(spacing, rows, columns, now);
                return effects;
            }
        } else if let Content::List {
            rows,
            on_select,
            on_activate,
            ..
        } = &pane.content
        {
            let state = self.panes.get_mut(&pane.id).unwrap();
            let rows = state.visible_rows(rows);
            let selected = state.selected_index(rows).unwrap_or(0);
            if matches!(token.as_str(), "h" | "Left" | "Right")
                && let Some(tree) = &state.tree
            {
                // Explorer arrows expand the current directory or fold its nearest open ancestor.
                // Keep domain expansion in the guest, using the same activation callback as Enter.
                let target = match (token.as_str(), rows.get(selected).and_then(|row| row.expanded)) {
                    ("Right", Some(false)) | ("h" | "Left", Some(true)) => Some(selected),
                    ("Right", _) => None,
                    _ => tree.parent(selected),
                };
                let Some(target) = target.filter(|index| rows.get(*index)
                    .is_some_and(|row| row.expanded.is_some() && !row.disabled)) else { return Vec::new(); };
                state.selected = rows.get(target).map(|row| row.id.clone());
                GridList::follow(&mut state.scroll, rows.len(), body.h, target, now);
                return on_select.iter().filter(|_| target != selected).chain(on_activate.iter())
                    .map(|action| Effect::Action { pane:pane.id.clone(), action:action.clone(),
                        argument:self.argument(action, Value::Null) }).collect();
            }
            let delta = match token.as_str() {
                "j" | "Down" => Some(1),
                "k" | "Up" => Some(-1),
                "Home" | "g" => Some(-(selected as isize)),
                "End" | "G" => Some(rows.len() as isize),
                "Ctrl+d" | "PageDown" => Some(body.h.max(1) as isize),
                "Ctrl+u" | "PageUp" => Some(-(body.h.max(1) as isize)),
                _ => None,
            };
            if let Some(delta) = delta {
                let next = if rows.is_empty() {
                    None
                } else if let Some(tree) = &state.tree {
                    tree.offset(selected, delta)
                        .map(|index| index.min(rows.len() - 1))
                } else {
                    (!rows.is_empty())
                        .then(|| selected.saturating_add_signed(delta).min(rows.len() - 1))
                };
                let Some(next) = next else {
                    return Vec::new();
                };
                state.selected = rows.get(next).map(|row| row.id.clone());
                GridList::follow(&mut state.scroll, rows.len(), body.h, next, now);
                let pane_id = pane.id.clone();
                let mut effects = on_select
                    .as_ref()
                    .map(|action| {
                        vec![Effect::Action {
                            pane: pane.id.clone(),
                            action: action.clone(),
                            argument: self.argument(action, Value::Null),
                        }]
                    })
                    .unwrap_or_default();
                if delta > 0
                    && let Some(effect) = self.reach_end(&pane_id, now)
                {
                    effects.push(effect);
                }
                return effects;
            }
            if matches!(token.as_str(), "Enter" | "l")
                && rows.get(selected).is_some_and(|row| !row.disabled)
            {
                return on_activate
                    .as_ref()
                    .map(|action| {
                        vec![Effect::Action {
                            pane: pane.id.clone(),
                            action: action.clone(),
                            argument: self.argument(action, Value::Null),
                        }]
                    })
                    .unwrap_or_default();
            }
        }
        if token == "Escape" {
            let include_text = !matches!(&pane.content, Content::Text { document } if document.read_only);
            return self
                .frame
                .on_escape
                .as_ref()
                .map(|action| {
                    vec![Effect::Action {
                        pane: "@panel".into(),
                        action: action.clone(),
                        argument: self.callback_argument(Value::Null, include_text && !self.frame.metadata_actions.contains(action)),
                    }]
                })
                .unwrap_or_else(|| vec![Effect::Close]);
        }
        Vec::new()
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
        if self.context_open() { return self.context_press(position, metrics, spacing); }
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
        if self.hunk_press(position, metrics) { return Vec::new(); }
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
            if !body.contains(x, y) { return effects; }
            let slots = buttons(items).trailing(0..body.w, 0..body.h, 1, spacing);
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
            if let Some(bounds) = bounds.filter(|b| b.contains(&position) && surface.matches_painted_bounds(*b)) {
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
                let checkbox_hit = state.tree.as_ref()
                    .and_then(|tree| tree.visible_rows(index, 1).next())
                    .and_then(|(_, tree)| checkbox::columns(body.w, &rows[index], &tree, spacing))
                    .is_some_and(|columns| columns.contains(&x.saturating_sub(body.x)));
                if checkbox_hit {
                    self.list_press = None;
                    GridList::follow(&mut state.scroll, rows.len(), body.h, index, now);
                    // A control click must not also expand a directory or activate a file.
                    if click_count == 1 && !rows[index].disabled
                        && let Some(binding) = pane.bindings.iter().find(|binding| binding.key == "Checkbox") {
                        effects.push(Effect::Action { pane: id, action: binding.action.clone(),
                            argument: self.argument(&binding.action, binding.argument.clone()) });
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
                        argument: self.argument(action,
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

/// Shared command notation for plugin bindings and native Vim keys.
pub(super) fn key_token(key: &Keystroke) -> String {
    if key.modifiers.alt {
        return format!("{}Alt+{}{}", if key.modifiers.control { "Ctrl+" } else { "" },
            if key.modifiers.shift { "Shift+" } else { "" }, key.key);
    }
    if key.modifiers.control {
        return format!("Ctrl+{}", key.key);
    }
    match key.key.as_str() {
        "escape" => "Escape".into(),
        "enter" => "Enter".into(),
        "space" => "Space".into(),
        "tab" if key.modifiers.shift => "Shift+Tab".into(),
        "tab" => "Tab".into(),
        "up" => "Up".into(),
        "down" => "Down".into(),
        "left" => "Left".into(),
        "right" => "Right".into(),
        "home" => "Home".into(),
        "end" => "End".into(),
        "pageup" => "PageUp".into(),
        "pagedown" => "PageDown".into(),
        _ => normal_character(key).unwrap_or_else(|| key.key.clone()),
    }
}
