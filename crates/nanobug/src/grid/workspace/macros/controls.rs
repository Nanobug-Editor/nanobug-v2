//! Only real user input may interrupt the current execution.
use super::super::keymap::{BoundCommand, PendingText};
use super::super::leader_hint::PassiveHint;
use super::{HostRegistry, Workspace};
use crate::ui::components::grid_shortcut::GridShortcut;
use gpui::{Context, KeyDownEvent, MouseButton, MouseDownEvent, Window};
use nanobug::{
    commands::{
        Call, CommandResult, Definition, Execution, Failure, NoArgs, OriginKind, Risk, Source,
        TargetKind, Ui,
    },
    i18n,
    shortcuts::bindings::{Binding, Decision, Resolver, Stroke},
    vim::MacroInput,
};
use std::{ops::Range, time::Instant};

/// A real user's interrupt sequence has its own deadline, independent of macro keys.
pub(in crate::grid::workspace) struct Interrupt {
    resolver: Resolver,
    recording: Vec<MacroInput>,
    pub(in crate::grid::workspace) text: Option<PendingText>,
    timer: Option<gpui::Task<()>>,
}

impl Interrupt {
    /// Keep a user's original printable input with its editor. The playback
    /// and queued sleep keys never own this recording.
    fn release_text(&mut self, boundary: MacroInput) -> Option<(PendingText, Vec<MacroInput>)> {
        let mut recording = std::mem::take(&mut self.recording);
        let text = self.text.take()?;
        if !recording.is_empty() {
            recording.push(boundary);
        }
        Some((text, recording))
    }
}

pub(super) fn register(registry: &mut HostRegistry) -> CommandResult<()> {
    registry.register_named::<NoArgs, ()>(
        "execution.cancel",
        Definition::new("commands.cancel_execution", TargetKind::Global)
            .sources([OriginKind::User])
            .risk(Risk::Low),
        |ws, _, _| {
            if ws.can_interrupt() {
                Ok(())
            } else {
                Err(Failure::unavailable("no_running_execution"))
            }
        },
        |ws, ui, _, _| {
            if ws.playback.is_some() {
                ws.stop_macro(Failure::cancelled(), ui.window, ui.cx);
            } else if ws.editor_sleep.is_some() {
                ws.finish_editor_sleep(true, ui.window, ui.cx);
            } else if let Some(token) = ws.running_shells.last() {
                token.cancel();
            }
            Execution::success(())
        },
    )?;
    Ok(())
}

