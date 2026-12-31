//! Keep original keyboard events distinct from literal IME commits and stable command IDs.
use super::{Workspace, register_name};
use gpui::{Context, KeyDownEvent, Keystroke, Window};
use nanobug::{
    commands::{
        Call, CommandResult, Execution, Failure, Invocation, Source, Status, TargetKind, Ui,
    },
    vim::{MacroFrame, MacroInput, Mode},
};
use serde_json::json;

impl super::Playback {
    pub(super) fn unfinished_command(&self, ws: &Workspace) -> Option<&MacroFrame> {
        self.frames.last().filter(|frame| {
            ws.keymap.vim_enabled
                && ws.shortcut_focus_for(ws.shortcut_modal()) == "editor"
                && frame.has_unfinished_command(ws.projects.active().editor.vim())
        })
    }
}

impl Workspace {
    pub(in crate::grid::workspace) fn cancel_macro_command(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(frame) = self
            .playback
            .as_ref()
            .and_then(|play| play.unfinished_command(self))
        else {
            return false;
        };
        self.keymap.vim_prefix = None;
        let edit = self
            .projects
            .active_mut()
            .editor
            .edit(|vim, register| frame.cancel_command(vim, register));
        self.apply_edit(edit, window, cx);
        cx.notify();
        true
    }

    pub(in crate::grid::workspace) fn mark_macro_shortcut_pending(&mut self) {
        if let Some(play) = self.playback.as_mut().filter(|p| p.dispatching) {
            play.pending_shortcut_key = true;
        }
    }

    pub(in crate::grid::workspace) fn fail_macro_input(&mut self, reason: Failure) {
        if let Some(play) = self.playback.as_mut().filter(|p| p.dispatching) {
            play.step = Some(Execution::failure(reason));
        }
    }

    /// A single stroke can release an earlier text prefix and then run its
    /// own command. Follow only the successful commit's verified receipt.
    pub(in crate::grid::workspace) fn continue_after_macro_text(&mut self) -> bool {
        let Some(play) = self.playback.as_ref().filter(|play| play.dispatching) else {
            return true;
        };
        if play
            .step
            .as_ref()
            .is_none_or(|step| step.status() != Status::Success)
        {
            return false;
        }
        match self.checked_macro_target() {
            Ok(root) => {
                self.playback.as_mut().unwrap().root = root;
                true
            }
            Err(reason) => {
                self.fail_macro_input(reason);
                false
            }
        }
    }

    pub(in crate::grid::workspace) fn recording_editor(&self) -> bool {
        self.playback.is_none()
            && self
                .projects
                .active_project()
                .is_some_and(|p| p.editor.register().is_recording_macro())
            && self.shortcut_context().focus == "editor"
    }

    pub(in crate::grid::workspace) fn record_editor_key(&mut self, event: &KeyDownEvent) {
        if !self.recording_editor() {
            return;
        }
        let vim = self.projects.active().editor.vim();
        if let Ok(stroke) = crate::ui::keys::stroke(&event.keystroke) {
            // The native grammar still owns an unbound q when a caller supplies a
            // partial keymap. A q bound to another command was captured upstream.
            if stroke.as_str() == "q"
                && vim.command_position() == "command"
                && vim.mode == Mode::Normal
            {
                return;
            }
            if vim.accepts_text() && stroke.printable() {
                let typed = event
                    .keystroke
                    .key_char
                    .clone()
                    .or_else(|| crate::ui::keys::normal_character(&event.keystroke));
                if let Some(text) = typed {
                    self.keymap.recording_keys.push_back((
                        stroke.into_string(),
                        text,
                        event.is_held,
                    ));
                }
            } else {
                self.projects
                    .active_mut()
                    .editor
                    .record_macro_input(MacroInput::Key(stroke.into_string(), None));
            }
        }
    }
    pub(in crate::grid::workspace) fn owns_macro_draft(&self, invocation: &Invocation) -> bool {
        self.playback.as_ref().is_some_and(|play| {
            play.dispatching
                && play.draft == Some(play.frames.len())
                && play.frames.iter().all(MacroFrame::authored)
                && invocation.call.user_macro()
                && play
                    .root
                    .call
                    .cancellation()
                    .same_request(invocation.call.cancellation())
        })
    }

    pub(in crate::grid::workspace) fn remember_macro_command(
        &mut self,
        id: &str,
        execution: Execution,
    ) {
        let play = self.playback.as_mut().expect("playing command");
        if id == "vim.open_ex"
            && execution.status() == nanobug::commands::Status::Success
            && self.projects.active().editor.vim().mode == Mode::Command
        {
            play.draft = Some(play.frames.len());
        }
        if id == "vim.prompt.submit" || id == "vim.leave_mode" {
            play.draft = None;
        }
        if play
            .step
            .as_ref()
            .is_none_or(|prior| prior.status() == Status::Success)
        {
            play.step = Some(execution);
        }
    }
    pub(in crate::grid::workspace) fn macro_argument(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.projects.active().editor.vim().expects_macro_register() {
            return false;
        }
        let Some(name) =
            crate::ui::keys::normal_character(&event.keystroke).and_then(|s| s.chars().next())
        else {
            return false;
        };
        if !register_name(name)
            || name == '@'
                && self
                    .projects
                    .active()
                    .editor
                    .register()
                    .repeats_special_register()
        {
            // Only direct syntax can repeat a command the current user did not record.
            if self.playback.is_some() {
                self.fail_macro_input(Failure::denied("source_denied"));
                return true;
            }
            return false;
        }
        let call = self
            .playback_call("vim.macro.play")
            .unwrap_or_else(|| Call::user(Source::Keyboard));
        self.run_user_command(
            "vim.macro.play",
            json!({"register": name}),
            call,
            window,
            cx,
        );
        true
    }

