//! Resolve semantic pane operations independently of their native and Ex spellings.
use super::{Focus, Resize, WindowCommand as W, Workspace, window_binding_available};
use crate::grid::workspace::{
    command_bus::HostRegistry, editor_close::CloseTarget, projects::SplitDocument,
};
use nanobug::commands::{
    CommandResult, Definition, Execution, Failure, History, Invocation, Parameter, Repeat, Risk,
    TargetKind, Type, Ui,
};
use serde_json::{Value, json};

mod destinations;

#[derive(Default, serde::Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(super) struct Args {
    direction: String,
    axis: String,
    change: String,
    source: String,
    count: Option<usize>,
    pane: Option<usize>,
    index: Option<usize>,
    window: Option<usize>,
    line: Option<usize>,
    path: Option<String>,
    first: bool,
    reverse: bool,
    quit: bool,
    force: bool,
    size: Option<usize>,
    target: String,
}

pub(super) fn route(action: W) -> (&'static str, Value) {
    match action {
        W::Direction(key) => (
            "workspace.focus",
            json!({"direction":match key{"h"=>"left","j"=>"down","k"=>"up",_=>"right"}}),
        ),
        W::Cycle { reverse } => (
            "workspace.focus",
            json!({"direction":if reverse{"backward"}else{"next"}}),
        ),
        W::Edge(start) => (
            "workspace.focus",
            json!({"direction":if start{"first"}else{"last"}}),
        ),
        W::Previous => ("workspace.focus", json!({"direction":"previous"})),
        W::Split { stacked } => (split_id(stacked), json!({})),
        W::SplitEmpty => ("workspace.split_horizontal", json!({"source":"empty"})),
        W::SplitFile { line } => (
            "workspace.split_horizontal",
            json!({"source":if line{"cursor_line"}else{"cursor"}}),
        ),
        W::SplitAlternate => ("workspace.split_horizontal", json!({"source":"alternate"})),
        W::SplitInclude { defines } => (
            "workspace.split_horizontal",
            json!({"source":if defines{"definition"}else{"include"}}),
        ),
        W::PreviewFocus => ("preview.focus", json!({})),
        W::PreviewClose => ("preview.close", json!({})),
        W::MoveToTab => ("workspace.move_to_tabpage", json!({})),
        W::Close { quit } => ("workspace.close_window", json!({"quit":quit})),
        W::Only => ("workspace.only", json!({})),
        W::Rotate { reverse } => ("workspace.rotate", json!({"reverse":reverse})),
        W::Exchange => ("workspace.exchange", json!({})),
        W::Move { stacked, first } => (
            "workspace.move_pane",
            json!({"direction":match (stacked,first){(true,true)=>"up",(true,false)=>"down",(false,true)=>"left",_=>"right"}}),
        ),
        W::Resize { stacked, amount } => (
            "workspace.resize",
            json!({"axis":if stacked{"rows"}else{"columns"},"change":match amount{Resize::Grow=>"grow",Resize::Shrink=>"shrink",Resize::Set=>"set"}}),
        ),
        W::Equalize => ("workspace.equalize", json!({})),
        W::Tab(direction) => (
            "tabpage.navigate",
            json!({"direction":match direction{1=>"next",-1=>"previous",_=>"last_used"}}),
        ),
        W::OpenFile { line } => (
            "tabpage.open_file",
            json!({"source":if line{"cursor_line"}else{"cursor"}}),
        ),
        W::Diagnostic => ("workspace.line_diagnostics", json!({})),
        W::TabPrefix => unreachable!("syntax has no effect"),
    }
}
pub(in crate::grid::workspace) fn split_id(stacked: bool) -> &'static str {
    if stacked {
        "workspace.split_horizontal"
    } else {
        "workspace.split_vertical"
    }
}
pub(in crate::grid::workspace) fn accepts_count(id: &str) -> bool {
    matches!(
        id,
        "workspace.focus"
            | "workspace.split_vertical"
            | "workspace.split_horizontal"
            | "workspace.move_to_tabpage"
            | "workspace.close_window"
            | "workspace.only"
            | "workspace.rotate"
            | "workspace.exchange"
            | "workspace.move_pane"
            | "workspace.resize"
            | "tabpage.navigate"
    )
}
pub(in crate::grid::workspace) fn register_commands(
    registry: &mut HostRegistry,
) -> CommandResult<()> {
    super::dividers::register(registry)?;
    destinations::register(registry)?;
    registry.register_named::<super::super::ex_windows::PreviewBuffer, ()>(
        "preview.open_buffer",
        Definition::new("project_command.preview_buffer", TargetKind::Document)
            .parameter(Parameter::new("selector", Type::String).default_value(""))
            .parameter(
                Parameter::new("command", Type::String)
                    .sensitive("edit.vim")
                    .optional(),
            )
            .permission("preview.open")
            .risk(Risk::Medium)
            .history(History::Conditional("layout".into()))
            .navigates(),
        |ws, req, args| {
            available(ws, req, &Args::default())?;
            args.check(ws, req)
        },
        |ws, ui, req, args| args.execute(ws, req, ui),
    )?;
    for (id, title) in [
        ("workspace.focus", "project_command.focus"),
        ("workspace.split_horizontal", "vim_window.split_stacked"),
        ("workspace.split_vertical", "vim_window.split_side_by_side"),
        ("workspace.move_to_tabpage", "vim_window.move_to_tab"),
        ("workspace.close_window", "vim_window.close"),
        ("workspace.only", "vim_window.only"),
        ("workspace.rotate", "vim_window.rotate"),
        ("workspace.exchange", "vim_window.exchange"),
        ("workspace.move_pane", "project_command.move_pane"),
        ("workspace.resize", "shortcut_guide.resize"),
        ("workspace.sync_scroll", "vim_window.sync_scroll"),
        ("workspace.equalize", "vim_window.equalize"),
        ("workspace.zoom", "leader.zoom_window"),
        ("workspace.line_diagnostics", "vim_window.diagnostic"),
        ("preview.focus", "vim_window.preview_focus"),
        ("preview.close", "vim_window.preview_close"),
        ("preview.open", "project_command.preview"),
        ("tabpage.navigate", "project_command.navigate"),
        ("tabpage.open_file", "vim_window.file_tab"),
    ] {
        let mut d = Definition::new(title, TargetKind::Project)
            .permission(id)
            .risk(Risk::Low);
        let history = match id {
            "tabpage.navigate"
            | "tabpage.open_file"
            | "workspace.sync_scroll"
            | "workspace.line_diagnostics" => History::None,
            "workspace.focus"
            | "preview.focus"
            | "workspace.close_window"
            | "workspace.only"
            | "preview.close" => History::Conditional("layout".into()),
            _ => History::Undoable("layout".into()),
        };
        d = d.history(history);
        if matches!(
            id,
            "workspace.focus"
                | "workspace.split_horizontal"
                | "workspace.split_vertical"
                | "workspace.move_to_tabpage"
                | "workspace.close_window"
                | "preview.focus"
                | "preview.open"
                | "preview.close"
                | "tabpage.navigate"
                | "tabpage.open_file"
        ) {
            d = d.navigates();
        }
        if accepts_count(id) {
            d = d.parameter(Parameter::new("count", Type::Unsigned).optional());
        }
        if matches!(
            id,
            "workspace.resize" | "workspace.focus" | "tabpage.navigate"
        ) {
            d = d.repeat(Repeat::Allowed);
        }
        match id {
            "workspace.focus" => {
                d = d
                    .parameter(
                        Parameter::new(
                            "direction",
                            Type::choices([
                                "next", "backward", "left", "right", "up", "down", "first", "last",
                                "previous", "editor", "explorer",
                            ]),
                        )
                        .default_value("next"),
                    )
                    .parameter(Parameter::new("pane", Type::Unsigned).optional())
                    .parameter(Parameter::new("index", Type::Unsigned).optional())
            }
            "workspace.move_pane" => {
                d = d.parameter(Parameter::new(
                    "direction",
                    Type::choices(["left", "right", "up", "down"]),
                ))
            }
            "workspace.rotate" => {
                d = d.parameter(Parameter::new("reverse", Type::Bool).default_value(false))
            }
            "workspace.only" => {
                d = d.parameter(
                    Parameter::new("target", Type::choices(["focused", "splits"]))
                        .default_value("focused"),
                )
            }
            "workspace.close_window" => {
                d = d
                    .parameter(
                        Parameter::new("force", Type::Bool)
                            .default_value(false)
                            .risk_when(true, Risk::High),
                    )
                    .parameter(Parameter::new("quit", Type::Bool).default_value(false))
                    .parameter(Parameter::new("pane", Type::Unsigned).optional())
                    .parameter(
                        Parameter::new(
                            "target",
                            Type::choices(["focused", "editor", "explorer", "ex", "help"]),
                        )
                        .default_value("focused"),
                    )
                    .risk(Risk::Medium)
            }
            "workspace.resize" => {
                d = d
                    .parameter(
                        Parameter::new("axis", Type::choices(["columns", "rows"]))
                            .default_value("columns"),
                    )
                    .parameter(
                        Parameter::new("change", Type::choices(["grow", "shrink", "set"]))
                            .default_value("grow"),
                    )
                    .parameter(
                        Parameter::new("target", Type::choices(["pane", "view"]))
                            .default_value("pane"),
                    )
                    .parameter(Parameter::new("window", Type::Unsigned).optional())
            }
            "workspace.split_horizontal" | "workspace.split_vertical" => {
                d = d
                    .parameter(
                        Parameter::new(
                            "source",
                            Type::choices([
                                "current",
                                "empty",
                                "file",
                                "cursor",
                                "cursor_line",
                                "alternate",
                                "include",
                                "definition",
                                "explorer",
                                "buffer",
                            ]),
                        )
                        .default_value("current"),
                    )
                    .parameter(Parameter::new("path", Type::String).optional())
                    .parameter(Parameter::new("line", Type::Unsigned).optional())
                    .parameter(Parameter::new("size", Type::Unsigned).optional())
                    .parameter(Parameter::new("first", Type::Bool).default_value(true))
                    .risk(Risk::Medium)
            }
            "tabpage.navigate" => {
                d = d.parameter(
                    Parameter::new(
                        "direction",
                        Type::choices(["next", "previous", "last_used", "first", "last"]),
                    )
                    .default_value("next"),
                )
            }
            "tabpage.open_file" => {
                d = d
                    .parameter(
                        Parameter::new("source", Type::choices(["cursor", "cursor_line"]))
                            .default_value("cursor"),
                    )
                    .risk(Risk::Medium)
            }
            "preview.open" => {
                d = d
                    .parameter(Parameter::new("path", Type::String))
                    .risk(Risk::Medium)
            }
            _ => {}
        }
        for binding in super::WINDOW_BINDINGS.iter().chain(super::TAB_BINDINGS) {
            if binding.action != W::TabPrefix {
                let (name, preset) = route(binding.action);
                if id == name {
                    d = d.preset_name(preset, binding.caption);
                }
            }
        }
        if id.starts_with("workspace.split_") {
            d = d.preset_name(
                json!({"first":false}),
                if id.ends_with("horizontal") {
                    "leader.split_below"
                } else {
                    "leader.split_right"
                },
            );
        }
        registry.register_named::<Args, ()>(id, d, available, execute)?;
    }
    Ok(())
}

