//! Commands for live diagnostics and saved result snapshots.
use super::Workspace;
use crate::grid::workspace::command_bus::HostRegistry;
use gpui::{Context, Window};
use nanobug::{
    commands::{
        CommandResult, Definition, Execution, Failure, Host, Invocation, NoArgs, Parameter, Repeat,
        Risk, TargetKind, Type,
    },
    shortcuts::bindings::{Binding, Layer},
    vim::{ListFilter, Mode, QuickfixCommand},
};
use nanobug_plugin_sdk::DiagnosticSeverity;
use serde::Deserialize;
use serde_json::{Value, json};

const LISTS: [&str; 4] = ["project", "buffer", "quickfix", "location"];

pub(super) fn default_bindings(keys: &mut Vec<Binding>) {
    for leader in ["<Leader>", "\\"] {
        let bind = |tail: &str, id: &str| {
            Binding::new(Layer::Profile, &format!("{leader} {tail}"), id)
                .unwrap()
                .focus("editor")
                .mode("normal")
                .when("!vim.pending")
                .unwrap()
        };
        keys.push(bind("c d", "workspace.line_diagnostics"));
        keys.push(bind("u d", "diagnostics.toggle_display"));
        for (suffix, list) in [
            ("x", "project"),
            ("X", "buffer"),
            ("q", "quickfix"),
            ("Q", "quickfix"),
            ("l", "location"),
            ("L", "location"),
        ] {
            keys.push(bind(&format!("x {suffix}"), "results.toggle").args(json!({"list":list})));
        }
        for (suffix, list) in [
            ("d", "project"),
            ("D", "buffer"),
            ("q", "quickfix"),
            ("l", "location"),
        ] {
            keys.push(bind(&format!("s {suffix}"), "results.search").args(json!({"list":list})));
        }
    }
}

#[derive(Deserialize)]
struct List {
    list: String,
}

#[derive(Deserialize)]
struct Navigate {
    direction: String,
    count: usize,
    severity: Option<DiagnosticSeverity>,
}

#[derive(Deserialize)]
struct Export {
    location: bool,
    open: bool,
    severity: Option<DiagnosticSeverity>,
    title: Option<String>,
}

#[derive(Deserialize)]
struct Filter {
    location: bool,
    pattern: String,
    inverted: bool,
}

fn action(id: &str, title: &str) -> Definition {
    Definition::new(title, TargetKind::Document)
        .permission(id)
        .risk(Risk::Low)
}

fn severity() -> Parameter {
    Parameter::new(
        "severity",
        Type::choices(["error", "warning", "information", "hint"]),
    )
    .optional()
}

fn location() -> Parameter {
    Parameter::new("location", Type::Bool).default_value(false)
}

pub(super) fn available(ws: &Workspace, request: &Invocation) -> CommandResult<()> {
    if ws.current_file(&request.target)
        && !ws.modal_open()
        && ws.hover_navigation().is_none()
        && !ws.has_active_composition()
        && !ws.terminal_keys_active()
        && !ws.plugins.owns_input()
        && !ws.native_overlay_focused()
        && ws.projects.active().focus == crate::grid::workspace::layout::Focus::Editor
        && matches!(
            ws.projects.active().editor.vim().mode,
            Mode::Normal | Mode::Plain
        )
    {
        Ok(())
    } else {
        Err(Failure::unavailable("inactive_results"))
    }
}

