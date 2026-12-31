//! Keep human responses separate from macro playback, diagnostics and ordinary typeahead.
mod hints;

use super::super::Workspace;
use gpui::{Context, KeyDownEvent, Window};
use nanobug::{
    commands::{Call, Cancellation, CommandResult, Failure, Invocation, Origin, Source},
    i18n,
    shortcuts::bindings::{Binding, Decision, Keymap, Layer, Resolver},
};
use std::time::Instant;

pub(in crate::grid::workspace) struct ProtectedInput {
    resolver: Resolver,
    timer: Option<gpui::Task<()>>,
    issued: Option<Cancellation>,
    generation: u64,
}

impl Default for ProtectedInput {
    fn default() -> Self {
        Self {
            resolver: Resolver::new(Keymap::default()),
            timer: None,
            issued: None,
            generation: 0,
        }
    }
}

impl ProtectedInput {
    pub(in crate::grid::workspace) fn replace(&mut self, keys: &Resolver) {
        self.cancel();
        self.resolver.timeout = keys.timeout;
        self.resolver.cancel_key = keys.cancel_key.clone();
        let mut bindings = keys
            .map()
            .bindings()
            .filter_map(response_binding)
            .collect::<Vec<_>>();
        // A partial map still has the host's review controls. Explicit masks win.
        if !bindings.iter().any(|b| {
            b.layer == Layer::Host
                && b.modal.as_deref() == Some("command_prompt")
                && b.command.is_some()
        }) {
            bindings.extend(super::super::command_bus::prompt_controls());
        }
        if !bindings.iter().any(|b| {
            b.layer == Layer::Host
                && b.modal.as_deref() == Some("credential")
                && b.command.is_some()
        }) {
            bindings.extend(super::super::plugins::manager_commands::credential_controls());
        }
        self.resolver.replace(Keymap::new(bindings));
    }

    pub(in crate::grid::workspace) fn map(&self) -> &Keymap {
        self.resolver.map()
    }

    pub(in crate::grid::workspace) fn cancel(&mut self) {
        self.timer = None;
        self.resolver.cancel();
        self.changed_target();
    }

    /// Retire the whole ambiguous sequence, including any delayed answer.
    pub(in crate::grid::workspace) fn cancel_interrupt_prefix(&mut self) -> bool {
        if !self
            .resolver
            .candidates()
            .any(|(_, binding)| binding.command.as_deref() == Some("execution.cancel"))
        {
            return false;
        }
        self.cancel();
        true
    }

    /// Movement can change the meaning of Confirm without ending a held navigation key.
    pub(in crate::grid::workspace) fn changed_target(&mut self) {
        self.generation = self.generation.wrapping_add(1);
    }
}

/// Ineligible commands never shadow the real controls. Use the ordinary resolver
/// for conflicts, conditions, explicit unbinds, and prefix and repeat semantics.
fn response_binding(binding: &Binding) -> Option<Binding> {
    if binding.layer == Layer::Plugin {
        return None;
    }
    if super::conflicts_with_prompt_interrupt(binding.modal.as_deref(), &binding.keys) {
        return None;
    }
    let text = match (binding.modal.as_deref()?, binding.command.as_deref()) {
        ("command_prompt", Some("prompt.text" | "prompt.paste")) => Some(true),
        ("command_prompt", Some("prompt.previous_page" | "prompt.next_page")) => Some(false),
        ("command_prompt", Some("prompt.confirm" | "prompt.cancel")) => None,
        ("credential", Some("credential.backspace" | "credential.paste")) => Some(true),
        ("credential", Some("credential.confirm" | "credential.cancel")) => None,
        ("credential", Some("credential.move")) => Some(false),
        ("command_prompt" | "credential", Some("execution.cancel") | None) => None,
        _ => return None,
    };
    let mut binding = binding.clone();
    if let Some(text) = text {
        if binding.text.is_some_and(|required| text != required) {
            return None;
        }
        binding.text = Some(text);
    }
    if binding
        .keys
        .strokes()
        .iter()
        .any(|stroke| stroke.printable() || stroke.as_str() == "<Leader>")
    {
        if binding.text == Some(true) {
            return None;
        }
        binding.text = Some(false);
    }
    Some(binding)
}

