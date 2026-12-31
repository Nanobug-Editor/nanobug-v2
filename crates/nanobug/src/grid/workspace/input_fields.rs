//! Shared editing operations for command-driven grid text fields.
mod protected;
pub(super) use protected::ProtectedInput;

use super::Workspace;
use crate::ui::components::grid_text_field::FieldEdit;
use nanobug::commands::{
    CommandResult, Definition, Failure, Invocation, Origin, OriginKind, Parameter, Repeat, Risk,
    Source, TargetKind, Type,
};
use nanobug::shortcuts::bindings::{Binding, Layer, Sequence};
use serde_json::json;

/// Emergency dismissal takes precedence at every stroke of a command prompt sequence.
pub(super) fn prompt_interrupt(key: &str) -> bool {
    matches!(key, "Ctrl+c" | "Ctrl+Break")
}

pub(super) fn conflicts_with_prompt_interrupt(modal: Option<&str>, keys: &Sequence) -> bool {
    modal == Some("command_prompt")
        && keys
            .strokes()
            .iter()
            .any(|key| prompt_interrupt(key.as_str()))
}

#[derive(serde::Deserialize)]
pub(super) struct FieldArgs {
    pub action: FieldEdit,
    pub extend: bool,
}

/// A field belongs to its current user interaction. A delegated command cannot
/// acquire the draft or dismiss its IME composition by targeting the same window.
pub(super) fn permit(ws: &Workspace, invocation: &Invocation, active: bool) -> CommandResult<()> {
    if !matches!(
        invocation.call.origin(),
        Origin::User(Source::Keyboard | Source::Pointer | Source::Menu)
    ) || invocation.call.chain().count() != 1
    {
        return Err(Failure::denied("user_response_required"));
    }
    if !active || !ws.accepts_native_text() || ws.has_active_composition() {
        return Err(Failure::unavailable("inactive_focus"));
    }
    Ok(())
}

pub(super) fn definition(id: &str, title: &str, target: TargetKind) -> Definition {
    schema(
        Definition::new(title, target)
            .permission(id)
            .sources([OriginKind::User])
            .risk(Risk::Low),
    )
}

pub(super) fn paste_definition(id: &str, title: &str, target: TargetKind) -> Definition {
    Definition::new(title, target)
        .permission(id)
        .permission("clipboard.read")
        .sources([OriginKind::User])
        .risk(Risk::Medium)
}

pub(super) fn schema(definition: Definition) -> Definition {
    definition
        .repeat(Repeat::Allowed)
        .parameter(Parameter::new(
            "action",
            Type::choices([
                "left",
                "right",
                "home",
                "end",
                "backspace",
                "delete",
                "select_all",
            ]),
        ))
        .parameter(Parameter::new("extend", Type::Bool).default_value(false))
}

pub(super) fn bindings(modal: &str, id: &str) -> Vec<Binding> {
    edit_bindings(id)
        .into_iter()
        .map(|b| b.modal(modal))
        .collect()
}

pub(super) fn edit_bindings(id: &str) -> Vec<Binding> {
    let mut keys = Vec::new();
    for (key, action) in [
        ("Left", FieldEdit::Left),
        ("Right", FieldEdit::Right),
        ("Home", FieldEdit::Home),
        ("End", FieldEdit::End),
        ("Backspace", FieldEdit::Backspace),
        ("Delete", FieldEdit::Delete),
        ("Ctrl+a", FieldEdit::SelectAll),
        ("Cmd+a", FieldEdit::SelectAll),
    ] {
        for extend in [false, true] {
            if action == FieldEdit::SelectAll && extend {
                continue;
            }
            let key = if extend {
                format!("Shift+{key}")
            } else {
                key.into()
            };
            let mut binding = Binding::new(Layer::Profile, &key, id)
                .unwrap()
                .args(json!({"action":action,"extend":extend}));
            binding.text = Some(true);
            keys.push(binding);
        }
    }
    keys
}

/// These fields accepted both platform shortcut variants, with or without Shift.
pub(super) fn paste_bindings(id: &str) -> impl Iterator<Item = Binding> + '_ {
    ["Ctrl+v", "Cmd+v", "Ctrl+Shift+v", "Cmd+Shift+v"]
        .into_iter()
        .map(|key| {
            let mut binding = Binding::new(Layer::Profile, key, id).unwrap();
            binding.text = Some(true);
            binding
        })
}
