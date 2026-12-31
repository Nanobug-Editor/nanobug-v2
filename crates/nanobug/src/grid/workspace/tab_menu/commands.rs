//! Pin the captured editor tab in place without changing its project, page, pane or selection.
use super::super::{Workspace, command_bus::HostRegistry};
use nanobug::commands::{
    Alias, Definition, Execution, Failure, History, Invocation, OriginKind, Parameter, Risk,
    TargetKind, Type, Ui, Visibility, declare_commands,
};
use serde::{Deserialize, Serialize};
use serde_json::json;

#[derive(Serialize, Deserialize)]
pub(super) struct Pin {
    pub pinned: bool,
}

declare_commands! {
    pub(in crate::grid::workspace) fn register_commands(registry: &mut HostRegistry) {
        pub(super) const PIN: Command<Pin, bool> = "buffer.pin" {
            definition: Definition::new("commands.pin", TargetKind::Document)
                .visibility(Visibility::Public)
                .sources([OriginKind::User, OriginKind::Macro, OriginKind::Composite, OriginKind::Plugin])
                .parameter(Parameter::new("pinned", Type::Bool).default_value(true))
                .alias(Alias::new("buffer.unpin", json!({"pinned": false})))
                .preset_name(json!({"pinned":true}),"commands.pin_tab")
                .preset_name(json!({"pinned":false}),"commands.unpin_tab")
                .returns(Type::Bool)
                .permission("buffer.pin")
                .history(History::Undoable("layout".into()))
                .risk(Risk::Low),
            available: |_, _, _| Ok(()),
            handler: pin,
        }
    }
}

fn pin(
    workspace: &mut Workspace,
    ui: Ui<'_, '_, Workspace>,
    invocation: &Invocation,
    args: Pin,
) -> Execution<bool> {
    let target = &invocation.target;
    let Some((editor, id)) = target
        .project
        .and_then(|scope| workspace.projects.project_by_scope_mut(scope))
        .and_then(|p| p.editor_by_id_mut(target.pane?))
        .zip(target.buffer)
    else {
        return Execution::failure(Failure::unavailable("document_unavailable"));
    };
    if editor.buffer_index(id).is_none() {
        return Execution::failure(Failure::unavailable("document_unavailable"));
    }
    workspace.layout_history.pin_tab(
        target.project.unwrap(),
        target.pane.unwrap(),
        editor,
        id,
        args.pinned,
    );
    workspace.sync(ui.window, ui.cx);
    Execution::success(args.pinned)
}
