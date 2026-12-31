//! Preserve a borrowed physical key when a pointer replaces its parent.
use super::{KeyContext, MacroInput, Resolver, Sequence, Workspace};
use gpui::{Context, KeyDownEvent, Window};

impl Workspace {
    /// A non-printable stroke borrowed by a text control has no input of
    /// its own. Only a real continuation may consume it after rebinding.
    pub(in crate::grid::workspace) fn replay_control_continuation(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Ok(key) = crate::ui::keys::stroke(&event.keystroke) else {
            return;
        };
        let child = self.keymap.hint_controls.pending_text();
        let resolver = child.unwrap_or(&self.keymap.resolver);
        // Only an enabled candidate can extend the sequence. A mask
        // would let the field retry this stroke as a standalone command.
        let extends = resolver.prefix().is_some_and(|prefix| {
            let depth = prefix.strokes().len();
            resolver
                .candidates()
                .any(|(keys, _)| keys.strokes().get(depth) == Some(&key))
        });
        if extends {
            if child.is_some() {
                self.sequence_control_key(event, window, cx);
            } else {
                self.dispatch_registered_key(event, window, cx);
            }
            return;
        }
        let owner = self.shortcut_context();
        if child.is_some() || !self.accepts_vim_continuation(&owner, &key) {
            self.release_macro_prefix(window, cx);
            return;
        }
        // Dispatch can restore a deferred operator and leave its count
        // edit to Vim. Never retry an unrelated stroke on its own.
        if self.dispatch_registered_key(event, window, cx)
            || !owner.same_target(&self.shortcut_context())
        {
            return;
        }
        let vim = self.projects.active().editor.vim();
        if vim.consumes_count_key(key.as_str()) {
            self.editor_key_down(event, window, cx);
        }
    }

    /// Clicking a candidate replaces the physical parent with a command.
    /// Remember which field chords would then become accidentally reachable.
    pub(in crate::grid::workspace) fn borrowed_control_key(
        &self,
        key: String,
        text: Option<String>,
        owner: &KeyContext,
    ) -> MacroInput {
        let Some(prefix) = self
            .keymap
            .hint_controls
            .nested
            .as_ref()
            .and_then(Resolver::prefix)
        else {
            return MacroInput::ControlKey(key, text);
        };
        let strokes = prefix.strokes();
        let continuation = !strokes.last().expect("pending stroke").printable();
        let map = self.keymap.resolver.map();
        let first = if continuation { 2 } else { 1 };
        let shadowed: Vec<_> = (first..=strokes.len())
            .filter(|&len| {
                map.longest_match(&strokes[strokes.len() - len..], owner)
                    .is_some_and(|(b, n)| len == n && b.command.is_some())
            })
            .collect();
        // The gesture can become adjacent to an ancestor after Back.
        let in_group = self
            .keymap
            .resolver
            .prefix()
            .is_some_and(|p| p.strokes().len() > 1);
        if shadowed.is_empty() && !in_group {
            return if continuation {
                MacroInput::ControlContinuation(key)
            } else {
                MacroInput::ControlKey(key, text)
            };
        }
        let text = (!continuation).then(|| {
            text.unwrap_or_else(|| {
                if key == "Space" {
                    " ".into()
                } else {
                    key.clone()
                }
            })
        });
        MacroInput::DetachedControlKey {
            key,
            text,
            parent: None,
            leader: self.leader_controls(),
            prefix: prefix.to_string(),
            shadowed,
        }
    }

    pub(in crate::grid::workspace) fn detached_control_shadows_field(
        &self,
        leader: bool,
        prefix: &str,
        shadowed: &[usize],
    ) -> bool {
        let owner = self.shortcut_context();
        let Ok(control) = prefix.parse::<Sequence>() else {
            return false;
        };
        let mut context = self.control_context(&owner);
        context.mode = if leader { "leader" } else { "browse" };
        let field = &self.keymap.resolver;
        let map = field.map();
        let last = control.strokes().last().unwrap();
        // A printable mismatch releases the pending text and retries this
        // stroke by itself. Compare the binding that retry would actually run.
        let mut keys = field
            .prefix()
            .filter(|_| field.unclaimed_prefix(last, &owner).is_none())
            .map_or_else(Vec::new, |p| p.strokes().to_vec());
        keys.push(last.clone());
        // Newly bound longer sequences still have first refusal. A removed
        // toolbar branch can no longer shield even the original shortcut.
        owner.text
            && shadowed.contains(&keys.len())
            && control.strokes().ends_with(&keys)
            && map
                .longest_match(&keys, &owner)
                .is_some_and(|(binding, len)| {
                    len == keys.len()
                        && binding.command.is_some()
                        && (binding.immediate || map.partial_match(&keys, &owner).is_none())
                })
            && map.partial_match(control.strokes(), &context).is_some()
    }
}
