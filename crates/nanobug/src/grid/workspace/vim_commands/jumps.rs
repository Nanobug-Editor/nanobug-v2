//! Cross-document Vim jumps resolve their targets at the owning project.
use super::{HostRegistry, Workspace};
use nanobug::commands::{
    CommandResult, Definition, Execution, Failure, FocusTarget, Invocation, Parameter, Risk,
    TargetKind, Type, declare_commands,
};
use serde::Deserialize;

#[derive(Deserialize)]
struct Mark {
    name: char,
    linewise: bool,
}

#[derive(Deserialize)]
struct Jump {
    forward: bool,
    count: usize,
}

fn definition(title: &'static str) -> Definition {
    Definition::new(title, TargetKind::Focused)
        .permission("edit.vim")
        .permission("file.open")
        .navigates()
        .risk(Risk::Medium)
}

fn available(ws: &Workspace, request: &Invocation) -> CommandResult<()> {
    (ws.keymap.vim_enabled
        && request.target.focus == Some(FocusTarget::Editor)
        && ws.current_file(&request.target))
    .then_some(())
    .ok_or_else(|| Failure::unavailable("inactive_focus"))
}

declare_commands! {
    pub(super) fn register_commands(registry: &mut HostRegistry) {
        const FILE_MARK: Command<Mark, ()> = "vim.jump.file_mark" {
            definition: definition("vim_hint.file_mark")
                .parameter(Parameter::new("name", Type::choices(('A'..='Z').chain('0'..='9').map(|c| c.to_string()))))
                .parameter(Parameter::new("linewise", Type::Bool).default_value(false)),
            available: |ws, request, args| {
                available(ws, request)?;
                ws.projects.active().editor.register().file_mark(args.name)
                    .map(drop).ok_or_else(|| Failure::unavailable("mark_unset"))
            },
            handler: |ws, _, _, args| {
                let Some(mark) = ws.projects.active().editor.register().file_mark(args.name) else {
                    return Execution::failure(Failure::unavailable("mark_unset"));
                };
                if mark.path.as_deref().is_some_and(|path| !ws.allow_file_open(path)) {
                    return Execution::failure(Failure::denied("file_open_denied"));
                }
                let now = ws.scroll_epoch.elapsed().as_secs_f64();
                match ws.projects.active_mut().jump_file_mark(
                    args.name,
                    (mark.opening, mark.path.as_deref()),
                    mark.location,
                    args.linewise,
                    now,
                ) {
                    Ok(()) => {
                        ws.finish_file_jump();
                        Execution::success(())
                    }
                    Err(error) => {
                        ws.set_status(format!("{error:#}"));
                        Execution::failure(Failure::failed("jump_failed"))
                    }
                }
            },
        }
        const HISTORY: Command<Jump, ()> = "vim.jump.history" {
            definition: definition("vim_hint.jump_history")
                .parameter(Parameter::new("forward", Type::Bool).default_value(false))
                .parameter(Parameter::new("count", Type::Unsigned).default_value(1)),
            available: |ws, request, args| {
                available(ws, request)?;
                (args.count > 0).then_some(()).ok_or_else(|| Failure::failed("invalid_count"))
            },
            handler: |ws, _, _, args| {
                let now = ws.scroll_epoch.elapsed().as_secs_f64();
                if !ws.projects.active_mut().visit_editor_jump(args.forward, args.count, now) {
                    return Execution::failure(Failure::unavailable("jump_unavailable"));
                }
                ws.finish_file_jump();
                Execution::success(())
            },
        }
    }
}
