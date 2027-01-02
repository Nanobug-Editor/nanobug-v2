//! The workspace is the sole owner of the physical key sequence and its command invocation.
mod commands;
pub(super) mod config;
mod context;
mod hints;
pub(super) use commands::register_commands;
pub(super) use hints::{Hints, key_label};
mod pending;
mod recording;
mod storage;
mod text;
pub(super) use text::PendingText;
mod watch;
pub(super) use pending::{Hint, HintRow};
#[cfg(all(test, windows))]
mod tests;

use super::{Workspace, fullscreen};
use crate::grid::{render::MessageLevel, windows::editor::EditorWindow};
use gpui::{Context, KeyDownEvent, Window};
use nanobug::{
    commands::{Call, Failure, Source, Status},
    i18n,
    shortcuts::bindings::{
        Binding, Context as KeyContext, Decision, Keymap, Resolver, Stroke, Variables,
    },
    vim::MacroInput,
};
use std::{sync::Arc, time::Instant};

pub(super) fn defaults() -> Vec<Binding> {
    let mut bindings = Vec::new();
    super::start_page::default_bindings(&mut bindings);
    super::start_page::launcher::default_bindings(&mut bindings);
    super::window_keys::default_bindings(&mut bindings);
    super::tabs::default_bindings(&mut bindings);
    super::markdown::default_bindings(&mut bindings);
    super::plugins::hover::default_bindings(&mut bindings);
    super::plugins::language::default_bindings(&mut bindings);
    super::tab_menu::default_bindings(&mut bindings);
    super::terminal::default_bindings(&mut bindings);
    super::activity::default_bindings(&mut bindings);
    fullscreen::default_bindings(&mut bindings);
    super::vim_menu::default_bindings(&mut bindings);
    super::plugins::manager_commands::default_bindings(&mut bindings);
    super::plugins::panel_commands::default_bindings(&mut bindings);
    super::plugins::surface_commands::default_bindings(&mut bindings);
    super::leader_hint::default_bindings(&mut bindings);
    super::settings::default_bindings(&mut bindings);
    super::plugins::trust::default_bindings(&mut bindings);
    super::editor_close::default_bindings(&mut bindings);
    super::app_commands::default_bindings(&mut bindings);
    super::shortcut_help::default_bindings(&mut bindings);
    super::language::default_bindings(&mut bindings);
    super::palette::default_bindings(&mut bindings);
    super::command_bus::prompt_bindings(&mut bindings);
    super::explorer::default_bindings(&mut bindings);
    super::file_picker::default_bindings(&mut bindings);
    super::file_history::default_bindings(&mut bindings);
    super::file_operations::default_bindings(&mut bindings);
    super::edit_history::default_bindings(&mut bindings);
    super::quickfix::default_bindings(&mut bindings);
    super::plain::default_bindings(&mut bindings);
    super::vim_commands::default_bindings(&mut bindings);
    super::command_window::default_bindings(&mut bindings);
    super::literal_input::default_bindings(&mut bindings);
    super::file_commands::default_bindings(&mut bindings);
    bindings
}

pub(super) struct State {
    pub(super) resolver: Resolver,
    pub(super) protected: super::input_fields::ProtectedInput,
    pub(super) interrupt: Option<super::macros::Interrupt>,
    pub(super) hint_controls: super::leader_hint::Controls,
    pub(super) picker_keys: Option<super::file_picker::PreviewKeys>,
    pub(super) hint_generation: usize,
    pub(super) pressed_hint: Option<Box<super::leader_hint::CandidatePress>>,
    pub(super) vim_prefix: Option<(nanobug::shortcuts::bindings::Context, String)>,
    window_count: super::window_keys::WindowSequence,
    clicked_binding: Option<nanobug::commands::Cancellation>,
    recording: recording::PrefixRecording,
    timer: Option<gpui::Task<()>>,
    pending_text: Option<text::PendingText>,
    pub(super) recording_keys: std::collections::VecDeque<(String, String, bool)>,
    pub(super) profile: Arc<str>,
    pub(super) project_enabled: bool,
    pub(super) vim_enabled: bool,
    pub(super) contributions: nanobug::plugins::keymaps::Contributions,
    pub(super) pending_commands: std::collections::BTreeSet<String>,
    config: config::Configuration,
    watch: Option<watch::Watch>,
    generation: u64,
    pub(super) variables: Variables,
}

