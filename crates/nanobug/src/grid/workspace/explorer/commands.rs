//! Tree navigation works on the live manager. Only the final open crosses into file.open.
use super::{ManagerWindow, Workspace};
use crate::grid::workspace::command_bus::HostRegistry;
use nanobug::{
    animation::scroll::ScrollInput,
    commands::{
        Alias, CommandResult, Definition, Execution, Failure, FocusTarget, Invocation, Origin,
        Parameter, Repeat, Risk, Source, TargetKind, Type, Ui,
    },
    shortcuts::bindings::{Binding, Layer},
};
use serde_json::{Value, json};

#[derive(Default, serde::Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Nav {
    to: String,
    count: Option<usize>,
    path: Option<std::path::PathBuf>,
    row: Option<usize>,
    column: Option<usize>,
    line: Option<usize>,
    blank: bool,
    rows: isize,
}

pub(in crate::grid::workspace) fn register_commands(
    registry: &mut HostRegistry,
) -> CommandResult<()> {
    for (id, title) in [
        ("explorer.move", "move_row"),
        ("explorer.edge", "edge"),
        ("explorer.align", "align"),
        ("explorer.scroll", "scroll"),
        ("explorer.collapse", "collapse"),
        ("explorer.expand", "expand"),
        ("explorer.activate", "activate"),
        ("explorer.filter", "filter"),
        ("explorer.menu", "menu"),
        ("explorer.refresh", "refresh"),
        ("explorer.mark", "mark"),
        ("explorer.clear_marks", "clear_marks"),
        ("explorer.select", "select"),
    ] {
        let target = if matches!(id, "explorer.refresh" | "explorer.scroll") {
            TargetKind::Project
        } else {
            TargetKind::Focused
        };
        let mut def = Definition::new(format!("file_tree.{title}"), target)
            .risk(Risk::Low)
            .permission(id);
        let variants: &[(&str, &str)] = match id {
            "explorer.move" => &[("down", "file_tree.down"), ("up", "file_tree.up")],
            "explorer.edge" => &[("first", "file_tree.first"), ("last", "file_tree.last")],
            "explorer.align" => &[
                ("center", "file_tree.center"),
                ("top", "file_tree.top"),
                ("bottom", "file_tree.bottom"),
            ],
            _ => &[],
        };
        if let Some((default, _)) = variants.first() {
            def = def.parameter(
                Parameter::new("to", Type::choices(variants.iter().map(|v| v.0)))
                    .default_value(*default),
            );
            for &(to, name) in variants {
                def = def
                    .alias(Alias::new(format!("explorer.{to}"), json!({"to":to})))
                    .preset_name(json!({"to":to}), name);
            }
        }
        if id == "explorer.move" {
            def = def
                .parameter(Parameter::new("count", Type::Unsigned).optional())
                .repeat(Repeat::Allowed);
        }
        if matches!(id, "explorer.select" | "explorer.menu") {
            def = def.parameter(Parameter::new("row", Type::Unsigned).optional());
        }
        if id == "explorer.select" {
            def = def.parameter(Parameter::new("path", Type::String).optional());
        }
        if id == "explorer.menu" {
            def = def
                .parameter(Parameter::new("blank", Type::Bool).default_value(false))
                .parameter(Parameter::new("column", Type::Unsigned).optional())
                .parameter(Parameter::new("line", Type::Unsigned).optional());
        }
        if id == "explorer.scroll" {
            def = def
                .parameter(Parameter::new("rows", Type::Integer).default_value(1))
                .repeat(Repeat::Allowed);
        }
        if id == "explorer.activate" {
            def = def.risk(Risk::Medium).permission("file.open");
        }
        registry.register_named::<Nav, Value>(id, def, available, execute)?;
    }
    super::filter::register_commands(registry)
}

fn available(ws: &Workspace, request: &Invocation, args: &Nav) -> CommandResult<()> {
    let project = ws
        .projects
        .active_project()
        .filter(|p| Some(p.plugin_scope) == request.target.project)
        .ok_or_else(|| Failure::unavailable("inactive_target"))?;
    if if matches!(request.id.as_str(), "explorer.refresh" | "explorer.scroll") {
        ws.modal_open() || ws.native_overlay_focused() || ws.plugins.owns_input()
    } else {
        request.target.focus != Some(FocusTarget::Manager) || ws.plugins.owns_input()
    } {
        return Err(Failure::unavailable("inactive_focus"));
    }
    let tree = project
        .manager
        .as_ref()
        .ok_or_else(|| Failure::unavailable("explorer_unavailable"))?
        .tree();
    if args.count.is_some_and(|count| !(1..=9999).contains(&count)) {
        return Err(Failure::failed("invalid_count"));
    }
    if request.id == "explorer.select" && args.path.is_some() == args.row.is_some()
        || args.blank && args.row.is_some()
        || args.line.is_some() != args.column.is_some()
        || args
            .line
            .zip(args.column)
            .is_some_and(|(y, x)| !ws.layout.tree.contains(x, y))
        || args.rows.unsigned_abs() > 100000
    {
        return Err(Failure::failed("invalid_parameter"));
    }
    if args.row.is_some_and(|row| row >= tree.entries.len())
        || args
            .path
            .as_ref()
            .is_some_and(|path| !tree.entries.iter().any(|entry| entry.path == *path))
    {
        return Err(Failure::unavailable("inactive_target"));
    }
    if matches!(request.id.as_str(), "explorer.activate" | "explorer.mark")
        && tree
            .entries
            .get(tree.selected)
            .is_none_or(|entry| request.id == "explorer.mark" && entry.path == tree.root)
    {
        return Err(Failure::unavailable("no_selection"));
    }
    Ok(())
}

