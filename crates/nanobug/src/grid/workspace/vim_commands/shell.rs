//! The Ex parser owns expansion. The host owns authorization, process lifetime
//! and delivery to the editor that requested the operation.
use super::{HostRegistry, Workspace};
use gpui::{Context, Window};
use nanobug::{
    commands::{
        CommandResult, Definition, Execution, Failure, FocusTarget, History, Invocation, Parameter,
        Risk, TargetKind, Type, Ui, declare_commands,
    },
    i18n,
    vim::Action,
};
use serde::{Deserialize, Serialize};
use std::ops::Range;

#[derive(Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
enum Output {
    Interactive,
    Script,
    Silent,
    SilentErrors,
}

#[derive(Serialize, Deserialize)]
struct Run {
    command: String,
    output: Output,
}

#[derive(Serialize, Deserialize)]
struct Filter {
    command: String,
    output: Output,
    start: usize,
    end: usize,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    keep_marks: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    lock_marks: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    keep_jumps: bool,
}

declare_commands! {
    pub(super) fn register_commands(registry: &mut HostRegistry) {
        const RUN: Command<Run, ()> = "shell.run" {
            definition: definition("commands.shell_run", "shell.run"),
            available: |ws, request, args| check(ws, request, &args.command),
            handler: execute,
        }
        const FILTER: Command<Filter, ()> = "shell.filter" {
            definition: definition("commands.shell_filter", "shell.filter")
                // The document write joins its caller's group. Starting the
                // external process still disqualifies the operation from rollback.
                .history(History::Conditional("document".into()))
                .permission("edit.vim")
                .parameter(Parameter::new("start", Type::Unsigned))
                .parameter(Parameter::new("end", Type::Unsigned))
                .parameter(Parameter::new("keep_marks", Type::Bool).optional())
                .parameter(Parameter::new("lock_marks", Type::Bool).optional())
                .parameter(Parameter::new("keep_jumps", Type::Bool).optional()),
            available: |ws, request, args| {
                check(ws, request, &args.command)?;
                let vim = ws.projects.active().editor.vim();
                if vim.is_read_only() || vim.is_plain() {
                    return Err(Failure::unavailable("read_only_file"));
                }
                let text = &vim.doc.text;
                if text.get(args.start..args.end).is_none()
                    || args.start > 0 && text.as_bytes()[args.start - 1] != b'\n'
                    || args.end < text.len() && (args.end == 0 || text.as_bytes()[args.end - 1] != b'\n')
                {
                    return Err(Failure::failed("invalid_range"));
                }
                Ok(())
            },
            handler: filter,
        }
    }
}

fn definition(title: &'static str, permission: &'static str) -> Definition {
    Definition::new(title, TargetKind::Focused)
        .permission(permission)
        .parameter(Parameter::new("command", Type::String))
        .parameter(
            Parameter::new(
                "output",
                Type::choices(["interactive", "script", "silent", "silent_errors"]),
            )
            .default_value("interactive"),
        )
        .history(History::Irreversible)
        .risk(Risk::High)
}

fn check(ws: &Workspace, request: &Invocation, command: &str) -> CommandResult<()> {
    if command.trim().is_empty() || command.contains('\0') {
        return Err(Failure::failed("invalid_parameter").field("command"));
    }
    if !ws.keymap.vim_enabled
        || request.target.focus != Some(FocusTarget::Editor)
        || !ws.current_file(&request.target)
    {
        return Err(Failure::unavailable("inactive_focus"));
    }
    Ok(())
}

impl Workspace {
    fn shell_output(&self) -> Output {
        match self.input_mappings.ex_silence() {
            Some(true) => Output::SilentErrors,
            Some(false) => Output::Silent,
            None if self.ex_source_depth != 0 => Output::Script,
            None => Output::Interactive,
        }
    }

    pub(in crate::grid::workspace) fn ex_shell(
        &mut self,
        command: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let output = self.shell_output();
        let result = self.invoke_command(RUN, Run { command, output }, self.vim_call(), window, cx);
        self.follow_ex_command(result, window, cx);
    }

    pub(in crate::grid::workspace) fn ex_filter(
        &mut self,
        range: Range<usize>,
        command: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let marks = nanobug::document::current_mark_modifiers();
        let args = Filter {
            command,
            output: self.shell_output(),
            start: range.start,
            end: range.end,
            keep_marks: marks.keep_marks,
            lock_marks: marks.lock_marks,
            keep_jumps: marks.keep_jumps,
        };
        let result = self.invoke_command(FILTER, args, self.vim_call(), window, cx);
        self.follow_ex_command(result, window, cx);
    }
}

