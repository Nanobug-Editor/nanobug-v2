//! Final text has an owner and a permission, but is never a sequence of physical keys.
use super::Workspace;
use crate::grid::workspace::{command_bus::HostRegistry, vim_commands::require_user_draft};
use gpui::{Context, Window};
use nanobug::{
    animation::scroll::ScrollInput,
    commands::{
        Call, CommandResult, Definition, Execution, Failure, FocusTarget, History, OriginKind,
        Parameter, Risk, Source, TargetKind, Type,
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

#[derive(Deserialize)]
struct FieldText {
    text: String,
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
    registry.register_named::<FieldText, ()>(
        "text.commit_field",
        Definition::new("commands.field_commit", TargetKind::Global)
            .sources([OriginKind::User])
            .permission("edit.input")
            .risk(Risk::Medium)
            .parameter(Parameter::new("text", Type::String)),
        |ws, request, _| {
            require_user_draft(request)?;
            (ws.accepts_native_text() && ws.ordinary_text_field())
                .then_some(())
                .ok_or_else(|| Failure::unavailable("inactive_focus"))
        },
        |ws, ui, _, args| {
            ws.commit_field_text(&args.text, ui.window, ui.cx);
            Execution::success(())
        },
    )?;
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
        "picker.commit",
        definition("commands.picker_commit", TargetKind::FileSelection).sources([OriginKind::User]),
        |ws, request, _| {
            require_user_draft(request)?;
            (ws.shortcut_modal() == Some("picker")
                && ws.accepts_native_text()
                && !ws.picker_operation_pending()
                && ws.file_picker.as_ref().is_some_and(|s| {
                    s.owns(request)
                        && (s.state.prompt.is_some()
                            || s.focused_editor().is_some_and(|e| e.vim().accepts_text()))
                }))
            .then_some(())
            .ok_or_else(|| Failure::unavailable("inactive_focus"))
        },
        |ws, ui, request, args| {
            ws.dispatch_vim(request, |ws| {
                ws.file_picker_commit(&args.text, !args.paste, ui.window, ui.cx);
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
    /// The protected prompt, credential editor, terminal and guest surfaces
    /// each have their own input contract. Never send those bytes to a binding.
    pub(super) fn ordinary_text_field(&self) -> bool {
        if self.command_prompt.is_some() || self.plugins.protects_input() {
            return false;
        }
        matches!(
            self.shortcut_modal(),
            Some(
                "palette"
                    | "keymap"
                    | "explorer_dialog"
                    | "explorer_filter"
                    | "hover"
                    | "settings"
                    | "help"
                    | "recent"
                    | "plugins"
            )
        )
    }

    fn commit_field_text(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(palette) = &mut self.palette {
            palette.insert(text);
            self.repaint_palette(ScrollInput::Reveal, window, cx);
        } else if let Some(dialog) = &mut self.manager_dialog {
            dialog.insert(text);
            if dialog.filter().is_some() {
                self.repaint_tree_filter(ScrollInput::Advance, window, cx);
            } else {
                self.sync(window, cx);
            }
        } else if let Some(nav) = self.hover_navigation_mut() {
            nav.insert(text);
            self.refresh_hover_cursor(window, cx);
            cx.notify();
        } else if let Some(settings) = &mut self.settings {
            settings.insert_text(text);
            self.repaint_settings(window, cx);
        } else if self.plugins.manager_accepts_text() {
            self.plugin_commit(text, window, cx);
        } else if let Some(list) = &mut self.help.list {
            list.commit_filter(text, self.scroll_epoch.elapsed().as_secs_f64());
            self.repaint_help(ScrollInput::Advance, window, cx);
        } else if let Some(page) = self.projects.start_mut()
            && let Some(picker) = &mut page.picker
        {
            picker.commit_filter(text);
            page.status.clear();
            self.sync(window, cx);
        }
    }

    pub(super) fn route_field_text(
        &mut self,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.run_user_command(
            "text.commit_field",
            json!({"text":text}),
            Call::user(Source::Keyboard),
            window,
            cx,
        );
    }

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
