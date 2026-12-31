//! Resolve both the footer and actual hit targets from this editor's effective bindings.
use super::*;
use crate::grid::{windows::settings::BUTTONS, workspace::keyboard};
use nanobug::{
    i18n,
    shortcuts::bindings::{Binding, Layer},
};

pub(in crate::grid::workspace) fn default_bindings(keys: &mut Vec<Binding>) {
    keyboard::leader_bindings(keys, ",", "settings.open", true);
    keys.extend(input_fields::bindings("settings", "settings.text"));
    let mut add = |key: &str, intent: Intent, mode: &str, primary: bool| {
        let (id, args) = route(intent);
        let mut binding = Binding::new(Layer::Profile, key, id)
            .unwrap()
            .args(args)
            .modal("settings")
            .mode(mode);
        binding.primary = primary;
        keys.push(binding);
    };
    for mode in ["list", "browse"] {
        for (key, to) in [
            ("Up", Movement::Previous),
            ("k", Movement::Previous),
            ("Down", Movement::Next),
            ("j", Movement::Next),
            ("Home", Movement::First),
            ("End", Movement::Last),
            ("PageUp", Movement::PageUp),
            ("PageDown", Movement::PageDown),
        ] {
            add(key, Intent::Move(to), mode, matches!(key, "j" | "k"));
        }
    }
    for (key, action) in [
        ("Left", Intent::Collapse),
        ("h", Intent::Collapse),
        ("Right", Intent::Expand),
        ("l", Intent::Expand),
        ("Tab", Intent::SwapPane),
        ("Enter", Intent::Activate),
        ("Space", Intent::Activate),
        ("Escape", Intent::Button(Button::Cancel)),
    ] {
        add(key, action, "browse", key == "Enter");
    }
    for key in ["Enter", "Escape"] {
        add(key, Intent::Host(Action::DismissCleanup), "cleanup", false);
    }
    for mode in ["list", "input", "code"] {
        add("Escape", Intent::Discard, mode, false);
        if mode != "code" {
            add("Enter", Intent::Finish, mode, true);
            add("Tab", Intent::Finish, mode, false);
        }
    }
    for mode in ["input", "code"] {
        for (key, action) in [
            ("c", Intent::Copy),
            ("x", Intent::Cut),
            ("v", Intent::Paste),
        ] {
            for modifier in ["Ctrl", "Cmd"] {
                add(&format!("{modifier}+{key}"), action, mode, false);
            }
        }
    }
    add("Space", Intent::Choose(None), "list", false);
    add("Ctrl+Enter", Intent::Finish, "code", true);
    add("Cmd+Enter", Intent::Finish, "code", false);
    for (key, action) in [
        ("Enter", LineEdit::Newline),
        ("Tab", LineEdit::Indent),
        ("Up", LineEdit::Previous),
        ("Down", LineEdit::Next),
        ("PageUp", LineEdit::PageUp),
        ("PageDown", LineEdit::PageDown),
    ] {
        add(key, Intent::Line(action, false), "code", true);
        if !matches!(action, LineEdit::Newline | LineEdit::Indent) {
            add(
                &format!("Shift+{key}"),
                Intent::Line(action, true),
                "code",
                false,
            );
        }
    }
    for (intent, label) in BUTTONS
        .map(|(button, label)| (Intent::Button(button), label))
        .into_iter()
        .chain([
            (Intent::Host(Action::Shortcuts), "key_center.settings"),
            (
                Intent::Host(Action::BrowseExecutable),
                "settings.executable_browse",
            ),
            (
                Intent::Host(Action::DetectExecutable),
                "settings.executable_detect",
            ),
            (
                Intent::Host(Action::AcceptCleanup),
                "file_history.settings_accept",
            ),
            (Intent::Host(Action::DismissCleanup), "settings.cancel"),
        ])
    {
        let (id, args) = route(intent);
        let cleanup = matches!(
            intent,
            Intent::Host(Action::AcceptCleanup | Action::DismissCleanup)
        );
        for binding in keyboard::mnemonic_bindings("settings", i18n::text(label), id, args) {
            if !cleanup
                && binding
                    .keys
                    .to_string()
                    .to_ascii_lowercase()
                    .contains("alt+")
            {
                continue;
            }
            let mut binding = binding.mode(if cleanup { "cleanup" } else { "browse" });
            if matches!(
                intent,
                Intent::Host(Action::BrowseExecutable | Action::DetectExecutable)
            ) {
                binding = binding.when("host.settings_executable").unwrap();
            }
            keys.push(binding);
        }
    }
}

pub(in crate::grid::workspace::settings) fn legend(
    hints: &Hints,
    intent: Intent,
) -> Option<String> {
    let (id, args) = route(intent);
    hints.primary_for(id, &args)
}

impl Workspace {
    pub(in crate::grid::workspace) fn settings_hint(&self, form: &Settings) -> String {
        let hints = self.command_hints();
        let key = |intent| legend(&hints, intent).unwrap_or_else(|| "—".into());
        let move_keys = format!(
            "{}/{}",
            key(Intent::Move(Movement::Next)),
            key(Intent::Move(Movement::Previous))
        );
        let cancel = if form.mode() == "cleanup" {
            Intent::Host(Action::DismissCleanup)
        } else if form.mode() == "browse" {
            Intent::Button(Button::Cancel)
        } else {
            Intent::Discard
        };
        let finish = if form.mode() == "browse" {
            Intent::Activate
        } else {
            Intent::Finish
        };
        i18n::format(
            form.hint_label(),
            &[
                ("move", &move_keys),
                ("pane", &key(Intent::SwapPane)),
                ("finish", &key(finish)),
                ("back", &key(cancel)),
                ("choose", &key(Intent::Choose(None))),
                ("newline", &key(Intent::Line(LineEdit::Newline, false))),
                ("indent", &key(Intent::Line(LineEdit::Indent, false))),
                ("accept", &key(Intent::Host(Action::AcceptCleanup))),
                ("browse", &key(Intent::Host(Action::BrowseExecutable))),
                ("detect", &key(Intent::Host(Action::DetectExecutable))),
                ("apply", &key(Intent::Button(Button::Apply))),
            ],
        )
    }
}
