//! Printable physical keys withheld while an explicit text-field binding is still possible.
use super::{Workspace, recording::PrefixRecording};
use crate::grid::render::Rect;
use gpui::{Context, KeyDownEvent, Window};
use nanobug::{
    animation::scroll::ScrollInput,
    shortcuts::bindings::{Context as Owner, Resolver, Sequence, Stroke},
    vim::MacroInput,
};

pub(in crate::grid::workspace) struct PendingText {
    owner: Owner,
    text: String,
    // Only printable suffixes add bytes. A clicked group or a function key
    // can add a level without changing the original string.
    suffixes: Vec<TextSuffix>,
}

struct TextSuffix {
    depth: usize,
    bytes: std::ops::Range<usize>,
    // Clicking a group can reach the same depth without consuming the
    // control characters typed before that click.
    control: bool,
}

impl Workspace {
    fn retained_text(&self) -> Option<&PendingText> {
        self.keymap
            .interrupt
            .as_ref()
            .and_then(|p| p.text.as_ref())
            .or(self.keymap.pending_text.as_ref())
    }

    pub(in crate::grid::workspace) fn pending_text_opening(&self) -> Option<u64> {
        self.retained_text().map(|pending| pending.owner.document)
    }

    pub(in crate::grid::workspace) fn pending_prefix_text_is_current(&self) -> bool {
        self.keymap.pending_text.is_some()
            && self.keymap.interrupt.is_none()
            && self.pending_text_is_current(&self.shortcut_context())
    }

    /// A delayed save may only release the physical keys of the same focused editor.
    pub(in crate::grid::workspace) fn pending_editor_text_is_current(&self) -> bool {
        let current = self.shortcut_context();
        current.focus == "editor" && self.pending_text_is_current(&current)
    }

    fn pending_text_is_current(&self, current: &Owner) -> bool {
        current.text
            && !self.has_active_composition()
            && !self.plugins.protects_input()
            && self.retained_text().is_some_and(|pending| {
                pending.owner.mode == current.mode && pending.owner.same_target(current)
            })
    }

    /// Keep the editor's original insertion point until a wheel frame would move it.
    /// The caller repaints the updated document and advances the same frame once.
    pub(in crate::grid::workspace) fn flush_text_before_scroll(
        &mut self,
        area: Rect,
        input: ScrollInput,
        now: f64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(pending) = self.retained_text() else {
            return false;
        };
        if !matches!(pending.owner.focus, "editor" | "command_history")
            || !self.active_vim_input().is_some_and(|(_, editor)| {
                editor.vim().doc.opening == pending.owner.document
                    && editor.scroll_moves_caret(area, &self.spacing, input, now)
            })
            || !self.pending_text_is_current(&self.shortcut_context())
        {
            return false;
        }
        self.committing_scroll_text = true;
        self.flush_pending_text(window, cx);
        self.committing_scroll_text = false;
        true
    }

    pub(super) fn retain_text_prefix(&mut self, event: &KeyDownEvent, owner: Owner) {
        let prefix = self.keymap.resolver.prefix().expect("pending sequence");
        PendingText::retain(&mut self.keymap.pending_text, prefix, event, owner);
    }

    /// The toolbar borrows the field's target. Keep its typed suffix one level
    /// past the active group so a completed control can remove just that suffix.
    pub(in crate::grid::workspace) fn retain_control_input(
        &mut self,
        event: &KeyDownEvent,
        key: &Stroke,
    ) {
        let (Some(prefix), Some(text)) = (self.keymap.resolver.prefix(), &self.keymap.pending_text)
        else {
            return;
        };
        let depth = prefix.strokes().len() + 1;
        if self.playback.is_none()
            && let Some(MacroInput::Key(name, typed)) = self.recording_key(key, &text.owner, event)
        {
            let input = self.borrowed_control_key(name, typed, &text.owner);
            self.keymap.recording.push(depth, input);
        }
        if key.printable() {
            self.keymap
                .pending_text
                .as_mut()
                .unwrap()
                .push(depth, key, event, true);
        }
    }

    pub(in crate::grid::workspace) fn discard_control_text(&mut self) {
        if let Some(prefix) = self.keymap.resolver.prefix()
            && let Some(text) = &mut self.keymap.pending_text
        {
            let depth = prefix.strokes().len();
            text.truncate_after(depth);
            self.keymap.recording.discard_controls_after(depth);
        }
    }

