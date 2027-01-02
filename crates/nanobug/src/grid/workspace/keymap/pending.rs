//! The pending prefix owns one cancellable timer and revalidates clickable continuations.
use super::super::{keyboard::leader_group_caption, vim_commands::VimChoice};
use super::{Decision, MacroInput, Workspace};
use gpui::{Context, Window};
use nanobug::{
    commands::{Call, Registration, Source},
    i18n,
    shortcuts::bindings::{Context as KeyContext, Resolver, Sequence},
};
use std::time::Instant;

pub(in crate::grid::workspace) struct Hint {
    pub prefix: String,
    pub deadline: Option<Instant>,
    pub title: String,
    pub rows: Vec<HintRow>,
}

#[derive(Clone)]
pub(in crate::grid::workspace) struct HintRow {
    pub label: String,
    pub name: String,
    choice: Choice,
}

#[derive(Clone)]
enum Choice {
    Registered(Sequence, Registration),
    Group(Sequence),
    Vim(VimChoice),
}

impl HintRow {
    /// The original registration is checked against the live registry at activation.
    pub(in crate::grid::workspace) fn same_choice(&self, other: &Self) -> bool {
        match (&self.choice, &other.choice) {
            (Choice::Registered(a, _), Choice::Registered(b, _))
            | (Choice::Group(a), Choice::Group(b)) => a == b,
            (Choice::Vim(a), Choice::Vim(b)) => a == b,
            _ => false,
        }
    }

    pub(in crate::grid::workspace) fn is_group(&self) -> bool {
        matches!(self.choice, Choice::Group(_))
    }
    pub(in crate::grid::workspace) fn vim(label: String, name: String, choice: VimChoice) -> Self {
        Self {
            label,
            name,
            choice: Choice::Vim(choice),
        }
    }
}

impl Workspace {
    pub(in crate::grid::workspace) fn timed_vim_hint(
        &self,
        resolver: &Resolver,
        owner: &KeyContext,
    ) -> Option<HintRow> {
        let commands = Self::completed_vim_action(resolver, owner)?;
        let name = self.command_title(&commands.last()?.id)?;
        let delay = i18n::format(
            "shortcut_feedback.timeout",
            &[("ms", &resolver.delay()?.as_millis())],
        );
        Some(HintRow::vim(delay, name.to_owned(), VimChoice::Timeout))
    }

    pub(in crate::grid::workspace) fn run_timed_vim_action(
        &mut self,
        steps: Vec<super::BoundCommand>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        for command in steps {
            self.run_key_command(command, false, window, cx);
            if !self.shortcut_context().vim_pending {
                break;
            }
        }
    }

    pub(in crate::grid::workspace) fn discard_macro_prefix(&mut self, cx: &mut Context<Self>) {
        self.keymap.pending_text = None;
        self.cancel_registered_prefix(cx);
    }

    /// Finish the replay's gesture in the field or Vim. A live interrupt
    /// sequence belongs to a separate resolver.
    pub(in crate::grid::workspace) fn release_macro_prefix(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // A motion's search prompt may itself be holding a text shortcut.
        // Deliver its text to the verified owner before unwinding the preview.
        if self.keymap.pending_text.is_some() && !self.release_control_text(None, window, cx) {
            return;
        }
        if self.keymap.resolver.prefix().is_some() {
            self.cancel_primary_prefix(cx);
        }
        self.cancel_macro_command(window, cx);
    }

