//! Actions on a read-only result split take precedence over document motions.
use super::{super::command_bus::HostRegistry, Workspace};
use gpui::{Context, Window};
#[cfg(all(test, windows))]
mod tests;
use nanobug::{
    commands::{
        Call, CommandResult, Definition, Execution, Failure, FocusTarget, Invocation, NoArgs, Risk,
        Source, TargetKind,
    },
    shortcuts::bindings::{Binding, Layer},
    vim::Mode,
};

pub(in crate::grid::workspace) fn default_bindings(bindings: &mut Vec<Binding>) {
    super::actions::default_bindings(bindings);
    for (key, command) in [("Enter", "results.open"), ("q", "results.close")] {
        bindings.push(
            Binding::new(Layer::Profile, key, command)
                .expect("result action")
                .focus("editor")
                .when(r#"results.active && !vim.pending && (mode == "normal" || mode == "plain")"#)
                .expect("browsing results"),
        );
    }
    for (key, to) in [("j", "down"), ("k", "up")] {
        bindings.push(
            Binding::new(Layer::Profile, key, "edit.move")
                .expect("result navigation")
                .focus("editor")
                .mode("plain")
                .when("results.active")
                .expect("result list")
                .args(serde_json::json!({"to":to})),
        );
    }
}

fn available(ws: &Workspace, invocation: &Invocation, _: &NoArgs) -> CommandResult<()> {
    let Some(project) = ws.projects.active_project() else {
        return Err(Failure::unavailable("project_unavailable"));
    };
    let editor = &project.editor;
    if invocation.target.focus == Some(FocusTarget::Editor)
        && editor.buffer().list_owner().is_some()
        && matches!(editor.vim().mode, Mode::Normal | Mode::Plain)
        && !editor.vim().awaiting_key()
    {
        return Ok(());
    }
    Err(Failure::unavailable("results_unavailable"))
}

pub(in crate::grid::workspace) fn register_commands(
    registry: &mut HostRegistry,
) -> CommandResult<()> {
    super::actions::register_commands(registry)?;
    for (id, name) in [
        ("results.open", "commands.result_open"),
        ("results.close", "commands.result_close"),
    ] {
        registry.register_named::<NoArgs, ()>(
            id,
            Definition::new(name, TargetKind::Focused)
                .permission(id)
                .navigates()
                .risk(Risk::Low),
            available,
            move |ws, ui, _, _| {
                let Some((kind, _)) = ws.projects.active().editor.buffer().list_owner() else {
                    return Execution::failure(Failure::unavailable("results_unavailable"));
                };
                ws.projects.active_mut().status.clear();
                if id == "results.close" {
                    ws.close_result_list(kind, ui.window, ui.cx);
                } else {
                    ws.activate_result_row(ui.window, ui.cx);
                }
                super::navigation::result(ws)
            },
        )?;
    }
    Ok(())
}

impl Workspace {
    pub(in crate::grid::workspace) fn open_result_at_pointer(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self
            .projects
            .active()
            .editor
            .buffer()
            .list_owner()
            .is_none()
        {
            return false;
        }
        self.execute_command(
            "results.open",
            serde_json::json!({}),
            Call::user(Source::Pointer),
            window,
            cx,
        )
        .into_ready()
        .is_some_and(|result| result.is_ok())
    }
}