    /// A completed parent consumes only its own keys. An intervening
    /// pointer choice may have moved to a deeper group in the meantime.
    pub(super) fn take_control_remainder(&mut self) -> Option<(PendingText, Vec<MacroInput>)> {
        let mut pending = self.keymap.pending_text.take()?;
        let text: String = pending
            .suffixes
            .iter()
            .filter(|s| s.control)
            .map(|s| &pending.text[s.bytes.clone()])
            .collect();
        if text.is_empty() {
            return None;
        }
        pending.text = text;
        pending.suffixes.clear();
        Some((pending, self.keymap.recording.take_controls()))
    }

    pub(super) fn commit_control_remainder(
        &mut self,
        remainder: Option<(PendingText, Vec<MacroInput>)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if let Some((text, recording)) = remainder {
            self.deliver_recorded_text(text, recording, window, cx);
            return self.continue_after_macro_text();
        }
        true
    }

    /// A failed printable control ends the whole typed sequence. A real
    /// timeout also separates it from subsequent physical keys on replay.
    pub(in crate::grid::workspace) fn release_control_text(
        &mut self,
        expired: Option<&Resolver>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.recording_editor()
            && let Some(prefix) = self.keymap.resolver.prefix()
        {
            let end = if expired.is_some() {
                MacroInput::ControlTimeout
            } else {
                MacroInput::ControlMismatch
            };
            self.keymap.recording.push(prefix.strokes().len() + 1, end);
        }
        if let Some(child) = expired
            && let Some(text) = &self.keymap.pending_text
        {
            self.keymap.resolver.finish_child_text(child, &text.owner);
        } else {
            self.keymap.resolver.cancel();
        }
        self.release_resolved_text(window, cx)
    }

    pub(in crate::grid::workspace) fn flush_pending_text(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self
            .keymap
            .interrupt
            .as_ref()
            .is_some_and(|p| p.text.is_some())
        {
            self.retire_interrupt(window, cx);
        }
        let Some(pending) = self.keymap.pending_text.take() else {
            return;
        };
        if self.keymap.resolver.prefix().is_some() {
            self.keymap.resolver.cancel();
        }
        let recording = pending.recording(&mut self.keymap.recording, self.playback.is_none());
        self.clear_prefix_state(cx);
        self.deliver_recorded_text(pending, recording, window, cx);
    }

    /// A mismatch is still a rebindable sequence. A timeout has its own event.
    /// Return whether the triggering key may still act on the editor.
    pub(super) fn release_resolved_text(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(pending) = self.keymap.pending_text.take() else {
            return true;
        };
        let recording = pending.recording(&mut self.keymap.recording, false);
        self.clear_prefix_state(cx);
        self.deliver_recorded_text(pending, recording, window, cx);
        self.continue_after_macro_text()
    }

    pub(in crate::grid::workspace) fn deliver_recorded_text(
        &mut self,
        pending: PendingText,
        recording: impl IntoIterator<Item = MacroInput>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let current = self.shortcut_context();
        if self.command_prompt.is_none()
            && !self.plugins.protects_input()
            && current.text
            && current.mode == pending.owner.mode
            && pending.owner.same_target(&current)
        {
            if pending.owner.focus == "editor" {
                self.projects
                    .active_mut()
                    .editor
                    .record_macro_sequence(recording);
            }
            self.deliver_committed_text(&pending.text, window, cx);
        } else {
            self.commit_recorded_text(pending, recording);
        }
    }

    /// A focus owner can also change during publication, outside a native input event.
    /// A retained editor is addressable by opening even after it loses focus. Never follow
    /// the new selection or synthesize commands on the new surface.
    pub(super) fn commit_recorded_text(
        &mut self,
        pending: PendingText,
        recording: impl IntoIterator<Item = MacroInput>,
    ) {
        let owner = pending.owner;
        if owner.focus == "editor"
            && let Some(project) = owner
                .project
                .and_then(|id| self.projects.project_by_scope_mut(id))
            && let Some(editor) = project.editor_by_id_mut(owner.pane)
            && let Some(index) = editor.buffers().iter().position(|buffer| {
                buffer.vim.doc.opening == owner.document && buffer.vim.accepts_text()
            })
        {
            let edit = editor.edit_buffer(index, |vim, register| {
                vim.record_macro_sequence(recording, register);
                vim.paste_text(&pending.text, register)
            });
            if let Some(path) = edit.changed_path {
                self.invalidate_transfer_history(&path);
            }
        }
    }
}

