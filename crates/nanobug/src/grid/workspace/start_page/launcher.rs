//! A launcher selects a semantic action. Forward the original call and await the selected domain.
use super::{StartAction, Workspace};
use crate::grid::workspace::command_bus::HostRegistry;
use nanobug::{
    commands::{
        CommandResult, Definition, Execution, Failure, Parameter, Repeat, Risk, TargetKind, Type,
    },
    shortcuts::bindings::{Binding, Layer},
};
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Deserialize)]
struct Activate {
    action: Option<StartAction>,
}

#[derive(Deserialize)]
struct Move {
    to: Direction,
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum Direction {
    Next,
    Previous,
}

fn ready(ws: &Workspace) -> CommandResult<()> {
    if ws.projects.start().is_some()
        && ws.shortcut_modal().is_none()
        && !ws.picker_operation_pending()
    {
        Ok(())
    } else {
        Err(Failure::unavailable("inactive_target"))
    }
}

pub(in crate::grid::workspace) fn register_commands(
    registry: &mut HostRegistry,
) -> CommandResult<()> {
    registry.register_named::<Move, ()>(
        "start.move",
        Definition::new("start.move", TargetKind::Global)
            .permission("start.move")
            .risk(Risk::Low)
            .repeat(Repeat::Allowed)
            .parameter(
                Parameter::new("to", Type::choices(["next", "previous"])).default_value("next"),
            ),
        |ws, _, _| ready(ws),
        |ws, ui, _, args| {
            let delta = match args.to {
                Direction::Next => 1,
                Direction::Previous => -1,
            };
            ws.projects.start_mut().unwrap().move_menu(delta);
            ws.update_cursor(ui.window, ui.cx);
            ui.cx.notify();
            Execution::success(())
        },
    )?;
    let mut def = Definition::new("start.activate", TargetKind::Global)
        .permission("start.activate")
        .risk(Risk::Medium)
        .parameter(
            Parameter::new(
                "action",
                Type::choices(["projects", "open", "config", "quit"]),
            )
            .optional(),
        );
    for (action, label) in [
        ("projects", "start.projects"),
        ("open", "start.open"),
        ("config", "start.config"),
        ("quit", "start.quit"),
    ] {
        def = def.preset_name(json!({"action":action}), label);
    }
    registry.register_named::<Activate, Value>(
        "start.activate",
        def,
        |ws, _, _| ready(ws),
        |ws, ui, request, args| {
            let page = ws.projects.start_mut().unwrap();
            let action = args.action.unwrap_or_else(|| page.selected_action());
            page.status.clear();
            page.select_action(action);
            let command = match action {
                StartAction::Projects => "project.recent",
                StartAction::Open => "picker.open",
                StartAction::Config => "settings.open",
                StartAction::Quit => "project.close_tab",
            };
            ws.execute_command(command, json!({}), request.call.clone(), ui.window, ui.cx)
        },
    )
}

pub(in crate::grid::workspace) fn default_bindings(keys: &mut Vec<Binding>) {
    let mut bind = |key: &str, id: &str, args: Value, primary: bool| {
        let mut binding = Binding::new(Layer::Profile, key, id)
            .unwrap()
            .focus("start")
            .args(args);
        binding.primary = primary;
        keys.push(binding);
    };
    for (key, to) in [
        ("Down", "next"),
        ("j", "next"),
        ("Up", "previous"),
        ("k", "previous"),
    ] {
        bind(
            key,
            "start.move",
            json!({"to":to}),
            matches!(key, "j" | "k"),
        );
    }
    bind("Enter", "start.activate", json!({}), true);
    for (key, action) in [
        ("p", "projects"),
        ("o", "open"),
        ("c", "config"),
        ("q", "quit"),
    ] {
        bind(key, "start.activate", json!({"action":action}), true);
        bind(
            &format!("Shift+{key}"),
            "start.activate",
            json!({"action":action}),
            false,
        );
    }
}
