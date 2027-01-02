//! Session argument lists and loaded / retained buffers. The editor still owns the
//! list, cursor and drafts. Only the Vim adapter may supply raw Ex operands.
use super::{HostRegistry, SAVE, Workspace, navigation};
use crate::grid::workspace::{ex_files::edit_arguments, layout::Focus};
use gpui::{Context, Window};
use nanobug::{
    commands::{
        CommandResult, Definition, Execution, Failure, History, Invocation, Parameter, Risk,
        TargetKind, Type, Ui,
    },
    vim::{
        ArgumentCommand, BufferCommand, BufferSet, FileArgument, FileBuffer, FileCommand,
        FileOperation,
    },
};
use serde_json::{Value, json};

const SET: &str = "arguments.set";
const STEP: &str = "arguments.navigate";
const ALL: &str = "arguments.open_all";
const BUFFER: &str = "buffer.navigate";
const NEW: &str = "buffer.new";
const LIST: &str = "buffer.list";
const ADD: &str = "buffer.add";
const ALT: &str = "buffer.alternate";
const HIDE: &str = "buffer.hide";
const SHOW: &str = "buffer.show";
const UNLOAD: &str = "buffer.unload";
const WIPE: &str = "buffer.wipe";

#[derive(Default, serde::Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Request {
    mode: String,
    list: String,
    direction: String,
    paths: Vec<String>,
    operands: Option<String>,
    selector: String,
    address: String,
    path: String,
    count: Option<usize>,
    split: bool,
    force: bool,
}

pub(super) fn register_commands(registry: &mut HostRegistry) -> CommandResult<()> {
    for (id, title) in [
        (SET, "commands.arguments_set"),
        (STEP, "commands.arguments_navigate"),
        (ALL, "commands.arguments_all"),
        (BUFFER, "commands.buffer_navigate"),
        (NEW, "commands.buffer_new"),
        (LIST, "commands.buffer_list"),
        (ADD, "commands.buffer_add"),
        (ALT, "commands.buffer_alternate"),
        (HIDE, "commands.buffer_hide"),
        (SHOW, "commands.buffer_show"),
        (UNLOAD, "commands.buffer_unload"),
        (WIPE, "commands.buffer_wipe"),
    ] {
        let mut def = Definition::new(title, TargetKind::Document)
            .permission(id)
            .risk(Risk::Low);
        if !matches!(id, LIST | NEW | ADD | ALT | UNLOAD | WIPE) {
            def = def.parameter(Parameter::new("count", Type::Unsigned).optional());
        }
        if matches!(id, SET | STEP | BUFFER | HIDE) {
            def = def.parameter(Parameter::new("operands", Type::String).optional());
        }
        if matches!(id, STEP | BUFFER) {
            def = def.navigates();
            let mut directions = vec!["current", "next", "previous", "first", "last"];
            if id == BUFFER {
                directions.push("modified");
                def = def.parameter(
                    Parameter::new("list", Type::choices(["session", "pane"]))
                        .default_value("session"),
                );
            }
            def = def
                .parameter(
                    Parameter::new("direction", Type::choices(directions)).default_value("current"),
                )
                .parameter(Parameter::new("split", Type::Bool).default_value(false));
        }
        if matches!(id, BUFFER | UNLOAD | WIPE) {
            def = def.parameter(Parameter::new("selector", Type::String).default_value(""));
        }
        if matches!(id, SET | BUFFER | STEP | UNLOAD | WIPE) {
            def = def.parameter(
                Parameter::new("force", Type::Bool)
                    .default_value(false)
                    .risk_when(true, Risk::High),
            );
        }
        def = match id {
            SET => def
                .parameter(
                    Parameter::new("paths", Type::List(Box::new(Type::String)))
                        .default_value(json!([])),
                )
                .parameter(
                    Parameter::new(
                        "mode",
                        Type::choices([
                            "set",
                            "add",
                            "edit",
                            "delete",
                            "deduplicate",
                            "local",
                            "global",
                        ]),
                    )
                    .default_value("set"),
                ),
            NEW | LIST => def.navigates(),
            ADD | ALT => def.parameter(Parameter::new("path", Type::String)),
            SHOW => def.parameter(
                Parameter::new("mode", Type::choices(["listed", "loaded"])).default_value("listed"),
            ),
            UNLOAD | WIPE => def
                .parameter(Parameter::new("address", Type::String).default_value(""))
                .history(History::Irreversible)
                .risk(Risk::Medium),
            _ => def,
        };
        registry.register_named::<Request, Value>(id, def, available, run)?;
    }
    Ok(())
}

