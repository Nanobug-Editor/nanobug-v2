//! Commands for a nonmodal document. A committed string never re-enters key resolution.
mod bindings;
use super::{Workspace, command_bus::HostRegistry};
use crate::grid::{render::Rect, windows::editor::EditorWindow};
use crate::ui::text::TextSpacing;
pub(super) use bindings::default_bindings;
use gpui::ClipboardItem;
use nanobug::{
    commands::{
        CommandResult, Definition, Execution, Failure, FocusTarget, History, Invocation, NoArgs,
        Parameter, Repeat, Risk, TargetKind, Type, Ui,
    },
    vim::{Action, Mode, PlainMotion},
};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Serialize, Deserialize)]
struct Movement {
    to: PlainMotion,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Operation {
    Move(PlainMotion, bool),
    SelectAll,
    Clear,
    Copy,
    Cut,
    Paste,
    Backspace,
    Delete,
    DeleteLeftWord,
    DeleteRightWord,
    Newline,
    Tab,
    Find,
    FindNext,
    FindPrevious,
    CloseFind,
    StepHistory(bool),
}

use Operation::*;

pub(super) fn register_commands(registry: &mut HostRegistry) -> CommandResult<()> {
    for (id, label, extend) in [
        ("edit.move", "commands.move_caret", false),
        ("edit.select", "commands.extend_selection", true),
    ] {
        let definition = Definition::new(label, TargetKind::Focused)
            .parameter(Parameter::new(
                "to",
                Type::choices(bindings::MOVEMENTS.map(|(_, to)| to)),
            ))
            .permission("edit.navigate")
            .repeat(Repeat::Allowed)
            .risk(Risk::Low);
        registry.register_named::<Movement, ()>(
            id,
            definition,
            move |ws, invocation, args| available(ws, invocation, Move(args.to, extend)),
            move |ws, ui, _, args| execute(ws, ui, Move(args.to, extend)),
        )?;
    }
    for (id, label, operation) in [
        ("edit.select_all", "commands.select_all", SelectAll),
        ("edit.clear_selection", "commands.clear_selection", Clear),
        ("edit.copy", "commands.copy", Copy),
        ("edit.cut", "commands.cut", Cut),
        ("edit.paste", "commands.paste", Paste),
        ("edit.backspace", "commands.backspace", Backspace),
        ("edit.delete", "commands.delete", Delete),
        (
            "edit.delete_previous_word",
            "commands.delete_previous_word",
            DeleteLeftWord,
        ),
        (
            "edit.delete_next_word",
            "commands.delete_next_word",
            DeleteRightWord,
        ),
        ("edit.newline", "commands.newline", Newline),
        ("edit.indent", "commands.indent", Tab),
        ("search.open", "commands.find", Find),
        ("search.next", "commands.find_next", FindNext),
        ("search.previous", "commands.find_previous", FindPrevious),
        ("search.close", "commands.close_find", CloseFind),
    ] {
        let mut definition = Definition::new(label, TargetKind::Focused).risk(Risk::Low);
        if matches!(
            operation,
            SelectAll | Clear | Find | FindNext | FindPrevious | CloseFind
        ) {
            definition = definition.permission("edit.navigate");
        }
        if matches!(operation, Copy | Cut) {
            definition = definition
                .permission("clipboard.write")
                .history(History::Irreversible)
                .risk(Risk::Medium);
        }
        if operation == Paste {
            definition = definition.permission("clipboard.read");
        }
        if operation.writes() {
            definition = definition.permission("edit.input").risk(Risk::Medium);
            if operation != Cut {
                definition = definition.history(History::Undoable("document".into()));
            }
        }
        if matches!(
            operation,
            Delete | Backspace | DeleteLeftWord | DeleteRightWord | Newline | Tab
        ) {
            definition = definition.repeat(Repeat::Allowed);
        }
        registry.register_named::<NoArgs, ()>(
            id,
            definition,
            move |ws, invocation, _| available(ws, invocation, operation),
            move |ws, ui, _, _| execute(ws, ui, operation),
        )?;
    }
    Ok(())
}

impl Operation {
    fn writes(self) -> bool {
        matches!(
            self,
            Cut | Paste | Backspace | Delete | DeleteLeftWord | DeleteRightWord | Newline | Tab
        )
    }
}

fn available(ws: &Workspace, invocation: &Invocation, operation: Operation) -> CommandResult<()> {
    if ws.keymap.vim_enabled {
        return Err(Failure::unavailable("plain_editor_unavailable"));
    }
    let vim = match invocation.target.focus {
        Some(FocusTarget::Editor) => ws.projects.active().editor.vim(),
        Some(focus) if matches!(focus, FocusTarget::NativeEditor | FocusTarget::FilePreview) => ws
            .focused_plain_auxiliary()
            .filter(|(owner, _)| *owner == focus)
            .ok_or_else(|| Failure::unavailable("inactive_focus"))?
            .1
            .vim(),
        _ => return Err(Failure::unavailable("plain_editor_unavailable")),
    };
    if !vim.is_plain() || vim.doc.is_file_surface() || ws.has_active_composition() {
        return Err(Failure::unavailable("plain_editor_unavailable"));
    }
    if vim.mode == Mode::Search {
        return match operation {
            Move(
                PlainMotion::Left | PlainMotion::Right | PlainMotion::Home | PlainMotion::End,
                false,
            )
            | Paste
            | Backspace
            | Delete
            | FindNext
            | FindPrevious
            | CloseFind => Ok(()),
            _ => Err(Failure::unavailable("plain_editor_unavailable")),
        };
    }
    if operation == CloseFind {
        return Err(Failure::unavailable("find_closed"));
    }
    if operation.writes() && vim.is_read_only() {
        return Err(Failure::unavailable("read_only_preview"));
    }
    if matches!(operation, Copy | Cut) && vim.selection_mode().is_none() {
        return Err(Failure::unavailable("empty_selection"));
    }
    Ok(())
}

impl Workspace {
    pub(in crate::grid::workspace) fn sync_auxiliary_editing(&mut self) {
        let enabled = self.keymap.vim_enabled;
        if let Some(editor) = self
            .file_picker
            .as_mut()
            .and_then(|session| session.focused_editor_mut())
            && editor.vim().is_plain() == enabled
        {
            editor.set_vim_enabled(enabled);
        }
        if let Some(panel) = self.native_overlay_mut() {
            panel.set_vim_enabled(enabled);
        }
    }

