//! File and working-directory commands. Ex supplies its parsed operands, while public
//! requests carry literal paths and one-based positions, never an injected Ex statement.
use super::{HostRegistry, Workspace};
use gpui::{Context, Window};
use nanobug::{
    commands::{
        CommandResult, Definition, Execution, Failure, History, Invocation, Origin, OriginKind,
        Parameter, Risk, TargetKind, Type, Ui, Visibility,
    },
    vim::{FileCommand, FileDestination, FileOperation},
};
use serde_json::{Value, json};
use std::path::PathBuf;

const OPEN: &str = "file.open";
const FIND: &str = "file.find";
const READ: &str = "file.read";
const NAME: &str = "file.rename_buffer";
const CHECK: &str = "file.check";
const SET_DIRECTORY: &str = "workspace.set_directory";
const GET_DIRECTORY: &str = "workspace.get_directory";

#[derive(Default, serde::Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Request {
    path: String,
    mode: String,
    line: Option<usize>,
    column: Option<usize>,
    after: Option<usize>,
    count: Option<usize>,
    scope: String,
    selector: String,
    force: bool,
}

pub(super) fn register_commands(registry: &mut HostRegistry) -> CommandResult<()> {
    for (id, title) in [
        (OPEN, "commands.file_open"),
        (FIND, "commands.file_find"),
        (READ, "commands.file_read"),
        (NAME, "commands.file_name"),
        (CHECK, "commands.file_check"),
        (SET_DIRECTORY, "commands.directory_set"),
        (GET_DIRECTORY, "commands.directory_get"),
    ] {
        let mut definition = Definition::new(title, TargetKind::Document)
            .permission(id)
            .risk(Risk::Low);
        if !matches!(id, CHECK | GET_DIRECTORY) {
            let path = Parameter::new("path", Type::String);
            definition = definition.parameter(if matches!(id, READ | FIND) {
                path
            } else {
                path.default_value("")
            });
        }
        if matches!(id, OPEN | FIND) {
            definition = definition.navigates().parameter(
                Parameter::new("force", Type::Bool)
                    .default_value(false)
                    .risk_when(true, Risk::High),
            );
        }
        let number = |name| Parameter::new(name, Type::Unsigned).optional();
        definition = match id {
            OPEN => definition
                .visibility(Visibility::Workspace)
                .sources([
                    OriginKind::User,
                    OriginKind::Macro,
                    OriginKind::Composite,
                    OriginKind::Background,
                ])
                .parameter(
                    Parameter::new(
                        "mode",
                        Type::choices([
                            "edit",
                            "view",
                            "split_view",
                            "drop",
                            "jump",
                            "workspace",
                            "name",
                        ]),
                    )
                    .default_value("edit"),
                )
                .parameter(number("line"))
                .parameter(number("column"))
                .parameter(number("count"))
                .risk(Risk::Medium),
            FIND => definition
                .parameter(
                    Parameter::new("mode", Type::choices(["edit", "split", "tab"]))
                        .default_value("edit"),
                )
                .parameter(number("count")),
            READ => definition
                .parameter(number("after"))
                .history(History::Undoable("document".into())),
            NAME => definition.parameter(number("count")).risk(Risk::Medium),
            CHECK => definition
                .parameter(Parameter::new("selector", Type::String).default_value(""))
                .history(History::Conditional("document".into())),
            // :tcd! / :lcd! clear a local working directory. They never discard text.
            SET_DIRECTORY => definition
                .parameter(
                    Parameter::new("scope", Type::choices(["global", "tab", "window"]))
                        .default_value("global"),
                )
                .parameter(Parameter::new("force", Type::Bool).default_value(false)),
            GET_DIRECTORY => definition.returns(Type::String),
            _ => unreachable!(),
        };
        registry.register_named::<Request, Value>(id, definition, available, navigate)?;
    }
    Ok(())
}