fn available(ws: &Workspace, invocation: &Invocation, args: &Request) -> CommandResult<()> {
    if !ws.current_file(&invocation.target) || ws.modal_open() {
        return Err(Failure::unavailable("inactive_target"));
    }
    if matches!(invocation.id.as_str(), NEW | LIST) && ws.projects.active().focus != Focus::Editor {
        return Err(Failure::unavailable("inactive_target"));
    }
    if args.operands.is_some() && !invocation.is_command_line() {
        return Err(Failure::denied("vim_operands_only"));
    }
    if args.list == "pane"
        && (args.operands.is_some()
            || args.split
            || args.force
            || !args.selector.is_empty()
            || matches!(args.direction.as_str(), "current" | "modified"))
    {
        return Err(Failure::failed("invalid_parameter").field("list"));
    }
    if args.count == Some(0) && !matches!(args.mode.as_str(), "add" | "edit") {
        return Err(Failure::failed("invalid_count"));
    }
    if args.force
        && !(matches!(invocation.id.as_str(), BUFFER | UNLOAD | WIPE | STEP)
            || matches!(args.mode.as_str(), "local" | "global"))
    {
        return Err(Failure::failed("invalid_force"));
    }
    Ok(())
}

fn literal(path: String) -> String {
    let escaped = navigation::literal(path);
    if escaped.starts_with('+') {
        format!("./{escaped}")
    } else {
        escaped
    }
}