    pub(in crate::grid::workspace) fn playback_call(&self, id: &str) -> Option<Call> {
        self.playback.as_ref().filter(|p| p.dispatching).map(|p| {
            p.root.call.sequence_step(
                self.command_registry()
                    .definition(id)
                    .map_or(TargetKind::Focused, |d| d.target),
            )
        })
    }

    fn dispatch_macro_key(
        &mut self,
        event: &KeyDownEvent,
        control: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        // A held printable stroke can still belong to the borrowed prefix.
        // Let that resolver transfer its repeat state back to the field.
        (control || event.is_held)
            && self.keymap.resolver.prefix().is_some()
            && self.sequence_control_key(event, window, cx)
            || self.dispatch_registered_key(event, window, cx)
    }

    pub(super) fn dispatch_macro_input(
        &mut self,
        input: MacroInput,
        ui: Ui<'_, '_, Self>,
    ) -> CommandResult<()> {
        let play = self.playback.as_mut().expect("dispatching macro");
        let pending_shortcut_key = std::mem::take(&mut play.pending_shortcut_key);
        let claimed_control = play.claimed_control;
        let control = matches!(input, MacroInput::ControlKey(..));
        match input {
            MacroInput::Held(name) => {
                let mut event = key_event(&name)?;
                event.is_held = true;
                self.dispatch_macro_key(&event, control, ui.window, ui.cx);
            }
            MacroInput::HeldText { key, text } => {
                let mut event = key_event(&key)?;
                event.is_held = true;
                if !self.dispatch_macro_key(&event, control, ui.window, ui.cx)
                    && self.projects.active().editor.vim().accepts_text()
                {
                    self.commit_text(&text, ui.window, ui.cx);
                }
            }
            MacroInput::DetachedControlKey {
                ref key,
                ref text,
                parent: Some(ref parent),
                ..
            } if {
                let mut event = key_event(key)?;
                event.keystroke.key_char = text.clone();
                self.resolve_control_key(&event, Some(parent), ui.window, ui.cx)
            } => {}
            MacroInput::DetachedControlKey {
                ref prefix,
                ref shadowed,
                parent: None,
                leader,
                ref text,
                ..
            } if self.detached_control_shadows_field(leader, prefix, shadowed) => {
                if self.pending_prefix_text_is_current() {
                    self.flush_pending_text(ui.window, ui.cx);
                    if !self.continue_after_macro_text() {
                        return Ok(());
                    }
                }
                if let Some(typed) = text {
                    self.commit_text(typed, ui.window, ui.cx);
                }
            }
            MacroInput::ControlContinuation(name)
            | MacroInput::DetachedControlKey {
                key: name,
                text: None,
                ..
            } => {
                self.replay_control_continuation(&key_event(&name)?, ui.window, ui.cx);
            }
            MacroInput::Key(name, text)
            | MacroInput::ControlKey(name, text)
            | MacroInput::DetachedControlKey {
                key: name, text, ..
            } => {
                let mut event = key_event(&name)?;
                event.keystroke.key_char = text;
                if self.dispatch_macro_key(&event, control, ui.window, ui.cx) {
                    return Ok(());
                }
                // A partial keymap must not delegate Ex submission to raw Vim.
                let vim = self.projects.active().editor.vim();
                if vim.mode == Mode::Command
                    && matches!(name.as_str(), "Enter" | "Ctrl+j" | "Ctrl+m")
                {
                    return Err(Failure::denied("source_denied"));
                }
                if !self.editor_key_down(&event, ui.window, ui.cx)
                    && self.projects.active().editor.vim().accepts_text()
                {
                    let text = event
                        .keystroke
                        .key_char
                        .as_deref()
                        .unwrap_or(if name == "Space" { " " } else { &name });
                    if text.chars().count() == 1 {
                        self.commit_text(text, ui.window, ui.cx);
                    }
                }
            }
            MacroInput::CancelPending => {
                // A rebound operator can still be a prefix. Cancel only the replay
                // stream, leaving a live user's independent sequence untouched.
                self.cancel_primary_prefix(ui.cx);
                if !self.cancel_macro_command(ui.window, ui.cx) {
                    // An omitted action can also have discarded a count or register.
                    self.cancel_pending_pane_input();
                }
            }
            MacroInput::Timeout => self.flush_macro_prefix(ui.window, ui.cx),
            // An untouched parent survives a cancelled toolbar gesture. If
            // it took any of these keys, the boundary now belongs to it too.
            MacroInput::CancelControl if !claimed_control => {
                self.keymap.hint_controls = Default::default();
            }
            MacroInput::ControlMismatch
                if !claimed_control && self.keymap.hint_controls.deadline().is_none() => {}
            // Back can keep a real parent. Once the shortcut has become
            // Vim grammar there are no resolver levels to return to.
            MacroInput::ShortcutDepth(depth)
                if depth > 0 && self.keymap.resolver.prefix().is_some() =>
            {
                while self
                    .keymap
                    .resolver
                    .prefix()
                    .is_some_and(|p| p.strokes().len() > depth)
                {
                    if !self.back_sequence(std::time::Instant::now(), ui.window, ui.cx) {
                        self.release_macro_prefix(ui.window, ui.cx);
                        break;
                    }
                }
            }
            MacroInput::CancelControl
            | MacroInput::ControlMismatch
            | MacroInput::FlushText
            | MacroInput::ShortcutDepth(_) => {
                self.release_macro_prefix(ui.window, ui.cx);
            }
            MacroInput::ControlTimeout => {
                let owner = self.shortcut_context();
                if let Some(due) = self.keymap.hint_controls.deadline() {
                    self.expire_sequence_control(&owner, due, ui.window, ui.cx);
                } else if pending_shortcut_key {
                    // Only the last stroke may transfer its timeout.
                    self.flush_macro_prefix(ui.window, ui.cx);
                }
                if claimed_control && owner.same_target(&self.shortcut_context()) {
                    // The gesture ends here even when its timed command
                    // just handed an incomplete operator to Vim.
                    self.release_macro_prefix(ui.window, ui.cx);
                }
            }
            MacroInput::VimSuffix { position, id } => {
                // The physical key that handed an operator to Vim can belong
                // to the selected alias, so it is absent from the recording.
                let resolver = &self.keymap.resolver;
                if let Some(prefix) = resolver.prefix() {
                    let grammar = super::super::vim_commands::prefix_steps(
                        resolver.map(),
                        &self.shortcut_context(),
                        prefix,
                    )
                    .filter(|grammar| grammar.partial.is_none())
                    .ok_or_else(|| Failure::unavailable("macro_key_unavailable"))?;
                    self.cancel_primary_prefix(ui.cx);
                    self.run_timed_vim_action(grammar.steps, ui.window, ui.cx);
                    if self
                        .playback
                        .as_ref()
                        .and_then(|p| p.step.as_ref())
                        .is_some_and(|step| step.status() != Status::Success)
                    {
                        return Ok(());
                    }
                }
                if self.shortcut_context().vim_position != position {
                    return Err(Failure::unavailable("macro_key_unavailable"));
                }
                self.run_user_command(
                    id,
                    json!({}),
                    self.playback_call(id).unwrap(),
                    ui.window,
                    ui.cx,
                );
            }
            MacroInput::MotionCount { operator, count } => {
                self.projects
                    .active_mut()
                    .editor
                    .resume_operator_count(operator, count)
                    .ok_or_else(|| Failure::unavailable("macro_key_unavailable"))?;
            }
            MacroInput::Unavailable => return Err(Failure::unavailable("macro_key_unavailable")),
            MacroInput::Preset(id, args) => {
                // A reloaded command may have gained sensitive or incompatible fields.
                self.command_registry().validate_preset(&id, &args)?;
                self.run_user_command(
                    &id,
                    args,
                    self.playback_call(&id).unwrap(),
                    ui.window,
                    ui.cx,
                );
            }
            MacroInput::Command(id) => self.run_user_command(
                &id,
                json!({}),
                self.playback_call(&id).unwrap(),
                ui.window,
                ui.cx,
            ),
            MacroInput::Paste => self.run_user_command(
                "text.paste",
                json!({}),
                self.playback_call("text.paste").unwrap(),
                ui.window,
                ui.cx,
            ),
            MacroInput::Text(text) => {
                if !self.projects.active().editor.vim().accepts_text() {
                    return Err(Failure::unavailable("inactive_focus"));
                }
                self.commit_text(&text, ui.window, ui.cx);
            }
        }
        Ok(())
    }
}

fn key_event(name: &str) -> CommandResult<KeyDownEvent> {
    let mut key = Keystroke::default();
    let mut raw = name;
    while raw != "+"
        && let Some((modifier, rest)) = raw.split_once('+')
    {
        match modifier {
            "Ctrl" => key.modifiers.control = true,
            "Shift" => key.modifiers.shift = true,
            "Alt" => key.modifiers.alt = true,
            "Meta" => key.modifiers.platform = true,
            "Fn" => key.modifiers.function = true,
            _ => return Err(Failure::failed("invalid_macro_key")),
        }
        raw = rest;
    }
    if matches!(raw.as_bytes(), [b'A'..=b'Z']) {
        key.modifiers.shift = true;
    }
    key.key = if raw == " " {
        "space".into()
    } else {
        raw.to_ascii_lowercase()
    };
    Ok(KeyDownEvent {
        keystroke: key,
        is_held: false,
        prefer_character_input: false,
    })
}
