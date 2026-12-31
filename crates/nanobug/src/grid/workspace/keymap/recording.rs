//! Keep physical inputs with their unresolved shortcut until its outcome is known.
use super::{Binding, Call, KeyContext, MacroInput, Workspace, accepts_suffix, recordable_command};
use crate::grid::windows::editor::EditorWindow;
use nanobug::shortcuts::bindings::{Resolver, Sequence, Stroke};

fn matching_parent_lengths<'a>(
    resolver: &'a Resolver,
    path: &'a str,
    depth: usize,
) -> impl Iterator<Item = usize> + 'a {
    resolver.candidates().filter_map(move |(keys, _)| {
        let strokes = keys.strokes();
        (strokes.len() > depth
            && strokes
                .iter()
                .map(Stroke::as_str)
                .eq(path.split_whitespace().take(strokes.len())))
        .then_some(strokes.len())
    })
}

impl Workspace {
    pub(in crate::grid::workspace) fn record_control_back(&mut self) {
        if self.keymap.pending_text.is_some() {
            self.keymap
                .recording
                .remember_parent_conflicts(&self.keymap.resolver);
        }
    }

    /// Back removed the group in which the user actually typed the key.
    /// Only a new, explicit binding on that path may take it away.
    pub(in crate::grid::workspace) fn restored_control_owns_key(
        &self,
        prefix: &Sequence,
        stroke: &Stroke,
        restored: Option<&(String, Vec<usize>)>,
    ) -> bool {
        let Some((path, previous)) = restored else {
            return false;
        };
        let depth = prefix.strokes().len();
        path.split_whitespace().take(depth + 1).eq(prefix
            .strokes()
            .iter()
            .chain([stroke])
            .map(Stroke::as_str))
            && matching_parent_lengths(&self.keymap.resolver, path, depth)
                .all(|length| previous.contains(&length))
    }

    pub(in crate::grid::workspace) fn record_control_cancel(&mut self) {
        if self.recording_editor()
            && let Some(prefix) = self.keymap.resolver.prefix()
        {
            self.keymap
                .recording
                .push(prefix.strokes().len() + 1, MacroInput::CancelControl);
        }
    }

    pub(in crate::grid::workspace) fn control_macro_input(
        &self,
        event: &gpui::KeyDownEvent,
    ) -> Option<MacroInput> {
        if !self.recording_editor() {
            return None;
        }
        let key = crate::ui::keys::stroke(&event.keystroke).ok()?;
        match self.recording_key(&key, &self.shortcut_context(), event)? {
            MacroInput::Key(name, text) => Some(MacroInput::ControlKey(name, text)),
            held => Some(held),
        }
    }

    /// A clicked group has no physical route to replay. Return true when
    /// the command must be recorded by choice after its text is delivered.
    pub(in crate::grid::workspace) fn record_control_command(
        &mut self,
        id: &str,
        keys: Vec<MacroInput>,
        event: Option<&gpui::KeyDownEvent>,
    ) -> bool {
        if !self.recording_editor()
            || !recordable_command(id)
            || event.is_some_and(|e| e.is_held)
                && self
                    .command_registry()
                    .definition(id)
                    .is_some_and(|def| def.repeat == nanobug::commands::Repeat::Never)
        {
            return false;
        }
        if self.keymap.recording.has_selection() {
            return true;
        }
        let last = match event {
            Some(event) => self.control_macro_input(event),
            None => Some(MacroInput::ControlTimeout),
        };
        let Some(prefix) = self.keymap.resolver.prefix() else {
            return true;
        };
        let depth = prefix.strokes().len() + 1;
        let recording = &mut self.keymap.recording;
        for input in keys.into_iter().chain(last) {
            recording.push(depth, input);
        }
        // A non-text parent can still complete, or be cancelled, after the
        // toolbar action has taken effect. Publish this gesture exactly once.
        if self.keymap.pending_text.is_none() {
            let editor = &mut self.projects.active_mut().editor;
            editor.record_macro_sequence(recording.take());
            recording.published_depth = depth - 1;
        }
        false
    }

    /// Only public presets are portable. Prompt answers belong to the invocation.
    pub(in crate::grid::workspace) fn record_choice(
        &mut self,
        id: &str,
        args: &serde_json::Value,
        call: &Call,
    ) {
        if !self.recording_editor() || !recordable_command(id) {
            return;
        }
        let input = if call.has_explicit_target() {
            // Dropping an explicit tab or pane would redirect its effects to the current one.
            MacroInput::Unavailable
        } else if args.as_object().is_some_and(|args| args.is_empty()) {
            let vim = self.projects.active().editor.vim();
            let position = vim.command_position();
            if super::super::vim_commands::awaits_suffix(position)
                && let Some(command) = nanobug::vim::EditorCommand::named(id)
                && vim.accepts_command(command)
            {
                MacroInput::VimSuffix {
                    position,
                    id: command.id,
                }
            } else {
                MacroInput::Command(id.to_owned())
            }
        } else if self.command_registry().validate_preset(id, args).is_ok() {
            MacroInput::Preset(id.to_owned(), args.clone())
        } else {
            MacroInput::Unavailable
        };
        self.projects.active_mut().editor.record_macro_input(input);
    }
}

/// A pointer can enter a group without typing a stroke, and count edits can
/// share a single depth. Never truncate the register based on the hint path.
#[derive(Default)]
pub(super) struct PrefixRecording {
    // Parent strokes that a completed toolbar action already placed in the register.
    published_depth: usize,
    // None marks a group entered by pointer. A deferred operator and its
    // partially typed motion can each contain their own selection.
    inputs: Vec<(usize, Option<MacroInput>)>,
}

