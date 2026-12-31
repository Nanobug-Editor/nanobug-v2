//! The toolbar has its own bindings without changing the owner of the outer sequence.
//! A continuation explicitly bound inside that sequence still has first refusal.
mod recording;

use super::{HintControl, Workspace};
use crate::grid::workspace::{command_bus::HostRegistry, keymap::Hints};
use gpui::{Context, KeyDownEvent, Window};
use nanobug::{
    commands::{
        Call, Cancellation, CommandResult, Definition, Execution, Failure, NoArgs, Origin, Repeat,
        Risk, Source, TargetKind,
    },
    shortcuts::bindings::{
        Binding, Context as KeyContext, Decision, Layer, Resolver, Sequence, Stroke,
    },
    vim::MacroInput,
};
use serde_json::json;
use std::time::Instant;

const ACTIONS: [(&str, &str, &str); 4] = [
    ("sequence.cancel", "Escape", "sequence_controls.cancel"),
    ("sequence.back", "Backspace", "sequence_controls.back"),
    ("sequence.page_up", "PageUp", "sequence_controls.up"),
    ("sequence.page_down", "PageDown", "sequence_controls.down"),
];

pub(in crate::grid::workspace) fn default_bindings(keys: &mut Vec<Binding>) {
    for (id, key, _) in ACTIONS {
        let mut binding = Binding::new(Layer::Profile, key, id)
            .unwrap()
            .modal("sequence");
        if id == "sequence.back" {
            binding = binding.mode("leader");
        }
        keys.push(binding);
    }
}

pub(in crate::grid::workspace) fn register_commands(
    registry: &mut HostRegistry,
) -> CommandResult<()> {
    for (id, _, name) in ACTIONS {
        let page = match id {
            "sequence.page_up" => Some(-1),
            "sequence.page_down" => Some(1),
            _ => None,
        };
        let mut definition = Definition::new(name, TargetKind::Global)
            .risk(Risk::Low)
            .permission(id);
        if page.is_some() {
            definition = definition.repeat(Repeat::Allowed);
        }
        registry.register_named::<NoArgs, ()>(
            id,
            definition,
            move |ws, _, _| {
                if ws.control_is_available(id) {
                    Ok(())
                } else {
                    Err(Failure::unavailable("sequence_unavailable"))
                }
            },
            move |ws, ui, request, _| {
                if let Some(delta) = page {
                    ws.page_sequence_hint(delta, ui.cx);
                } else {
                    if id == "sequence.back"
                        && (ws.pending_text_opening().is_none()
                            || ws.retains_sequence_text(id, &request.call))
                        && ws.back_sequence(
                            ws.keymap.hint_controls.event_time(&request.call),
                            ui.window,
                            ui.cx,
                        )
                    {
                        return Execution::success(());
                    }
                    ws.flush_pending_text(ui.window, ui.cx);
                    ws.dismiss_sequence_hint(ui.cx);
                    ws.finish_terminal_normal(ui.window, ui.cx);
                }
                Execution::success(())
            },
        )?;
    }
    Ok(())
}

#[derive(Default)]
pub(in crate::grid::workspace) struct Controls {
    // Constructed only for a multi-key toolbar shortcut. Its lifetime is bounded by the
    // original input owner's prefix and cannot outlast that prefix or its deadline.
    nested: Option<Resolver>,
    // A successful command needs the entire gesture, including non-printable
    // strokes. The field itself only retains text until that decision.
    recording: Vec<MacroInput>,
    timer: Option<gpui::Task<()>>,
    dispatch: Option<(Cancellation, Instant)>,
}

impl Controls {
    pub(in crate::grid::workspace) fn deadline(&self) -> Option<Instant> {
        self.nested.as_ref().and_then(Resolver::deadline)
    }

    pub(in crate::grid::workspace) fn pending_text(&self) -> Option<&Resolver> {
        self.nested.as_ref().filter(|child| {
            child
                .prefix()
                .is_some_and(|prefix| prefix.strokes()[0].printable())
        })
    }

    // A late timer still represents its original deadline. Only the control
    // being dispatched may use that time, never another command or click.
    fn event_time(&self, call: &Call) -> Instant {
        self.dispatch
            .as_ref()
            .filter(|(request, _)| request.same_request(call.cancellation()))
            .map_or_else(Instant::now, |(_, at)| *at)
    }
}