impl Default for State {
    fn default() -> Self {
        Self {
            resolver: Resolver::new(Keymap::default()),
            protected: Default::default(),
            interrupt: None,
            hint_controls: Default::default(),
            picker_keys: None,
            hint_generation: 0,
            pressed_hint: None,
            vim_prefix: None,
            window_count: Default::default(),
            clicked_binding: None,
            recording: Default::default(),
            timer: None,
            pending_text: None,
            recording_keys: Default::default(),
            profile: "builtin".into(),
            project_enabled: false,
            vim_enabled: true,
            contributions: Default::default(),
            pending_commands: Default::default(),
            config: Default::default(),
            watch: None,
            generation: 0,
            variables: Variables::default(),
        }
    }
}

impl State {
    /// GPUI carries a press across redraws with the same element identity.
    pub(super) fn invalidate_hint_press(&mut self) {
        self.hint_generation = self.hint_generation.wrapping_add(1);
    }

    pub(super) fn is_clicked_binding(&self, call: &Call) -> bool {
        self.clicked_binding
            .as_ref()
            .is_some_and(|stamp| stamp.same_request(call.cancellation()))
            && call.chain().count() == 1
    }

    fn has_interrupt_prefix(&self) -> bool {
        self.resolver.prefix().is_some()
            && self
                .resolver
                .candidates()
                .any(|(_, binding)| binding.command.as_deref() == Some("execution.cancel"))
    }

    pub(super) fn take_over_prefix(&mut self, resolver: Resolver, inputs: Vec<MacroInput>) {
        self.resolver = resolver;
        self.recording = Default::default();
        for (index, input) in inputs.into_iter().enumerate() {
            self.recording.push(index + 1, input);
        }
    }
}

/// Dismissing an incomplete motion also ends its Vim grammar. A leading
/// count or a selected register is still at the command position.
pub(super) fn editor_awaits_suffix(owner: &KeyContext) -> bool {
    owner.focus == "editor" && super::vim_commands::awaits_suffix(owner.vim_position)
}

/// A manual binding wins before the operator is armed. Afterwards the editor
/// decides which suffixes can be executed and captured in a recording.
fn accepts_suffix(editor: &EditorWindow, position: &str, id: &str) -> bool {
    !super::vim_commands::awaits_suffix(position)
        || matches!(id, "execution.cancel" | "vim.leave_mode")
        || nanobug::vim::EditorCommand::named(id)
            .is_some_and(|cmd| editor.vim().accepts_command(cmd))
}

pub(super) fn recordable_command(id: &str) -> bool {
    // The prefix already drops the cancelled or backed-out keys. Replaying
    // the footer control by itself would require a hint that no longer exists.
    !matches!(
        id,
        "vim.macro.record"
            | "palette.open"
            | "execution.cancel"
            | "sequence.cancel"
            | "sequence.back"
    )
}

/// Copy the resolved operation before it can change its owning keymap.
pub(super) struct BoundCommand {
    id: String,
    args: serde_json::Value,
    grammar_label: Option<String>,
    // Keep the actual invocation source. Only the recording needs the resolved choice.
    from_selected_group: bool,
    pub(super) motion_count: nanobug::vim::OperatorCount,
}

impl From<&Binding> for BoundCommand {
    fn from(binding: &Binding) -> Self {
        let id = binding.command.clone().expect("resolved command");
        let grammar_label = nanobug::vim::EditorCommand::named(&id)
            .filter(|cmd| cmd.is_operator() || cmd.prefix_position().is_some())
            .map(|_| binding.keys.to_string());
        Self {
            id,
            args: binding.args.clone(),
            grammar_label,
            from_selected_group: false,
            motion_count: Default::default(),
        }
    }
}