impl PendingText {
    pub(super) fn back_to(&mut self, depth: usize) {
        let mut controls = Vec::new();
        while let Some(suffix) = self.suffixes.last()
            && suffix.depth > depth
        {
            if suffix.control {
                controls.push(self.text.split_off(suffix.bytes.start));
            } else {
                self.text.truncate(suffix.bytes.start);
            }
            self.suffixes.pop();
        }
        for text in controls.into_iter().rev() {
            self.append(depth, &text, true);
        }
    }

    fn truncate_after(&mut self, depth: usize) {
        while let Some(suffix) = self.suffixes.last()
            && suffix.depth > depth
        {
            self.text.truncate(suffix.bytes.start);
            self.suffixes.pop();
        }
    }

    /// The path across a clicked group must stay literal to avoid invoking
    /// a sibling command. Unused toolbar keys still belong to the field.
    fn selected_text(&self, prefix: &mut PrefixRecording) -> Vec<MacroInput> {
        let mut result = Vec::new();
        let mut cursor = 0;
        let mut controls = self.suffixes.iter().filter(|s| s.control);
        for key in prefix.take_controls() {
            // A boundary has no character range. It must not shift the
            // pairing between the next physical key and its actual text.
            if matches!(
                key,
                MacroInput::FlushText
                    | MacroInput::ControlContinuation(_)
                    | MacroInput::DetachedControlKey { text: None, .. }
            ) {
                result.push(key);
                continue;
            }
            let Some(suffix) = controls.next() else { break };
            if cursor < suffix.bytes.start {
                if cursor != 0 && !matches!(result.last(), Some(MacroInput::FlushText)) {
                    result.push(MacroInput::FlushText);
                }
                result.push(MacroInput::Text(
                    self.text[cursor..suffix.bytes.start].to_owned(),
                ));
            }
            result.push(key);
            cursor = suffix.bytes.end;
        }
        if cursor < self.text.len() {
            result.push(MacroInput::Text(self.text[cursor..].to_owned()));
        }
        result
    }

    pub(super) fn recording(
        &self,
        prefix: &mut PrefixRecording,
        forced: bool,
    ) -> impl Iterator<Item = MacroInput> + use<> {
        let selected = prefix.has_selection();
        let text = if selected {
            self.selected_text(prefix)
        } else {
            Vec::new()
        };
        prefix
            .take()
            .chain(text)
            .chain((forced && !selected).then_some(MacroInput::FlushText))
    }

    pub(in crate::grid::workspace) fn retain(
        pending: &mut Option<Self>,
        prefix: &Sequence,
        event: &KeyDownEvent,
        owner: Owner,
    ) {
        let keys = prefix.strokes();
        let last = keys.last().expect("pending stroke");
        if !owner.text || !keys[0].printable() || !last.printable() {
            return;
        }
        let pending = pending.get_or_insert_with(|| PendingText {
            owner,
            text: String::new(),
            suffixes: Vec::new(),
        });
        pending.push(keys.len(), last, event, false);
    }

    fn push(&mut self, depth: usize, last: &Stroke, event: &KeyDownEvent, control: bool) {
        // Preserve Caps Lock and the layout's actual character. The canonical name
        // of a physical space is "Space", which must never enter the document.
        let text = event
            .keystroke
            .key_char
            .as_deref()
            .filter(|ch| !ch.is_empty())
            .unwrap_or_else(|| {
                if last.as_str() == "Space" {
                    " "
                } else {
                    last.as_str()
                }
            });
        self.append(depth, text, control);
    }

    fn append(&mut self, depth: usize, text: &str, control: bool) {
        if depth > 1 || control {
            let start = self.text.len();
            self.suffixes.push(TextSuffix {
                depth,
                bytes: start..start + text.len(),
                control,
            });
        }
        self.text.push_str(text);
    }
}