fn run(
    ws: &mut Workspace,
    ui: Ui<'_, '_, Workspace>,
    invocation: &Invocation,
    args: Request,
) -> Execution {
    let id = invocation.id.as_str();
    let (window, cx) = (ui.window, ui.cx);
    ws.set_status(String::new());
    let count = args.count;
    let force = args.force;
    let mode = args.mode.as_str();
    let direction = args.direction.as_str();
    let mut lifetime = None;
    match id {
        LIST => {
            ws.list_ex_buffers(window, cx);
            return Execution::success(Value::Null);
        }
        NEW => {
            ws.open_ex_empty_buffer();
            ws.sync(window, cx);
        }
        SET => {
            let arguments = args.operands.unwrap_or_else(|| {
                args.paths
                    .into_iter()
                    .map(literal)
                    .collect::<Vec<_>>()
                    .join(" ")
            });
            if matches!(mode, "local" | "global") {
                lifetime = Some(BufferCommand::ArgumentScope {
                    local: mode == "local",
                    arguments,
                    force,
                });
            } else {
                let command = match mode {
                    "add" | "edit" => ArgumentCommand::Add {
                        edit: mode == "edit",
                    },
                    "delete" => ArgumentCommand::Delete,
                    "deduplicate" => ArgumentCommand::Deduplicate,
                    _ => ArgumentCommand::List,
                };
                let listing = command == ArgumentCommand::List && arguments.is_empty();
                ws.apply_arguments(command, count, arguments, window, cx);
                if listing {
                    return Execution::success(Value::Null);
                }
            }
        }
        STEP if args.split => {
            let target = match direction {
                "first" => FileArgument::First,
                "last" => FileArgument::Last,
                "next" => FileArgument::Next,
                "previous" => FileArgument::Previous,
                _ => FileArgument::Current,
            };
            let operation = FileOperation::Argument {
                target,
                write: false,
            };
            ws.perform_file_operation(
                FileCommand {
                    operation,
                    count,
                    force,
                    arguments: args.operands.unwrap_or_default(),
                },
                &invocation.call,
                window,
                cx,
            );
        }
        STEP => {
            let command = match direction {
                "first" | "last" => ArgumentCommand::Edge {
                    last: direction == "last",
                },
                "next" | "previous" => ArgumentCommand::Step {
                    forward: direction == "next",
                },
                _ => ArgumentCommand::At,
            };
            ws.apply_arguments(
                command,
                count,
                args.operands.unwrap_or_default(),
                window,
                cx,
            );
        }
        BUFFER if args.list == "pane" => {
            let forward = matches!(direction, "next" | "last");
            let edge = matches!(direction, "first" | "last");
            if ws
                .projects
                .active_mut()
                .editor
                .navigate_buffers(forward, edge, count)
            {
                ws.last_cursor_space = None;
            } else {
                ws.set_status(nanobug::i18n::text("vim_bracket.no_buffer").into());
            }
        }
        BUFFER if args.split || direction == "modified" || args.operands.is_some() || force => {
            let target = match direction {
                "first" => FileBuffer::First,
                "last" => FileBuffer::Last,
                "next" => FileBuffer::Next,
                "previous" => FileBuffer::Previous,
                "modified" => FileBuffer::Modified,
                _ => FileBuffer::Exact,
            };
            let operation = FileOperation::Buffer {
                target,
                split: args.split,
            };
            let arguments = args.operands.unwrap_or_else(|| literal(args.selector));
            ws.perform_file_operation(
                FileCommand {
                    operation,
                    count,
                    force,
                    arguments,
                },
                &invocation.call,
                window,
                cx,
            );
        }
        BUFFER if direction == "current" => ws.select_ex_buffer(&args.selector),
        BUFFER => ws.navigate_ex_buffer(
            if matches!(direction, "first" | "previous") {
                -1
            } else {
                1
            },
            count.unwrap_or(1),
            matches!(direction, "first" | "last"),
        ),
        ADD | ALT => {
            let arguments = if invocation.is_command_line() {
                args.path
            } else {
                literal(args.path)
            };
            lifetime = Some(BufferCommand::Add {
                alternate: id == ALT,
                arguments,
            });
        }
        HIDE => {
            lifetime = Some(BufferCommand::Hide {
                window: count,
                command: args.operands.unwrap_or_default(),
            })
        }
        ALL | SHOW => {
            let set = if id == ALL {
                BufferSet::Arguments
            } else if mode == "loaded" {
                BufferSet::Loaded
            } else {
                BufferSet::Listed
            };
            lifetime = Some(BufferCommand::Show {
                set,
                maximum: count,
                force: false,
            });
        }
        UNLOAD | WIPE => {
            lifetime = Some(BufferCommand::Remove {
                wipe: id == WIPE,
                force,
                address: args.address,
                selectors: args.selector,
            })
        }
        _ => unreachable!(),
    }
    if let Some(command) = lifetime {
        ws.apply_buffer_lifecycle(command, window, cx);
        ws.prune_resolved_drafts();
    }
    navigation::result(ws)
}

impl Workspace {
    pub(in crate::grid::workspace) fn argument_list_command(
        &mut self,
        command: ArgumentCommand,
        count: Option<usize>,
        arguments: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use ArgumentCommand::*;
        let (id, mut args) = match command {
            List => (SET, json!({})),
            Add { edit } => (SET, json!({"mode":if edit {"edit"} else {"add"}})),
            Delete => (SET, json!({"mode":"delete"})),
            Deduplicate => (SET, json!({"mode":"deduplicate"})),
            At => (STEP, json!({})),
            Edge { last } => (STEP, json!({"direction":if last {"last"} else {"first"}})),
            Step { forward } => (
                STEP,
                json!({"direction":if forward {"next"} else {"previous"}}),
            ),
        };
        if !arguments.is_empty() {
            args["operands"] = json!(arguments);
        }
        if let Some(n) = count {
            args["count"] = json!(n);
        }
        self.vim_destination(id, args, window, cx);
    }