impl Workspace {
    pub(super) fn replace_keymap(&mut self, map: Keymap, cx: &mut Context<Self>) {
        self.dismiss_sequence_hint(cx);
        if let Some(list) = &mut self.help.list {
            list.cancel_navigation();
        }
        self.keymap.resolver.replace(map);
        self.keymap.protected.replace(&self.keymap.resolver);
        self.keymap.interrupt = None;
        self.reapply_panel_bindings();
        self.reapply_surface_bindings();
        self.picker_sync_bindings(true);
        if self.native_overlay().is_some() {
            self.prepare_native_view(cx);
        }
        #[cfg(windows)]
        if let Some(hook) = &self.alt_escape {
            hook.set_enabled(self.editor_accepts_alt_escape());
        }
        self.refresh_palette_keymap(cx);
        self.refresh_command_prompt(cx);
        self.refresh_open_help(cx);
        self.refresh_recent_hints();
        self.refresh_hover_hints();
        self.refresh_start_page(cx);
        self.refresh_remove_recent_project(cx);
        if self.settings.is_some() {
            self.refresh_settings(cx);
            self.refresh_footer(cx);
        }
        self.refresh_open_menu_shortcuts(cx);
        self.refresh_explorer_hints(cx);
        self.cancel_pending_pane_input();
        if self.file_picker.is_some() {
            self.refresh_file_picker(cx);
        }
    }

    pub(super) fn recording_key(
        &self,
        key: &Stroke,
        context: &KeyContext,
        event: &KeyDownEvent,
    ) -> Option<MacroInput> {
        if context.focus != "editor"
            || !self
                .projects
                .active()
                .editor
                .register()
                .is_recording_macro()
        {
            return None;
        }
        if event.is_held {
            return Some(MacroInput::Held(key.as_str().to_owned()));
        }
        Some(MacroInput::Key(
            key.as_str().to_owned(),
            event
                .keystroke
                .key_char
                .clone()
                .filter(|ch| context.text && key.printable() && ch != key.as_str()),
        ))
    }