    pub(in crate::grid::workspace) fn flush_macro_prefix(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(deadline) = self.keymap.resolver.deadline() {
            self.expire_registered_prefix(deadline, window, cx);
        }
    }
    pub(in crate::grid::workspace) fn registered_hint(&self) -> Option<Hint> {
        let resolver = &self.keymap.resolver;
        let prefix = resolver.prefix()?;
        let depth = prefix.strokes().len();
        let delay = i18n::format(
            "shortcut_feedback.timeout",
            &[("ms", &resolver.delay()?.as_millis())],
        );
        let mut groups = std::collections::BTreeSet::new();
        let stop_keys = self.stop_keys();
        let mut rows = resolver
            .candidates()
            .filter_map(|(keys, binding)| {
                let id = binding.command.as_deref()?;
                // A scratch grammar prefix only asks for the next argument.
                // It is not an executable timeout choice alongside a user mapping.
                if keys == prefix
                    && matches!(id, "command_history.edit" | "picker.vim")
                    && binding.args["operation"]
                        .as_str()
                        .and_then(nanobug::vim::EditorCommand::named)
                        .and_then(|command| command.prefix_position())
                        .is_some()
                {
                    return None;
                }
                if !self.inspector_allows(id) || !stop_keys.reachable(&keys.strokes()[depth..]) {
                    return None;
                }
                let name = self.command_title_for(id, &binding.args)?;
                if matches!(binding.keys.strokes()[0].as_str(), "<Leader>" | "\\")
                    && keys.strokes().len() > depth + 1
                {
                    let group = &keys.strokes()[..=depth];
                    let path = group[1..]
                        .iter()
                        .map(|stroke| stroke.as_str())
                        .collect::<String>();
                    let caption = match path.as_str() {
                        "f" if id == "history.open" => Some("file_history.group"),
                        _ => leader_group_caption(&path),
                    };
                    let group_name = caption
                        .map(|key| i18n::text(key).to_owned())
                        .or_else(|| self.plugin_leader_caption(id, &path));
                    if let Some(name) = group_name {
                        let label = group[depth].to_string();
                        if !groups.insert(label.clone()) {
                            return None;
                        }
                        return Some(HintRow {
                            label,
                            name,
                            choice: Choice::Group(
                                resolver
                                    .map()
                                    .partial_match(group, &self.shortcut_context())?,
                            ),
                        });
                    }
                }
                let label = if keys == prefix {
                    delay.clone()
                } else {
                    super::key_label(keys)
                        .split_whitespace()
                        .skip(prefix.strokes().len())
                        .collect::<Vec<_>>()
                        .join(" ")
                };
                Some(HintRow {
                    label,
                    name: name.to_owned(),
                    choice: Choice::Registered(
                        keys.clone(),
                        self.command_registry().registration(id)?,
                    ),
                })
            })
            .collect::<Vec<_>>();
        rows.extend(self.deferred_vim_rows(resolver, &self.shortcut_context()));
        // The timeout action is not a continuation key. Keep the next physical strokes
        // at the top so that adding an overlapping default cannot move their click targets.
        rows.sort_by_key(|row| row.label == delay);
        let deadline = resolver.deadline()?;
        let prefix = super::key_label(prefix);
        (!rows.is_empty()).then(|| Hint {
            deadline: Some(deadline),
            title: format!("{prefix}   {delay}"),
            prefix,
            rows,
        })
    }

    pub(in crate::grid::workspace) fn hint_deadline_is_current(
        &self,
        deadline: Option<Instant>,
    ) -> bool {
        self.keymap.resolver.deadline() == deadline
            && deadline.is_none_or(|due| Instant::now() < due)
    }

    /// A condition can change after painting without moving the input field.
    /// Pointer controls must retire the same stale prefix as keyboard input.
    pub(in crate::grid::workspace) fn sync_hint_target(
        &mut self,
        deadline: Option<Instant>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        self.sync_registered_prefix(window, cx);
        self.hint_deadline_is_current(deadline)
    }

    pub(in crate::grid::workspace) fn activate_registered_hint(
        &mut self,
        deadline: Option<Instant>,
        row: &HintRow,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.sync_hint_target(deadline, window, cx) {
            return;
        }
        match &row.choice {
            Choice::Group(keys) => {
                let context = self.shortcut_context();
                if self
                    .keymap
                    .resolver
                    .resume_prefix(keys.clone(), &context, Instant::now())
                {
                    if self.recording_editor() {
                        self.keymap.recording.select_group(keys.strokes().len());
                    }
                    self.arm_registered_prefix(window, cx);
                }
            }
            Choice::Registered(keys, stamp) => {
                let Some(prefix) = self.keymap.resolver.prefix() else {
                    return;
                };
                let command = self
                    .keymap
                    .resolver
                    .candidates()
                    .find_map(|(candidate, b)| {
                        let id = b.command.as_deref()?;
                        (candidate == keys
                            && self
                                .stop_keys()
                                .reachable(&candidate.strokes()[prefix.strokes().len()..])
                            && stamp.current(self.command_registry(), id))
                        .then(|| super::BoundCommand::from(b))
                    });
                let Some(command) = command else { return };
                let remainder = self.take_control_remainder();
                self.cancel_registered_prefix(cx);
                if self.commit_control_remainder(remainder, window, cx) {
                    self.run_clicked_binding(command, window, cx);
                }
            }
            Choice::Vim(choice) => {
                let Some(steps) = choice.resolve(self) else {
                    return;
                };
                self.cancel_registered_prefix(cx);
                for command in steps {
                    self.run_clicked_binding(command, window, cx);
                    if !self.shortcut_context().vim_pending {
                        return;
                    }
                }
            }
        }
    }

