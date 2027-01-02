//! Bind the active read-only picker provider without exposing physical input to it.
use super::{PickerSession, Workspace};
use crate::grid::workspace::command_bus::HostRegistry;
use nanobug::{
    commands::{
        CommandResult, Definition, Execution, Failure, OriginKind, Parameter, Risk, TargetKind,
        Type,
    },
    shortcuts::bindings::{Binding, Keymap, Layer, When},
};
use serde_json::json;

const COMMAND: &str = "picker.preview_action";
const ORIGIN: &str = "picker-preview";
pub(in crate::grid::workspace) type PreviewKeys = (u64, Vec<(String, String)>);

#[derive(serde::Deserialize)]
struct Action {
    action: String,
}

fn scope(id: &str) -> Option<When> {
    if !id.contains('.')
        || id.len() > 128
        || !id.split('.').all(|s| {
            !s.is_empty()
                && s.bytes()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_'))
        })
    {
        return None;
    }
    format!("host.picker_preview.{id}").parse().ok()
}

pub(super) fn register(registry: &mut HostRegistry) -> CommandResult<()> {
    registry.register_named::<Action, ()>(
        COMMAND,
        Definition::new("commands.picker_preview_action", TargetKind::FileSelection)
            .permission(COMMAND)
            .risk(Risk::Low)
            .sources([OriginKind::User, OriginKind::Composite, OriginKind::Macro])
            .parameter(Parameter::new("action", Type::String)),
        |ws, req, args| {
            if ws.shortcut_modal() == Some("picker")
                && scope(&args.action).is_some()
                && ws
                    .file_picker
                    .as_ref()
                    .filter(|s| s.owns(req))
                    .and_then(PickerSession::preview_actions)
                    .is_some_and(|(_, items)| {
                        items.iter().filter(|a| a.id == args.action).count() == 1
                    })
            {
                Ok(())
            } else {
                Err(Failure::unavailable("inactive_target"))
            }
        },
        |ws, ui, _, args| {
            if !ws
                .file_picker
                .as_mut()
                .is_some_and(|s| s.activate_preview(&args.action))
            {
                return Execution::failure(Failure::unavailable("inactive_target"));
            }
            ws.sync(ui.window, ui.cx);
            Execution::success(())
        },
    )
}

impl Workspace {
    pub(in crate::grid::workspace) fn picker_sync_bindings(&mut self, replaced: bool) {
        let next = self
            .file_picker
            .as_ref()
            .and_then(PickerSession::preview_actions)
            .map(|(request, actions)| {
                (
                    request,
                    actions
                        .iter()
                        .map(|a| (a.id.clone(), a.key.clone()))
                        .collect::<Vec<_>>(),
                )
            });
        if self.keymap.picker_keys == next && (!replaced || next.is_none()) {
            return;
        }
        let mut defaults = Vec::new();
        if let Some((_, actions)) = &next {
            for (action, keys) in actions {
                if let Some(when) = scope(action)
                    && let Ok(mut key) = Binding::new(Layer::Plugin, keys, COMMAND)
                    && key
                        .keys
                        .strokes()
                        .first()
                        .is_some_and(|s| s.as_str() != "Escape")
                {
                    key.origin = Some(ORIGIN.into());
                    key.command_scope = Some(when.into());
                    defaults.push(
                        key.modal("picker")
                            .mode("preview")
                            .args(json!({"action":action})),
                    );
                }
            }
        }
        self.keymap.picker_keys = next;
        let map = self.keymap.resolver.map();
        let keys = defaults.into_iter().chain(
            map.bindings()
                .filter(|key| key.origin.as_deref() != Some(ORIGIN))
                .cloned(),
        );
        self.keymap.resolver.replace(Keymap::new(keys));
    }

    pub(in crate::grid::workspace) fn scope_picker_binding(key: &mut Binding) {
        if key.command.as_deref() == Some(COMMAND) {
            let when = key
                .args
                .get("action")
                .and_then(|v| v.as_str())
                .and_then(scope)
                .unwrap_or_else(|| "false".parse().unwrap());
            key.command_scope = Some(when.into());
            key.modal.get_or_insert_with(|| "picker".into());
        }
    }
}
