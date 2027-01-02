//! Addressed edits use one-based inclusive command arguments. Ex resolves marks,
//! searches and visual ranges in the model before crossing the host boundary.
use super::{HostRegistry, Workspace, active_document};
use gpui::{Context, Window};
use nanobug::{
    commands::{
        Alias, CommandResult, Definition, Execution, Failure, FocusTarget, History, Parameter,
        Risk, TargetKind, Type,
    },
    vim::{Action, LineEdit, LineOperation, Mode, Substitution, Vim},
};
use serde_json::{Value, json};
use std::ops::Range;

const SORT: &str = "vim.sort";
const RETAB: &str = "vim.retab";
const MOVE: &str = "vim.move_lines";
const COPY: &str = "vim.copy_lines";
const REPLACE: &str = "vim.replace_range";

#[derive(Default, serde::Deserialize)]
#[serde(default)]
struct Args {
    first: Option<usize>,
    last: Option<usize>,
    after: usize,
    reverse: bool,
    options: String,
    width: usize,
    indent_only: bool,
    force: bool,
    #[serde(flatten)]
    replace: serde_json::Map<String, Value>,
}

impl Args {
    fn rows(&self, id: &str, vim: &Vim) -> CommandResult<Range<usize>> {
        let total = vim.line_count();
        let current = vim.doc.location(vim.doc.cursor).0.min(total - 1) + 1;
        let (start, end) = if vim.mode.is_visual() {
            let anchor = vim.doc.location(vim.anchor).0.min(total - 1) + 1;
            (current.min(anchor), current.max(anchor))
        } else if matches!(id, SORT | RETAB) {
            (1, total)
        } else {
            (current, current)
        };
        let first = self.first.unwrap_or(start);
        let last = self.last.or(self.first).unwrap_or(end);
        if first == 0 || first > last || last > total || self.after > total {
            return Err(Failure::failed("invalid_range"));
        }
        Ok(first - 1..last)
    }

    fn edit(self, id: &str, vim: &Vim) -> CommandResult<LineEdit> {
        let rows = self.rows(id, vim)?;
        let operation = match id {
            SORT => LineOperation::Sort {
                options: self.options,
                reverse: self.reverse,
            },
            RETAB => LineOperation::Retab {
                width: self.width,
                indent_only: self.indent_only,
                force: self.force,
            },
            MOVE => LineOperation::Move { after: self.after },
            COPY => LineOperation::Copy { after: self.after },
            REPLACE => LineOperation::Replace(
                serde_json::from_value::<Substitution>(Value::Object(self.replace))
                    .map_err(|_| Failure::failed("invalid_parameter"))?,
            ),
            _ => unreachable!(),
        };
        Ok(LineEdit { rows, operation })
    }
}

pub(super) fn register_commands(registry: &mut HostRegistry) -> CommandResult<()> {
    for (id, label) in [
        (SORT, "commands.sort_lines"),
        (RETAB, "commands.retab_lines"),
        (MOVE, "commands.move_lines"),
        (COPY, "commands.copy_lines"),
        (REPLACE, "commands.replace_range"),
    ] {
        let flag = |name| Parameter::new(name, Type::Bool).default_value(false);
        let mut def = Definition::new(label, TargetKind::Focused)
            .permission("edit.vim")
            .risk(Risk::Medium)
            .history(History::Conditional("document".into()))
            .parameter(Parameter::new("first", Type::Unsigned).optional())
            .parameter(Parameter::new("last", Type::Unsigned).optional());
        def = match id {
            SORT => def
                .parameter(flag("reverse"))
                .parameter(Parameter::new("options", Type::String).default_value(""))
                .alias(Alias::new("vim.sort_reverse", json!({"reverse":true})))
                .preset_name(json!({"reverse":true}), "commands.sort_reverse"),
            RETAB => def
                .parameter(flag("force"))
                .parameter(flag("indent_only"))
                .parameter(Parameter::new("width", Type::Unsigned).default_value(0))
                .alias(Alias::new("vim.retab_force", json!({"force":true})))
                .preset_name(json!({"force":true}), "commands.retab_force"),
            COPY | MOVE => def.parameter(Parameter::new("after", Type::Unsigned)),
            REPLACE => def
                .parameter(Parameter::new("pattern", Type::String))
                .parameter(Parameter::new("replacement", Type::String))
                .parameter(flag("global"))
                .parameter(flag("quiet"))
                .parameter(flag("count_only"))
                .parameter(flag("confirm"))
                .parameter(Parameter::new("ignore_case", Type::Bool).optional())
                .parameter(Parameter::new("magic", Type::Bool).optional())
                .parameter(
                    Parameter::new(
                        "print",
                        Type::Choice(vec!["p".into(), "l".into(), "#".into()]),
                    )
                    .optional(),
                ),
            _ => unreachable!(),
        };
        registry.register_named::<Args, ()>(
            id,
            def,
            move |ws, req, args| {
                active_document(ws, req)?;
                let editor = &ws.projects.active().editor;
                let vim = editor.vim();
                if req.target.focus != Some(FocusTarget::Editor)
                    || vim.is_read_only()
                    || !editor.composition().is_empty()
                    || vim.substitute_confirmation_active()
                    || !req.is_command_line()
                        && (vim.awaiting_key()
                            || !(vim.mode == Mode::Normal || vim.mode.is_visual()))
                {
                    return Err(Failure::unavailable("vim_unavailable"));
                }
                args.rows(id, vim)?;
                Ok(())
            },
            move |ws, ui, request, args| {
                let edit = match args.edit(id, ws.projects.active().editor.vim()) {
                    Ok(edit) => edit,
                    Err(error) => return Execution::failure(error),
                };
                let result = ws.dispatch_vim(request, |ws| {
                    ws.run_vim(
                        |vim, register| {
                            vim.publish_ex_message("", false);
                            if vim.mode.is_visual() {
                                vim.end_selection();
                            }
                            vim.apply_line_edit(edit, register);
                            Action::None
                        },
                        ui.window,
                        ui.cx,
                    );
                });
                if !request.is_command_line() {
                    ws.repaint_editor_input(None, None, ui.window, ui.cx);
                }
                if ws.projects.active().editor.vim().ex_failed() {
                    return Execution::failure(Failure::failed("ex_failed"));
                }
                result
            },
        )?;
    }
    Ok(())
}

impl Workspace {
    pub(in crate::grid::workspace) fn run_line_command(
        &mut self,
        edit: LineEdit,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let id = match &edit.operation {
            LineOperation::Sort { .. } => SORT,
            LineOperation::Retab { .. } => RETAB,
            LineOperation::Move { .. } => MOVE,
            LineOperation::Copy { .. } => COPY,
            LineOperation::Replace(_) => REPLACE,
        };
        let mut args = json!(edit.operation);
        args["first"] = json!(edit.rows.start + 1);
        args["last"] = json!(edit.rows.end);
        self.vim_destination(id, args, window, cx);
    }
}
