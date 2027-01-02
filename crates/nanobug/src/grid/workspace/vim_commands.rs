//! Bridge a resolved Vim operation to the active editor and the normal edit notification path.
use super::{Workspace, command_bus::HostRegistry};
mod bindings;
mod catalog;
mod combinations;
mod dispatch;
mod information;
mod io;
mod jumps;
mod lines;
mod scripts;
mod shell;
mod signs;
mod spelling;
pub(super) use bindings::default_bindings;
pub(super) use combinations::{VimChoice, next_slot, prefix_steps, vim_groups};
pub(super) use dispatch::Dispatch;
pub(super) use spelling::Suggestion;
#[cfg(all(test, windows))]
mod tests;
use nanobug::{
    commands::{
        CommandResult, Definition, Execution, Failure, FocusTarget, History, Invocation, NoArgs,
        Origin, OriginKind, Repeat, Risk, TargetKind, Ui, Visibility,
    },
    vim::EditorCommand,
};

/// Grammar slots resolved by the keymap. Counts, literal arguments and
/// substitution confirmations still belong to Vim's native parser.
pub(super) fn awaits_suffix(position: &str) -> bool {
    matches!(
        position,
        "operator"
            | "inner"
            | "around"
            | "g"
            | "z"
            | "["
            | "]"
            | "Z"
            | "insert_control"
            | "completion"
    )
}

/// A digit unclaimed by the keymap can start a count in these grammar slots.
pub(super) fn starts_suffix_count(position: &str, key: &str) -> bool {
    match position {
        "operator" => nanobug::vim::OperatorCount::default().edit(key),
        "z" => matches!(key.as_bytes(), [b'0'..=b'9']),
        _ => false,
    }
}

pub(super) fn register_commands(registry: &mut HostRegistry) -> CommandResult<()> {
    information::register_commands(registry)?;
    catalog::register_commands(registry)?;
    signs::register_commands(registry)?;
    spelling::register_commands(registry)?;
    io::register_commands(registry)?;
    jumps::register_commands(registry)?;
    lines::register_commands(registry)?;
    scripts::register_commands(registry)?;
    shell::register_commands(registry)?;
    super::sleep::register_commands(registry)?;
    registry.register_named::<NoArgs, ()>(
        "text.paste",
        Definition::new("commands.paste", TargetKind::Focused)
            .permission("clipboard.read")
            .permission("edit.input")
            .history(History::Undoable("document".into()))
            .risk(Risk::Medium),
        |ws, inv, _| {
            if ws.keymap.vim_enabled
                && inv.target.focus == Some(FocusTarget::Editor)
                && ws.projects.active().editor.vim().accepts_text()
            {
                Ok(())
            } else {
                Err(Failure::unavailable("inactive_focus"))
            }
        },
        |ws, ui, request, _| {
            if let Some(text) = ui.cx.read_from_clipboard().and_then(|item| item.text()) {
                ws.projects.active_mut().editor.composition_mut().clear();
                return ws.dispatch_vim(request, |ws| {
                    ws.commit_editor_text(&text, false, ui.window, ui.cx);
                });
            }
            Execution::success(())
        },
    )?;
    for &command in EditorCommand::ALL {
        let mut definition = Definition::new(command.title, TargetKind::Focused)
            .history(History::Conditional("document".into()))
            .permission("edit.vim")
            .repeat(Repeat::Allowed)
            .risk(Risk::Medium);
        if command.id == "vim.macro.record" {
            definition.sources = vec![OriginKind::User];
            definition.repeat = Repeat::Never;
        }
        if matches!(command.id, "vim.spell.good" | "vim.spell.bad") {
            definition = definition
                .permission("vim.spell.write")
                .history(History::Irreversible);
        }
        if command.background_edit() {
            definition.visibility = Visibility::Public;
            definition.sources.push(OriginKind::Background);
        }
        registry.register_named::<NoArgs, ()>(
            command.id,
            definition,
            move |ws, invocation, _| available(ws, invocation, command),
            move |ws, ui, invocation, _| execute(ws, ui, invocation, command),
        )?;
    }
    Ok(())
}

fn available(ws: &Workspace, invocation: &Invocation, command: EditorCommand) -> CommandResult<()> {
    if !ws.keymap.vim_enabled
        || invocation.target.focus != Some(FocusTarget::Editor)
        || if background(invocation) {
            !command.background_edit() || ws.projects.active().editor.vim().is_read_only()
        } else {
            !ws.projects.active().editor.vim().accepts_command(command)
        }
    {
        return Err(Failure::unavailable("vim_unavailable"));
    }
    if command.id == "vim.prompt.submit"
        && ws.projects.active().editor.vim().mode == nanobug::vim::Mode::Command
    {
        let editor = &ws.projects.active().editor;
        if !ws.owns_macro_draft(invocation) {
            require_user_draft(invocation)?;
        } else if editor.vim().protected_ex_draft(editor.register()) {
            // A new binding or paste may turn a recorded ordinary prompt into
            // a request carrying guarded text. Only a user may submit that.
            return Err(Failure::unavailable("macro_key_unavailable"));
        }
    }
    Ok(())
}

/// An Ex draft is user-authored code. Its host actions have their own target
/// and permission checks, but cannot be delegated through a draft submission.
pub(super) fn require_user_draft(invocation: &Invocation) -> CommandResult<()> {
    if invocation
        .call
        .chain()
        .all(|origin| matches!(origin, Origin::User(_)))
    {
        Ok(())
    } else {
        Err(Failure::denied("source_denied"))
    }
}

fn active_document(ws: &Workspace, request: &Invocation) -> CommandResult<()> {
    (ws.keymap.vim_enabled && ws.current_file(&request.target))
        .then_some(())
        .ok_or_else(|| Failure::unavailable("inactive_target"))
}

fn background(invocation: &Invocation) -> bool {
    invocation
        .call
        .chain()
        .any(|source| matches!(source, Origin::Background))
}

fn execute(
    ws: &mut Workspace,
    ui: Ui<'_, '_, Workspace>,
    invocation: &Invocation,
    command: EditorCommand,
) -> Execution<()> {
    if background(invocation) {
        ws.run_vim(
            |vim, _| {
                vim.execute_background_edit(command);
                nanobug::vim::Action::None
            },
            ui.window,
            ui.cx,
        );
        return Execution::success(());
    }
    let macro_ex = command.id == "vim.prompt.submit"
        && ws.owns_macro_draft(invocation)
        && ws.projects.active().editor.vim().mode == nanobug::vim::Mode::Command;
    let result = ws.dispatch_vim(invocation, |ws| {
        ws.execute_focused_vim_command(command, ui.window, ui.cx);
    });
    if macro_ex
        && result.status() == nanobug::commands::Status::Success
        && ws.current_file(&invocation.target)
        && ws.projects.active().editor.vim().ex_failed()
    {
        return Execution::failure(Failure::failed("ex_failed"));
    }
    result
}
