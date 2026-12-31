//! A layout import is data. Its command never sources the portable Ex fallback.
use super::{ExportKind, SESSION_PREFIX, Workspace};
use crate::grid::workspace::command_bus::HostRegistry;
use gpui::{Context, Window};
use nanobug::{
    commands::{
        CommandResult, Definition, Execution, Failure, History, Invocation, OriginKind, Parameter,
        Risk, TargetKind, Type, Ui, declare_commands,
    },
    filesystem::display_path,
    i18n,
};
use serde::{Deserialize, Serialize};

#[derive(serde::Serialize, serde::Deserialize)]
pub(super) struct Save {
    pub path: String,
    pub force: bool,
}

#[derive(serde::Serialize, serde::Deserialize)]
struct Restore {
    path: String,
}

#[derive(Serialize, Deserialize)]
pub(super) struct View {
    #[serde(flatten)]
    pub save: Save,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub slot: Option<u8>,
}

#[derive(Serialize, Deserialize)]
pub(super) struct Load {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub slot: Option<u8>,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Format {
    Vimrc,
    Exrc,
}

#[derive(Serialize, Deserialize)]
pub(super) struct Config {
    #[serde(flatten)]
    pub save: Save,
    pub format: Format,
}

fn writer(title: &'static str, permission: &'static str) -> Definition {
    Definition::new(title, TargetKind::Document)
        .permission(permission)
        .parameter(Parameter::new("path", Type::String).default_value(""))
        .parameter(
            Parameter::new("force", Type::Bool)
                .default_value(false)
                .risk_when(true, Risk::High),
        )
        .history(History::Irreversible)
        .risk(Risk::Medium)
}

fn check_slot(slot: Option<u8>) -> CommandResult<()> {
    if slot.is_some_and(|value| !(1..=9).contains(&value)) {
        return Err(Failure::failed("invalid_parameter").field("slot"));
    }
    Ok(())
}

declare_commands! {
    pub(in crate::grid::workspace) fn register_commands(registry: &mut HostRegistry) {
        pub(super) const SAVE: Command<Save, ()> = "session.save" {
            definition: writer("commands.session_save", "session.save"),
            available: active,
            handler: |ws, _, request, args| save(ws, request, ExportKind::Session, args, None),
        }
        pub(super) const EXPORT_CONFIG: Command<Config, ()> = "vim.config.export" {
            definition: writer("commands.vim_config_export", "vim.config.export")
                .parameter(Parameter::new("format", Type::choices(["vimrc","exrc"]))),
            available: active,
            handler: |ws, _, request, args| {
                let kind = match args.format {
                    Format::Vimrc => ExportKind::Vimrc,
                    Format::Exrc => ExportKind::Exrc,
                };
                save(ws, request, kind, args.save, None)
            },
        }
        pub(super) const SAVE_VIEW: Command<View, ()> = "vim.view.save" {
            definition: writer("commands.vim_view_save", "vim.view.save")
                .parameter(Parameter::new("slot",Type::Unsigned).optional()),
            available: |ws, request, args| {
                active(ws,request,args)?;
                if args.slot.is_some() && !args.save.path.is_empty() {
                    return Err(Failure::failed("invalid_parameter").field("slot"));
                }
                check_slot(args.slot)
            },
            handler: |ws, _, request, args| save(ws, request, ExportKind::View, args.save, args.slot),
        }
        pub(super) const LOAD_VIEW: Command<Load, ()> = "vim.view.load" {
            definition: Definition::new("commands.vim_view_load",TargetKind::Focused)
                .permission("vim.view.load")
                .permission("vim.source")
                .permission("edit.vim")
                .sources([OriginKind::User, OriginKind::Macro])
                .parameter(Parameter::new("slot",Type::Unsigned).optional())
                .history(History::Conditional("document".into()))
                .risk(Risk::Medium),
            available: |ws, request, args| {
                active(ws,request,args)?;
                check_slot(args.slot)
            },
            handler: |ws, ui, request, args| {
                match ws.view_path(args.slot, false) {
                    Ok(path) => ws.source_view(request, path, ui.window, ui.cx),
                    Err(error) => {
                        ws.set_status(format!("{error:#}"));
                        Execution::failure(Failure::failed("view_load_failed"))
                    }
                }
            },
        }
        const RESTORE: Command<Restore, ()> = "session.restore" {
            definition: Definition::new("commands.session_restore", TargetKind::Document)
                .permission("session.restore")
                .parameter(Parameter::new("path", Type::String).default_value("Session.vim"))
                .history(History::Conditional("layout".into()))
                .risk(Risk::Medium),
            available: active,
            handler: restore,
        }
    }
}

fn active<T>(ws: &Workspace, invocation: &Invocation, _: &T) -> CommandResult<()> {
    if !ws.current_file(&invocation.target) || ws.modal_open() {
        return Err(Failure::unavailable("inactive_target"));
    }
    Ok(())
}

fn save(
    ws: &mut Workspace,
    invocation: &Invocation,
    kind: ExportKind,
    args: Save,
    slot: Option<u8>,
) -> Execution<()> {
    let path = if args.path.is_empty() {
        None
    } else {
        match ws.command_operand(invocation, &args.path) {
            Ok(path) => Some(path),
            Err(error) => return Execution::failure(error),
        }
    };
    match ws.save_ex_export(kind, path, slot, args.force) {
        Ok(()) => Execution::success(()),
        Err(error) => {
            ws.set_status(format!("{error:#}"));
            Execution::failure(Failure::failed("session_save_failed"))
        }
    }
}

fn snapshot(text: &str) -> Option<&str> {
    text.trim_start_matches('\u{feff}')
        .lines()
        .next()?
        .strip_prefix(SESSION_PREFIX)
}

fn restore(
    ws: &mut Workspace,
    ui: Ui<'_, '_, Workspace>,
    _: &Invocation,
    args: Restore,
) -> Execution<()> {
    let path = ws.ex_current_dir().join(&args.path);
    let loaded = std::fs::read(&path).and_then(|bytes| nanobug::vim::decode_ex_source(&bytes));
    let text = match loaded {
        Ok(text) => text,
        Err(error) => {
            ws.set_status(format!("{}: {error}", display_path(&path)));
            return Execution::failure(Failure::failed("session_read_failed"));
        }
    };
    let Some(layout) = snapshot(&text) else {
        ws.set_status(i18n::format(
            "editor.invalid_ex_argument",
            &[("argument", &args.path)],
        ));
        return Execution::failure(Failure::failed("invalid_session"));
    };
    ws.finish_editor_input(ui.window, ui.cx);
    match ws.projects.restore_ex_session(layout) {
        Ok(()) => {
            ws.reset_tab_view(ui.window, ui.cx);
            Execution::success(())
        }
        Err(error) => {
            ws.set_status(format!("{}: {error:#}", display_path(&path)));
            Execution::failure(Failure::failed("session_restore_failed"))
        }
    }
}

impl Workspace {
    /// Recognize the marker here. The command rechecks the destination itself and will
    /// reject a replacement script, even when the original source contained a layout.
    pub(in crate::grid::workspace) fn restore_exported_session(
        &mut self,
        text: &str,
        source: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if snapshot(text).is_none() {
            return false;
        }
        self.invoke_vim_line(
            RESTORE,
            Restore {
                path: source.to_owned(),
            },
            window,
            cx,
        );
        true
    }
}
