//! File clipboard operations use the originating view's clipboard and transaction history.
use super::super::{Workspace, command_bus::HostRegistry};
use crate::grid::{render::MessageLevel, windows::manager::Transfer};
use nanobug::{
    commands::{
        CommandResult, Definition, Execution, Failure, FocusTarget, History, Invocation, Parameter,
        Risk, TargetKind, Type, Ui,
    },
    shortcuts::bindings::{Binding, Layer},
};
use serde_json::Value;

#[derive(Default, serde::Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Request {
    current: bool,
    root: bool,
}

pub(in crate::grid::workspace) fn register_commands(
    registry: &mut HostRegistry,
) -> CommandResult<()> {
    super::paths::register_commands(registry)?;
    super::mutation::register_commands(registry)?;
    for (id, label) in [
        ("files.copy", "copy"),
        ("files.cut", "cut"),
        ("files.paste", "paste"),
        ("files.undo_transfer", "undo"),
        ("files.redo_transfer", "redo"),
    ] {
        let mut def = Definition::new(format!("file_actions.{label}"), TargetKind::FileSelection)
            .permission(id)
            .risk(Risk::Low);
        def = match id {
            "files.copy" | "files.cut" => {
                def.parameter(Parameter::new("current", Type::Bool).default_value(false))
            }
            "files.paste" => def
                .parameter(Parameter::new("root", Type::Bool).default_value(false))
                .history(History::Conditional("files".into()))
                .risk(Risk::Medium),
            _ => def
                .permission("edit.history")
                .history(History::Conditional("files".into()))
                .risk(Risk::Medium),
        };
        registry.register_named::<Request, Value>(id, def, available, execute)?;
    }
    Ok(())
}

pub(in crate::grid::workspace) fn default_bindings(bindings: &mut Vec<Binding>) {
    super::mutation::default_bindings(bindings);
    for (keys, id) in [
        ("c", "files.copy"),
        ("x", "files.cut"),
        ("v", "files.paste"),
    ] {
        bindings.push(
            Binding::new(Layer::Profile, keys, id)
                .unwrap()
                .focus("explorer"),
        );
    }
}

fn available(ws: &Workspace, request: &Invocation, args: &Request) -> CommandResult<()> {
    if let Some(session) = &ws.file_picker {
        return session
            .allows_file_action(request, args.root, args.current)
            .then_some(())
            .ok_or_else(|| Failure::unavailable("inactive_focus"));
    }
    if request.target.focus != Some(FocusTarget::Manager)
        || ws.plugins.owns_input()
        || ws.modal_open()
    {
        return Err(Failure::unavailable("inactive_focus"));
    }
    let manager = ws.projects.active().manager.as_ref().unwrap();
    let tree = manager.tree();
    let allowed = match request.id.as_str() {
        "files.copy" | "files.cut" => {
            if args.current {
                tree.entries
                    .get(tree.selected)
                    .is_some_and(|entry| entry.path != tree.root)
            } else {
                !tree.marked.is_empty()
            }
        }
        "files.paste" => manager.can_paste(),
        _ => manager.can_replay_transfer(request.id == "files.redo_transfer"),
    };
    if !allowed {
        return Err(Failure::unavailable(if request.id.ends_with("_transfer") {
            "empty_history"
        } else {
            "no_selection"
        }));
    }
    Ok(())
}

fn execute(
    ws: &mut Workspace,
    ui: Ui<'_, '_, Workspace>,
    request: &Invocation,
    args: Request,
) -> Execution {
    if ws.file_picker.is_some() {
        return ws.perform_picker_transfer(request, args.current, ui);
    }
    let (window, cx) = (ui.window, ui.cx);
    ws.cancel_pending_pane_input();
    let project = ws.projects.active_mut();
    let scope = project.plugin_scope;
    let manager = project.manager.as_mut().unwrap();
    let result = match request.id.as_str() {
        "files.copy" | "files.cut" => {
            let tree = manager.tree();
            let paths = if args.current {
                vec![tree.entries[tree.selected].path.clone()]
            } else {
                tree.marked.iter().cloned().collect()
            };
            match manager.capture_paths(paths, request.id == "files.cut") {
                Ok(message) => {
                    ws.manager_notice(scope, MessageLevel::Info, message, window, cx);
                    Ok(())
                }
                Err(error) => {
                    ws.manager_notice(scope, MessageLevel::Error, format!("{error:#}"), window, cx);
                    Err(Failure::failed("transfer_capture_failed"))
                }
            }
        }
        _ => {
            let action = match request.id.as_str() {
                "files.paste" => Transfer::Paste,
                "files.undo_transfer" => Transfer::Undo,
                _ => Transfer::Redo,
            };
            let directory = args.root.then(|| project.root.clone());
            ws.end_history_segment(scope);
            ws.transfer(action, directory, window, cx)
                .then_some(())
                .ok_or_else(|| Failure::failed("transfer_replay_failed"))
        }
    };
    ws.sync(window, cx);
    Execution::ready(result.map(|()| Value::Null))
}
