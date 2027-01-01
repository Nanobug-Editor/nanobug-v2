//! Global shortcuts, modal keyboard routing and committed native text.

mod catalog;
mod committed;
pub(super) use committed::register_commands;
mod leader;
pub(super) use leader::{
    allows_plugin_leader, conflicts_with_builtin_leader, leader_group_caption,
};

use crate::grid::windows::editor::MarkdownViewMode;
use crate::ui::keys::normal_character;

use super::{Workspace, layout::Focus, sleep::Source};
use gpui::{Context, KeyDownEvent, Keystroke, Window};
use nanobug::{
    animation::scroll::ScrollInput,
    vim::{Action, EditorCommand},
};

/// The launcher and browsing panes share both historic Leader spellings.
pub(super) fn leader_bindings(
    keys: &mut Vec<nanobug::shortcuts::bindings::Binding>,
    suffix: &str,
    id: &str,
    include_start: bool,
) {
    use nanobug::shortcuts::bindings::{Binding, Layer};
    for leader in ["<Leader>", "\\"] {
        let binding = Binding::new(Layer::Profile, &format!("{leader} {suffix}"), id).unwrap();
        let mut when = r#"focus == "explorer" || (focus == "terminal" && mode == "browse") || (focus == "editor" && mode == "normal" && !vim.pending)"#.to_owned();
        if include_start {
            when.push_str(r#" || focus == "start""#);
        }
        keys.push(binding.clone().when(&when).unwrap());
        keys.push(
            binding
                .modal("picker")
                .when(r#"mode == "browse" && !text"#)
                .unwrap(),
        );
    }
}

/// Build equivalent access keys from the translated label, with the bare letter as primary.
pub(super) fn mnemonic_bindings(
    modal: &str,
    caption: &str,
    id: &str,
    args: serde_json::Value,
) -> Vec<nanobug::shortcuts::bindings::Binding> {
    use nanobug::shortcuts::bindings::{Binding, Layer};
    let letter = crate::ui::components::grid_shortcut::GridShortcut::localized(caption)
        .legend()
        .to_ascii_lowercase();
    if letter.len() != 1 || !letter.as_bytes()[0].is_ascii_alphanumeric() {
        return Vec::new();
    }
    let mut keys = vec![letter.clone(), format!("Alt+{letter}")];
    if letter.as_bytes()[0].is_ascii_alphabetic() {
        keys.extend([letter.to_ascii_uppercase(), format!("Alt+Shift+{letter}")]);
    }
    keys.into_iter()
        .map(|key| {
            let mut b = Binding::new(Layer::Profile, &key, id)
                .unwrap()
                .modal(modal)
                .args(args.clone());
            b.primary = key == letter;
            b
        })
        .collect()
}

#[derive(Clone, Copy)]
enum EditorInput<'a> {
    Native(&'a Keystroke),
    Command(EditorCommand),
}

impl Workspace {
    /// Route committed native `text` to the active input in `window` through `cx`.
    pub(super) fn commit_text(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.command_prompt.is_some() || self.plugins.protects_input() {
            self.keymap.protected.cancel();
            if self.command_prompt.is_some() {
                self.command_prompt_text(text, window, cx);
            } else if self.plugins.accepts_text() {
                self.plugin_commit(text, window, cx);
            }
            return;
        }
        self.flush_pending_text(window, cx);
        if self.palette.is_some() {
            self.deliver_text(text, true, window, cx);
            return;
        }
        self.deliver_typed_text(text, window, cx);
    }

    pub(super) fn deliver_typed_text(
        &mut self,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.recording_editor() && self.projects.active().editor.vim().accepts_text() {
            use nanobug::vim::MacroInput;
            let input = match self.keymap.recording_keys.pop_front() {
                Some((key, typed, true)) if typed == text => {
                    MacroInput::HeldText { key, text: typed }
                }
                Some((key, typed, false)) if typed == text => MacroInput::Key(key, Some(typed)),
                _ => {
                    self.keymap.recording_keys.clear();
                    MacroInput::Text(text.to_owned())
                }
            };
            self.projects.active_mut().editor.record_macro_input(input);
        }
        self.deliver_committed_text(text, window, cx);
    }

    pub(super) fn deliver_committed_text(
        &mut self,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.activate_input_mappings();
        self.hint_page = 0;
        self.deliver_text(text, true, window, cx);
        self.sync_sequence_hint_delay(cx);
        self.track_mapping_timeout(window, cx);
    }

    /// Route clipboard `text` to the active input without requesting editor completion.
    pub(super) fn commit_pasted_text(
        &mut self,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.command_prompt.is_some() || self.plugins.protects_input() {
            self.commit_text(text, window, cx);
            return;
        }
        self.flush_pending_text(window, cx);
        if self.palette.is_some() {
            self.deliver_text(text, false, window, cx);
            return;
        }
        if self.recording_editor() && self.projects.active().editor.vim().accepts_text() {
            self.projects
                .active_mut()
                .editor
                .record_macro_input(nanobug::vim::MacroInput::Paste);
        }
        self.activate_input_mappings();
        self.deliver_text(text, false, window, cx);
        self.sync_sequence_hint_delay(cx);
        self.track_mapping_timeout(window, cx);
    }

    /// Deliver `text` to its focused surface. `typed` enables completion in the project editor.
    fn deliver_text(
        &mut self,
        text: &str,
        typed: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.accepts_native_text() {
            return;
        }
        if let Some(palette) = &mut self.palette {
            palette.insert(text);
            self.repaint_palette(ScrollInput::Reveal, window, cx);
            return;
        }
        if let Some(dialog) = &mut self.manager_dialog {
            dialog.insert(text);
            if dialog.filter().is_some() {
                self.repaint_tree_filter(ScrollInput::Advance, window, cx);
            } else {
                self.sync(window, cx);
            }
            return;
        }
        if let Some(nav) = self.hover_navigation_mut() {
            nav.insert(text);
            self.refresh_hover_cursor(window, cx);
            cx.notify();
            return;
        }
        if let Some(settings) = &mut self.settings {
            settings.insert_text(text);
            self.repaint_settings(window, cx);
            return;
        }
        if self.builtin_native_open() && self.native_plugin_text(text, window, cx) {
            return;
        }
        if self.terminal_keys_active() {
            self.commit_terminal_text(text, !typed);
            self.sync(window, cx);
            return;
        }
        if self.command_window.is_some() {
            self.route_editor_text("command_history.commit", text, typed, window, cx);
            return;
        }
        if self.plugin_commit(text, window, cx) {
            return;
        }
        #[cfg(feature = "plugin-probe")]
        if self.probe_commit(text, window, cx) {
            return;
        }
        if let Some(list) = &mut self.help.list {
            list.commit_filter(text, self.scroll_epoch.elapsed().as_secs_f64());
            self.repaint_help(ScrollInput::Advance, window, cx);
            return;
        }
        if self.file_picker.is_some() {
            self.file_picker_commit(text, typed, window, cx);
            return;
        }
        if let Some(page) = self.projects.start_mut()
            && let Some(picker) = &mut page.picker
        {
            picker.commit_filter(text);
            page.status.clear();
            self.sync(window, cx);
            return;
        }
        self.route_editor_text("text.commit", text, typed, window, cx);
    }

    /// Insert `text` in `window` through `cx`. `typed` distinguishes native input from paste.
    pub(super) fn commit_editor_text(
        &mut self,
        text: &str,
        typed: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let vim = self.projects.active().editor.vim();
        if !vim.accepts_text() {
            return;
        }
        let revision = vim.doc.revision;
        let caret = vim.doc.cursor;
        // The wheel will immediately move away from this insertion. A deferred request
        // at the old caret would still claim the next completion key (including Ctrl+Z).
        let suggest = typed && vim.mode.is_insert() && !self.committing_scroll_text;
        self.cursor
            .update(cx, |cursor, cx| cursor.activity(window, cx));
        self.projects.active_mut().status.clear();
        let text = text.replace("\r\n", "\n");
        self.run_vim(
            |vim, register| {
                if typed {
                    vim.commit_text(&text, register)
                } else {
                    vim.paste_text(&text, register)
                }
            },
            window,
            cx,
        );
        if suggest && self.projects.active().editor.vim().doc.revision != revision {
            self.refresh_automatic_completion((revision, caret), window, cx);
        } else {
            self.dismiss_completion(cx);
        }
        self.repaint_editor_input(None, None, window, cx);
        #[cfg(feature = "plugin-probe")]
        if let Some(client) = self.probe.as_ref().and_then(|probe| probe.client.as_ref()) {
            client.mark("editor_input", serde_json::json!({ "bytes": text.len() }));
        }
    }

    /// A rejected key or a control outside the recording can clear the
    /// grammar. Separate its already recorded strokes from the next edit.
    pub(super) fn cancel_pending_pane_input(&mut self) {
        if self.recording_editor() {
            let editor = &mut self.projects.active_mut().editor;
            if editor.vim().awaiting_key() && !editor.vim().accepts_text() {
                editor.record_macro_input(nanobug::vim::MacroInput::CancelPending);
            }
        }
        self.consume_pending_pane_input();
    }

    /// A recorded command or timeout already represents this transition.
    pub(super) fn consume_pending_pane_input(&mut self) {
        self.keymap.vim_prefix = None;
        if let Some(project) = self.projects.active_project_mut() {
            if let Some(manager) = &mut project.manager {
                manager.clear_count();
            }
            if project.focus == Focus::Editor {
                project.editor.cancel_key_sequences();
            }
        } else if let Some(picker) = self.projects.start_mut().and_then(|p| p.picker.as_mut()) {
            picker.clear_count();
        }
    }

    /// Open shortcut help for `pane` in `window`, retaining the previous pane focus through `cx`.
    pub(super) fn open_shortcut_help(
        &mut self,
        pane: Focus,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.finish_text_input(window, cx);
        self.cancel_pending_pane_input();
        let project = self.projects.active_mut();
        if let Some(manager) = &mut project.manager {
            manager.clear_click();
        }
        project.editor.stop_drag();
        project.editor.composition_mut().clear();
        self.hovered_controls = None;
        self.pane_resize = None;
        let owner = self.shortcut_context();
        self.help
            .open(pane == Focus::Manager, self.projects.manager_available());
        self.populate_shortcut_help(owner);
        self.sync(window, cx);
    }

    /// Dispatch shell shortcuts and Vim commands from `event`, updating `window` through `cx`.
    /// Insert, search and command-line text use the native input path.
    pub(super) fn key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.cancel_layout_drag() {
            self.sync(window, cx);
            if event.keystroke.key == "escape" {
                cx.stop_propagation();
                return;
            }
        }
        // Do not resolve a protected character (including AltGr and preedit)
        // against a recording, macro interrupt or any other normal binding.
        if (self.command_prompt.is_some() || self.plugins.protects_input())
            && self.accepts_native_text()
            && (event.prefer_character_input
                || self.has_active_composition()
                || crate::ui::keys::stroke(&event.keystroke).is_ok_and(|key| key.printable()))
        {
            self.keymap.protected.cancel();
            return;
        }
        // An overdue short command owns the prefix before a late toolbar key
        // (notably Escape) or the next ordinary key can consume it.
        if self.expire_sequence_deadlines(window, cx) {
            // Never let the triggering key answer a newly opened prompt.
            cx.stop_propagation();
            return;
        }
        if !self.keymap.recording_keys.is_empty()
            && !crate::ui::keys::stroke(&event.keystroke).is_ok_and(|key| key.printable())
        {
            self.keymap.recording_keys.clear();
        }
        if self.macro_control_key(event, window, cx) {
            cx.stop_propagation();
            return;
        }
        if self.command_prompt.is_some() {
            if self.command_prompt_key(event, window, cx) {
                cx.stop_propagation();
            }
            return;
        }
        if self.plugins.protects_input() {
            self.sync_registered_prefix(window, cx);
            if self.plugin_key(event, window, cx) {
                if !event.is_held && !self.plugins.protects_input() {
                    self.held_close_key = Some(event.keystroke.key.clone());
                }
                cx.stop_propagation();
            }
            return;
        }
        if self.palette.is_some() {
            if self.palette_key(event, window, cx) {
                cx.stop_propagation();
            }
            return;
        }
        // A held confirmation or dismissal must never repeat into the new owner.
        if self.held_close_key.as_deref() == Some(event.keystroke.key.as_str()) {
            if event.is_held {
                cx.stop_propagation();
                return;
            }
            self.held_close_key = None;
        }
        // Dead keys and AltGr may have a printable physical name. Their native character
        // arrives later, once the keyboard layout or input method finishes composition.
        if event.prefer_character_input && self.accepts_native_text() {
            self.flush_pending_text(window, cx);
            return;
        }
        // Resolve a pending prefix before its controls can claim this key. A
        // fresh stroke replaces the previous repeat owner in Resolver::press.
        if event.is_held || self.keymap.resolver.prefix().is_some() {
            self.sync_registered_prefix(window, cx);
        }
        self.cancel_interrupted_hover_prefix(event, cx);
        if self.sequence_control_key(event, window, cx) {
            cx.stop_propagation();
            return;
        }
        if self.project_trust_area().is_some() {
            self.dispatch_registered_key(event, window, cx);
            cx.stop_propagation();
            return;
        }
        if self.manager_dialog.is_some() {
            if self.dispatch_registered_key(event, window, cx) || !self.accepts_native_text() {
                cx.stop_propagation();
            }
            return;
        }
        if self.pause_editor_input(event) || self.dispatch_registered_key(event, window, cx) {
            cx.stop_propagation();
            return;
        }
        if self.settings.is_some() {
            self.settings_key(event, window, cx);
            return;
        }
        if self.builtin_native_open() {
            if self.native_plugin_key(event, window, cx) {
                cx.stop_propagation();
            }
            return;
        }
        self.activate_input_mappings();
        self.dispatch_key_down(event, window, cx);
        self.sync_registered_prefix(window, cx);
        self.sync_sequence_hint_delay(cx);
        self.track_mapping_timeout(window, cx);
    }

    /// Route `event` through the current modal or pane in `window` through `cx`.
    fn dispatch_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // A queued key cannot answer a newly opened prompt.
        if self.command_prompt.is_some() || self.plugins.protects_input() || self.palette.is_some()
        {
            cx.stop_propagation();
            return;
        }
        if self.project_trust_area().is_some() {
            cx.stop_propagation();
            return;
        }
        if self.vim_menu.is_some() {
            cx.stop_propagation();
            return;
        }
        if self.command_window.is_some() {
            if self.command_window_key(event, window, cx) {
                cx.stop_propagation();
            }
            return;
        }
        self.dispatch_workspace_key(event, window, cx);
    }

    /// Dispatch a native key to the owning workspace surface.
    fn dispatch_workspace_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.builtin_native_open() {
            if self.native_plugin_key(event, window, cx) {
                cx.stop_propagation();
            }
            return;
        }
        let raw = event.keystroke.key.as_str();
        match self.hover_mode() {
            // The native input handler owns committed text and preedit in the reader's search field.
            Some("input") => return,
            Some("diagnostics") => {
                // A diagnostic is transient. Its first unclaimed key belongs to the editor.
                self.dismiss_definition_hover(cx);
                if self.dispatch_registered_key(event, window, cx) {
                    cx.stop_propagation();
                    return;
                }
            }
            Some(_) => {
                cx.stop_propagation();
                return;
            }
            None => {
                self.dismiss_definition_hover(cx);
            }
        }
        if self.plugins.owns_input() {
            if self.plugin_key(event, window, cx) {
                cx.stop_propagation();
            }
            return;
        }
        if !self.terminal_keys_active()
            && let Some((Source::Editor, editor)) = self.active_vim_input()
            && editor.markdown_view_mode() != Some(MarkdownViewMode::Preview)
            && (!editor.is_file_surface() || editor.vim().mode != nanobug::vim::Mode::Normal)
            && !(event.is_held && self.held_close_key.as_deref() == Some(raw))
        {
            let modifiers = event.keystroke.modifiers;
            let confirming = editor.vim().substitute_confirmation_active();
            let composing = !editor.composition().is_empty()
                && !modifiers.control
                && !(cfg!(windows) && raw == "escape" && !modifiers.modified());
            if confirming || !composing && editor.wants_language_chord(&event.keystroke) {
                self.hint_page = 0;
                self.cursor
                    .update(cx, |cursor, cx| cursor.activity(window, cx));
                if self.editor_key_down(event, window, cx) || confirming {
                    cx.stop_propagation();
                    return;
                }
            }
        }
        #[cfg(feature = "plugin-probe")]
        if self.probe_key(event, window, cx) {
            return;
        }
        self.hint_page = 0;
        if self.remove_recent_project.is_some() {
            cx.stop_propagation();
            return;
        }
        self.cursor
            .update(cx, |cursor, cx| cursor.activity(window, cx));
        if self.editor_close.is_some() {
            cx.stop_propagation();
            return;
        }
        if self.language_selection.is_some() {
            cx.stop_propagation();
            return;
        }
        if self.help.is_open() {
            if !self.help.is_filtering() {
                if let Some(list) = &mut self.help.list {
                    list.cancel_navigation();
                }
                cx.stop_propagation();
            }
            return;
        }
        if self.file_picker.is_some() {
            if self.plugin_preview_key(event, window, cx) || self.file_picker_key(event, window, cx)
            {
                cx.stop_propagation();
            }
            return;
        }
        self.pane_key_down(event, window, cx);
    }

    /// Dispatch `event` to the pane in `window` through `cx`.
    /// While keyboard help is visible, run only commands that can finish with the popup open.
    fn pane_key_down(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let raw = event.keystroke.key.as_str();
        let modifiers = event.keystroke.modifiers;
        let character = normal_character(&event.keystroke);
        if self.projects.active_project().is_none() {
            if let Some(picker) = self.projects.start_mut().and_then(|p| p.picker.as_mut()) {
                if picker.filter_focused() {
                    return;
                }
                picker.input_count(character.as_deref().filter(|_| !modifiers.modified()));
            }
            cx.stop_propagation();
            return;
        }
        let project = self.projects.active();
        let focus = project.focus;
        let preview_only = project.editor.markdown_view_mode() == Some(MarkdownViewMode::Preview);
        if !self.projects.active().editor.composition().is_empty()
            && !modifiers.control
            && !modifiers.platform
            // Windows delivers a composing Escape as a modal command.
            && !(cfg!(windows) && raw == "escape" && !modifiers.modified())
        {
            return;
        }
        if let Some(consumed) = self.terminal_key_down(event, window, cx) {
            if consumed {
                cx.stop_propagation();
            }
            return;
        } else if focus == Focus::Manager {
            // Counts are grammar, never a fallback for a claimed or explicitly unbound digit.
            if !modifiers.modified()
                && let [digit @ b'0'..=b'9'] = raw.as_bytes()
                && let Some(manager) = self.projects.active_mut().manager.as_mut()
            {
                manager.push_count(*digit - b'0');
                cx.stop_propagation();
            } else {
                self.cancel_pending_pane_input();
            }
            return;
        }
        if self.forward_surface_event(event, window, cx) {
            cx.stop_propagation();
            return;
        }
        // Preview actions and saving have already gone through the keymap.
        if preview_only {
            cx.stop_propagation();
            return;
        }
        if self.editor_key_down(event, window, cx) {
            cx.stop_propagation();
        }
    }

    /// Dispatch a native key to Vim, applying host effects and revealing the resulting viewport.
    pub(super) fn editor_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        self.layout_history.boundary();
        self.record_editor_key(event);
        self.macro_argument(event, window, cx)
            || self.apply_focused_input(EditorInput::Native(&event.keystroke), window, cx)
    }

    pub(super) fn execute_focused_vim_command(
        &mut self,
        command: EditorCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.activate_input_mappings();
        // Repainting the edit already synchronizes the input owner and prefix.
        self.apply_focused_input(EditorInput::Command(command), window, cx);
        self.sync_sequence_hint_delay(cx);
        self.track_mapping_timeout(window, cx);
    }

    fn apply_focused_input(
        &mut self,
        source: EditorInput<'_>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let doc = &self.projects.active().editor.vim().doc;
        let (revision, caret) = (doc.revision, doc.cursor);
        let area = self.active_editor_area();
        let directory = self.ex_current_dir().to_owned();
        if match source {
            EditorInput::Native(key) => matches!(key.key.as_str(), "tab" | "a" | "d" | "l"),
            EditorInput::Command(command) => matches!(
                command.id,
                "vim.prompt.complete"
                    | "vim.prompt.complete_back"
                    | "vim.prompt.all"
                    | "vim.prompt.list"
                    | "vim.prompt.common"
            ),
        } {
            self.refresh_ex_language_completion();
        }
        let project = self.projects.active_mut();
        let mode = project.editor.vim().mode;
        project
            .editor
            .set_numbered_marks(self.numbered_marks.clone());
        if !project.status.is_empty() {
            project.editor.edit(|vim, _| {
                vim.remember_host_message(&project.status);
                Action::None
            });
        }
        let input = match source {
            EditorInput::Native(key) => {
                let Some(result) = project
                    .editor
                    .key(key, area, &self.spacing, &directory, false)
                else {
                    return false;
                };
                result
            }
            EditorInput::Command(command) => {
                project
                    .editor
                    .execute_vim_command(command, area, &self.spacing, &directory)
            }
        };
        // Vim can change the operator or its count without moving the caret,
        // replacing the prefix timer or changing the displayed motion.
        self.keymap.pressed_hint = None;
        if input.clear_status {
            self.projects.active_mut().status.clear();
        }
        #[cfg(feature = "plugin-probe")]
        if let Some(client) = self.probe.as_ref().and_then(|probe| probe.client.as_ref())
            && mode != self.projects.active().editor.vim().mode
        {
            let current = self.projects.active().editor.vim();
            client.mark(
                "editor_mode",
                serde_json::json!({
                    "insert": current.mode.is_insert(),
                    "revision": current.doc.revision,
                }),
            );
        }
        // Dot can write the first part of an insertion before Ctrl+O gs.
        // Attest that synchronous edit on the original document so vim.wait
        // can validate the resulting version both now and when it wakes.
        if matches!(input.edit.action, Action::Sleep(_))
            && revision != self.projects.active().editor.vim().doc.revision
            && self.vim_request().is_some_and(|request| {
                request.target.revision == Some(revision) && self.current_file(&request.target)
            })
        {
            self.track_ex_document();
            if !self.advance_ex_document() {
                // This return skips the normal repaint and its input sync.
                self.sync_registered_prefix(window, cx);
                return true;
            }
        }
        self.apply_edit(input.edit, window, cx);
        self.finish_terminal_normal(window, cx);
        if mode.is_insert()
            && match source {
                EditorInput::Native(key) => key.key == "backspace" && !key.modifiers.modified(),
                EditorInput::Command(command) => command.id == "vim.insert.backspace",
            }
            && self.projects.active().editor.vim().doc.revision != revision
        {
            self.refresh_automatic_completion((revision, caret), window, cx);
        }
        self.repaint_editor_input(input.view_top, input.view_left, window, cx);
        true
    }

    /// Honor explicit `view_top` or `view_left` targets while the help view may own repaint.
    pub(super) fn repaint_editor_input(
        &mut self,
        view_top: Option<usize>,
        view_left: Option<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let explicit = view_top.is_some() || view_left.is_some();
        if let Some(project) = self.projects.active_project_mut() {
            project.editor.markdown_source_takes_scroll();
            if explicit {
                project.refresh_shared_documents();
            }
        }
        let inputs = [
            if explicit {
                ScrollInput::Advance
            } else {
                ScrollInput::Reveal
            },
            view_top.map_or(ScrollInput::Reveal, ScrollInput::PositionWithTail),
            view_left.map_or(ScrollInput::Reveal, ScrollInput::PositionWithTail),
        ];

        if explicit {
            self.repaint(inputs, window, cx);
        } else {
            self.sync(window, cx);
        }
    }

    /// Focus `pane` in the selected project, restoring it if hidden.
    pub(super) fn select_pane(&mut self, pane: Focus) {
        let project = self.projects.active_mut();
        project.focus_pane(pane);
        if project.hidden_pane == Some(pane) {
            project.hidden_pane = None;
        }
    }
}

#[cfg(test)]
mod tests;
