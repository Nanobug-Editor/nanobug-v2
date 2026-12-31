//! Manual format requests retain their original caller through provider selection and dispatch.
use super::Response;
use crate::grid::workspace::command_bus::HostRegistry;
use nanobug::commands::{
    CommandResult, Definition, Execution, Failure, History, NoArgs, Parameter, Risk, TargetKind,
    Type,
};
use serde::Deserialize;

#[derive(Deserialize)]
struct Format {
    start: Option<usize>,
    end: Option<usize>,
}

pub(in crate::grid::workspace::plugins) fn register_commands(
    registry: &mut HostRegistry,
) -> CommandResult<()> {
    registry.register_named::<Format, ()>(
        "language.format",
        Definition::new("commands.language_format", TargetKind::Focused)
            .permission("language.format")
            .permission("edit.input")
            .risk(Risk::Medium)
            .history(History::Undoable("document".into()))
            .parameter(Parameter::new("start", Type::Unsigned).optional())
            .parameter(Parameter::new("end", Type::Unsigned).optional()),
        |ws, r, args| {
            ws.language_editor(r)?;
            let vim = ws.projects.active().editor.vim();
            if vim.is_read_only() {
                return Err(Failure::unavailable("read_only_preview"));
            }
            let text = &vim.doc.text;
            match (args.start, args.end) {
                (None, None) => Ok(()),
                (Some(start), Some(end)) if start < end && text.get(start..end).is_some() => Ok(()),
                _ => Err(Failure::unavailable("invalid_selection")),
            }
        },
        |ws, ui, r, args| {
            let selection = args.start.zip(args.end).map(|(start, end)| start..end);
            let (pending, response) = Response::begin(r);
            ws.start_format(selection, None, None, Some(response), ui.window, ui.cx);
            pending
        },
    )?;
    registry.register_named::<NoArgs, ()>(
        "language.cancel_format",
        Definition::new("commands.language_cancel_format", TargetKind::Focused)
            .permission("language.cancel_format")
            .risk(Risk::Low),
        |ws, r, _| {
            ws.language_editor(r)?;
            let opening = ws.projects.active().editor.vim().doc.opening;
            if ws.plugins.formatting.pending.contains_key(&opening) {
                Ok(())
            } else {
                Err(Failure::unavailable("no_format_pending"))
            }
        },
        |ws, ui, _, _| {
            ws.cancel_format(ui.window, ui.cx);
            Execution::success(())
        },
    )
}