    fn run_clicked_binding(
        &mut self,
        command: super::BoundCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Only the shortcut being completed may claim a pending editor count.
        // A pointer label alone also covers unrelated buttons and menu items.
        let call = Call::user(Source::Pointer);
        let previous = self
            .keymap
            .clicked_binding
            .replace(call.cancellation().clone());
        self.run_bound_command(command, call, window, cx);
        self.keymap.clicked_binding = previous;
    }

    pub(super) fn clear_prefix_state(&mut self, cx: &mut Context<Self>) {
        if self.keymap.recording.published() && self.recording_editor() {
            self.projects
                .active_mut()
                .editor
                .record_macro_input(MacroInput::ShortcutDepth(0));
        }
        self.keymap.recording = Default::default();
        self.keymap.timer = None;
        self.keymap.hint_controls = Default::default();
        self.hint_page = 0;
        self.hint_delay = super::super::HintDelay::Idle;
        cx.notify();
    }

    pub(in crate::grid::workspace) fn cancel_registered_prefix(&mut self, cx: &mut Context<Self>) {
        self.keymap.protected.cancel();
        if let Some((pending, recording)) = self.take_interrupt_text(cx) {
            self.commit_recorded_text(pending, recording);
        }
        self.cancel_primary_prefix(cx);
    }

    /// Only a physical branch that can stop this job belongs to its lifetime.
    /// Leave the playback resolver and sleep queue untouched when jobs overlap.
    pub(in crate::grid::workspace) fn retire_background_prefix(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.playback.is_some() || self.editor_sleep.is_some() {
            return;
        }
        if self.keymap.protected.cancel_interrupt_prefix() {
            self.sync_sequence_hint_delay(cx);
            cx.notify();
        }
        if !self.keymap.has_interrupt_prefix() {
            return;
        }
        if self.keymap.pending_text.is_some() {
            self.flush_pending_text(window, cx);
        } else {
            self.cancel_primary_prefix(cx);
        }
    }

    pub(in crate::grid::workspace) fn cancel_primary_prefix(&mut self, cx: &mut Context<Self>) {
        if self.keymap.resolver.cancel() {
            if let Some(pending) = self.keymap.pending_text.take() {
                let recording =
                    pending.recording(&mut self.keymap.recording, self.playback.is_none());
                self.commit_recorded_text(pending, recording);
            }
            self.clear_prefix_state(cx);
        }
    }

    pub(in crate::grid::workspace) fn sync_registered_prefix(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.keymap.resolver.tracking_context() {
            return;
        }
        let context = self.shortcut_context();
        if self.keymap.resolver.sync_context(&context) {
            if self.keymap.pending_text.is_some() {
                self.flush_pending_text(window, cx);
            } else {
                self.clear_prefix_state(cx);
            }
        }
    }

