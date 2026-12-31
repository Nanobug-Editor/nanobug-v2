//! Project tabpages own independent panes. Caption hits and Ex addresses use zero-based indexes.
use super::Workspace;
use crate::grid::workspace::{command_bus::HostRegistry, editor_close::CloseTarget};
use nanobug::commands::{
    CommandResult, Definition, Execution, Failure, History, Invocation, Parameter, Risk,
    TargetKind, Type, Ui,
};
use nanobug::shortcuts::bindings::{Binding, Layer};

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Page {
    index: Option<usize>,
    path: Option<String>,
}
pub(in crate::grid::workspace) fn default_bindings(keys: &mut Vec<Binding>) {
    keys.push(
        Binding::new(Layer::Profile, "Ctrl+Tab", "tabpage.navigate")
            .unwrap()
            .args(serde_json::json!({"direction":"last_used"}))
            .focus("editor")
            .when("host.window_keys")
            .unwrap(),
    );
    for leader in ["<Leader>", "\\"] {
        for (suffix, id) in [("Tab", "tabpage.new"), ("d", "tabpage.close")] {
            keys.push(
                Binding::new(Layer::Profile, &format!("{leader} Tab {suffix}"), id)
                    .unwrap()
                    .when("host.window_keys")
                    .unwrap(),
            );
        }
    }
}
pub(in crate::grid::workspace) fn register_commands(
    registry: &mut HostRegistry,
) -> CommandResult<()> {
    for (id, title) in [
        ("tabpage.new", "leader.new_tabpage"),
        ("tabpage.close", "leader.close_tabpage"),
        ("tabpage.only", "project_command.only_page"),
        ("tabpage.list", "project_command.list_pages"),
        ("tabpage.move", "project_command.move_page"),
        ("tabpage.select", "project_command.select_page"),
    ] {
        let mut def = Definition::new(title, TargetKind::Project)
            .permission(id)
            .risk(Risk::Low);
        match id {
            "tabpage.new" => {
                def = def
                    .parameter(Parameter::new("path", Type::String).optional())
                    .risk(Risk::Medium)
            }
            "tabpage.select" | "tabpage.move" => {
                def = def.parameter(Parameter::new("index", Type::Unsigned))
            }
            _ => {}
        }
        if matches!(id, "tabpage.new" | "tabpage.close" | "tabpage.select") {
            def = def.navigates();
        }
        let history = match id {
            "tabpage.select" | "tabpage.list" => History::None,
            "tabpage.close" | "tabpage.only" => History::Conditional("layout".into()),
            _ => History::Undoable("layout".into()),
        };
        registry.register_named::<Page, ()>(id, def.history(history), available, execute)?;
    }
    Ok(())
}
fn unavailable() -> Failure {
    Failure::unavailable("inactive_tabpage")
}
fn available(ws: &Workspace, req: &Invocation, a: &Page) -> CommandResult<()> {
    let p = ws.projects.active_project().ok_or_else(unavailable)?;
    if Some(p.plugin_scope) != req.target.project
        || ws.modal_open()
        || ws.plugins.owns_input()
        || ws.native_overlay_focused()
        || ws.close_receipt.is_some()
        || req.target.pane.is_some_and(|id| id != p.active_editor_id())
        || req
            .target
            .buffer
            .is_some_and(|id| id != p.editor.buffer().id)
        || a.index.is_some_and(|i| i >= p.page_count())
        || a.path.as_ref().is_some_and(String::is_empty)
        || req.id == "tabpage.new" && !ws.projects.manager_available()
        || matches!(req.id.as_str(), "tabpage.close" | "tabpage.only") && p.page_count() <= 1
    {
        return Err(unavailable());
    }
    Ok(())
}
fn execute(
    ws: &mut Workspace,
    ui: Ui<'_, '_, Workspace>,
    req: &Invocation,
    a: Page,
) -> Execution<()> {
    ws.layout_history.boundary();
    let (window, cx) = (ui.window, ui.cx);
    match req.id.as_str() {
        "tabpage.select" => ws.select_editor_page(a.index.unwrap(), window, cx),
        "tabpage.list" => ws.list_ex_tabs(window, cx),
        "tabpage.close" | "tabpage.only" => {
            ws.finish_editor_input(window, cx);
            return ws.close_for_command(
                if req.id == "tabpage.close" {
                    CloseTarget::Page
                } else {
                    CloseTarget::OtherPages
                },
                req,
                window,
                cx,
            );
        }
        "tabpage.move" => {
            let before = ws.projects.active().layout_before();
            ws.projects.active_mut().move_active_page(a.index.unwrap());
            ws.record_layout(before, None);
            ws.reset_tab_view(window, cx);
        }
        "tabpage.new" => {
            let path = a.path.map(|file| {
                if req.is_command_line() {
                    ws.file_operand(&file)
                        .unwrap_or_else(|| ws.ex_current_dir().join(file.replace("\\ ", " ")))
                } else {
                    ws.ex_current_dir().join(file)
                }
            });
            if path.as_deref().is_some_and(|p| !ws.allow_file_open(p)) {
                return Execution::failure(Failure::denied("file_unavailable"));
            }
            ws.finish_editor_input(window, cx);
            let before = ws.projects.active().layout_before();
            let now = ws.scroll_epoch.elapsed().as_secs_f64();
            if let Err(error) = ws.projects.active_mut().open_page(path, now) {
                ws.set_status(format!("{error:#}"));
                return Execution::failure(Failure::failed("open_failed"));
            }
            ws.projects.active_mut().status.clear();
            ws.record_layout(before, None);
            ws.reset_tab_view(window, cx);
        }
        _ => unreachable!(),
    }
    ws.finish_terminal_normal(window, cx);
    Execution::success(())
}