impl Workspace {
    /// A toolbar gesture belongs to its active input sequence. Commands from
    /// other callers must still commit the original field before dispatch.
    pub(in crate::grid::workspace) fn retains_sequence_text(&self, id: &str, call: &Call) -> bool {
        ACTIONS.iter().any(|(action, _, _)| *action == id)
            && matches!(
                call.origin(),
                Origin::User(Source::Keyboard | Source::Pointer)
            )
            && call.chain().count() == 1
            && !call.has_explicit_target()
            && self.has_active_prefix()
            && self
                .keymap
                .resolver
                .deadline()
                .is_some_and(|due| self.keymap.hint_controls.event_time(call) < due)
            && self.pending_prefix_text_is_current()
    }

    /// Both clocks may be due when a busy window resumes. The toolbar can
    /// complete only while its owning sequence is still active.
    /// Return true when the input owner changed during that dispatch.
    pub(in crate::grid::workspace) fn expire_sequence_deadlines(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.playback.is_some() {
            return false;
        }
        let outer = self.keymap.resolver.deadline();
        let control = self.keymap.hint_controls.deadline();
        if outer.is_none() && control.is_none() {
            return false;
        }
        let now = Instant::now();
        if outer.is_none_or(|due| now < due) && control.is_none_or(|due| now < due) {
            return false;
        }
        let owner = self.shortcut_context();
        if let Some(due) = control
            && due <= now
            && outer.is_none_or(|owner| due < owner)
        {
            self.expire_sequence_control(&owner, due, window, cx);
        }
        self.expire_registered_prefix(now, window, cx)
            || !owner.same_target(&self.shortcut_context())
    }

    pub(in crate::grid::workspace) fn expire_sequence_control(
        &mut self,
        owner: &KeyContext,
        due: Instant,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let controls = std::mem::take(&mut self.keymap.hint_controls);
        if let Some(mut resolver) = controls.nested {
            let context = self.control_context(owner);
            let typing = context.text
                && resolver
                    .prefix()
                    .is_some_and(|p| p.strokes()[0].printable());
            match resolver.expire(&context, due) {
                Some(Decision::Invoke(binding))
                    if !typing || self.control_accepts_text(binding) =>
                {
                    self.discard_control_text();
                    self.perform_bound_control(
                        binding.clone(),
                        controls.recording,
                        None,
                        due,
                        window,
                        cx,
                    );
                }
                Some(Decision::TimedOut | Decision::Invoke(_)) if typing => {
                    self.release_control_text(Some(&resolver), window, cx);
                }
                None if typing => self.flush_pending_text(window, cx),
                _ => {}
            }
        }
    }

    pub(super) fn leader_controls(&self) -> bool {
        self.keymap
            .resolver
            .candidates()
            .any(|(_, binding)| matches!(binding.keys.strokes()[0].as_str(), "<Leader>" | "\\"))
    }

    fn sequence_pages(&self) -> usize {
        self.visible_sequence_hint().map_or(0, |hint| {
            hint.len()
                .div_ceil(self.sequence_hint_layout(&hint).page_size)
        })
    }
    fn control_context(&self, owner: &KeyContext) -> KeyContext {
        KeyContext {
            modal: Some("sequence"),
            focus: "sequence",
            require_explicit_text: true,
            mode: if self.leader_controls() {
                "leader"
            } else {
                "browse"
            },
            ..owner.clone()
        }
    }

    // A matching first stroke belongs to the outer sequence, even if the
    // toolbar shortcut would go on to use a different second stroke.
    fn outer_claims(&self, prefix: &Sequence, owner: &KeyContext, first: &Stroke) -> bool {
        let map = self.keymap.resolver.map();
        let mut next = prefix.strokes().to_vec();
        next.push(first.clone());
        map.partial_match(&next, owner).is_some()
            || map
                .longest_match(&next, owner)
                .is_some_and(|(_, len)| len == next.len())
    }

