//! Preserve parsed Quickfix addresses and list ownership across Vim, Ex and command calls.
use super::Workspace;
use crate::grid::workspace::command_bus::HostRegistry;
use gpui::{Context, Window};
use nanobug::{
    commands::{CommandResult, Definition, Execution, Failure, Parameter, Risk, TargetKind, Type},
    vim::QuickfixCommand,
};
use serde::Deserialize;
use serde_json::json;

#[derive(Deserialize)]
struct Selection {
    location: bool,
    action: String,
    count: Option<usize>,
    from: Option<isize>,
    to: Option<isize>,
}

impl Selection {
    fn command(&self) -> CommandResult<QuickfixCommand> {
        use QuickfixCommand::*;
        let n = self.count.unwrap_or(1);
        let action = self.action.as_str();
        let invalid = || Failure::unavailable("invalid_list_address");
        if (action != "list" && (self.from.is_some() || self.to.is_some()))
            || (matches!(action, "list" | "close" | "current_line" | "first" | "last")
                && self.count.is_some())
            || n == 0 && !matches!(action, "open" | "window" | "list_next")
        {
            return Err(invalid());
        }
        Ok(match action {
            "open" => Open(self.count),
            "close" => Close,
            "window" => Window(self.count),
            "current" => Current(self.count),
            "current_line" => CurrentLine,
            "next" => Next(n),
            "previous" => Previous(n),
            "next_file" | "previous_file" => File {
                forward: action == "next_file",
                count: n,
            },
            "next_visible" | "previous_visible" => Bracket {
                forward: action == "next_visible",
                count: n,
            },
            "first" => First,
            "last" => Last,
            "list" => List {
                from: self.from,
                to: self.to,
            },
            "list_next" => ListNext(n),
            "older" => Older(n),
            "newer" => Newer(n),
            "history" => History(self.count),
            _ => return Err(invalid()),
        })
    }
}

pub(super) fn result(ws: &Workspace) -> Execution<()> {
    if ws.projects.active().status.is_empty() {
        Execution::success(())
    } else {
        Execution::failure(Failure::failed("result_operation_failed"))
    }
}

pub(super) fn register_commands(registry: &mut HostRegistry) -> CommandResult<()> {
    registry.register_named::<Selection, ()>(
        "results.quickfix",
        Definition::new("commands.results_quickfix", TargetKind::Document)
            .permission("results.quickfix")
            .risk(Risk::Low)
            .navigates()
            .parameter(Parameter::new("location", Type::Bool).default_value(false))
            .parameter(Parameter::new(
                "action",
                Type::choices([
                    "open",
                    "close",
                    "window",
                    "current",
                    "current_line",
                    "next",
                    "previous",
                    "next_file",
                    "previous_file",
                    "next_visible",
                    "previous_visible",
                    "first",
                    "last",
                    "list",
                    "list_next",
                    "older",
                    "newer",
                    "history",
                ]),
            ))
            .parameter(Parameter::new("count", Type::Unsigned).optional())
            .parameter(Parameter::new("from", Type::Integer).optional())
            .parameter(Parameter::new("to", Type::Integer).optional()),
        |ws, r, args| {
            super::actions::available(ws, r)?;
            args.command().map(drop)
        },
        |ws, ui, _, args| {
            ws.projects.active_mut().status.clear();
            ws.quickfix_command(
                args.location,
                args.command().expect("validated list operation"),
                ui.window,
                ui.cx,
            );
            result(ws)
        },
    )
}

impl Workspace {
    pub(in crate::grid::workspace) fn quickfix_action(
        &mut self,
        location: bool,
        command: QuickfixCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use QuickfixCommand::*;
        let (action, count) = match command {
            Open(n) => ("open", n),
            Close => ("close", None),
            Window(n) => ("window", n),
            Current(n) => ("current", n),
            CurrentLine => ("current_line", None),
            Next(n) => ("next", Some(n)),
            Previous(n) => ("previous", Some(n)),
            File { forward, count } => (
                if forward {
                    "next_file"
                } else {
                    "previous_file"
                },
                Some(count),
            ),
            Bracket { forward, count } => (
                if forward {
                    "next_visible"
                } else {
                    "previous_visible"
                },
                Some(count),
            ),
            First => ("first", None),
            Last => ("last", None),
            List { .. } => ("list", None),
            ListNext(n) => ("list_next", Some(n)),
            Older(n) => ("older", Some(n)),
            Newer(n) => ("newer", Some(n)),
            History(n) => ("history", n),
        };
        let mut args = json!({"location":location,"action":action});
        if let Some(count) = count {
            args["count"] = count.into();
        }
        if let List { from, to } = command {
            if let Some(n) = from {
                args["from"] = n.into();
            }
            if let Some(n) = to {
                args["to"] = n.into();
            }
        }
        self.vim_destination("results.quickfix", args, window, cx);
    }
}