fn available(ws: &Workspace, invocation: &Invocation, args: &Request) -> CommandResult<()> {
    if matches!(invocation.call.origin(), Origin::Background)
        && (invocation.id != OPEN
            || args.mode != "workspace"
            || args.force
            || args.line.is_some()
            || args.column.is_some()
            || args.count.is_some()
            || !ws.authorized_plugin_open(&invocation.call, &args.path))
    {
        return Err(Failure::denied("navigation_denied"));
    }
    if !ws.current_file(&invocation.target) || ws.modal_open() {
        return Err(Failure::unavailable("inactive_target"));
    }
    if invocation.id == CHECK && (ws.native_overlay_focused() || ws.plugins.owns_input()) {
        return Err(Failure::unavailable("inactive_focus"));
    }
    if invocation.id == READ {
        let vim = ws.projects.active().editor.vim();
        if vim.is_read_only() || vim.doc.is_file_surface() {
            return Err(Failure::unavailable("read_only_preview"));
        }
    }
    if args.line == Some(0)
        || args.column == Some(0)
        || args.column.is_some() && args.line.is_none()
    {
        return Err(Failure::failed("invalid_position"));
    }
    if args.path.is_empty() && matches!(args.mode.as_str(), "jump" | "workspace" | "name") {
        return Err(Failure::failed("invalid_path"));
    }
    Ok(())
}

pub(super) fn literal(path: String) -> String {
    let mut text = String::with_capacity(path.len());
    for ch in path.chars() {
        if ch.is_whitespace() {
            text.push('\\');
        }
        text.push(ch);
    }
    text
}

fn navigate(
    ws: &mut Workspace,
    ui: Ui<'_, '_, Workspace>,
    invocation: &Invocation,
    args: Request,
) -> Execution {
    use FileOperation::*;
    if matches!(invocation.call.origin(), Origin::Background)
        && !ws.valid_plugin_open_path(&args.path)
    {
        return Execution::failure(Failure::denied("navigation_denied"));
    }
    let ex = invocation.is_command_line();
    let id = invocation.id.as_str();
    let (window, cx) = (ui.window, ui.cx);
    ws.set_status(String::new());
    let operation = match id {
        GET_DIRECTORY => {
            let path = ws.ex_current_dir().to_string_lossy().into_owned();
            if ex {
                ws.perform_file_operation(
                    FileCommand {
                        operation: WorkingDirectory,
                        count: None,
                        force: false,
                        arguments: String::new(),
                    },
                    &invocation.call,
                    window,
                    cx,
                );
            }
            return Execution::ready(Ok(Value::String(path)));
        }
        SET_DIRECTORY => match args.scope.as_str() {
            "tab" => TabDirectory,
            "window" => WindowDirectory,
            _ => GlobalDirectory,
        },
        OPEN => match args.mode.as_str() {
            "workspace" => {
                ws.open_file_from_workspace(PathBuf::from(args.path), window, cx);
                return result(ws);
            }
            "name" => {
                let path = if ex {
                    ws.file_operand(&args.path)
                        .unwrap_or_else(|| ws.ex_current_dir().join(args.path.replace("\\ ", " ")))
                } else {
                    ws.ex_current_dir().join(args.path)
                };
                if path.is_dir() {
                    ws.open_project(&path, window, cx);
                } else if let Err(error) = ws.jump_to_file(&path, false, |doc| Some(doc.cursor)) {
                    ws.set_status(format!("{error:#}"));
                }
                return result(ws);
            }
            "jump" => {
                let path = if ex {
                    ws.vim_file_path(&args.path)
                } else {
                    ws.ex_current_dir().join(args.path)
                };
                if let Err(error) = ws.jump_to_file(&path, true, |doc| {
                    Some(args.line.map_or(doc.cursor, |line| {
                        let range = doc.line_range((line - 1).min(doc.starts.len() - 1));
                        range.start + (args.column.unwrap_or(1) - 1).min(range.len())
                    }))
                }) {
                    ws.set_status(format!("{error:#}"));
                }
                return result(ws);
            }
            "drop" => Drop,
            "view" => View { split: false },
            "split_view" => View { split: true },
            _ => Edit,
        },
        FIND => Find(match args.mode.as_str() {
            "split" => FileDestination::Split,
            "tab" => FileDestination::Tabpage,
            _ => FileDestination::Current,
        }),
        NAME => Name,
        CHECK => return ws.ex_checktime(invocation, &args.selector, window, cx),
        READ => {
            let after = args.after.unwrap_or_else(|| {
                let doc = &ws.projects.active().editor.vim().doc;
                doc.location(doc.cursor).0 + 1
            });
            let path = if ex { args.path } else { literal(args.path) };
            ws.read_ex_file(after, &path, window, cx);
            return result(ws);
        }
        _ => unreachable!(),
    };
    let arguments = if ex {
        args.path
    } else {
        // A leading '+' names a file for programmatic callers, not an Ex post-load command.
        let path = if args.path.starts_with('+') {
            format!("./{}", args.path)
        } else {
            args.path
        };
        literal(path)
    };
    ws.perform_file_operation(
        FileCommand {
            operation,
            count: args.count,
            force: args.force,
            arguments,
        },
        &invocation.call,
        window,
        cx,
    );
    if id == OPEN
        && let Some(line) = args.line
        && ws
            .projects
            .active_project()
            .is_some_and(|p| p.status.is_empty())
    {
        ws.run_vim(
            |vim, _| {
                let range = vim.doc.line_range((line - 1).min(vim.doc.starts.len() - 1));
                vim.set_cursor(range.start + (args.column.unwrap_or(1) - 1).min(range.len()));
                nanobug::vim::Action::None
            },
            window,
            cx,
        );
    }
    result(ws)
}