    pub(super) fn control_hints(&self) -> Hints<'_> {
        let owner = self.shortcut_context();
        let mut hints = self.command_hints_for(&self.control_context(&owner));
        if let Some(prefix) = self.keymap.resolver.prefix() {
            hints.retain_routes(|keys| !self.outer_claims(prefix, &owner, &keys.strokes()[0]));
        }
        hints
    }

    pub(in crate::grid::workspace) fn back_sequence(
        &mut self,
        at: Instant,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let context = self.shortcut_context();
        if let Some((_, prefix)) = self
            .keymap
            .resolver
            .prefix()
            .and_then(|p| p.strokes().split_last())
            && let Some(parent) = self.keymap.resolver.map().partial_match(prefix, &context)
            && self.keymap.resolver.resume_prefix(parent, &context, at)
        {
            self.record_control_back();
            self.arm_registered_prefix(window, cx);
            return true;
        }
        false
    }

    pub(in crate::grid::workspace) fn sequence_control_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        self.resolve_control_key(event, None, window, cx)
    }

    pub(in crate::grid::workspace) fn resolve_control_key(
        &mut self,
        event: &KeyDownEvent,
        restored_parent: Option<&(String, Vec<usize>)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let pending = self.keymap.resolver.prefix();
        if pending.is_none() && !matches!(self.hint_delay, super::HintDelay::Visible)
            || self.has_active_composition()
            || self.accepts_native_text() && !self.pending_prefix_text_is_current()
            || self
                .active_vim_input()
                .is_some_and(|(_, e)| e.wants_language_chord(&event.keystroke))
        {
            return false;
        }
        let Ok(stroke) = crate::ui::keys::stroke(&event.keystroke) else {
            return false;
        };
        let owner = self.shortcut_context();
        let context = self.control_context(&owner);
        let map = self.keymap.resolver.map();
        let now = Instant::now();
        if self.keymap.hint_controls.nested.is_none() {
            // The field tracks the held key that started its own prefix.
            if context.text && event.is_held && stroke.printable() {
                return false;
            }
            let keys = std::slice::from_ref(&stroke);
            let partial = map.partial_match(keys, &context).is_some();
            // A printable unbind masks the shortcut while leaving the
            // character available to the field, as in Resolver::press.
            let complete = map.longest_match(keys, &context).filter(|(binding, _)| {
                !context.text || !stroke.printable() || binding.command.is_some()
            });
            if !partial && complete.is_none() {
                return false;
            }
            if let Some(prefix) = pending
                && self.outer_claims(prefix, &owner, &stroke)
                && !self.restored_control_owns_key(prefix, &stroke, restored_parent)
            {
                return false;
            }
            if !partial {
                let Some((binding, _)) = complete else {
                    return false;
                };
                // In a text field the ordinary Escape still releases pending
                // characters and runs the field's own dismissal or mode change.
                if stroke.as_str() == "Escape"
                    && binding.command.as_deref() == Some("sequence.cancel")
                    && self.accepts_native_text()
                {
                    return false;
                }
                if context.text && stroke.printable() && !self.control_accepts_text(binding) {
                    return false;
                }
                return self.perform_bound_control(
                    binding.clone(),
                    Vec::new(),
                    Some(event),
                    now,
                    window,
                    cx,
                );
            }
            // The held tail of a control such as F11 F11 cannot start a
            // new control and steal the next continuation from its parent.
            if event.is_held {
                return true;
            }
            // A masked Escape can leave the previous control's text at the
            // same depth. Return it to the field before borrowing that level.
            if context.text
                && let Some(prefix) = pending
            {
                self.restore_prefix_input(prefix.strokes().len());
            }
            self.keymap.hint_controls.nested = Some(self.keymap.resolver.independent());
        }
        // An exact short binding normally reserves repeats while its longer
        // alternatives are pending. If the control has no target, let the
        // field handle a hold just as it would with no short binding.
        if event.is_held
            && context.text
            && stroke.printable()
            && let Some(child) = self.keymap.hint_controls.pending_text()
            && let Some(prefix) = child.prefix()
            && prefix.strokes().last() == Some(&stroke)
            && child
                .map()
                .resolve(prefix, &context)
                .is_some_and(|short| !self.control_accepts_text(short))
        {
            self.keymap.resolver.finish_child_text(child, &owner);
            return false;
        }
        let resolver = self.keymap.hint_controls.nested.as_mut().unwrap();
        let typing = context.text
            && resolver
                .prefix()
                .map_or_else(|| stroke.printable(), |p| p.strokes()[0].printable());
        match resolver.press(stroke, event.is_held, &context, now) {
            Decision::Pending => {
                let deadline = resolver.deadline().unwrap();
                let keys = resolver.prefix().unwrap().strokes();
                if typing {
                    let key = keys.last().expect("pending stroke").clone();
                    self.retain_control_input(event, &key);
                }
                // Replay has its own recorded timeout event and never arms
                // a wall-clock timer for this borrowed prefix.
                if self.playback.is_some() {
                    return true;
                }
                if let Some(input) = self.control_macro_input(event) {
                    self.keymap.hint_controls.recording.push(input);
                }
                let timer = super::super::deadline::timeout(cx.background_executor(), deadline);
                self.keymap.hint_controls.timer =
                    Some(cx.spawn_in(window, async move |view, cx| {
                        timer.await;
                        let _ = cx.update(|window, cx| {
                            let _ = view.update(cx, |ws, cx| {
                                if ws.keymap.hint_controls.deadline() == Some(deadline) {
                                    ws.expire_sequence_deadlines(window, cx);
                                }
                            });
                        });
                    }));
            }
            Decision::Invoke(binding) | Decision::Repeat(binding) => {
                let binding = binding.clone();
                let keys = std::mem::take(&mut self.keymap.hint_controls).recording;
                if typing && !self.control_accepts_text(&binding) {
                    return !self.release_control_text(None, window, cx);
                }
                self.discard_control_text();
                self.perform_bound_control(binding, keys, Some(event), now, window, cx);
            }
            Decision::Suppressed => {}
            Decision::Invalid | Decision::Unmatched if typing => {
                if event.is_held && self.keymap.resolver.adopt_text_repeat(resolver) {
                    return false;
                }
                return !self.release_control_text(None, window, cx);
            }
            Decision::Cancelled => {
                if typing {
                    self.record_control_cancel();
                }
                self.keymap.hint_controls = Controls::default();
                // Give the text field its usual Escape path, including any
                // explicit control binding or mask. With the nested prefix
                // gone this is a first stroke, so it cannot cancel again.
                if self.accepts_native_text() {
                    return self.sequence_control_key(event, window, cx);
                }
            }
            Decision::Invalid => {
                self.keymap.hint_controls = Controls::default();
                // Dismissal drops the prefix. Return its text to the original
                // input (including prompts) before clearing the owner.
                self.flush_pending_text(window, cx);
                self.dismiss_sequence_hint(cx);
                self.invalid_sequence(window, cx);
            }
            _ => self.keymap.hint_controls = Controls::default(),
        }
        true
    }

    fn control_accepts_text(&self, binding: &Binding) -> bool {
        binding
            .command
            .as_deref()
            .is_some_and(|id| self.control_is_available(id))
    }

    // Only the toolbar can know it has no page or group to act on. Other
    // commands must first commit the field, then check their target and grants.
    fn control_is_available(&self, id: &str) -> bool {
        match id {
            // Reserved stop keys can hide every row without ending the prefix.
            "sequence.cancel" => self.has_active_prefix() || self.active_sequence_hint().is_some(),
            "sequence.back" => self.leader_controls() && self.active_sequence_hint().is_some(),
            "sequence.page_up" | "sequence.page_down" => {
                self.active_sequence_hint().is_some() && self.sequence_pages() > 1
            }
            _ => true,
        }
    }

    fn perform_bound_control(
        &mut self,
        binding: Binding,
        keys: Vec<MacroInput>,
        event: Option<&KeyDownEvent>,
        at: Instant,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(id) = binding.command.as_deref() else {
            return true;
        };
        if id.starts_with("sequence.page_") && self.sequence_pages() <= 1
            || id == "sequence.cancel" && self.keymap.resolver.prefix().is_none()
        {
            return false;
        }
        let held = event.is_some_and(|event| event.is_held);
        let command = !ACTIONS.iter().any(|(action, _, _)| *action == id);
        let selected = command && self.record_control_command(id, keys, event);
        if command && self.pending_prefix_text_is_current() {
            // Commit under the original request. Only a successful receipt
            // can supply the document version for the bound command.
            self.flush_pending_text(window, cx);
            if !self.continue_after_macro_text() {
                return true;
            }
        }
        let call = self
            .playback_call(id)
            .unwrap_or_else(|| Call::user(Source::Keyboard));
        if selected {
            self.record_choice(id, &binding.args, &call);
        }
        let previous = self
            .keymap
            .hint_controls
            .dispatch
            .replace((call.cancellation().clone(), at));
        self.run_user_command(
            id,
            binding.args,
            if held { call.held() } else { call },
            window,
            cx,
        );
        self.keymap.hint_controls.dispatch = previous;
        true
    }

    pub(super) fn apply_hint_control(
        &mut self,
        control: HintControl,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let id = match control {
            HintControl::Back => "sequence.back",
            HintControl::Close => "sequence.cancel",
        };
        self.run_user_command(id, json!({}), Call::user(Source::Pointer), window, cx);
    }
}
