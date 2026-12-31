//! Final text has an owner and a permission, but is never a sequence of physical keys.
use super::Workspace;
use crate::grid::workspace::{command_bus::HostRegistry, vim_commands::require_user_draft};
use gpui::{Context, Window};
use nanobug::{
    commands::{
        Call, CommandResult, Definition, Failure, FocusTarget, History, OriginKind, Parameter,
        Risk, Source, TargetKind, Type,
    },
    vim::Mode,
};
use serde::Deserialize;
use serde_json::json;

#[derive(Deserialize)]
struct Commit {
    text: String,
    paste: bool,
}

fn definition(title: &'static str, target: TargetKind) -> Definition {
    Definition::new(title, target)
        .permission("edit.input")
        .risk(Risk::Medium)
        .parameter(Parameter::new("text", Type::String))
        .parameter(Parameter::new("paste", Type::Bool).default_value(false))
}

pub(in crate::grid::workspace) fn register_commands(
    registry: &mut HostRegistry,
) -> CommandResult<()> {
    registry.register_named::<Commit, ()>(
        "text.commit",
        definition("commands.text_commit", TargetKind::Focused)
            .history(History::Conditional("document".into())),
        |ws, request, _| {
            if request.target.focus != Some(FocusTarget::Editor)
                || !ws.current_file(&request.target)
                || !ws.projects.active().editor.vim().accepts_text()
            {
                return Err(Failure::unavailable("inactive_focus"));
            }
            if ws.projects.active().editor.vim().mode == Mode::Command
                && !ws.owns_macro_draft(request)
            {
                require_user_draft(request)?;
            }
            Ok(())
        },
        |ws, ui, request, args| {
            ws.dispatch_vim(request, |ws| {
                ws.commit_editor_text(&args.text, !args.paste, ui.window, ui.cx);
            })
        },
    )?;
    registry.register_named::<Commit, ()>(
        "command_history.commit",
        definition("commands.history_commit", TargetKind::Project).sources([OriginKind::User]),
        |ws, request, _| {
            if ws.keymap.vim_enabled
                && ws
                    .projects
                    .active_project()
                    .is_some_and(|p| Some(p.plugin_scope) == request.target.project)
                && ws
                    .command_window
                    .as_ref()
                    .is_some_and(|h| h.editor.vim().accepts_text())
                && ws.shortcut_modal() == Some("command_history")
            {
                Ok(())
            } else {
                Err(Failure::unavailable("history_inactive"))
            }
        },
        |ws, ui, request, args| {
            ws.dispatch_vim(request, |ws| {
                ws.commit_command_window_text(&args.text, !args.paste, ui.window, ui.cx);
            })
        },
    )
}

impl Workspace {
    pub(super) fn route_editor_text(
        &mut self,
        id: &'static str,
        text: &str,
        typed: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let call = self
            .playback_call(id)
            .or_else(|| self.vim_request().map(|request| request.call.clone()))
            .unwrap_or_else(|| Call::user(Source::Keyboard));
        self.run_user_command(id, json!({"text":text, "paste":!typed}), call, window, cx);
    }
}
