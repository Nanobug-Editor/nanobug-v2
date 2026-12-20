//! Alt legends and keyboard activation share the same current activity buttons.
use super::{Action, Button, Context, ScrollInput, Window, Workspace};
use crate::ui::components::grid_shortcut::GridShortcut;
use gpui::{KeyDownEvent, Keystroke, Modifiers, ModifiersChangedEvent};
use nanobug::{i18n, shortcuts::global};
use std::collections::HashSet;

fn alt_letter(chord: &str) -> Option<char> {
    let [letter] = chord.strip_prefix("Alt+")?.as_bytes() else {
        return None;
    };
    letter
        .is_ascii_alphabetic()
        .then(|| char::from(letter.to_ascii_uppercase()))
}

/// Allocate by command identity before looking at focus, language or drag order.
pub(super) fn letters(buttons: &[Button]) -> Vec<Option<char>> {
    let mut taken: HashSet<_> = global::GROUPS
        .iter()
        .flat_map(|group| group.keys)
        .filter_map(|key| alt_letter(key))
        .collect();
    taken.insert('Z'); // Native comparison folding.
    let mut keys = vec![None; buttons.len()];
    let mut plugins = Vec::new();
    for (i, button) in buttons.iter().enumerate() {
        keys[i] = match &button.action {
            Action::Files => alt_letter(global::ACTIVITY_FILES),
            Action::History => alt_letter(global::ACTIVITY_HISTORY),
            Action::Plugins => alt_letter(global::ACTIVITY_PLUGINS),
            Action::Settings => alt_letter(global::ACTIVITY_SETTINGS),
            Action::Command(key, id, _) => {
                plugins.push((&key.namespace, &key.instance.module, id, i));
                None
            }
        };
    }
    plugins.sort_unstable();
    for (namespace, module, id, i) in plugins {
        // A generic "open" command is best identified by the module it opens.
        let name = if id == "open" { module } else { id };
        keys[i] = name
            .chars()
            .chain(module.chars())
            .chain(namespace.chars())
            .filter(char::is_ascii_alphabetic)
            .map(|ch| ch.to_ascii_uppercase())
            .chain('A'..='Z')
            .find(|ch| taken.insert(*ch));
    }
    keys
}

impl Button {
    pub(super) fn tooltip(&self, shortcut: Option<&GridShortcut<'_>>) -> String {
        let Some(shortcut) = shortcut else {
            return self.title.clone();
        };
        i18n::format(
            "workspace.activity_tooltip",
            &[
                ("title", &self.title),
                ("shortcut", &format_args!("Alt+{}", shortcut.legend())),
            ],
        )
    }
}

impl Workspace {
    pub(in crate::grid::workspace) fn set_activity_alt(
        &mut self,
        held: bool,
        cx: &mut Context<Self>,
    ) {
        if self.activity.alt_held != held {
            self.activity.alt_held = held;
            cx.notify();
        }
    }

    pub(in crate::grid::workspace) fn activity_modifiers_changed(
        &mut self,
        event: &ModifiersChangedEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.set_activity_alt(event.modifiers == Modifiers::alt(), cx);
    }

    pub(super) fn activity_shortcuts(
        &self,
        buttons: &[Button],
    ) -> Vec<Option<GridShortcut<'static>>> {
        if !self.can_switch_activity()
            || self.activity.press.is_some()
            || self.accepts_native_text()
            || self.editor_sleep.is_some()
            || self.hover_navigation().is_some()
        {
            return Vec::new();
        }
        let native = self
            .native_overlay()
            .filter(|_| !self.modal_open() && self.native_overlay_focused());
        if native.is_some_and(|panel| panel.menu_open()) {
            return Vec::new();
        }
        let pane = native.and_then(|panel| {
            panel
                .frame()
                .panes
                .iter()
                .find(|pane| pane.id == panel.focus())
        });
        let editor = self.active_vim_input().filter(|_| self.settings.is_none());
        letters(buttons)
            .into_iter()
            .zip(buttons)
            .map(|(letter, button)| {
                let letter = letter.filter(|_| button.enabled)?;
                if pane.is_some_and(|pane| {
                    pane.bindings
                        .iter()
                        .any(|binding| alt_letter(&binding.key) == Some(letter))
                }) || editor.is_some_and(|(_, editor)| {
                    editor.wants_native_mapping(&Keystroke {
                        key: letter.to_ascii_lowercase().to_string(),
                        modifiers: Modifiers::alt(),
                        key_char: None,
                    })
                }) {
                    return None;
                }
                Some(GridShortcut::menu("", Some(letter)))
            })
            .collect()
    }

    pub(in crate::grid::workspace) fn activity_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let key = &event.keystroke;
        if key.modifiers != Modifiers::alt()
            || event.prefer_character_input
            || !matches!(key.key.as_bytes(), [ch] if ch.is_ascii_alphabetic())
        {
            return false;
        }
        let Some(layout) = self.activity_layout(ScrollInput::Advance) else {
            return false;
        };
        let keys = self.activity_shortcuts(&layout.buttons);
        let Some(index) = keys
            .iter()
            .position(|shortcut| shortcut.as_ref().is_some_and(|s| s.matches(&key.key)))
        else {
            return false;
        };
        if !event.is_held {
            self.activate_activity(layout.buttons[index].action.clone(), window, cx);
        }
        true
    }
}