fn unavailable() -> Failure {
    Failure::unavailable("inactive_target")
}
fn available(ws: &Workspace, req: &Invocation, a: &Args) -> CommandResult<()> {
    let p = ws
        .projects
        .active_project()
        .filter(|p| Some(p.plugin_scope) == req.target.project)
        .ok_or_else(unavailable)?;
    if ws.modal_open()
        || ws.plugins.owns_input()
        || ws.native_overlay_focused()
        || ws.close_receipt.is_some()
    {
        return Err(unavailable());
    }
    if req.target.pane.is_some_and(|id| id != p.active_editor_id()) && a.source != "buffer"
        || req
            .target
            .buffer
            .is_some_and(|id| id != p.editor.buffer().id)
            && a.source != "buffer"
        || a.target != "view" && a.count.is_some_and(|n| n == 0 || n > 9999 * 9999)
        || a.window.is_some() && a.target != "view"
        || (a.target == "view" || req.id == "workspace.sync_scroll") && p.focus != Focus::Editor
        || a.size.is_some_and(|n| n == 0 || n > 100_000)
        || a.pane.is_some_and(|pane| !p.splits().ids().contains(&pane))
        || a.index.is_some_and(|index| {
            index >= p.split_count() + usize::from(p.manager.is_some() && p.hidden_pane.is_none())
        })
    {
        return Err(unavailable());
    }
    let id = req.id.as_str();
    if a.force
        && (a.target != "ex"
            || !req.is_command_line()
            || req.call.chain().count() != 1
            || !matches!(req.call.origin(), nanobug::commands::Origin::User(_)))
    {
        return Err(Failure::denied("force_requires_user"));
    }
    if a.target == "help" && !p.page_editors().any(|(_, editor)| editor.vim().is_help()) {
        return Err(unavailable());
    }
    if a.target == "splits" && (p.split_count() < 2 || p.focus != Focus::Editor) {
        return Err(unavailable());
    }
    if id.starts_with("workspace.split_") {
        if (a.source == "file") != a.path.is_some()
            || a.line.is_some() && (a.source != "file" || a.line == Some(0))
        {
            return Err(Failure::failed("invalid_parameter"));
        }
        if a.source == "explorer" {
            return ws.explorer_destination(req, false).map(drop);
        }
        if a.source == "buffer" {
            if req
                .target
                .pane
                .is_none_or(|pane| !p.splits().ids().contains(&pane))
            {
                return Err(unavailable());
            }
        } else if p.focus != Focus::Editor {
            return Err(unavailable());
        }
    }
    if matches!(id, "preview.close" | "preview.focus") && p.preview_pane().is_none()
        || id == "workspace.zoom" && !ws.can_zoom_leader_window()
        || id == "workspace.move_to_tabpage" && (p.focus != Focus::Editor || p.split_count() < 2)
        || matches!(
            id,
            "workspace.equalize"
                | "workspace.rotate"
                | "workspace.exchange"
                | "workspace.move_pane"
                | "workspace.only"
        ) && !window_binding_available(p, a.window_action(id))
        || (a.direction == "explorer" || a.target == "explorer") && p.manager.is_none()
    {
        return Err(unavailable());
    }
    Ok(())
}