fn execute(
    ws: &mut Workspace,
    ui: Ui<'_, '_, Workspace>,
    request: &Invocation,
    args: Nav,
) -> Execution {
    let (window, cx) = (ui.window, ui.cx);
    if request.id == "explorer.scroll" {
        ws.scroll_frame(
            [
                ScrollInput::Wheel(args.rows),
                ScrollInput::Advance,
                ScrollInput::Advance,
            ],
            window,
            cx,
        );
        return Execution::success(Value::Null);
    }
    let height = ManagerWindow::body(ws.layout.tree).h;
    let project = ws.projects.active_mut();
    let scope = project.plugin_scope;
    let manager = project.manager.as_mut().unwrap();
    let typed = manager
        .take_window_count()
        .filter(|_| matches!(request.call.origin(), Origin::User(Source::Keyboard)));
    let pointer = request.id == "explorer.select"
        && matches!(request.call.origin(), Origin::User(Source::Pointer));
    if !pointer {
        manager.clear_click();
    }
    if let Some(row) = args.row {
        manager.select_row(row);
    }
    let mut scroll = if pointer {
        ScrollInput::Advance
    } else {
        ScrollInput::Reveal
    };
    let mut result = Execution::success(Value::Null);
    match request.id.as_str() {
        "explorer.move" => manager.move_row(args.to == "up", args.count.or(typed).unwrap_or(1)),
        "explorer.edge" => {
            manager.move_edge(args.to == "last");
            if args.to == "first" {
                scroll = ScrollInput::Position(0);
            }
        }
        "explorer.select" => {
            if let Some(path) = args.path {
                manager.select_path(&path);
            }
        }
        "explorer.collapse" | "explorer.expand" => manager.branch(request.id == "explorer.expand"),
        "explorer.align" => {
            let last = height.saturating_sub(1);
            let inset = match args.to.as_str() {
                "top" => 0,
                "bottom" => last,
                _ => last / 2,
            };
            scroll = ScrollInput::Position(manager.tree().selected.saturating_sub(inset));
        }
        "explorer.activate" => {
            if let Some(path) = manager.activate() {
                if !path.is_file() {
                    return Execution::failure(Failure::unavailable("stale_path"));
                }
                if let Some(path) = path.to_str() {
                    result = ws.execute_command(
                        "file.open",
                        json!({"mode":"workspace","path":path}),
                        request.call.clone(),
                        window,
                        cx,
                    );
                } else {
                    ws.open_file_from_workspace(path, window, cx);
                }
            }
        }
        "explorer.menu" => ws.show_manager_menu(args.blank, args.column.zip(args.line), window, cx),
        "explorer.filter" => {
            let Some(dialog) = manager.filter_dialog(scope) else {
                return Execution::failure(Failure::unavailable("explorer_unavailable"));
            };
            ws.manager_dialog = Some(dialog);
            scroll = ScrollInput::Advance;
        }
        "explorer.refresh" => {
            let refresh = manager.refresh();
            scroll = ScrollInput::Advance;
            if let Err(error) = refresh {
                ws.manager_notice(
                    scope,
                    crate::grid::render::MessageLevel::Error,
                    format!("{error:#}"),
                    window,
                    cx,
                );
                result = Execution::failure(Failure::failed("explorer_refresh_failed"));
            } else {
                ws.manager_notice(
                    scope,
                    crate::grid::render::MessageLevel::Info,
                    nanobug::i18n::text("workspace.project_refreshed").to_owned(),
                    window,
                    cx,
                );
            }
        }
        "explorer.mark" => {
            let count = manager.toggle_mark();
            ws.manager_notice(
                scope,
                crate::grid::render::MessageLevel::Info,
                nanobug::i18n::format("manager.marked", &[("count", &count)]),
                window,
                cx,
            );
        }
        "explorer.clear_marks" => manager.clear_marks(),
        _ => unreachable!(),
    }
    ws.update_layout(window, cx);
    ws.repaint(
        [scroll, ScrollInput::Reveal, ScrollInput::Reveal],
        window,
        cx,
    );
    result
}

pub(in crate::grid::workspace) fn default_bindings(bindings: &mut Vec<Binding>) {
    super::filter::default_bindings(bindings);
    for (keys, id) in [
        ("j", "explorer.down"),
        ("Down", "explorer.down"),
        ("k", "explorer.up"),
        ("Up", "explorer.up"),
        ("Home", "explorer.first"),
        ("g g", "explorer.first"),
        ("G", "explorer.last"),
        ("End", "explorer.last"),
        ("z z", "explorer.center"),
        ("z t", "explorer.top"),
        ("z b", "explorer.bottom"),
        ("h", "explorer.collapse"),
        ("Left", "explorer.collapse"),
        ("Right", "explorer.expand"),
        ("l", "explorer.activate"),
        ("Enter", "explorer.activate"),
        ("m", "explorer.menu"),
        ("/", "explorer.filter"),
        ("s", "explorer.mark"),
        ("Escape", "explorer.clear_marks"),
    ] {
        let mut binding = Binding::new(Layer::Profile, keys, id)
            .expect("Explorer key")
            .focus("explorer")
            .mode("browse");
        if keys.contains(' ') {
            binding.timeout = Some(std::time::Duration::from_secs(5));
        }
        bindings.push(binding);
    }
    for focus in ["editor", "terminal", "explorer"] {
        bindings.push(
            Binding::new(Layer::Profile, "F5", "explorer.refresh")
                .unwrap()
                .focus(focus),
        );
    }
}