pub(super) fn result(ws: &Workspace) -> Execution {
    if ws
        .projects
        .active_project()
        .is_some_and(|p| !p.status.is_empty())
    {
        Execution::failure(Failure::failed("file_operation_failed"))
    } else {
        Execution::ready(Ok(Value::Null))
    }
}

impl Workspace {
    /// Establish a document for native workspace tests without changing production authority.
    #[cfg(all(test, windows))]
    pub(in crate::grid::workspace) fn open(
        &mut self,
        path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use nanobug::commands::{Call, Source};
        // Startup before a project exists has no document owner to resolve.
        let Some(path_str) = path
            .to_str()
            .filter(|_| self.projects.active_project().is_some() && !self.modal_open())
        else {
            self.open_file_from_workspace(path, window, cx);
            return;
        };
        self.execute_command(
            OPEN,
            json!({"path":path_str,"mode":"workspace"}),
            Call::user(Source::Menu),
            window,
            cx,
        );
    }

    pub(in crate::grid::workspace) fn file_ex_command(
        &mut self,
        command: FileCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use FileOperation::*;
        let FileCommand {
            operation,
            count,
            force,
            arguments,
        } = command;
        let (id, mut args) = match operation {
            Edit | Drop | View { .. } => (
                OPEN,
                json!({"path":arguments,"force":force,"mode": match operation {
                    Drop=>"drop",View{split:true}=>"split_view",View{split:false}=>"view",_=>"edit",
                }}),
            ),
            Find(destination) => (
                FIND,
                json!({"path":arguments,"force":force,"mode":match destination {
                    FileDestination::Current=>"edit",FileDestination::Split=>"split",FileDestination::Tabpage=>"tab",
                }}),
            ),
            Name => (NAME, json!({"path":arguments})),
            CheckTime => (
                CHECK,
                json!({"selector": if arguments.is_empty(){count.map(|n|n.to_string()).unwrap_or_default()}else{arguments}}),
            ),
            WorkingDirectory => (GET_DIRECTORY, json!({})),
            GlobalDirectory | TabDirectory | WindowDirectory => (
                SET_DIRECTORY,
                json!({"path":arguments,"force":force,
                "scope":match operation {TabDirectory=>"tab",WindowDirectory=>"window",_=>"global"}}),
            ),
            Buffer { .. } | Argument { .. } => {
                self.split_destination(
                    FileCommand {
                        operation,
                        count,
                        force,
                        arguments,
                    },
                    window,
                    cx,
                );
                return;
            }
        };
        if let Some(n) = count
            && matches!(id, OPEN | FIND | NAME)
        {
            args["count"] = json!(n);
        }
        self.vim_destination(id, args, window, cx);
    }

    pub(in crate::grid::workspace) fn jump_file_operand(
        &mut self,
        name: String,
        position: Option<(usize, usize)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut args = json!({"path":name,"mode":"jump"});
        if let Some((row, column)) = position {
            args["line"] = json!(row.saturating_add(1));
            args["column"] = json!(column.saturating_add(1));
        }
        self.vim_destination(OPEN, args, window, cx);
    }
}