impl Args {
    fn window_action(&self, id: &str) -> W {
        let d = self.direction.as_str();
        match id {
            "workspace.focus" => match d {
                "left" => W::Direction("h"),
                "right" => W::Direction("l"),
                "up" => W::Direction("k"),
                "down" => W::Direction("j"),
                "first" | "last" => W::Edge(d == "first"),
                "previous" => W::Previous,
                _ => W::Cycle {
                    reverse: d == "backward",
                },
            },
            "workspace.move_pane" => W::Move {
                stacked: matches!(d, "up" | "down"),
                first: matches!(d, "left" | "up"),
            },
            "workspace.resize" => W::Resize {
                stacked: self.axis == "rows",
                amount: match self.change.as_str() {
                    "set" => Resize::Set,
                    "shrink" => Resize::Shrink,
                    _ => Resize::Grow,
                },
            },
            "workspace.rotate" => W::Rotate {
                reverse: self.reverse,
            },
            "workspace.exchange" => W::Exchange,
            "workspace.equalize" => W::Equalize,
            "workspace.move_to_tabpage" => W::MoveToTab,
            "workspace.only" => W::Only,
            "workspace.line_diagnostics" => W::Diagnostic,
            "preview.focus" => W::PreviewFocus,
            "tabpage.open_file" => W::OpenFile {
                line: self.source == "cursor_line",
            },
            "tabpage.navigate" => W::Tab(match d {
                "next" => 1,
                "previous" => -1,
                _ => 0,
            }),
            _ => unreachable!("registered window action"),
        }
    }
}

