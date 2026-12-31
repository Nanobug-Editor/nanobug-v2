//! User-authored scripts retain their caller across all host operations.
use super::{HostRegistry, Workspace};
use gpui::{Context, Window};
use nanobug::{
    commands::{
        CommandResult, Definition, Execution, Failure, History, Invocation, NoArgs, OriginKind,
        Parameter, Risk, TargetKind, Type, declare_commands,
    },
    i18n,
};
use serde::{Deserialize, Serialize};
use std::{ops::Range, path::PathBuf};

#[derive(Serialize, Deserialize)]
struct Source {
    #[serde(skip_serializing_if = "Option::is_none")]
    path: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    first: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    last: Option<usize>,
}

#[derive(Deserialize)]
struct Runtime {
    patterns: String,
    all: bool,
}

fn source_definition(title: &'static str, permission: &'static str) -> Definition {
    Definition::new(title, TargetKind::Focused)
        .permission(permission)
        .permission("edit.vim")
        .sources([OriginKind::User, OriginKind::Macro])
        .history(History::Conditional("document".into()))
        .risk(Risk::Medium)
}

fn active(ws: &Workspace, request: &Invocation) -> CommandResult<()> {
    if !request.call.user_macro() {
        super::require_user_draft(request)?;
    }
    super::active_document(ws, request)
}

declare_commands! {
    pub(super) fn register_commands(registry: &mut HostRegistry) {
        const SOURCE: Command<Source, ()> = "vim.source" {
            definition: source_definition("commands.vim_source", "vim.source")
                .parameter(Parameter::new("path", Type::String).optional())
                .parameter(Parameter::new("first", Type::Unsigned).optional())
                .parameter(Parameter::new("last", Type::Unsigned).optional()),
            available: |ws, request, args| {
                active(ws, request)?;
                match (&args.path, args.first, args.last) {
                    (Some(path), None, None) if !path.is_empty() => Ok(()),
                    (None, None, None) => Ok(()),
                    (None, Some(first), Some(last)) if first > 0 && first <= last
                        && last <= ws.projects.active().editor.vim().doc.starts.len() => Ok(()),
                    _ => Err(Failure::failed("invalid_range")),
                }
            },
            handler: |ws, ui, request, args| {
                let path = match args.path {
                    Some(path) => match ws.command_operand(request, &path) {
                        Ok(path) => Some(path),
                        Err(error) => return Execution::failure(error),
                    },
                    None => None,
                };
                let lines = args.first.zip(args.last).map(|(first, last)| first - 1..last);
                ws.dispatch_vim(request, |ws| ws.source_ex(path, lines, ui.window, ui.cx))
            },
        }
        const RUNTIME: Command<Runtime, ()> = "vim.runtime" {
            definition: source_definition("commands.vim_runtime", "vim.runtime")
                .permission("vim.source")
                .parameter(Parameter::new("patterns", Type::String))
                .parameter(Parameter::new("all", Type::Bool).default_value(false)),
            available: |ws, request, _| active(ws, request),
            handler: |ws, ui, request, args| ws.dispatch_vim(request, |ws| {
                ws.source_ex_runtime(&args.patterns, args.all, ui.window, ui.cx);
            }),
        }
        const SAVE_CONFIG: Command<NoArgs, ()> = "vim.config.save" {
            definition: Definition::new("commands.vim_config_save", TargetKind::Document)
                .permission("vim.config.save")
                .history(History::Irreversible)
                .risk(Risk::Medium),
            available: |ws, request, _| active(ws, request),
            handler: |ws, _, _, _| {
                if !ws.save_vim_config() {
                    return Execution::failure(Failure::failed("config_write_failed"));
                }
                if ws.ex_source_depth > 0 {
                    ws.set_status(String::new());
                }
                Execution::success(())
            },
        }
    }
}

impl Workspace {
    pub(in crate::grid::workspace) fn source_vim_script(
        &mut self,
        path: Option<String>,
        lines: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let first = lines.as_ref().map(|range| range.start + 1);
        let last = lines.map(|range| range.end);
        self.invoke_vim_line(SOURCE, Source { path, first, last }, window, cx);
    }

    /// A numbered view resolves to a concrete path, even when it contains Ex metacharacters.
    pub(in crate::grid::workspace) fn source_view(
        &mut self,
        request: &Invocation,
        path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Execution<()> {
        let Ok(path) = path.into_os_string().into_string() else {
            return Execution::failure(Failure::failed("invalid_path"));
        };
        self.invoke_command(
            SOURCE,
            Source {
                path: Some(path),
                first: None,
                last: None,
            },
            request.call.sequence_step(TargetKind::Focused),
            window,
            cx,
        )
    }

    pub(in crate::grid::workspace) fn command_operand(
        &mut self,
        request: &Invocation,
        name: &str,
    ) -> CommandResult<PathBuf> {
        if request.is_command_line() {
            self.file_operand(name).ok_or_else(|| {
                self.set_status(i18n::format(
                    "editor.invalid_ex_argument",
                    &[("argument", &name)],
                ));
                Failure::failed("invalid_path")
            })
        } else if name.is_empty() || name.contains('\0') {
            Err(Failure::failed("invalid_path"))
        } else {
            Ok(self.ex_current_dir().join(name))
        }
    }
}