impl Workspace {
    /// A source label alone does not prove local input. The grant exists only
    /// during this synchronous response and is distinct from the waiting call.
    pub(in crate::grid::workspace) fn check_protected_response(
        &self,
        request: &Invocation,
        active: bool,
    ) -> CommandResult<()> {
        if !matches!(
            request.call.origin(),
            Origin::User(Source::Keyboard | Source::Pointer)
        ) || request.call.chain().count() != 1
            || !self
                .keymap
                .protected
                .issued
                .as_ref()
                .is_some_and(|stamp| stamp.same_request(request.call.cancellation()))
        {
            return Err(Failure::denied("user_response_required"));
        }
        if !active || self.has_active_composition() {
            return Err(Failure::unavailable("inactive_focus"));
        }
        Ok(())
    }

    pub(in crate::grid::workspace) fn protected_response(
        &mut self,
        id: &str,
        args: serde_json::Value,
        call: Call,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.playback_call(id).is_some() || self.keymap.protected.issued.is_some() {
            return;
        }
        if self.retire_stale_prompt() {
            self.sync(window, cx);
            return;
        }
        self.keymap.protected.issued = Some(call.cancellation().clone());
        // A human's answer must never be recorded as a macro menu/pointer command.
        self.execute_command(id, args, call, window, cx);
        self.keymap.protected.issued = None;
    }

    pub(in crate::grid::workspace) fn protected_response_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Ok(stroke) = crate::ui::keys::stroke(&event.keystroke) else {
            self.keymap.protected.cancel();
            return false;
        };
        let context = self.shortcut_context();
        if context.text
            && (stroke.printable() || event.prefer_character_input || self.has_active_composition())
        {
            self.keymap.protected.cancel();
            return false;
        }
        let now = Instant::now();
        if self.expire_protected_response(now, window, cx) {
            return true;
        }
        let keys = &mut self.keymap.protected;
        let continuing = keys.resolver.prefix().is_some();
        let decision = keys.resolver.press(stroke, event.is_held, &context, now);
        match decision {
            Decision::Invoke(binding) | Decision::Repeat(binding) => {
                keys.timer = None;
                let binding = binding.clone();
                self.perform_protected_binding(binding, event.is_held, window, cx);
            }
            Decision::Pending => {
                let deadline = keys.resolver.deadline().expect("pending response");
                let timer = super::super::deadline::timeout(cx.background_executor(), deadline);
                keys.timer = Some(cx.spawn_in(window, async move |view, cx| {
                    timer.await;
                    let _ = cx.update(|window, cx| {
                        view.update(cx, |ws, cx| {
                            if ws.keymap.protected.resolver.deadline() == Some(deadline) {
                                ws.expire_protected_response(Instant::now(), window, cx);
                            }
                        })
                    });
                }));
                self.hint_page = 0;
                if !continuing {
                    self.hint_delay = Default::default();
                }
                self.refresh_sequence_hint(cx);
                cx.notify();
            }
            Decision::Suppressed => return true,
            other => {
                keys.timer = None;
                if matches!(other, Decision::Invalid) {
                    self.warn_response_key("shortcut_feedback.invalid", window, cx);
                }
            }
        }
        if continuing && self.keymap.protected.resolver.prefix().is_none() {
            self.sync_sequence_hint_delay(cx);
            cx.notify();
        }
        true
    }

    fn expire_protected_response(
        &mut self,
        now: Instant,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self
            .keymap
            .protected
            .resolver
            .deadline()
            .is_none_or(|due| now < due)
        {
            return false;
        }
        let context = self.shortcut_context();
        let keys = &mut self.keymap.protected;
        keys.timer = None;
        self.hint_delay = Default::default();
        cx.notify();
        match keys.resolver.expire(&context, now) {
            Some(Decision::Invoke(binding)) => {
                let binding = binding.clone();
                // A fresh field or review page can have exactly the same shortcut context.
                let generation = keys.generation;
                self.perform_protected_binding(binding, false, window, cx);
                self.keymap.protected.generation != generation
                    || !context.same_target(&self.shortcut_context())
            }
            Some(Decision::TimedOut) => {
                self.warn_response_key("shortcut_feedback.expired", window, cx);
                false
            }
            _ => false,
        }
    }

    fn warn_response_key(&mut self, key: &'static str, window: &Window, cx: &mut Context<Self>) {
        let message = i18n::text(key).into();
        if self.plugins.protects_input() {
            self.warn_plugin_input(message, window, cx);
        } else {
            self.warn_command_prompt(message, window, cx);
        }
    }

    fn perform_protected_binding(
        &mut self,
        binding: Binding,
        held: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(id) = binding.command else { return };
        let call = Call::user(Source::Keyboard);
        let call = if held { call.held() } else { call };
        self.protected_response(&id, binding.args, call, window, cx);
    }
}