fn execute(
    ws: &mut Workspace,
    ui: Ui<'_, '_, Workspace>,
    req: &Invocation,
    a: Args,
) -> Execution<()> {
    let id = req.id.as_str();
    if id != "workspace.resize" {
        ws.layout_history.boundary();
    }
    if matches!(
        id,
        "workspace.close_window" | "workspace.only" | "preview.close"
    ) {
        return close(ws, ui, req, a);
    }
    if id.starts_with("workspace.split_") {
        let before = ws.projects.active().layout_before();
        let panes = ws.projects.active().editors().count();
        let result = split(ws, ui, req, a);
        if ws.projects.active().editors().count() == panes
            && result.status() == nanobug::commands::Status::Success
        {
            return Execution::failure(Failure::failed("split_failed"));
        }
        ws.record_layout(before, None);
        return result;
    }
    let (window, cx) = (ui.window, ui.cx);
    let project = ws.projects.active();
    let before = match id {
        "workspace.focus" | "preview.focus" => project.layout_before_focus(),
        "tabpage.navigate"
        | "tabpage.open_file"
        | "workspace.sync_scroll"
        | "workspace.line_diagnostics" => None,
        _ => Some(project.layout_before()),
    };
    match id {
        "workspace.focus" => {
            ws.clear_canvas_focus();
            if let Some(pane) = a.pane {
                ws.focus_editor_pane(pane, window, cx);
                ws.sync(window, cx);
            } else if matches!(a.direction.as_str(), "editor" | "explorer") {
                let pane = if a.direction == "editor" {
                    Focus::Editor
                } else {
                    Focus::Manager
                };
                ws.select_pane(pane);
                ws.sync(window, cx);
            } else {
                let action = a.window_action(id);
                let project = ws.projects.active();
                if let W::Direction(key) = action
                    && project.hidden_pane == Some(Focus::Editor)
                    && super::direction_target(
                        project.focus,
                        (project.stacked, project.editor_first),
                        key,
                    ) == Some(Focus::Editor)
                {
                    ws.select_pane(Focus::Editor);
                    ws.sync(window, cx);
                } else {
                    ws.apply_window_command(action, a.index.map(|n| n + 1).or(a.count), window, cx);
                }
            }
        }
        "workspace.resize" if a.target == "view" => {
            use nanobug::vim::ViewSize;
            let size = if a.change == "set" {
                a.count.map_or(ViewSize::Maximum, ViewSize::Absolute)
            } else {
                let delta = isize::try_from(a.count.unwrap_or(1)).unwrap_or(isize::MAX);
                ViewSize::Relative(if a.change == "shrink" { -delta } else { delta })
            };
            if let Err(error) =
                ws.resize_editor_view(a.window, a.axis == "columns", size, window, cx)
            {
                return Execution::failure(error);
            }
        }
        "workspace.sync_scroll" => ws.sync_scrollbound_editors(window, cx),
        "workspace.zoom" => ws.toggle_leader_window_zoom(window, cx),
        "preview.open" => {
            let path = a.path.unwrap();
            let Some(path) = operand(ws, req, &path) else {
                return Execution::failure(Failure::failed("invalid_path"));
            };
            if let Err(error) = ws.open_preview_path(path, window, cx) {
                return Execution::failure(error);
            }
        }
        "tabpage.navigate" if matches!(a.direction.as_str(), "first" | "last") => {
            let index = if a.direction == "first" {
                0
            } else {
                ws.projects.active().page_count() - 1
            };
            ws.select_editor_page(index, window, cx);
        }
        _ => ws.apply_window_command(a.window_action(id), a.count, window, cx),
    }
    if let Some(before) = before {
        ws.record_layout(
            before,
            (id == "workspace.resize").then_some(a.axis == "rows"),
        );
    }
    ws.finish_terminal_normal(window, cx);
    Execution::success(())
}

