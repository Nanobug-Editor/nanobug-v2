//! Convert an accepted Session request into one specific host operation.
//! No plugin-supplied argument selects the request or confers its authority.
use super::{Action, Workspace};
use crate::grid::workspace::command_bus::HostRegistry;
use gpui::{Context, Window};
use nanobug::{
    commands::{
        Call, CommandResult, Definition, Execution, Failure, History, NoArgs, Origin, OriginKind,
        Risk, TargetKind, Type, Visibility,
    },
    plugins::session::{View, WorkspaceRequest},
};
use nanobug_plugin_sdk::WorkspaceRequest as Request;
use serde_json::{Value, json};
use std::path::Path;

const CHOOSE: &str = "plugins.choose_directory";

pub(in crate::grid::workspace) fn register_workspace_request(
    registry: &mut HostRegistry,
) -> CommandResult<()> {
    registry.register_named::<NoArgs, Value>(
        CHOOSE,
        Definition::new("plugin_controls.choose_directory", TargetKind::Project)
            .permission(CHOOSE)
            .risk(Risk::Medium)
            .history(History::None)
            .sources([OriginKind::Background])
            .visibility(Visibility::Internal)
            .returns(Type::Json),
        |ws, req, _| {
            let (_, request) = ws.workspace_dispatch(&req.call)?;
            if !matches!(request.request, Request::ChooseDirectory { .. })
                || ws.file_picker.is_some()
                || ws.modal_open()
            {
                return Err(Failure::unavailable("inactive_focus"));
            }
            Ok(())
        },
        |ws, ui, req, _| {
            let Ok((id, request)) = ws.workspace_dispatch(&req.call) else {
                return Execution::failure(denied());
            };
            let Request::ChooseDirectory { initial } = request.request else {
                return Execution::failure(denied());
            };
            let (execution, task) = req.pending::<Value>();
            let opened = ws.choose_directory(
                id,
                initial.map(Into::into),
                move |ws, path, _, _| {
                    // The legacy API treats a cancelled chooser as a successful null selection.
                    task.finish(ws.live_workspace_request(id).map(|_| json!({"path":path})));
                },
                ui.window,
                ui.cx,
            );
            if !opened {
                return Execution::failure(Failure::unavailable("inactive_focus"));
            }
            execution
        },
    )
}

fn denied() -> Failure {
    Failure::denied("permission_denied")
}

impl Workspace {
    fn live_workspace_request(&self, id: u64) -> CommandResult<WorkspaceRequest> {
        let view = self.plugins.session.as_ref().ok_or_else(denied)?.view();
        let scope = self
            .projects
            .active_project()
            .ok_or_else(denied)?
            .plugin_scope;
        view.workspace_requests
            .get(&id)
            .filter(|request| request.project == scope && request.is_current(&view))
            .cloned()
            .ok_or_else(denied)
    }

    fn workspace_dispatch(&self, call: &Call) -> CommandResult<(u64, WorkspaceRequest)> {
        let (id, cancellation) = self
            .plugins
            .workspace_dispatch
            .as_ref()
            .ok_or_else(denied)?;
        if !matches!(call.origin(), Origin::Background)
            || call.chain().count() != 1
            || !cancellation.same_request(call.cancellation())
        {
            return Err(denied());
        }
        Ok((*id, self.live_workspace_request(*id)?))
    }

    pub(in crate::grid::workspace) fn authorized_plugin_project(
        &self,
        call: &Call,
        path: &Path,
    ) -> bool {
        self.workspace_dispatch(call).is_ok_and(|(_, request)| {
            matches!(
                request.request,
                Request::OpenProject { path: authorized }
                    if path.is_absolute() && Path::new(&authorized) == path
            )
        })
    }

    pub(super) fn process_plugin_workspace_requests(
        &mut self,
        previous: &View,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(id) = self.plugin_directory_request()
            && self.live_workspace_request(id).is_err()
        {
            self.finish_file_picker(None, window, cx);
        }
        let requests: Vec<_> = self
            .plugins
            .view
            .workspace_requests
            .iter()
            .filter(|(id, _)| !previous.workspace_requests.contains_key(id))
            .map(|(id, request)| (*id, request.request.clone()))
            .collect();
        for (id, request) in requests {
            let (command, args) = match &request {
                Request::ChooseDirectory { .. } => (CHOOSE, json!({})),
                Request::OpenProject { path } => ("project.open", json!({"path":path})),
            };
            let call = Call::background([command]);
            self.plugins.workspace_dispatch = Some((id, call.cancellation().clone()));
            let execution = self.execute_command(command, args, call, window, cx);
            self.plugins.workspace_dispatch = None;
            cx.spawn_in(window, async move |workspace, cx| {
                let result = execution
                    .wait()
                    .await
                    .map(|value| match request {
                        Request::OpenProject { path } => json!({"path":path}),
                        Request::ChooseDirectory { .. } => value,
                    })
                    .map_err(|error| error.to_string());
                let _ = cx.update(|_, cx| {
                    workspace.update(cx, |ws, _| {
                        if command == "project.open" && result.is_ok() {
                            ws.sync_plugin_projects();
                        }
                        if let Some(session) = &ws.plugins.session
                            && session.view().workspace_requests.contains_key(&id)
                        {
                            let _ = session.send(Action::WorkspaceResult(id, result));
                        }
                    })
                });
            })
            .detach();
        }
    }
}