    pub(in crate::grid::workspace) fn buffer_lifecycle(
        &mut self,
        command: BufferCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use BufferCommand::*;
        let (id, mut args, count) = match command {
            ArgumentScope {
                local,
                arguments,
                force,
            } => (
                SET,
                json!({"mode":if local {"local"} else {"global"},"operands":arguments,"force":force}),
                None,
            ),
            Add {
                alternate,
                arguments,
            } => (
                if alternate { ALT } else { ADD },
                json!({"path":arguments}),
                None,
            ),
            Remove {
                wipe,
                force,
                address,
                selectors,
            } => (
                if wipe { WIPE } else { UNLOAD },
                json!({"address":address,"selector":selectors,"force":force}),
                None,
            ),
            Hide { window, command } => (HIDE, json!({"operands":command}), window),
            Show {
                set: BufferSet::Arguments,
                maximum,
                ..
            } => (ALL, json!({}), maximum),
            Show { set, maximum, .. } => (
                SHOW,
                json!({"mode":if set==BufferSet::Listed{"listed"}else{"loaded"}}),
                maximum,
            ),
        };
        if let Some(n) = count {
            args["count"] = json!(n);
        }
        self.vim_destination(id, args, window, cx);
    }

    pub(super) fn split_destination(
        &mut self,
        command: FileCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let FileCommand {
            operation,
            count,
            force,
            arguments,
        } = command;
        let (id, direction, split) = match operation {
            FileOperation::Buffer { target, split } => (
                BUFFER,
                match target {
                    FileBuffer::First => "first",
                    FileBuffer::Last => "last",
                    FileBuffer::Modified => "modified",
                    FileBuffer::Exact => "current",
                    FileBuffer::Next => "next",
                    FileBuffer::Previous => "previous",
                },
                split,
            ),
            FileOperation::Argument {
                target,
                write: false,
            } => (
                STEP,
                match target {
                    FileArgument::First => "first",
                    FileArgument::Last => "last",
                    FileArgument::Current => "current",
                    FileArgument::Next => "next",
                    FileArgument::Previous => "previous",
                },
                true,
            ),
            FileOperation::Argument {
                target,
                write: true,
            } => {
                let direction = if target == FileArgument::Next {
                    "next"
                } else {
                    "previous"
                };
                let step = json!({"direction":direction,"count":count.unwrap_or(1)});
                if let Err(error) = self.write_then_step(step, &arguments, force, window, cx) {
                    self.set_vim_result(Execution::failure(error));
                }
                return;
            }
            _ => unreachable!(),
        };
        let mut args =
            json!({"direction":direction,"split":split,"force":force,"operands":arguments});
        if let Some(n) = count {
            args["count"] = json!(n);
        }
        self.vim_destination(id, args, window, cx);
    }

    /// Validate both steps before the first side effect. A formatter can advance the
    /// original document, but an unrelated edit or tab switch cannot authorize a jump.
    fn write_then_step(
        &mut self,
        step: Value,
        arguments: &str,
        force: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> CommandResult<()> {
        self.track_ex_document();
        let mut call = self
            .command_registry()
            .capture(STEP, &step, &self.vim_call(), self)?;
        call.track_document_sequence();
        let Some((_, name)) = edit_arguments(arguments) else {
            self.invalid_file_argument(arguments);
            return Err(Failure::failed("invalid_path"));
        };
        let args = self.ex_save_args((!name.is_empty()).then_some(name), false, force, false)?;
        let save = self.invoke_command(
            SAVE,
            args,
            call.clone().with_command_line(SAVE.id),
            window,
            cx,
        );
        self.follow_ex_write(
            save,
            Some(Box::new(move |ws, window, cx, error| {
                if let Some(error) = error {
                    ws.set_status(error);
                    ws.set_vim_result(Execution::failure(Failure::failed("write_failed")));
                    return;
                }
                if let Err(error) = call.advance_document(ws, Some(TargetKind::Document)) {
                    ws.set_vim_result(Execution::failure(error));
                    return;
                }
                let navigation = ws.execute_command(STEP, step, call, window, cx);
                ws.follow_ex_command(navigation, window, cx);
            })),
            window,
            cx,
        );
        Ok(())
    }
}
