//! One literal text operation on a captured selection. Do not feed the text back as Vim input.
use super::{Workspace, command_bus::HostRegistry};
use nanobug::{
    commands::{
        CommandResult, Definition, Execution, Failure, History, Invocation, Parameter, Risk,
        Selection, TargetKind, Type, Ui, declare_commands,
    },
    vim::{Action, Mode},
};
use serde::{Deserialize, Serialize};
use std::ops::Range;

#[derive(Deserialize, Serialize)]
struct Replacement {
    text: String,
}

declare_commands! {
    pub(super) fn register_commands(registry: &mut HostRegistry) {
        const REPLACE: Command<Replacement, ()> = "edit.replace_selection" {
            definition: Definition::new("commands.replace_selection", TargetKind::Document)
                .permission("edit.replace_selection")
                .parameter(Parameter::new("text", Type::String))
                .history(History::Undoable("document".into()))
                .risk(Risk::Medium),
            available: |ws, invocation, _| range(ws,invocation).map(|_| ()),
            handler: replace,
        }
    }
}

fn unavailable() -> Failure {
    Failure::unavailable("selection_unavailable")
}

fn range(ws: &Workspace, invocation: &Invocation) -> CommandResult<Range<usize>> {
    let target = &invocation.target;
    let buffer = ws
        .projects
        .ordered()
        .find(|p| Some(p.plugin_scope) == target.project)
        .and_then(|p| p.editor_by_id(target.pane?))
        .and_then(|e| e.buffers().get(e.buffer_index(target.buffer?)?))
        .ok_or_else(unavailable)?;
    let vim = &buffer.vim;
    if vim.is_read_only()
        || vim.doc.is_file_surface()
        || vim.substitute_confirmation_active()
        || matches!(vim.mode, Mode::Command | Mode::Search)
    {
        return Err(unavailable());
    }
    match &target.selection {
        Some(Selection::Caret(at)) => Ok(*at..*at),
        Some(Selection::Text { range, .. } | Selection::Lines { range, .. }) => Ok(range.clone()),
        _ => Err(unavailable()),
    }
}

fn replace(
    ws: &mut Workspace,
    ui: Ui<'_, '_, Workspace>,
    invocation: &Invocation,
    args: Replacement,
) -> Execution<()> {
    Execution::ready((|| {
        let range = range(ws, invocation)?;
        let target = &invocation.target;
        let editor = ws
            .projects
            .project_by_scope_mut(target.project.ok_or_else(unavailable)?)
            .and_then(|p| p.editor_by_id_mut(target.pane?))
            .ok_or_else(unavailable)?;
        let index = editor
            .buffer_index(target.buffer.ok_or_else(unavailable)?)
            .ok_or_else(unavailable)?;
        let edit = editor.edit_buffer(index, |vim, _| {
            vim.end_selection();
            vim.apply_completion(range, &args.text);
            Action::None
        });
        ws.apply_edit(edit, ui.window, ui.cx);
        ws.sync(ui.window, ui.cx);
        Ok(())
    })())
}
