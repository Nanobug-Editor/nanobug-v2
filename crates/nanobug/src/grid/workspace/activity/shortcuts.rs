//! Alt legends and keyboard activation share the same current activity buttons.
use super::{Action, Button, Context, Window, Workspace};
use crate::ui::components::grid_shortcut::GridShortcut;
use gpui::{Keystroke, Modifiers, ModifiersChangedEvent};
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
    pub(super) fn tooltip(&self, shortcut: Option<&str>) -> String {
        let Some(shortcut) = shortcut else {
            return self.title.clone();
        };
        i18n::format(
            "workspace.activity_tooltip",
            &[("title", &self.title), ("shortcut", &shortcut)],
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
        self.activity_shortcut_labels(buttons)
            .into_iter()
            .map(|label| {
                Some(GridShortcut::menu(
                    "",
                    Some(label?.split(" / ").find_map(alt_letter)?),
                ))
            })
            .collect()
    }

    pub(super) fn activity_keyboard_ready(&self) -> bool {
        self.can_switch_activity()
            && self.activity.press.is_none()
            && !self.accepts_native_text()
            && self.editor_sleep.is_none()
            && self.hover_navigation().is_none()
            && !self
                .native_overlay()
                .filter(|_| !self.modal_open() && self.native_overlay_focused())
                .is_some_and(|panel| panel.menu_open())
    }

    pub(super) fn free_activity_letter(&self, letter: char) -> bool {
        let pane = self
            .native_overlay()
            .filter(|_| !self.modal_open() && self.native_overlay_focused())
            .and_then(|panel| {
                panel
                    .frame()
                    .panes
                    .iter()
                    .find(|pane| pane.id == panel.focus())
            });
        let editor = self.active_vim_input().filter(|_| self.settings.is_none());
        !pane.is_some_and(|pane| {
            pane.bindings
                .iter()
                .any(|binding| alt_letter(&binding.key) == Some(letter))
        }) && !editor.is_some_and(|(_, editor)| {
            editor.wants_language_chord(&Keystroke {
                key: letter.to_ascii_lowercase().to_string(),
                modifiers: Modifiers::alt(),
                key_char: None,
            })
        })
    }

    pub(super) fn activity_shortcut_labels(&self, buttons: &[Button]) -> Vec<Option<String>> {
        if !self.activity_keyboard_ready() {
            return Vec::new();
        }
        let hints = self.command_hints();
        buttons
            .iter()
            .map(|button| {
                if !button.enabled {
                    return None;
                }
                let keys = hints.keys(
                    "activity.activate",
                    &serde_json::json!({"id":button.action.id()}),
                );
                (!keys.is_empty()).then(|| keys.join(" / "))
            })
            .collect()
    }
}