    pub(in crate::grid::workspace) fn focused_plain_auxiliary(
        &self,
    ) -> Option<(FocusTarget, &EditorWindow)> {
        if self.keymap.vim_enabled || self.file_picker.is_none() && !self.native_overlay_focused() {
            return None;
        }
        let (focus, editor) = match self.shortcut_context().focus {
            "picker" => (
                FocusTarget::FilePreview,
                self.file_picker.as_ref()?.focused_editor()?,
            ),
            "native" => (
                FocusTarget::NativeEditor,
                self.native_overlay()?.unlocked_editor()?,
            ),
            _ => return None,
        };
        editor.vim().is_plain().then_some((focus, editor))
    }
}

pub(super) fn native_history(
    ws: &mut Workspace,
    ui: Ui<'_, '_, Workspace>,
    redo: bool,
) -> Execution<()> {
    execute(ws, ui, StepHistory(redo))
}

fn execute(ws: &mut Workspace, ui: Ui<'_, '_, Workspace>, operation: Operation) -> Execution<()> {
    let auxiliary = ws.focused_plain_auxiliary();
    let owner = auxiliary.map(|(focus, _)| focus);
    if matches!(operation, Copy | Cut) {
        let editor = auxiliary.map_or_else(|| &ws.projects.active().editor, |(_, editor)| editor);
        let Some(text) = editor.vim().selection_text() else {
            return Execution::failure(Failure::unavailable("empty_selection"));
        };
        ui.cx.write_to_clipboard(ClipboardItem::new_string(text));
        if operation == Copy {
            return Execution::success(());
        }
    }
    let mut clipboard = None;
    if operation == Paste {
        let Some(text) = ui.cx.read_from_clipboard().and_then(|item| item.text()) else {
            return Execution::success(());
        };
        if owner.is_none() {
            // edit.paste already checked clipboard.read and edit.input.
            ws.commit_editor_text(&text, false, ui.window, ui.cx);
            return Execution::success(());
        }
        clipboard = Some(text.replace("\r\n", "\n"));
    }
    ws.dismiss_completion(ui.cx);
    let directory = ws.ex_current_dir().to_owned();
    let mut found = true;
    let mut apply = |editor: &mut EditorWindow, area: Rect, spacing: &TextSpacing| {
        if let Move(motion, extend) = operation {
            return editor
                .move_plain(motion, extend, area, spacing, &directory)
                .edit;
        }
        editor.edit(|vim, register| {
            match operation {
                Find => vim.start_plain_find(),
                FindNext | FindPrevious => found = vim.find_plain(operation == FindPrevious),
                CloseFind => vim.cancel_plain_find(),
                SelectAll => vim.select_plain(0, vim.doc.text.len()),
                Clear => vim.end_selection(),
                Cut | Delete | Backspace | DeleteLeftWord | DeleteRightWord => vim.delete_plain(
                    matches!(operation, Backspace | DeleteLeftWord),
                    matches!(operation, DeleteLeftWord | DeleteRightWord),
                ),
                Newline => return vim.commit_text("\n", register),
                Tab => return vim.commit_text("\t", register),
                Paste => return vim.paste_text(clipboard.as_deref().unwrap_or_default(), register),
                StepHistory(redo) => {
                    vim.step_history(redo, 1);
                }
                Move(..) | Copy => unreachable!(),
            }
            Action::None
        })
    };
    match owner {
        Some(FocusTarget::NativeEditor) => ws.run_native_editor_command(apply, ui.window, ui.cx),
        Some(FocusTarget::FilePreview) => {
            let area = ws.file_picker_layout().preview_editor_area();
            let editor = ws
                .file_picker
                .as_mut()
                .and_then(|session| session.focused_editor_mut())
                .expect("validated picker preview");
            let edit = apply(editor, area, &ws.spacing);
            ws.finish_focused_file_action(
                edit.action,
                "",
                [nanobug::animation::scroll::ScrollInput::Reveal; 2],
                ui.window,
                ui.cx,
            );
        }
        _ => {
            let area = ws.active_editor_area();
            let edit = apply(&mut ws.projects.active_mut().editor, area, &ws.spacing);
            ws.apply_edit(edit, ui.window, ui.cx);
            ws.repaint_editor_input(None, None, ui.window, ui.cx);
        }
    }
    if !found {
        return Execution::failure(Failure::unavailable("no_plain_match"));
    }
    Execution::success(())
}