pub(super) fn register_commands(registry: &mut HostRegistry) -> CommandResult<()> {
    registry.register_named::<NoArgs, ()>(
        "diagnostics.toggle_display",
        action("diagnostics.toggle_display", "leader.toggle_diagnostics"),
        |ws, r, _| available(ws, r),
        |ws, ui, _, _| {
            ws.toggle_diagnostic_display(ui.window, ui.cx);
            Execution::success(())
        },
    )?;
    registry.register_named::<Navigate, ()>(
        "diagnostics.navigate",
        Definition::new("commands.diagnostic_navigate", TargetKind::Focused)
            .permission("diagnostics.navigate")
            .risk(Risk::Low)
            .parameter(Parameter::new(
                "direction",
                Type::choices(["next", "previous", "first", "last"]),
            ))
            .parameter(Parameter::new("count", Type::Unsigned).default_value(1))
            .parameter(severity())
            .repeat(Repeat::Allowed),
        |ws, r, args| {
            ws.language_editor(r)?;
            if args.count == 0 {
                return Err(Failure::unavailable("invalid_count"));
            }
            Ok(())
        },
        |ws, ui, _, args| {
            let forward = matches!(args.direction.as_str(), "next" | "last");
            let edge = matches!(args.direction.as_str(), "first" | "last");
            if ws.jump_diagnostic(forward, edge, args.count, args.severity, ui.window, ui.cx) {
                Execution::success(())
            } else {
                Execution::failure(Failure::unavailable("no_diagnostics"))
            }
        },
    )?;
    registry.register_named::<Export, ()>(
        "diagnostics.export",
        action("diagnostics.export", "commands.diagnostic_export")
            .parameter(location())
            .parameter(Parameter::new("open", Type::Bool).default_value(true))
            .parameter(severity())
            .parameter(Parameter::new("title", Type::String).optional())
            .navigates(),
        |ws, r, _| available(ws, r),
        |ws, ui, _, args| {
            ws.set_diagnostic_list(
                args.location,
                args.open,
                args.severity,
                args.title,
                ui.window,
                ui.cx,
            );
            Execution::success(())
        },
    )?;
    registry.register_named::<Filter, ()>(
        "results.filter",
        action("results.filter", "commands.results_filter")
            .parameter(location())
            .parameter(Parameter::new("pattern", Type::String))
            .parameter(Parameter::new("inverted", Type::Bool).default_value(false)),
        |ws, r, _| available(ws, r),
        |ws, ui, _, args| {
            let Ok(filter) = ListFilter::compile(&args.pattern, args.inverted) else {
                return Execution::failure(Failure::failed("invalid_pattern"));
            };
            ws.apply_list_filter(args.location, filter, ui.window, ui.cx);
            Execution::success(())
        },
    )?;
    for (id, name) in [
        ("results.toggle", "commands.results_toggle"),
        ("results.search", "commands.results_search"),
    ] {
        let definition = action(id, name)
            .navigates()
            .parameter(Parameter::new("list", Type::choices(LISTS)))
            .preset_name(json!({"list":"project"}), "leader.project_diagnostics")
            .preset_name(json!({"list":"buffer"}), "leader.buffer_diagnostics")
            .preset_name(json!({"list":"quickfix"}), "leader.quickfix_list")
            .preset_name(json!({"list":"location"}), "leader.location_list");
        registry.register_named::<List, Value>(
            id,
            definition,
            |ws, r, _| available(ws, r),
            move |ws, ui, r, args| {
                ws.results_request(r, &args.list, id == "results.search", ui.window, ui.cx)
            },
        )?;
    }
    super::navigation::register_commands(registry)
}

impl Workspace {
    fn results_request(
        &mut self,
        request: &Invocation,
        list: &str,
        search: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Execution {
        let location = list == "location";
        let buffer = list == "buffer";
        let diagnostic = matches!(list, "project" | "buffer");
        let project = self.projects.active();
        let kind = if diagnostic {
            self.diagnostic_list_kind(buffer)
        } else {
            Some(project.result_list_kind(location))
        };
        let Some(kind) = kind else {
            return Execution::failure(Failure::unavailable("no_result_source"));
        };
        let opening = search || project.result_pane(kind).is_none();
        if search
            && !request.call.permits(if self.keymap.vim_enabled {
                "edit.vim"
            } else {
                "edit.navigate"
            })
        {
            return Execution::failure(Failure::denied("search_unavailable"));
        }
        if search {
            if diagnostic {
                self.show_diagnostics(buffer, window, cx)
            } else {
                self.quickfix_command(location, QuickfixCommand::Open(None), window, cx)
            }
        } else if diagnostic {
            self.toggle_diagnostics(buffer, window, cx)
        } else {
            self.toggle_quickfix(location, window, cx)
        }
        let project = self.projects.active();
        let matches = project
            .editor
            .buffer()
            .list_owner()
            .is_some_and(|(owner, _)| owner == kind);
        if (opening && !matches) || (!opening && project.result_pane(kind).is_some()) {
            return Execution::failure(Failure::unavailable("results_unavailable"));
        }
        if !search {
            return Execution::success(Value::Null);
        }
        // Only the just-opened list may receive the search. Carry the original
        // authority and cancellation token across that synchronous focus change.
        let Ok(target) = self.resolve(TargetKind::Focused, &Default::default()) else {
            return Execution::failure(Failure::unavailable("inactive_results"));
        };
        let command = if self.keymap.vim_enabled {
            "vim.motion.search"
        } else {
            "search.open"
        };
        self.execute_command(
            command,
            json!({}),
            request.call.clone().with_initial_target(target),
            window,
            cx,
        )
    }
}