impl PrefixRecording {
    pub(super) fn published(&self) -> bool {
        self.published_depth > 0
    }

    pub(super) fn push(&mut self, depth: usize, input: MacroInput) {
        self.inputs.push((depth, Some(input)));
    }

    pub(super) fn select_group(&mut self, depth: usize) {
        self.inputs.push((depth, None));
    }

    pub(super) fn has_selection(&self) -> bool {
        self.inputs.iter().any(|(_, input)| input.is_none())
    }

    pub(super) fn discard_controls_after(&mut self, depth: usize) {
        while self.inputs.last().is_some_and(|(level, _)| *level > depth) {
            self.inputs.pop();
        }
    }

    /// Backing out discards the entered group but never consumes unfinished
    /// control keys. Keep them with the parent in their original order.
    pub(super) fn back_to(&mut self, depth: usize) {
        if self.inputs.last().is_some_and(|(level, _)| *level > depth) {
            self.inputs.retain_mut(|(level, input)| {
                if matches!(
                    input,
                    Some(
                        MacroInput::ControlKey(..)
                            | MacroInput::ControlContinuation(_)
                            | MacroInput::DetachedControlKey { .. }
                            | MacroInput::CancelControl
                    )
                ) {
                    *level = (*level).min(depth);
                }
                *level <= depth
            });
        }
        if depth < self.published_depth {
            self.published_depth = depth;
            self.push(depth, MacroInput::ShortcutDepth(depth));
        }
    }

    fn remember_parent_conflicts(&mut self, resolver: &Resolver) {
        let Some(outer) = resolver.prefix() else {
            return;
        };
        let depth = outer.strokes().len();
        // Only a first stroke can be claimed by the restored parent. Read
        // backwards to see the entire gesture before examining that stroke.
        let mut tail = None;
        for (level, input) in self.inputs.iter_mut().rev() {
            if *level <= depth {
                break;
            }
            let Some(MacroInput::DetachedControlKey {
                key,
                prefix,
                parent,
                ..
            }) = input
            else {
                tail = None;
                continue;
            };
            let path = tail.get_or_insert_with(|| format!("{outer} {prefix}"));
            if key == prefix {
                let taken = matching_parent_lengths(resolver, path, depth).collect();
                *parent = Some((std::mem::take(path), taken));
                tail = None;
            }
        }
    }

    /// A pointer choice replays by command. Its unused control keys still
    /// follow the field's live bindings, ending before the chosen command.
    pub(super) fn take_controls(&mut self) -> Vec<MacroInput> {
        let mut keys: Vec<_> = std::mem::take(&mut self.inputs)
            .into_iter()
            .filter_map(|(_, input)| {
                let mut input = input?;
                match input {
                    MacroInput::ControlKey(key, text) => Some(MacroInput::Key(key, text)),
                    MacroInput::DetachedControlKey { ref mut parent, .. } => {
                        *parent = None;
                        Some(input)
                    }
                    key @ MacroInput::ControlContinuation(_) => Some(key),
                    // No toolbar remains after the click. Close the field's
                    // partial shortcut before the next independent gesture.
                    MacroInput::CancelControl => Some(MacroInput::FlushText),
                    _ => None,
                }
            })
            .collect();
        if !keys.is_empty() && !matches!(keys.last(), Some(MacroInput::FlushText)) {
            keys.push(MacroInput::FlushText);
        }
        keys
    }

    pub(super) fn take(&mut self) -> impl Iterator<Item = MacroInput> + use<> {
        self.published_depth = 0;
        std::mem::take(&mut self.inputs)
            .into_iter()
            .filter_map(|(_, input)| match input? {
                // With a physical parent the resolver has its real context.
                key @ MacroInput::DetachedControlKey {
                    parent: Some(_), ..
                } => Some(key),
                MacroInput::DetachedControlKey {
                    key, text: None, ..
                } => Some(MacroInput::ControlContinuation(key)),
                MacroInput::DetachedControlKey { key, text, .. } => {
                    Some(MacroInput::ControlKey(key, text))
                }
                input => Some(input),
            })
    }

    /// Vim accepted the beginning of a deferred binding. A partially matched
    /// alias after the operator still belongs to the shortcut resolver.
    /// Return true when the accepted part needs to be recorded by command.
    pub(super) fn accept_grammar(&mut self, editor: &mut EditorWindow, consumed: usize) -> bool {
        let end = self.inputs.partition_point(|(depth, _)| *depth <= consumed);
        // A selected suffix will replay by command, without the physical key
        // that disambiguated this operator. Record the accepted steps as
        // commands too, retaining any selection in the unfinished alias.
        let selected = self.has_selection();
        let accepted = self.inputs.drain(..end);
        if selected {
            drop(accepted);
        } else {
            editor.record_macro_sequence(accepted.filter_map(|(_, input)| input));
        }
        for (depth, _) in &mut self.inputs {
            *depth -= consumed;
        }
        selected
    }

    /// A short binding ends with a timeout instead of one more physical key.
    pub(super) fn finish(
        &mut self,
        editor: &mut EditorWindow,
        context: &KeyContext,
        binding: Option<&Binding>,
        last: MacroInput,
    ) {
        if let Some(id) = binding.and_then(|b| b.command.as_deref())
            && (!recordable_command(id) || !accepts_suffix(editor, context.vim_position, id))
        {
            return;
        }
        editor.record_macro_sequence(self.take().chain([last]));
    }
}
