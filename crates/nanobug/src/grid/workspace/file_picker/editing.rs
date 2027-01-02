//! Reuse editor grammar slots, but keep the picker session as the command target.
use super::Workspace;
use crate::grid::workspace::{command_bus::HostRegistry, vim_commands};
use nanobug::{
    animation::scroll::ScrollInput,
    commands::{
        CommandResult, Definition, Execution, Failure, Invocation, OriginKind, Parameter, Repeat,
        Risk, TargetKind, Type, Ui,
    },
    shortcuts::bindings::Binding,
    vim::EditorCommand,
};
use serde_json::json;
use std::path::Path;

const EDIT: &str = "picker.vim";

#[derive(serde::Deserialize)]
struct Edit {
    operation: String,
}

pub(super) fn defaults(bindings: &mut Vec<Binding>) {
    let mut editor = Vec::new();
    vim_commands::default_bindings(&mut editor);
    for mut binding in editor {
        let Some(cmd) = binding.command.as_deref().and_then(EditorCommand::named) else {
            continue;
        };
        // In a resting preview Escape belongs to picker.back. Keep the Vim
        // binding for a selected range, pending operator or active prompt.
        if cmd.id == "vim.leave_mode" && binding.keys.to_string() == "Escape" {
            let when = binding.when.as_ref().unwrap().source();
            let condition = format!(r#"({when}) && (mode != "normal" || vim.pending)"#);
            binding = binding.when(&condition).expect("preview escape");
        }
        binding.command = Some(EDIT.into());
        binding.args = json!({"operation":cmd.id});
        bindings.push(binding.focus("picker").modal("picker"));
    }
}

pub(super) fn register(registry: &mut HostRegistry) -> CommandResult<()> {
    let mut def = Definition::new("file_browser.vim", TargetKind::FileSelection)
        .permission("edit.vim")
        .sources([OriginKind::User])
        .repeat(Repeat::Allowed)
        .risk(Risk::Medium)
        .parameter(Parameter::new(
            "operation",
            Type::choices(EditorCommand::ALL.iter().map(|cmd| cmd.id)),
        ));
    for cmd in EditorCommand::ALL {
        def = def.preset_name(json!({"operation":cmd.id}), cmd.title);
    }
    registry.register_named::<Edit, ()>(EDIT, def, check, run)
}

fn check(ws: &Workspace, inv: &Invocation, edit: &Edit) -> CommandResult<()> {
    let command = EditorCommand::named(&edit.operation).expect("validated Vim operation");
    if ws.shortcut_modal() != Some("picker")
        || !ws.file_picker.as_ref().is_some_and(|s| {
            s.owns(inv)
                && !s.operation
                && !s.state.busy
                && s.focused_editor().is_some_and(|e| {
                    (e.composition().is_empty() || command.id == "vim.leave_mode")
                        && e.vim().accepts_command(command)
                })
        })
    {
        return Err(Failure::unavailable("inactive_focus"));
    }
    if command.id == "vim.prompt.submit" {
        vim_commands::require_user_draft(inv)?;
    }
    Ok(())
}

fn run(
    ws: &mut Workspace,
    ui: Ui<'_, '_, Workspace>,
    inv: &Invocation,
    edit: Edit,
) -> Execution<()> {
    let command = EditorCommand::named(&edit.operation).expect("validated Vim operation");
    let area = ws.file_picker_layout().preview_editor_area();
    let session = ws.file_picker.as_mut().expect("active picker");
    let file = session.focused.as_mut().expect("active preview");
    let directory = file
        .path
        .parent()
        .unwrap_or_else(|| Path::new("."))
        .to_owned();
    let editor = session.focused_editor_mut().expect("text preview");
    if editor.register().is_recording_macro() {
        editor.edit(|vim, register| {
            vim.record_local_command(command, register);
            nanobug::vim::Action::None
        });
    }
    let before = editor.register().yank_revision();
    let result = editor.execute_vim_command(command, area, &ws.spacing, &directory);
    if editor.register().yank_revision() != before && inv.call.permits("clipboard.write") {
        ui.cx.write_to_clipboard(gpui::ClipboardItem::new_string(
            editor.register().text.clone(),
        ));
    }
    ws.dispatch_vim(inv, |ws| {
        ws.finish_focused_file_action(
            result.edit.action,
            if command.id == "vim.prompt.submit" {
                "enter"
            } else {
                "escape"
            },
            [
                result
                    .view_top
                    .map_or(ScrollInput::Reveal, ScrollInput::PositionWithTail),
                result
                    .view_left
                    .map_or(ScrollInput::Reveal, ScrollInput::PositionWithTail),
            ],
            ui.window,
            ui.cx,
        );
    })
}