pub(super) fn operand(ws: &Workspace, req: &Invocation, path: &str) -> Option<std::path::PathBuf> {
    if req.is_command_line() {
        ws.file_operand(path)
    } else {
        (!path.is_empty()).then(|| ws.ex_current_dir().join(path))
    }
}

fn split(
    ws: &mut Workspace,
    ui: Ui<'_, '_, Workspace>,
    req: &Invocation,
    a: Args,
) -> Execution<()> {
    let stacked = req.id == "workspace.split_horizontal";
    if a.source == "explorer" {
        return ws.open_explorer_destination(req, false, ui);
    }
    let (window, cx) = (ui.window, ui.cx);
    let mut size = a.size;
    let source = match a.source.as_str() {
        "cursor" | "cursor_line" => {
            let Some((path, line)) = ws.window_file_at_cursor(a.source == "cursor_line", a.count)
            else {
                return Execution::failure(Failure::unavailable("no_file"));
            };
            SplitDocument::File(path, Some(line))
        }
        "alternate" => SplitDocument::Alternate(a.count),
        "definition" | "include" => {
            let Some((path, row, column)) = ws
                .projects
                .active()
                .editor
                .vim()
                .split_include_target(a.count, a.source == "definition")
            else {
                ws.set_status(nanobug::i18n::text("vim_window.no_include").into());
                return Execution::failure(Failure::unavailable("no_include"));
            };
            SplitDocument::Include(path, row, column)
        }
        "buffer" => {
            let pane = req.target.pane.unwrap();
            let Some(view) = ws
                .projects
                .active()
                .editor_by_id(pane)
                .and_then(|e| e.buffers().iter().find(|b| Some(b.id) == req.target.buffer))
                .and_then(|b| b.split_view())
            else {
                return Execution::failure(unavailable());
            };
            ws.focus_editor_pane(pane, window, cx);
            SplitDocument::SharedView(Box::new(view))
        }
        "file" => {
            let Some(path) = operand(ws, req, a.path.as_ref().unwrap()) else {
                return Execution::failure(Failure::failed("invalid_path"));
            };
            SplitDocument::File(path, a.line)
        }
        "empty" => {
            size = size.or(a.count);
            SplitDocument::Empty
        }
        _ => {
            size = size.or(a.count);
            SplitDocument::Current
        }
    };
    ws.open_editor_split_at(stacked, a.first, source, size, window, cx);
    ws.finish_terminal_normal(window, cx);
    Execution::success(())
}