    /// Return true when an overdue command changed the input target within the same modal.
    pub(in crate::grid::workspace) fn expire_registered_prefix(
        &mut self,
        now: Instant,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self
            .keymap
            .resolver
            .deadline()
            .is_none_or(|deadline| now < deadline)
        {
            return false;
        }
        let context = self.shortcut_context();
        let recording = self.recording_editor();
        let selected = self.keymap.recording.has_selection();
        let completed = Self::completed_vim_action(&self.keymap.resolver, &context);
        let discard = recording
            && self.keymap.pending_text.is_none()
            && (self.keymap.has_interrupt_prefix() || selected);
        // A deadline can race a focus change before the next UI sync. The
        // previous owner lost the prefix, the new one did not time out.
        let Some(action) = self.keymap.resolver.expire(&context, now) else {
            if self.keymap.pending_text.is_some() {
                self.flush_pending_text(window, cx);
            } else {
                self.clear_prefix_state(cx);
            }
            return false;
        };
        if recording && !selected {
            let editor = &mut self.projects.active_mut().editor;
            match action {
                Decision::Invoke(b) => {
                    self.keymap
                        .recording
                        .finish(editor, &context, Some(b), MacroInput::Timeout)
                }
                Decision::TimedOut if !discard || completed.is_some() => self
                    .keymap
                    .recording
                    .finish(editor, &context, None, MacroInput::Timeout),
                _ => {}
            }
        }
        if let (Decision::TimedOut, Some(mut steps)) = (action, completed) {
            for command in &mut steps {
                command.from_selected_group = selected;
            }
            self.clear_prefix_state(cx);
            self.run_timed_vim_action(steps, window, cx);
            return !context.same_target(&self.shortcut_context());
        }
        let mut remainder = None;
        let invocation = match action {
            Decision::Invoke(b) => {
                let mut command = super::BoundCommand::from(b);
                command.from_selected_group = selected;
                self.resume_control_repeat(&context);
                remainder = self.take_control_remainder();
                Some(command)
            }
            Decision::TimedOut if self.keymap.pending_text.is_some() => {
                self.resume_control_repeat(&context);
                self.release_resolved_text(window, cx);
                return false;
            }
            Decision::TimedOut => {
                if discard {
                    self.cancel_pending_pane_input();
                } else {
                    self.consume_pending_pane_input();
                }
                self.warn_shortcut("shortcut_feedback.expired", window, cx);
                None
            }
            _ => None,
        };
        self.clear_prefix_state(cx);
        if let Some(command) = invocation {
            if !self.commit_control_remainder(remainder, window, cx) {
                return false;
            }
            // A command can open a review inside the same modal. Flushing search
            // text above can also change the highlighted row, but keeps the field.
            let center = |ws: &Self| {
                ws.palette
                    .as_ref()
                    .filter(|_| context.modal == Some("keymap"))
                    .map(|page| page.center_target())
            };
            let page = center(self);
            self.run_key_command(command, false, window, cx);
            return page != center(self);
        }
        false
    }

    // When the parent expires first, its command can consume only the
    // parent's own strokes. The last borrowed letter returns to the field.
    fn resume_control_repeat(&mut self, owner: &KeyContext) {
        if self.keymap.pending_text.is_some()
            && let Some(child) = self.keymap.hint_controls.pending_text()
        {
            self.keymap.resolver.finish_child_text(child, owner);
        }
    }

    pub(in crate::grid::workspace) fn restore_prefix_input(&mut self, depth: usize) {
        self.keymap.recording.back_to(depth);
        if let Some(text) = &mut self.keymap.pending_text {
            text.back_to(depth);
        }
    }

    pub(in crate::grid::workspace) fn arm_registered_prefix(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let depth = self
            .keymap
            .resolver
            .prefix()
            .expect("pending sequence")
            .strokes()
            .len();
        self.keymap.window_count.back_to(depth);
        if self.playback.is_some() {
            return;
        }
        self.keymap.invalidate_hint_press();
        // A partially typed toolbar shortcut belongs to the old group only.
        // Preserve its end even if backing out later removes the click.
        if self.keymap.pending_text.is_some() && self.keymap.hint_controls.pending_text().is_some()
        {
            self.record_control_cancel();
        }
        self.keymap.hint_controls = Default::default();
        self.restore_prefix_input(depth);
        let deadline = self
            .keymap
            .resolver
            .deadline()
            .expect("pending key deadline");
        let timer = super::super::deadline::timeout(cx.background_executor(), deadline);
        self.keymap.timer = Some(cx.spawn_in(window, async move |view, cx| {
            timer.await;
            let _ = cx.update(|window, cx| {
                let _ = view.update(cx, |ws, cx| {
                    if ws.keymap.resolver.deadline() == Some(deadline) {
                        ws.expire_sequence_deadlines(window, cx);
                    }
                });
            });
        }));
        self.hint_page = 0;
        self.refresh_sequence_hint(cx);
        cx.notify();
    }
}
