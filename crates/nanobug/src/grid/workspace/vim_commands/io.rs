//! Native Vim output and persistent archives. Only the Ex parser supplies
//! escaped names. UI, palette and other clients supply literal paths.
use super::{HostRegistry, Workspace, active_document as available};
use gpui::{Context, Window};
use nanobug::{
    commands::{
        CommandResult, Definition, Execution, Failure, History, NoArgs, OriginKind, Parameter,
        Risk, TargetKind, Type, declare_commands,
    },
    i18n,
    vim::{RedirectMode, SpellingChange},
};
use serde::Deserialize;

#[derive(Default, Deserialize)]
struct Archive {
    path: Option<String>,
    #[serde(default)]
    force: bool,
}

#[derive(Deserialize)]
struct File {
    path: String,
    mode: String,
}

#[derive(Deserialize)]
struct Append {
    append: bool,
}

#[derive(Deserialize)]
struct Destination {
    target: String,
}

fn definition(title: &'static str, permission: &'static str) -> Definition {
    Definition::new(title, TargetKind::Document)
        .permission(permission)
        .risk(Risk::Medium)
        .history(History::Irreversible)
}

pub(super) fn register_commands(registry: &mut HostRegistry) -> CommandResult<()> {
    register_output(registry)?;
    for (id, title, info, write) in [
        ("vim.undo_file.read", "commands.vim_undo_read", false, false),
        (
            "vim.undo_file.write",
            "commands.vim_undo_write",
            false,
            true,
        ),
        ("vim.info.read", "commands.vim_info_read", true, false),
        ("vim.info.write", "commands.vim_info_write", true, true),
    ] {
        let path = Parameter::new("path", Type::String);
        let mut def = definition(title, id).parameter(if info { path.optional() } else { path });
        if info || write {
            def = def.parameter(
                Parameter::new("force", Type::Bool)
                    .default_value(false)
                    .risk_when(true, Risk::High),
            );
        }
        registry.register_named::<Archive, ()>(
            id,
            def,
            |ws, request, _| available(ws, request),
            move |ws, _, request, args| {
                let path = match args
                    .path
                    .map(|s| ws.command_operand(request, &s))
                    .transpose()
                {
                    Ok(path) => path,
                    Err(error) => return Execution::failure(error),
                };
                let success = if info {
                    ws.transfer_vim_info(write, args.force, path)
                } else {
                    let Some(path) = path else {
                        return Execution::failure(Failure::failed("invalid_path"));
                    };
                    let result = ws
                        .projects
                        .active_mut()
                        .editor
                        .ex_undo_file(&path, write, args.force);
                    ws.report_ex_result(result)
                };
                if success {
                    Execution::success(())
                } else {
                    Execution::failure(Failure::failed("archive_failed"))
                }
            },
        )?;
    }
    Ok(())
}

