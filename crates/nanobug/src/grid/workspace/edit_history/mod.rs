//! Route undo and redo to a single focus domain or a checked set of documents.
mod groups;
pub(super) use groups::{Groups, Kind};
#[cfg(all(test, windows))]
mod tests;

use super::{Workspace, command_bus::HostRegistry};
use crate::grid::windows::manager::Transfer;
use groups::{GroupArgs, group_available, group_definition, reverse_group};
use nanobug::{
    commands::{
        CommandResult, Definition, Execution, Failure, FocusTarget, History, Invocation, NoArgs,
        Origin, Repeat, Risk, Source, TargetKind, Ui, declare_commands,
    },
    shortcuts::bindings::{Binding, Layer},
    vim::{Action, Mode},
};

pub(super) fn default_bindings(bindings: &mut Vec<Binding>) {
    for (keys, command) in [("u", UNDO.id), ("Ctrl+r", REDO.id)] {
        bindings.push(
            Binding::new(Layer::Profile, keys, command)
                .expect("editor history key")
                .focus("editor")
                .mode("normal")
                .when("!vim.pending || vim.has_count")
                .expect("editor history context"),
        );
        bindings.push(
            Binding::new(Layer::Profile, keys, command)
                .expect("file transfer history key")
                .focus("explorer")
                .mode("browse"),
        );
    }
}

declare_commands! {
    pub(super) fn register_commands(registry: &mut HostRegistry) {
        const UNDO: Command<NoArgs, ()> = "edit.undo" {
            definition: focused("commands.undo"),
            available: |ws, invocation, _| available(ws, invocation, false),
            handler: |ws, ui, invocation, _| step(ws, ui, invocation, false),
        }
        const REDO: Command<NoArgs, ()> = "edit.redo" {
            definition: focused("commands.redo"),
            available: |ws, invocation, _| available(ws, invocation, true),
            handler: |ws, ui, invocation, _| step(ws, ui, invocation, true),
        }
        const UNDO_GROUP: Command<GroupArgs, ()> = "workspace.undo_group" {
            definition: group_definition(false),
            available: |ws, invocation, args| group_available(ws, invocation, args, false),
            handler: |ws, ui, invocation, args| reverse_group(ws, ui, invocation, args, false),
        }
        const REDO_GROUP: Command<GroupArgs, ()> = "workspace.redo_group" {
            definition: group_definition(true),
            available: |ws, invocation, args| group_available(ws, invocation, args, true),
            handler: |ws, ui, invocation, args| reverse_group(ws, ui, invocation, args, true),
        }
    }
}

fn focused(name: &str) -> Definition {
    Definition::new(name, TargetKind::Focused)
        .permission("edit.history")
        .history(History::Conditional("focus".into()))
        .repeat(Repeat::Allowed)
        .risk(Risk::Medium)
}

fn available(ws: &Workspace, invocation: &Invocation, redo: bool) -> CommandResult<()> {
    if let Some(editor) = match invocation.target.focus {
        Some(FocusTarget::Editor) => Some(&ws.projects.active().editor),
        Some(FocusTarget::NativeEditor) => ws.focused_plain_auxiliary().map(|(_, editor)| editor),
        _ => None,
    } {
        let vim = editor.vim();
        if vim.is_read_only()
            || matches!(vim.mode, Mode::Command | Mode::Search)
            || vim.substitute_confirmation_active()
        {
            return Err(Failure::unavailable("history_unavailable"));
        }
        if vim.doc.can_undo(redo) {
            return Ok(());
        }
    } else if invocation.target.focus == Some(FocusTarget::Manager) {
        if invocation.call.is_held() {
            return Err(Failure::unavailable("repeat_disabled"));
        }
        if ws
            .projects
            .active()
            .manager
            .as_ref()
            .is_some_and(|m| m.can_replay_transfer(redo))
        {
            return Ok(());
        }
    }
    Err(Failure::unavailable("empty_history"))
}

fn step(
    ws: &mut Workspace,
    ui: Ui<'_, '_, Workspace>,
    invocation: &Invocation,
    redo: bool,
) -> Execution<()> {
    ws.end_history_segment(ws.projects.active().plugin_scope);
    if invocation.target.focus == Some(FocusTarget::NativeEditor) {
        return super::plain::native_history(ws, ui, redo);
    }
    if invocation.target.focus == Some(FocusTarget::Manager) {
        ws.cancel_pending_pane_input();
        let action = if redo { Transfer::Redo } else { Transfer::Undo };
        let applied = ws.transfer(action, None, ui.window, ui.cx);
        ws.sync(ui.window, ui.cx);
        return if applied {
            Execution::success(())
        } else {
            Execution::failure(Failure::failed("transfer_replay_failed"))
        };
    }
    // A delegated command can have the same root source as a shortcut.
    let counted = invocation
        .call
        .chain()
        .eq([&Origin::User(Source::Keyboard)])
        || ws.keymap.is_clicked_binding(&invocation.call)
        || ws.is_macro_step(invocation);
    ws.run_vim(
        |vim, _| {
            let count = if counted {
                vim.take_window_count().flatten().unwrap_or(1)
            } else {
                1
            };
            vim.step_history(redo, count);
            Action::None
        },
        ui.window,
        ui.cx,
    );
    ws.sync(ui.window, ui.cx);
    Execution::success(())
}
