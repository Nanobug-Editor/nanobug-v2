//! Capture only the keyboard owner and already-published state. Never consult plugins or storage.
use super::Workspace;
use crate::grid::workspace::layout::Focus;
use nanobug::{shortcuts::bindings::Context, vim::Mode};

impl Workspace {
    pub(in crate::grid::workspace) fn shortcut_context(&self) -> Context {
        self.shortcut_context_for(self.shortcut_modal())
    }

    /// A paused replay can own a selected register or count at the command
    /// position. Project the state after takeover, without changing the replay
    /// or allowing live input to complete its arguments and confirmations.
    pub(in crate::grid::workspace) fn interrupt_context(&self) -> Context {
        let mut owner = self.shortcut_context();
        if self.editor_sleep.is_none()
            && owner.focus == "editor"
            && owner.vim_pending
            && owner.mode == "normal"
            && owner.vim_position == "command"
        {
            owner.vim_pending = false;
            owner.vim_has_count = false;
            self.navigation_variables(&mut owner);
        }
        owner
    }

    /// Wheel frames need only the keyboard owner, without cloning binding variables.
    pub(in crate::grid::workspace) fn shortcut_focus_for(
        &self,
        modal: Option<&'static str>,
    ) -> &'static str {
        let project = self.projects.active_project();
        if let Some(owner) = modal {
            owner
        } else if self.native_overlay().is_some() && self.native_overlay_focused() {
            "native"
        } else if self.plugins.owns_input() {
            "surface"
        } else if self.terminal_keys_active() {
            "terminal"
        } else if project.is_some_and(|p| p.focus == Focus::Manager) {
            "explorer"
        } else if project.is_some() {
            "editor"
        } else {
            "start"
        }
    }

    /// Command routing and asynchronous feedback need the input target and Vim
    /// position only. Always use shortcut_context for binding/when evaluation.
    pub(super) fn shortcut_owner(&self) -> Context {
        self.shortcut_owner_for(self.shortcut_modal())
    }

    pub(super) fn shortcut_owner_for(&self, modal: Option<&'static str>) -> Context {
        let project = self.projects.active_project();
        let text = modal != Some("divider") && self.accepts_native_text();
        let focus = self.shortcut_focus_for(modal);
        let editor = match focus {
            "native" => self.native_overlay().and_then(|panel| panel.editor()),
            "editor" | "command_history" | "picker" => {
                self.active_vim_input().map(|(_, editor)| editor)
            }
            _ => None,
        };
        let mode = editor.map(|editor| editor.vim().mode);
        let mode = mode.map_or(if text { "input" } else { "browse" }, |mode| match mode {
            Mode::Plain => "plain",
            Mode::Normal => "normal",
            Mode::Insert => "insert",
            Mode::Replace => "replace",
            Mode::Visual => "visual",
            Mode::VisualLine => "visual_line",
            Mode::VisualBlock => "visual_block",
            Mode::Command => "command",
            Mode::Search => "search",
        });
        let mode = if modal == Some("hover") {
            self.hover_mode().unwrap_or(mode)
        } else if modal == Some("plugins") {
            self.plugin_manager_mode()
        } else {
            mode
        };
        let mode = if modal == Some("settings") {
            self.settings.as_ref().map_or(mode, |form| form.mode())
        } else {
            mode
        };
        let mode = if focus == "picker" {
            self.file_picker
                .as_ref()
                .and_then(|s| s.input_mode())
                .unwrap_or(mode)
        } else {
            mode
        };
        let grammar = editor.filter(|editor| {
            self.keymap.vim_enabled
                && editor.markdown_view_mode()
                    != Some(crate::grid::windows::editor::MarkdownViewMode::Preview)
                && (!editor.is_file_surface() || editor.vim().mode != Mode::Normal)
        });
        Context {
            modal,
            focus,
            mode,
            text,
            require_explicit_text: false,
            results: editor.is_some_and(|editor| editor.buffer().list_owner().is_some()),
            project: project.map(|p| p.plugin_scope),
            page: project.map_or(self.projects.selected, |p| p.active_page()),
            pane: project.map_or(0, |p| p.active_editor_id()),
            document: editor
                .or_else(|| project.map(|p| &p.editor))
                .map_or(0, |editor| editor.vim().doc.opening),
            surface: self
                .preview_input_id(focus)
                .or_else(|| {
                    self.file_picker
                        .as_ref()
                        .and_then(|s| s.preview_actions())
                        .map(|(request, _)| format!("picker:{request}").into())
                })
                .or_else(|| self.panel_shortcut_target())
                .or_else(|| self.legacy_shortcut_target()),
            vim: self.keymap.vim_enabled && editor.is_some(),
            vim_pending: self.keymap.vim_enabled
                && editor.is_some_and(|editor| editor.vim().awaiting_key()),
            vim_has_count: self.keymap.vim_enabled
                && editor.is_some_and(|editor| editor.vim().has_command_count()),
            vim_position: grammar.map_or("", |editor| {
                if matches!(focus, "editor" | "command_history")
                    && editor.vim().spelling_suggestions().is_some()
                {
                    "spelling"
                } else if focus == "editor" && editor.vim().awaits_recording_register() {
                    "record"
                } else {
                    editor.vim().command_position()
                }
            }),
            vim_operator: grammar
                .and_then(|editor| editor.vim().pending_operator())
                .map_or("", |op| op.id),
            profile: self.keymap.profile.clone(),
            project_enabled: self.keymap.project_enabled,
            variables: self.keymap.variables.clone(),
        }
    }

    pub(in crate::grid::workspace) fn shortcut_context_for(
        &self,
        modal: Option<&'static str>,
    ) -> Context {
        let mut owner = self.shortcut_owner_for(modal);
        let (focus, mode, text) = (owner.focus, owner.mode, owner.text);
        let project = self.projects.active_project();
        let variables = &mut owner.variables;
        if focus == "picker"
            && let Some((_, actions)) = self.file_picker.as_ref().and_then(|s| s.preview_actions())
        {
            for action in actions {
                let _ = variables.set_host(&format!("picker_preview.{}", action.id), true);
            }
        }
        if !text
            && modal.is_none()
            && let Some(fact) = self.preview_fact(focus)
        {
            variables
                .set_host(&fact, true)
                .expect("validated preview module");
        }
        if self.canvas_key_owner().is_some() && !text && matches!(focus, "editor" | "explorer") {
            variables.set_host("canvas_keys", true).unwrap();
        }
        if self.in_script_sleep() {
            variables.set_host("script_sleep", true).unwrap();
        }
        if focus == "editor" && text {
            self.completion_variables(variables);
        }
        if focus == "editor"
            && mode == "normal"
            && project.is_some_and(|p| p.editor.markdown_view_mode().is_some())
        {
            variables.set_host("markdown_editor", true).unwrap();
        }
        if focus == "editor"
            && mode == "normal"
            && self
                .active_vim_input()
                .is_some_and(|(_, editor)| editor.is_file_surface())
        {
            variables.set_host("file_view", true).unwrap();
        }
        if focus == "editor"
            && !text
            && project.is_some_and(|p| {
                p.editor.markdown_view_mode()
                    == Some(crate::grid::windows::editor::MarkdownViewMode::Preview)
            })
        {
            variables.set_host("markdown_preview", true).unwrap();
        }
        if focus == "terminal"
            && let Some(terminal) = project.and_then(|p| p.editor.terminal())
        {
            variables
                .set_host(
                    "terminal_vim",
                    self.keymap.vim_enabled && !terminal.pending_copy(),
                )
                .unwrap();
            variables
                .set_host("terminal_count", terminal.counting())
                .unwrap();
            variables
                .set_host("terminal_exited", terminal.exited())
                .unwrap();
        }
        if focus == "native" {
            self.history_variables(variables);
            self.panel_variables(variables);
        }
        if !text {
            self.activity_variables(variables);
            self.menu_variables(variables);
            self.trust_variables(variables);
            if let Some(settings) = &self.settings {
                variables
                    .set_host("settings_executable", settings.executable_field().is_some())
                    .unwrap();
            }
            if focus == "picker"
                && self
                    .file_picker
                    .as_ref()
                    .is_some_and(|s| s.can_leave_preview())
            {
                variables
                    .set_host("picker_can_leave", true)
                    .expect("valid host variable");
            }
            if self
                .vim_menu
                .as_ref()
                .is_some_and(|menu| menu.manager.is_some() && menu.menu.root_active())
            {
                variables
                    .set_host("explorer_menu", true)
                    .expect("valid host variable");
            }
        }
        self.navigation_variables(&mut owner);
        owner
    }

    /// Projecting the next grammar slot must retire the same command-only
    /// facts as entering that slot in the editor. Other host and plugin facts stay live.
    pub(in crate::grid::workspace) fn pending_editor_navigation(owner: &mut Context) -> bool {
        if owner.focus != "editor" || !owner.vim_pending || owner.vim_has_count {
            return false;
        }
        Self::clear_window_variables(owner);
        owner.variables.remove_host("terminal_panel");
        true
    }

    pub(in crate::grid::workspace) fn navigation_variables(&self, owner: &mut Context) {
        if Self::pending_editor_navigation(owner) {
            return;
        }
        self.window_variables(owner);
        if matches!(owner.focus, "editor" | "terminal" | "explorer")
            && self.can_toggle_terminal(Some(owner))
        {
            owner.variables.set_host("terminal_panel", true).unwrap();
        }
    }

    pub(in crate::grid::workspace) fn shortcut_modal(&self) -> Option<&'static str> {
        // A prompt may replace another text field without changing plugin or document.
        // Give protected input a distinct owner so the old timer cannot invoke a binding.
        if self.command_prompt.is_some() {
            Some("command_prompt")
        } else if self.plugins.protects_input() {
            Some("credential")
        } else if self.pane_resize.is_some() {
            Some("divider")
        } else if let Some(palette) = &self.palette {
            Some(
                if palette.kind() == crate::grid::windows::palette::Kind::Bindings {
                    "keymap"
                } else if palette.accepts_text() {
                    "palette"
                } else {
                    "key_inspector"
                },
            )
        } else if self.project_trust_area().is_some() {
            Some("trust")
        } else if let Some(dialog) = &self.manager_dialog {
            Some(if dialog.filter().is_some() {
                "explorer_filter"
            } else {
                "explorer_dialog"
            })
        } else if self.vim_menu.is_some() {
            Some("menu")
        } else if self.hover_mode().is_some() {
            Some("hover")
        } else if self.editor_close.is_some() {
            Some("editor_close")
        } else if self.remove_recent_project.is_some() {
            Some("remove_recent")
        } else if self.command_window.is_some() {
            Some("command_history")
        } else if self.language_selection.is_some() {
            Some("language")
        } else if self.help.is_open() {
            Some("help")
        } else if self.settings.is_some() {
            Some("settings")
        } else if self.plugins.open {
            Some("plugins")
        } else if self.file_picker.is_some() {
            Some("picker")
        } else if self.modal_open() {
            Some("dialog")
        } else if self
            .projects
            .start()
            .is_some_and(|page| page.picker.is_some())
        {
            Some("recent")
        } else {
            None
        }
    }
}