fn close(
    ws: &mut Workspace,
    ui: Ui<'_, '_, Workspace>,
    req: &Invocation,
    a: Args,
) -> Execution<()> {
    let (window, cx) = (ui.window, ui.cx);
    let project = ws.projects.active();
    let only = req.id == "workspace.only";
    let target = if req.id == "preview.close" {
        CloseTarget::Split(project.preview_pane().unwrap())
    } else if matches!(a.target.as_str(), "ex" | "help") {
        let help = a.target == "help";
        if project.split_count() > 1 {
            let pane = if help {
                project
                    .page_editors()
                    .find_map(|(pane, editor)| editor.vim().is_help().then_some(pane))
                    .expect("available help pane")
            } else {
                project.active_editor_id()
            };
            CloseTarget::Split(pane)
        } else if !a.quit && !help {
            ws.set_status(nanobug::i18n::text("ex.last_window").into());
            return Execution::failure(unavailable());
        } else if project.page_count() > 1 {
            CloseTarget::Page
        } else {
            CloseTarget::Tab
        }
    } else if let Some(pane) = a.pane.filter(|_| project.split_count() > 1) {
        CloseTarget::Split(pane)
    } else if (a.target == "focused" || only)
        && project.split_count() > 1
        && project.focus == Focus::Editor
    {
        if only {
            CloseTarget::OtherSplits
        } else {
            let id = match a.count {
                Some(n) => match project.splits().ids().get(n - 1) {
                    Some(&id) => id,
                    None => return Execution::failure(unavailable()),
                },
                None => project.active_editor_id(),
            };
            CloseTarget::Split(id)
        }
    } else {
        let first = if project.editor_first {
            Focus::Editor
        } else {
            Focus::Manager
        };
        let mut pane = match a.target.as_str() {
            "editor" => Focus::Editor,
            "explorer" => Focus::Manager,
            _ => a.count.map_or(
                project.focus,
                |n| if n == 1 { first } else { first.other() },
            ),
        };
        if only {
            pane = pane.other();
        }
        if project.hidden_pane == Some(pane) {
            return Execution::failure(unavailable());
        }
        if project.manager.is_some() && project.hidden_pane.is_none() {
            if pane == Focus::Manager {
                let before = project.layout_before();
                ws.hide_pane(pane, window, cx);
                ws.record_layout(before, None);
                ws.sync(window, cx);
                return Execution::success(());
            }
            CloseTarget::Editor
        } else if ws.projects.len() > 1 || a.target != "focused" {
            CloseTarget::Tab
        } else if a.quit {
            CloseTarget::Quit
        } else {
            let mut message = nanobug::i18n::text("vim_window.last_close").to_owned();
            if let Some(key) = ws
                .command_hints()
                .primary_for("workspace.close_window", &json!({"quit":true}))
            {
                message.push_str(&nanobug::i18n::format(
                    "vim_window.quit_hint",
                    &[("key", &key)],
                ));
            }
            ws.show_notice(
                crate::grid::render::MessageLevel::Warning,
                message,
                window,
                cx,
            );
            return Execution::failure(unavailable());
        }
    };
    ws.finish_editor_input(window, cx);
    if a.force {
        return ws.force_close_for_command(target, req, window, cx);
    }
    ws.close_for_command(target, req, window, cx)
}