    pub(super) fn dispatch_registered_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let now = Instant::now();
        let Ok(key) = crate::ui::keys::stroke(&event.keystroke) else {
            if self.keymap.pending_text.is_some() {
                self.flush_pending_text(window, cx);
                return false;
            }
            if self.keymap.resolver.prefix().is_none() {
                return false;
            }
            self.cancel_registered_prefix(cx);
            self.invalid_sequence(window, cx);
            return true;
        };
        if !self.keymap.resolver.may_consume(&key)
            && !self
                .projects
                .active_project()
                .is_some_and(|p| p.editor.vim().awaiting_key())
        {
            return false;
        }
        let m = event.keystroke.modifiers;
        // Windows forwards the physical cancel key even during terminal IME
        // composition. Resolve its binding before forwarding any raw PTY byte.
        if self.has_active_composition()
            && !m.control
            && !m.platform
            && !(cfg!(windows) && key.as_str() == "Escape" && self.terminal_keys_active())
        {
            self.cancel_registered_prefix(cx);
            // Preedit stays with the IME. An explicit non-text dismissal can still
            // abandon the current prompt without submitting its unfinished string.
            if !key.printable()
                && !event.is_held
                && let Some((binding, _)) = self
                    .keymap
                    .resolver
                    .map()
                    .longest_match(std::slice::from_ref(&key), &self.shortcut_context())
                && (matches!(
                    binding.command.as_deref(),
                    Some(
                        "plugins.cancel_input"
                            | "history.filter_cancel"
                            | "history.cancel"
                            | "panel.vim.leave_mode"
                            | "vim.leave_mode"
                            | "hover.back"
                            | "settings.discard_edit"
                            | "shortcuts.cancel_filter"
                    )
                ) || matches!(
                    binding.command.as_deref(),
                    Some("picker.vim" | "command_history.edit")
                ) && binding
                    .args
                    .get("operation")
                    .and_then(|value| value.as_str())
                    == Some("vim.leave_mode"))
            {
                let command = BoundCommand::from(binding);
                self.run_key_command(command, false, window, cx);
                return true;
            }
            return false;
        }
        let mut context = self.shortcut_context();
        let mut waiting = self.keymap.resolver.prefix().is_some();
        // While Vim is waiting for a literal argument the next key is data, including
        // a bound function key, a control chord or a digit of a numeric character code.
        if context.text && context.vim_pending {
            return false;
        }
        if !waiting {
            self.keymap.window_count = Default::default();
        } else if !event.is_held
            && let Some(prefix) = self
                .keymap
                .resolver
                .unclaimed_prefix(&key, &context)
                .cloned()
            && self.keymap.resolver.candidates().any(|(_, b)| {
                b.command
                    .as_deref()
                    .is_some_and(super::window_keys::accepts_count)
            })
            && self
                .keymap
                .window_count
                .edit_count(key.as_str(), prefix.strokes().len())
        {
            if self.recording_editor() {
                self.keymap.recording.push(
                    prefix.strokes().len(),
                    MacroInput::Key(key.as_str().to_owned(), None),
                );
            }
            self.keymap.resolver.resume_prefix(prefix, &context, now);
            self.arm_registered_prefix(window, cx);
            return true;
        }
        // Only the complete hand-written branch wins. A different suffix can
        // still extend an operator in the editor, including via another alias.
        if waiting
            && !event.is_held
            && let Some(prefix) = self.keymap.resolver.unclaimed_prefix(&key, &context)
            && let Some(deferred) =
                super::vim_commands::prefix_steps(self.keymap.resolver.map(), &context, prefix)
        {
            // Vim consumes these recorded strokes as an operator, not a discarded stop.
            let mut recording = std::mem::take(&mut self.keymap.recording);
            let consumed =
                prefix.strokes().len() - deferred.partial.as_ref().map_or(0, |p| p.strokes().len());
            let selected =
                recording.accept_grammar(&mut self.projects.active_mut().editor, consumed);
            self.keymap.resolver.cancel();
            self.clear_prefix_state(cx);
            for mut command in deferred.steps {
                command.from_selected_group = selected;
                self.run_key_command(command, false, window, cx);
                context = self.shortcut_context();
                if !context.vim_pending {
                    return true;
                }
            }
            waiting = if let Some(partial) = deferred.partial {
                if !self.keymap.resolver.resume_prefix(partial, &context, now) {
                    self.invalid_sequence(window, cx);
                    return true;
                }
                self.keymap.recording = recording;
                true
            } else {
                false
            };
        }
        if !waiting
            && matches!(context.focus, "editor" | "picker" | "command_history")
            && context.vim
            && (matches!(context.vim_position, "argument" | "confirm")
                || context.vim_position == "record"
                    && matches!(
                        key.as_str().as_bytes(),
                        [b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'"']
                    )
                || self
                    .active_vim_input()
                    .is_some_and(|(_, editor)| editor.vim().consumes_count_key(key.as_str())))
        {
            return false;
        }
        let pending_motion = editor_awaits_suffix(&context);
        let pass_to_grammar = matches!(key.as_str(), "Escape" | "Ctrl+[" | "Ctrl+c")
            || super::vim_commands::starts_suffix_count(context.vim_position, key.as_str());
        let recorded_key = if self.playback.is_none() {
            self.recording_key(&key, &context, event)
        } else {
            None
        };
        let decision = self
            .keymap
            .resolver
            .press(key, event.is_held, &context, now);
        // A disabled repeat is inert both while recording and after rebinding.
        // Eligible repeats still carry Call::held through command validation.
        if let Decision::Repeat(binding) = decision
            && binding
                .command
                .as_deref()
                .and_then(|id| self.command_registry.definition(id))
                .is_some_and(|def| def.repeat == nanobug::commands::Repeat::Never)
        {
            return true;
        }
        match decision {
            Decision::Unmatched if pending_motion && !pass_to_grammar => {
                self.invalid_sequence(window, cx);
            }
            Decision::Unmatched => {
                // A held printable key already ended the prefix. Its repeat
                // must see that same state during playback.
                return !self.release_resolved_text(window, cx);
            }
            Decision::Invoke(binding) | Decision::Repeat(binding) => {
                let mut command = BoundCommand::from(binding);
                command.from_selected_group = self.keymap.recording.has_selection();
                if !command.from_selected_group
                    && let Some(input) = recorded_key
                {
                    self.keymap.recording.finish(
                        &mut self.projects.active_mut().editor,
                        &context,
                        Some(binding),
                        input,
                    );
                }
                if matches!(
                    command.id.as_str(),
                    "panel.close"
                        | "surface.close"
                        | "surface.submit"
                        | "surface.release_focus"
                        | "results.close"
                        | "completion.accept"
                        | "completion.cancel"
                        | "results.open"
                        | "files.confirm"
                        | "files.cancel"
                        | "workspace.close_window"
                        | "preview.close"
                        | "workspace.only"
                        | "buffer.close"
                        | "buffer.close_range"
                        | "tabpage.close"
                        | "tabpage.only"
                        | "project.close_tab"
                        | "project.close_all"
                        | "project.open"
                        | "terminal.close"
                        | "start.activate"
                        | "app.quit"
                        | "app.restart"
                ) || context.modal.is_some()
                    && self
                        .command_registry()
                        .definition(&command.id)
                        .is_some_and(|def| def.repeat == nanobug::commands::Repeat::Never)
                {
                    self.held_close_key = Some(event.keystroke.key.clone());
                }
                let remainder = self.take_control_remainder();
                if waiting {
                    self.clear_prefix_state(cx);
                }
                if !self.commit_control_remainder(remainder, window, cx) {
                    return true;
                }
                let was_menu = context.focus == "native"
                    && self.native_overlay().is_some_and(|panel| panel.menu_open());
                self.stage_surface_key(Some((&command.id, event)));
                self.run_key_command(command, event.is_held, window, cx);
                self.stage_surface_key(None);
                if was_menu && self.native_overlay().is_none_or(|panel| !panel.menu_open()) {
                    self.held_close_key = Some(event.keystroke.key.clone());
                }
            }
            Decision::Pending => {
                self.mark_macro_shortcut_pending();
                if let Some(input) = recorded_key {
                    let prefix = self.keymap.resolver.prefix().expect("pending sequence");
                    self.keymap.recording.push(prefix.strokes().len(), input);
                }
                self.retain_text_prefix(event, context);
                self.arm_registered_prefix(window, cx);
            }
            Decision::Invalid | Decision::Cancelled if self.keymap.pending_text.is_some() => {
                // This stroke still belongs to normal input (another prefix, motion, save, ...).
                return !self.release_resolved_text(window, cx)
                    || self.dispatch_registered_key(event, window, cx);
            }
            Decision::Invalid => {
                self.clear_prefix_state(cx);
                self.invalid_sequence(window, cx);
            }
            Decision::Masked | Decision::Cancelled | Decision::TimedOut => {
                self.fail_macro_input(Failure::unavailable("macro_key_unavailable"));
                if context.focus == "terminal" && !context.text {
                    self.cancel_pending_pane_input();
                    self.finish_terminal_normal(window, cx);
                }
                if context.focus == "explorer"
                    || context.vim_has_count
                    || matches!(context.focus, "editor" | "picker" | "command_history")
                        && context.vim_pending
                        && !context.text
                        && context.vim_position != "spelling"
                {
                    self.cancel_pending_pane_input();
                }
                if waiting {
                    self.clear_prefix_state(cx);
                }
            }
            Decision::Suppressed => {}
        }
        true
    }

    pub(super) fn run_key_command(
        &mut self,
        command: BoundCommand,
        held: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let call = self
            .playback_call(&command.id)
            .unwrap_or_else(|| Call::user(self.palette_source(&command.id, Source::Keyboard)));
        let call = if held { call.held() } else { call };
        self.run_bound_command(command, call, window, cx);
    }

    fn run_bound_command(
        &mut self,
        command: BoundCommand,
        call: Call,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.inspector_allows(&command.id) {
            return;
        }
        // A hint page belongs to one grammar position. Completing or
        // extending that position starts the next list at its first page.
        self.hint_page = 0;
        let BoundCommand {
            id,
            mut args,
            grammar_label,
            from_selected_group,
            motion_count,
        } = command;
        let id = id.as_str();
        let selected = (from_selected_group || self.keymap.is_clicked_binding(&call))
            && self.recording_editor();
        let mut owner = self.shortcut_owner();
        if owner.focus == "editor"
            && owner.text
            && !id.starts_with("completion.")
            && id != "vim.insert.backspace"
        {
            self.dismiss_completion(cx);
        }
        if owner.focus == "editor"
            && !accepts_suffix(&self.projects.active().editor, owner.vim_position, id)
        {
            self.invalid_sequence(window, cx);
            return;
        } else if super::window_keys::accepts_count(id) {
            let mut count = std::mem::take(&mut self.keymap.window_count);
            count.before = self.take_window_count();
            if selected && count.before.is_some() {
                // The preset below already includes (or overrides) this
                // number. The earlier physical digits still need an end.
                self.projects
                    .active_mut()
                    .editor
                    .record_macro_input(MacroInput::CancelPending);
            }
            if let Some(n) = count.count().filter(|_| args.get("count").is_none()) {
                args["count"] = n.into();
            }
            owner = self.shortcut_owner();
        } else if owner.focus == "editor"
            && owner.vim_has_count
            && !matches!(id, "edit.undo" | "edit.redo" | "vim.macro.play")
            && nanobug::vim::EditorCommand::named(id).is_none()
        {
            // Only physical keys re-enter this count handling on playback.
            // A recorded choice goes straight to the command registry.
            if !selected && recordable_command(id) {
                self.consume_pending_pane_input();
            } else {
                self.cancel_pending_pane_input();
            }
            owner = self.shortcut_owner();
        }
        self.keymap.vim_prefix = grammar_label.map(|label| {
            let prefix = self
                .keymap
                .vim_prefix
                .take()
                .filter(|(previous, _)| previous.same_target(&owner) && owner.vim_pending)
                .map_or_else(String::new, |(_, prior)| format!("{prior} "));
            (owner.clone(), format!("{prefix}{label}"))
        });
        if from_selected_group {
            self.record_choice(id, &args, &call);
        }
        self.run_user_command(id, args, call, window, cx);
        if motion_count.active() && owner.same_target(&self.shortcut_owner()) {
            let editor = &mut self.projects.active_mut().editor;
            let restored = editor.resume_operator_count(id, motion_count);
            if selected && let Some(operator) = restored {
                editor.record_macro_input(MacroInput::MotionCount {
                    operator,
                    count: motion_count,
                });
            }
        }
        // A registered workspace command also consumes the terminal's single
        // Normal operation. Never resume a different terminal after a switch.
        if owner.focus == "terminal"
            && !owner.text
            && !id.starts_with("terminal.")
            && owner.same_target(&self.shortcut_owner())
        {
            self.finish_terminal_normal(window, cx);
        }
    }

    pub(super) fn record_command_choice(
        &mut self,
        id: &str,
        args: &serde_json::Value,
        call: &Call,
    ) {
        if matches!(
            call.origin(),
            nanobug::commands::Origin::User(Source::Palette | Source::Menu | Source::Pointer)
        ) {
            self.record_choice(id, args, call);
        }
    }

    pub(super) fn run_user_command(
        &mut self,
        id: &str,
        args: serde_json::Value,
        call: Call,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let owner = self.shortcut_owner();
        // Launchers close before the selected command settles. Capture the
        // return target before dispatch, never from a tab opened by the child.
        let return_to = (self.palette.is_some()
            && matches!(id, "palette.execute" | "keymap.control"))
        .then(|| self.shortcut_owner_for(None));
        let request = call.cancellation().clone();
        let execution = self.execute_recorded_command(id, args, call, window, cx);
        if self.playback.as_ref().is_some_and(|p| p.dispatching) {
            self.remember_macro_command(id, execution);
            return;
        }
        if execution.status() == Status::Running {
            let owner = return_to
                .filter(|_| self.palette.is_none())
                .unwrap_or(owner);
            cx.spawn_in(window, async move |view, cx| {
                if let Err(error) = execution.wait_guarded().await {
                    let _ = cx.update(|window, cx| {
                        let _ = view.update(cx, |ws, cx| {
                            if ws.shortcut_owner().same_target(&owner)
                                && !ws.notifications.reported(&request, &error)
                            {
                                ws.key_command_error(error, window, cx);
                            }
                        });
                    });
                }
            })
            .detach();
        } else if let Some(Err(error)) = execution.into_guarded() {
            if self.notifications.reported(&request, &error) {
                return;
            }
            if let Some(reason) = self.center_feedback(id, &error) {
                self.show_notice(MessageLevel::Warning, reason, window, cx);
                return;
            }
            if error.code == "unknown_command"
                && let Some(reason) = self.missing_plugin_binding(id)
            {
                self.warn_shortcut(reason, window, cx);
                return;
            }
            self.key_command_error(error, window, cx);
        }
    }

    fn key_command_error(&mut self, error: Failure, window: &Window, cx: &mut Context<Self>) {
        if error.status == Status::Cancelled
            || matches!(
                error.code.as_str(),
                "repeat_disabled" | super::file_commands::UNFORMATTED
            )
        {
            return;
        }
        let label = match (error.status, error.code.as_str()) {
            (_, "missing_filename") => "palette.missing_filename",
            (_, "read_only_file") => "palette.read_only_file",
            (_, "read_only_preview") => "editor.read_only_preview",
            (_, "no_plain_match") => "shortcut_feedback.no_plain_match",
            (_, "macro_depth") => "shortcut_feedback.macro_depth",
            (_, "macro_events") => "shortcut_feedback.macro_events",
            (_, "macro_timeout") => "shortcut_feedback.macro_timeout",
            (_, "macro_key_unavailable") => "shortcut_feedback.macro_unavailable",
            (_, "save_in_progress") => "palette.save_in_progress",
            (Status::Unavailable, "empty_history") => {
                self.cancel_pending_pane_input();
                "shortcut_feedback.empty_history"
            }
            (Status::Unavailable, "empty_group_history") => "shortcut_feedback.empty_group_history",
            (Status::Unavailable, "stale_group") => "shortcut_feedback.stale_group",
            (
                Status::Failed,
                "transfer_replay_failed"
                | "transfer_capture_failed"
                | "file_mutation_failed"
                | "explorer_refresh_failed",
            ) => return, // The owning window supplied the cause.
            (Status::Failed, _) => "shortcut_feedback.failed",
            (Status::Denied, _) => "shortcut_feedback.denied",
            _ => "shortcut_feedback.unavailable",
        };
        self.warn_shortcut(label, window, cx);
    }

    pub(super) fn invalid_sequence(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.fail_macro_input(Failure::unavailable("invalid_macro_key"));
        self.finish_terminal_normal(window, cx);
        self.cancel_pending_pane_input();
        self.warn_shortcut("shortcut_feedback.invalid", window, cx);
    }
}