fn filter(
    ws: &mut Workspace,
    ui: Ui<'_, '_, Workspace>,
    request: &Invocation,
    args: Filter,
) -> Execution<()> {
    let marks = nanobug::document::MarkModifiers {
        keep_marks: args.keep_marks,
        lock_marks: args.lock_marks,
        keep_jumps: args.keep_jumps,
    };
    run(
        ws,
        ui,
        request,
        Run {
            command: args.command,
            output: args.output,
        },
        Some((args.start..args.end, marks)),
    )
}

fn execute(
    ws: &mut Workspace,
    ui: Ui<'_, '_, Workspace>,
    request: &Invocation,
    args: Run,
) -> Execution<()> {
    run(ws, ui, request, args, None)
}

fn run(
    ws: &mut Workspace,
    ui: Ui<'_, '_, Workspace>,
    request: &Invocation,
    args: Run,
    filter: Option<(Range<usize>, nanobug::document::MarkModifiers)>,
) -> Execution<()> {
    let root = ws.ex_current_dir().to_owned();
    let text = filter
        .as_ref()
        .map(|(range, _)| ws.projects.active().editor.vim().doc.text[range.clone()].to_owned());
    let visible = matches!(args.output, Output::Interactive | Output::Script);
    if visible {
        ws.set_status(i18n::text("editor.filter_running").into());
    }
    let token = request.call.cancellation().clone();
    ws.retire_background_prefix(ui.window, ui.cx);
    ws.running_shells.push(token.clone());
    ws.refresh_footer(ui.cx);
    let (job, done) = request.pending();
    let worker = ui.cx.background_executor().spawn(async move {
        nanobug::vim::run_shell_checked(&root, &args.command, text.as_deref(), || {
            token.is_cancelled()
        })
    });
    ui.cx
        .spawn_in(ui.window, async move |view, cx| {
            let result = worker.await;
            let _ = cx.update(|window, cx| {
                view.update(cx, |ws, cx| {
                    let request = done.invocation();
                    if ws
                        .running_shells
                        .last()
                        .is_some_and(|token| token.same_request(request.call.cancellation()))
                    {
                        ws.retire_background_prefix(window, cx);
                    }
                    ws.running_shells
                        .retain(|token| !token.same_request(request.call.cancellation()));
                    if visible
                        && ws.running_shells.is_empty()
                        && ws.current_file(&request.target)
                        && ws.projects.active().status == i18n::text("editor.filter_running")
                    {
                        ws.set_status(String::new());
                    }
                    done.commit(ws, |ws, request| {
                        if !ws.keymap.vim_enabled || !ws.current_file(&request.target) {
                            return Err(Failure::unavailable("stale_target"));
                        }
                        if let Some((range, marks)) = filter {
                            let editor = &mut ws.projects.active_mut().editor;
                            if editor.vim().is_plain() || editor.vim().is_read_only() {
                                return Err(Failure::unavailable("read_only_file"));
                            }
                            let output = result.map_err(|error| {
                                let message = i18n::format(
                                    "editor.filter_failed",
                                    &[("error", &format!("{error:#}"))],
                                );
                                ws.input_mappings.remember_ex_error(&message);
                                if args.output != Output::SilentErrors {
                                    ws.set_status(message);
                                }
                                Failure::failed("shell_failed")
                            })?;
                            let edit = ws.projects.active_mut().editor.edit(|vim, _| {
                                nanobug::document::with_mark_modifiers(marks, || {
                                    vim.apply_filter(range, &output)
                                })
                            });
                            ws.apply_edit(edit, window, cx);
                            if visible {
                                ws.set_status(i18n::text("editor.filter_complete").into());
                            }
                            return Ok(());
                        }
                        let (output, success) = match result {
                            Ok(text) => (text, true),
                            Err(error) => (format!("{error:#}"), false),
                        };
                        if !success {
                            ws.input_mappings.remember_ex_error(output.trim());
                        }
                        if args.output == Output::Interactive && output.lines().count() > 1 {
                            ws.set_status(String::new());
                            ws.action(Action::ShowListing(output), window, cx);
                        } else {
                            let output = output.trim_end_matches(['\r', '\n']);
                            if !output.is_empty() {
                                ws.input_mappings.record_ex_output(output, true);
                            }
                            if visible || !success && args.output != Output::SilentErrors {
                                ws.set_status(output.trim().into());
                            }
                        }
                        if success {
                            Ok(())
                        } else {
                            Err(Failure::failed("shell_failed"))
                        }
                    });
                    ws.sync(window, cx);
                })
            });
        })
        .detach();
    job
}