declare_commands! {
    fn register_output(registry: &mut HostRegistry) {
        const SPELL: Command<SpellingChange, ()> = "vim.spell.update" {
            definition: definition("commands.vim_spell_update","vim.spell.write")
                .parameter(Parameter::new("word",Type::String))
                .parameter(Parameter::new("list",Type::Unsigned).default_value(1))
                .parameter(Parameter::new("operation",Type::choices(["good","bad","rare","remove"]))),
            available: |ws,request,args| {
                available(ws,request)?;
                if !args.valid() {return Err(Failure::failed("invalid_word"));}
                Ok(())
            },
            handler: |ws,_,_,args| {
                let mut success=false;
                ws.projects.active_mut().editor.edit(|vim,_|{
                    success=vim.store_spelling(args);
                    nanobug::vim::Action::None
                });
                if success { Execution::success(()) } else { Execution::failure(Failure::failed("spelling_write_failed")) }
            },
        }
        const FILE: Command<File, ()> = "vim.redirect.file" {
            definition: definition("commands.vim_redirect_file","vim.redirect.file")
                .parameter(Parameter::new("path",Type::String))
                .parameter(Parameter::new("mode",Type::choices(["create","replace","append"]))
                    .default_value("create").risk_when("replace",Risk::High)),
            available: |ws, request, args| {
                available(ws, request)?;
                if args.path.is_empty() || args.path.contains('\0') {
                    return Err(Failure::failed("invalid_path"));
                }
                Ok(())
            },
            handler: |ws, _, request, args| {
                let mode = match args.mode.as_str() {
                    "append" => RedirectMode::Append,
                    "replace" => RedirectMode::Replace,
                    _ => RedirectMode::Create,
                };
                if ws.ex_redirect_file(&args.path, mode, request.is_command_line()) {
                    Execution::success(())
                } else {
                    Execution::failure(Failure::failed("redirect_failed"))
                }
            },
        }
        const CLIPBOARD: Command<Append, ()> = "vim.redirect.clipboard" {
            definition: definition("commands.vim_redirect_clipboard","clipboard.write")
                .parameter(Parameter::new("append",Type::Bool).default_value(false)),
            available: |ws, request, args| {
                available(ws,request)?;
                if args.append && !request.call.permits("clipboard.read") {
                    return Err(Failure::denied("permission_denied"));
                }
                Ok(())
            },
            handler: |ws, ui, _, args| {
                let existing = if args.append {
                    ui.cx.read_from_clipboard().and_then(|item| item.text()).unwrap_or_default()
                } else { String::new() };
                ws.input_mappings.begin_redirect_clipboard(existing);
                Execution::success(())
            },
        }
        const RUN: Command<NoArgs, ()> = "vim.execute_clipboard" {
            definition: Definition::new("commands.vim_execute_clipboard", TargetKind::Focused)
                .permission("clipboard.read")
                .permission("edit.vim")
                .permission("vim.source")
                .sources([OriginKind::User, OriginKind::Macro])
                .history(History::Conditional("document".into()))
                // No argument identifies the volatile script. Consent cannot
                // be reused for whatever replaces it on the clipboard.
                .risk(Risk::High)
                .confirm_each_time(),
            available: |ws, request, _| {
                available(ws,request)?;
                if request.call.user_macro() { Ok(()) } else { super::require_user_draft(request) }
            },
            handler: |ws, ui, request, _| {
                let Some(text) = ui.cx.read_from_clipboard().and_then(|item| item.text()) else {
                    ws.set_status(i18n::text("ex.register_empty").into());
                    return Execution::failure(Failure::failed("register_empty"));
                };
                ws.dispatch_vim(request, |ws| ws.execute_ex_input(&text, "@+", 1, false, ui.window, ui.cx))
            },
        }
        const OPEN: Command<Destination, ()> = "system.open_external" {
            definition: definition("commands.system_open_external","system.open_external")
                .parameter(Parameter::new("target", Type::String)).risk(Risk::High),
            available: |ws, request, args| {
                available(ws, request)?;
                if args.target.is_empty() || args.target.contains('\0') {
                    return Err(Failure::failed("invalid_path"));
                }
                Ok(())
            },
            handler: |ws, _, request, args| {
                let target = args.target;
                let result = if url::Url::parse(&target)
                    .is_ok_and(|url| matches!(url.scheme(), "https" | "http" | "mailto"))
                {
                    open::that_detached(&target)
                } else {
                    let path = if request.is_command_line() {
                        ws.vim_file_path(&target)
                    } else {
                        ws.ex_current_dir().join(&target)
                    };
                    if !path.is_file() && !path.is_dir() {
                        ws.set_status(i18n::format("vim_g.missing_file", &[("path", &target)]));
                        return Execution::failure(Failure::failed("missing_file"));
                    }
                    open::that_detached(path)
                };
                match result {
                    Ok(()) => Execution::success(()),
                    Err(error) => {
                        ws.set_status(error.to_string());
                        Execution::failure(Failure::failed("open_failed"))
                    }
                }
            },
        }
    }
}

impl Workspace {
    pub(in crate::grid::workspace) fn commit_spelling(
        &mut self,
        change: SpellingChange,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let result = self.invoke_command(SPELL, change, self.vim_call(), window, cx);
        let success = result.status() == nanobug::commands::Status::Success;
        self.follow_ex_command(result, window, cx);
        success
    }
}