/// One snapshot for a complete hint lookup, including both halves of a Vim binding.
#[derive(Default)]
pub(in crate::grid::workspace) struct StopKeys(Option<GridShortcut<'static>>);

impl StopKeys {
    pub(in crate::grid::workspace) fn reachable(&self, suffix: &[Stroke]) -> bool {
        let Some(button) = &self.0 else {
            return true;
        };
        suffix.iter().all(|stroke| {
            let key = stroke.as_str();
            if super::super::input_fields::prompt_interrupt(key) {
                return false;
            }
            let Some(alt) = key.strip_prefix("Alt+") else {
                return true;
            };
            let alt = alt.strip_prefix("Fn+").unwrap_or(alt);
            let letter = alt.strip_prefix("Shift+").unwrap_or(alt);
            !button.matches(letter)
        })
    }
}

impl Workspace {
    fn can_interrupt(&self) -> bool {
        self.playback.as_ref().map_or_else(
            || self.editor_sleep.is_some() || !self.running_shells.is_empty(),
            |play| !play.dispatching,
        )
    }

    fn allows_interrupt_keys(&self) -> bool {
        self.inspector_allows("execution.cancel")
            && !self.palette.as_ref().is_some_and(|page| page.recording())
    }

    /// A macro may be dispatching its first prompt frame, but will be paused on input.
    pub(in crate::grid::workspace) fn stop_keys(&self) -> StopKeys {
        let active =
            (self.playback.is_some() || self.can_interrupt()) && self.allows_interrupt_keys();
        StopKeys(active.then(|| GridShortcut::localized_button(i18n::text("commands.stop_macro"))))
    }

    pub(in crate::grid::workspace) fn check_macro_focus(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(play) = self.playback.as_ref().filter(|p| !p.dispatching) else {
            return;
        };
        let asking = self
            .command_prompt
            .as_ref()
            .is_some_and(|prompt| prompt.belongs_to(play.root.call.cancellation()))
            || self.awaiting_project_trust(play.root.call.cancellation());
        if !self.keymap.vim_enabled
            || !self.current_file(&play.root.target)
            || self.projects.active().focus != super::super::layout::Focus::Editor
            || (!asking
                && (self.modal_open()
                    || self.native_overlay_focused()
                    || self.terminal_keys_active()))
        {
            self.stop_macro(Failure::cancelled(), window, cx);
        }
    }

    pub(in crate::grid::workspace) fn stop_macro(
        &mut self,
        reason: Failure,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.interrupt_macro(reason, false, window, cx);
    }

    fn interrupt_macro(
        &mut self,
        reason: Failure,
        user_input: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(play) = self.playback.as_ref().filter(|p| !p.dispatching) else {
            return;
        };
        let token = play.root.call.cancellation().clone();
        let sleeping = self.editor_sleep.is_some();
        let confirming = play.confirming && self.current_file(&play.root.target);
        self.finish_macro(Err(reason), user_input, Ui::new(window, cx));
        token.cancel();
        self.cancel_trust_command(&token, window, cx);
        if sleeping {
            self.finish_editor_sleep(true, window, cx);
        }
        if confirming {
            self.cancel_pending_pane_input();
        }
        if self
            .command_prompt
            .as_ref()
            .is_some_and(|p| p.belongs_to(&token))
        {
            self.keymap.protected.cancel();
            self.command_prompt.take().unwrap().cancel();
            self.sync(window, cx);
        }
    }

    pub(in crate::grid::workspace) fn macro_cancel_button(
        &self,
    ) -> Option<(GridShortcut<'static>, Range<usize>)> {
        if !self.can_interrupt() {
            return None;
        }
        let button = GridShortcut::localized_button(i18n::text("commands.stop_macro"));
        let right = self.footer_slots().position.end;
        let start = right.saturating_sub(button.columns(&self.spacing));
        Some((button, start..right))
    }

    pub(in crate::grid::workspace) fn interrupt_hint(&self) -> Option<PassiveHint> {
        let pending = self.keymap.interrupt.as_ref()?;
        let owner = self.interrupt_context();
        let extra = (!owner.vim_pending)
            .then(|| self.deferred_vim_rows(&pending.resolver, &owner))
            .into_iter()
            .flatten()
            .map(|row| (row.label, row.name));
        self.passive_hint(&pending.resolver, extra, |binding| {
            self.command_title_for(binding.command.as_deref()?, &binding.args)
        })
    }

    fn take_interrupt(&mut self, cx: &mut Context<Self>) -> Option<Interrupt> {
        let pending = self.keymap.interrupt.take()?;
        if self.editor_sleep.is_none() {
            self.hint_delay = Default::default();
            self.hint_page = 0;
            cx.notify();
        }
        Some(pending)
    }

    pub(in crate::grid::workspace) fn take_interrupt_text(
        &mut self,
        cx: &mut Context<Self>,
    ) -> Option<(PendingText, Vec<MacroInput>)> {
        self.take_interrupt(cx)?.release_text(MacroInput::FlushText)
    }

    pub(in crate::grid::workspace) fn retire_interrupt(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some((text, recording)) = self.take_interrupt_text(cx) {
            self.deliver_recorded_text(text, recording, window, cx);
        }
    }

    fn issue_interrupt(&mut self, source: Source, window: &mut Window, cx: &mut Context<Self>) {
        self.retire_interrupt(window, cx);
        self.run_user_command(
            "execution.cancel",
            serde_json::json!({}),
            Call::user(source),
            window,
            cx,
        );
    }

    fn arm_interrupt(
        &mut self,
        mut pending: Interrupt,
        continuing: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let deadline = pending.resolver.deadline().expect("pending interrupt");
        let timer = super::super::deadline::timeout(cx.background_executor(), deadline);
        pending.timer = Some(cx.spawn_in(window, async move |view, cx| {
            timer.await;
            let _ = cx.update(|window, cx| {
                view.update(cx, |ws, cx| ws.expire_interrupt(Instant::now(), window, cx))
            });
        }));
        self.keymap.interrupt = Some(pending);
        if self.editor_sleep.is_none() {
            self.hint_page = 0;
            if !continuing {
                self.hint_delay = Default::default();
            }
            self.refresh_sequence_hint(cx);
            cx.notify();
        }
    }

    fn expire_interrupt(
        &mut self,
        now: Instant,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self
            .keymap
            .interrupt
            .as_ref()
            .and_then(|p| p.resolver.deadline())
            .is_none_or(|due| now < due)
        {
            return false;
        }
        if !self.can_interrupt() {
            self.retire_interrupt(window, cx);
            return false;
        }
        let mut pending = self.take_interrupt(cx).unwrap();
        let owner = self.interrupt_context();
        let completed = if self.editor_sleep.is_none() && !owner.vim_pending {
            Self::completed_vim_action(&pending.resolver, &owner)
        } else {
            None
        };
        let decision = pending.resolver.expire(&owner, now);
        match decision {
            Some(Decision::Invoke(binding))
                if binding.command.as_deref() == Some("execution.cancel") =>
            {
                self.issue_interrupt(Source::Keyboard, window, cx);
                true
            }
            Some(Decision::Invoke(binding)) if self.editor_sleep.is_none() => {
                if !pending.recording.is_empty() {
                    pending.recording.push(MacroInput::Timeout);
                }
                self.run_shared_binding(binding, pending.recording, window, cx);
                !owner.same_target(&self.shortcut_context())
            }
            Some(Decision::TimedOut) | None if pending.text.is_some() => {
                let boundary = if decision.is_some() {
                    MacroInput::Timeout
                } else {
                    MacroInput::FlushText
                };
                let (text, recording) = pending.release_text(boundary).unwrap();
                self.deliver_recorded_text(text, recording, window, cx);
                false
            }
            Some(Decision::TimedOut) if self.editor_sleep.is_none() => {
                if let Some(steps) = completed {
                    self.stop_macro_for_navigation(window, cx);
                    if self.playback.is_some() || self.shortcut_context() != owner {
                        return true;
                    }
                    if !pending.recording.is_empty() {
                        let editor = &mut self.projects.active_mut().editor;
                        editor.record_macro_sequence(
                            pending.recording.into_iter().chain([MacroInput::Timeout]),
                        );
                    }
                    self.run_timed_vim_action(steps, window, cx);
                    return !owner.same_target(&self.shortcut_context());
                }
                self.warn_shortcut("shortcut_feedback.expired", window, cx);
                false
            }
            _ => false,
        }
    }

    fn run_shared_binding(
        &mut self,
        binding: &Binding,
        recording: Vec<MacroInput>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Record only a completed ordinary keyboard gesture. Neither a stop
        // sequence nor a discarded suffix may change the active register.
        if !recording.is_empty()
            && binding
                .command
                .as_deref()
                .is_some_and(super::super::keymap::recordable_command)
        {
            let editor = &mut self.projects.active_mut().editor;
            editor.record_macro_sequence(recording);
        }
        self.stop_macro_for_navigation(window, cx);
        self.run_key_command(BoundCommand::from(binding), false, window, cx);
    }

    pub(in crate::grid::workspace) fn press_macro_stop(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some((_, slot)) = self.macro_cancel_button() else {
            return false;
        };
        let area = self.footer_bounds();
        let x = f32::from(event.position.x - area.left()) / self.metrics.cw;
        if event.button != MouseButton::Left
            || event.click_count != 1
            || !area.contains(&event.position)
            || !slot.contains(&(x as usize))
        {
            return false;
        }
        self.issue_interrupt(Source::Pointer, window, cx);
        true
    }

    pub(in crate::grid::workspace) fn macro_control_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        // Inspection and shortcut capture own the physical stroke, including
        // emergency keys. Never execute the action the user is inspecting.
        if !self.can_interrupt() || !self.allows_interrupt_keys() {
            self.retire_interrupt(window, cx);
            return false;
        }
        let now = Instant::now();
        if self.expire_interrupt(now, window, cx) {
            return true;
        }
        if !self.can_interrupt() {
            return false;
        }
        let key = &event.keystroke;
        let chord = crate::ui::keys::chord(key);
        let mnemonic = key.modifiers.alt
            && !key.modifiers.control
            && !key.modifiers.platform
            && self
                .macro_cancel_button()
                .is_some_and(|(button, _)| button.matches(&key.key));
        let emergency = super::super::input_fields::prompt_interrupt(&chord);
        if emergency
            && let Some(prompt) = &self.command_prompt
            && self
                .playback
                .as_ref()
                .is_none_or(|play| !prompt.belongs_to(play.root.call.cancellation()))
        {
            // The foreground question owns this key. Only a question from the
            // current playback may stop the whole waiting chain here.
            return false;
        }
        if emergency || mnemonic {
            if !event.is_held {
                self.issue_interrupt(Source::Keyboard, window, cx);
            }
            return true;
        }
        // Background commands leave the foreground key stream free. Only sleep
        // and suspended playback need to separate live input from queued keys.
        if self.playback.is_none() && self.editor_sleep.is_none() {
            return false;
        }
        if self.command_prompt.is_some() || self.plugins.protects_input() {
            // The prompt owns a separate local stream. Resolve mapped stops there
            // alongside other responses, including ones sharing the same prefix.
            self.retire_interrupt(window, cx);
            return false;
        }
        if self.editor_sleep.is_none()
            && self.accepts_native_text()
            && (event.prefer_character_input
                || self.has_active_composition()
                    && !key.modifiers.control
                    && !key.modifiers.platform)
        {
            // The layout/IME, rather than the physical stroke, supplies this character.
            self.stop_macro_for_navigation(window, cx);
            self.retire_interrupt(window, cx);
            return false;
        }
        let continuing = self.keymap.interrupt.is_some() && self.editor_sleep.is_none();
        let consumed = self.resolve_interrupt(event, now, window, cx);
        if continuing && self.keymap.interrupt.is_none() {
            self.sync_sequence_hint_delay(cx);
            cx.notify();
        }
        consumed
    }

    fn resolve_interrupt(
        &mut self,
        event: &KeyDownEvent,
        now: Instant,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        // A suspended macro may already own the primary resolver. A physical
        // sequence must never be extended by keys from that replay.
        let mut pending = self.keymap.interrupt.take().unwrap_or_else(|| Interrupt {
            resolver: self.keymap.resolver.independent(),
            recording: Vec::new(),
            text: None,
            timer: None,
        });
        let context = self.interrupt_context();
        if pending.resolver.sync_context(&context)
            && let Some((text, recording)) = pending.release_text(MacroInput::FlushText)
        {
            self.deliver_recorded_text(text, recording, window, cx);
        }
        let resolver = &mut pending.resolver;
        let key = crate::ui::keys::stroke(&event.keystroke);
        if event.is_held && resolver.prefix().is_some() {
            // A held key cannot extend a sequence. A printable repeat, however,
            // belongs to the typist. Preserve its repeat state after takeover.
            if pending.text.is_some()
                && let Ok(stroke) = key
                && matches!(
                    resolver.press(stroke, true, &context, now),
                    Decision::Unmatched
                )
            {
                self.stop_macro_for_navigation(window, cx);
                self.keymap.resolver = pending.resolver;
                self.deliver_recorded_text(pending.text.unwrap(), pending.recording, window, cx);
                return false;
            }
            self.keymap.interrupt = Some(pending);
            return true;
        }
        let shared = self.editor_sleep.is_none() && resolver.prefix().is_some();
        if shared
            && !context.vim_pending
            && let Ok(stroke) = &key
            && let Some(prefix) = resolver.unclaimed_prefix(stroke, &context)
            && let Some(deferred) =
                super::super::vim_commands::prefix_steps(resolver.map(), &context, prefix)
            && deferred.accepts(resolver.map(), stroke)
        {
            // Release the replay before handing the live prefix to normal dispatch.
            // The current event is still unconsumed and will be recorded there.
            self.stop_macro_for_navigation(window, cx);
            if self.playback.is_some() || self.shortcut_context() != context {
                return true;
            }
            self.keymap
                .take_over_prefix(pending.resolver, pending.recording);
            return false;
        }
        // With no prefix, classify a hold only to swallow a configured
        // stop key before ordinary navigation could cancel this new run.
        let mut recorded_key = None;
        let decision = key.map_or(Decision::Invalid, |stroke| {
            if self.editor_sleep.is_none() && !event.is_held {
                recorded_key = self.recording_key(&stroke, &context, event);
            }
            resolver.press(stroke, false, &context, now)
        });
        match decision {
            Decision::Invoke(binding) if binding.command.as_deref() == Some("execution.cancel") => {
                if !event.is_held {
                    self.issue_interrupt(Source::Keyboard, window, cx);
                }
                return true;
            }
            Decision::Invoke(binding) if shared => {
                pending.recording.extend(recorded_key);
                self.run_shared_binding(binding, pending.recording, window, cx);
                return true;
            }
            Decision::Invalid | Decision::Cancelled if pending.text.is_some() => {
                self.stop_macro_for_navigation(window, cx);
                // The mismatching key continues through normal input and records itself.
                self.deliver_recorded_text(pending.text.unwrap(), pending.recording, window, cx);
                return false;
            }
            Decision::Invalid if shared => {
                // The suspended macro may still own a Vim confirmation or syntax request.
                self.warn_shortcut("shortcut_feedback.invalid", window, cx);
                return true;
            }
            Decision::Cancelled | Decision::Masked if shared => return true,
            Decision::Pending => {
                // Sleep queues typeahead. Outside sleep we own the entire branch
                // even after it diverges from the stop key.
                if shared
                    || resolver
                        .candidates()
                        .any(|(_, b)| b.command.as_deref() == Some("execution.cancel"))
                {
                    if !event.is_held {
                        pending.recording.extend(recorded_key);
                        if !self.pause_editor_input(event) {
                            let prefix = resolver.prefix().expect("pending sequence");
                            PendingText::retain(&mut pending.text, prefix, event, context);
                        }
                        self.arm_interrupt(pending, shared, window, cx);
                    }
                    return true;
                }
            }
            _ => {}
        }
        if self.macro_confirmation_key(event, window, cx) {
            return true;
        }
        self.stop_macro_for_navigation(window, cx);
        false
    }

    fn stop_macro_for_navigation(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.command_prompt.is_none()
            && self.editor_sleep.is_none()
            && !self
                .playback
                .as_ref()
                .is_some_and(|play| self.awaiting_project_trust(play.root.call.cancellation()))
        {
            // User navigation, even away and back in one turn, takes priority.
            self.interrupt_macro(Failure::cancelled(), true, window, cx);
        }
    }
}
