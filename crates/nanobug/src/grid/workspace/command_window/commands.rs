//! Command-history edits belong to the scratch editor. A modal binding must
//! never act on the document whose prompt opened the window.
use super::{Resume, ScrollInput, Workspace};
use crate::grid::workspace::command_bus::HostRegistry;
use nanobug::{
    commands::{
        Alias, CommandResult, Definition, Execution, Failure, FocusTarget, NoArgs, Origin,
        OriginKind, Parameter, Repeat, Risk, Source, TargetKind, Type,
    },
    shortcuts::bindings::{Binding, Layer},
    vim::{EditorCommand, Mode},
};
use serde::Deserialize;
use serde_json::json;

const MOVES: &[(&str, &str)] = &[
    ("command_history.left", "vim.motion.left"),
    ("command_history.right", "vim.motion.right"),
    ("command_history.previous", "vim.motion.up"),
    ("command_history.next", "vim.motion.down"),
];

#[derive(Deserialize)]
struct Edit {
    operation: String,
}

#[derive(Deserialize)]
struct Open {
    prompt: char,
}

pub(in crate::grid::workspace) fn default_bindings(bindings: &mut Vec<Binding>) {
    for prompt in [":", "/", "?"] {
        bindings.push(
            Binding::new(Layer::Profile, prompt, "command_history.open")
                .expect("history prompt")
                .focus("editor")
                .when(r#"vim.enabled && vim.position == "record""#)
                .expect("record prefix")
                .args(json!({"prompt":prompt})),
        );
    }
    // Use the same grammar slots as the editor, with a separate scratch target.
    // Submission of a history entry and submission *inside* its own Ex prompt
    // have different owners.
    let mut editor = Vec::new();
    super::super::vim_commands::default_bindings(&mut editor);
    for mut binding in editor {
        let Some(id) = binding.command.as_deref() else {
            continue;
        };
        let key = binding.keys.to_string();
        if key == "Ctrl+c"
            || matches!(key.as_str(), "Enter" | "Ctrl+m" | "Ctrl+j")
                && matches!(
                    id,
                    "vim.motion.enter"
                        | "vim.motion.next_line"
                        | "vim.motion.down"
                        | "vim.insert.newline"
                )
        {
            continue;
        }
        if id == "text.paste" {
            binding.command = Some("command_history.paste".into());
        } else if id == "vim.spell.choose" {
            binding.command = Some("command_history.spell".into());
        } else if let Some(command) = EditorCommand::named(id) {
            binding.command = Some("command_history.edit".into());
            binding.args = json!({"operation":command.id});
        } else {
            continue;
        }
        bindings.push(binding.focus("command_history").modal("command_history"));
    }
    for (key, id) in [
        ("u", "command_history.undo"),
        ("Ctrl+r", "command_history.redo"),
    ] {
        bindings.push(
            Binding::new(Layer::Profile, key, id)
                .expect("scratch history key")
                .focus("command_history")
                .mode("normal")
                .modal("command_history")
                .when("vim.enabled && (!vim.pending || vim.has_count)")
                .unwrap(),
        );
    }
    for key in ["Ctrl+w c", "Ctrl+w q"] {
        bindings.push(
            Binding::new(Layer::Profile, key, "command_history.close")
                .expect("close history")
                .focus("command_history")
                .mode("normal")
                .modal("command_history")
                .when("vim.enabled && !vim.pending")
                .expect("history close"),
        );
    }
    for (key, id) in [
        ("Enter", "command_history.run"),
        ("Ctrl+j", "command_history.run"),
        ("Ctrl+m", "command_history.run"),
        ("Ctrl+c", "command_history.return"),
    ] {
        let mut binding = Binding::new(Layer::Profile, key, id)
            .expect("history action")
            .focus("command_history")
            .modal("command_history");
        if id == "command_history.run" {
            binding = binding
                .when(r#"vim.enabled && !vim.pending && mode != "command" && mode != "search""#)
                .expect("history submit");
        }
        bindings.push(binding);
    }
}

fn owner(ws: &Workspace, scope: Option<u64>) -> bool {
    ws.keymap.vim_enabled
        && ws
            .projects
            .active_project()
            .is_some_and(|project| Some(project.plugin_scope) == scope)
}

pub(in crate::grid::workspace) fn register_commands(
    registry: &mut HostRegistry,
) -> CommandResult<()> {
    registry.register_named::<Open, ()>(
        "command_history.open",
        Definition::new("commands.history_open", TargetKind::Focused)
            .permission("edit.vim")
            .sources([OriginKind::User])
            .risk(Risk::Low)
            .parameter(Parameter::new("prompt", Type::choices([":", "/", "?"]))),
        |ws, inv, args| {
            if !owner(ws, inv.target.project)
                || inv.target.focus != Some(FocusTarget::Editor)
                || !ws.current_file(&inv.target)
            {
                return Err(Failure::unavailable("inactive_focus"));
            }
            let vim = ws.projects.active().editor.vim();
            let available = match vim.mode {
                Mode::Normal => !vim.awaiting_key() || vim.awaits_recording_register(),
                Mode::Command | Mode::Search => vim.prompt() == args.prompt,
                _ => false,
            };
            let area = ws.command_window_rect();
            if available && area.w >= 10 && area.h >= 3 {
                Ok(())
            } else {
                Err(Failure::unavailable("history_inactive"))
            }
        },
        |ws, ui, _, args| {
            ws.open_command_window(args.prompt, ui.window, ui.cx);
            Execution::success(())
        },
    )?;
    for (id, name, redo) in [
        ("command_history.undo", "commands.undo", false),
        ("command_history.redo", "commands.redo", true),
    ] {
        registry.register_named::<NoArgs, ()>(
            id,
            Definition::new(name, TargetKind::Project)
                .permission("edit.vim")
                .sources([OriginKind::User])
                .risk(Risk::Medium)
                .repeat(Repeat::Allowed),
            |ws, inv, _| {
                (owner(ws, inv.target.project)
                    && ws.shortcut_modal() == Some("command_history")
                    && ws.command_window.as_ref().is_some_and(|h| {
                        let vim = h.editor.vim();
                        vim.mode == Mode::Normal && (!vim.awaiting_key() || vim.has_command_count())
                    }))
                .then_some(())
                .ok_or_else(|| Failure::unavailable("history_inactive"))
            },
            move |ws, ui, inv, _| {
                let counted = matches!(inv.call.origin(), Origin::User(Source::Keyboard))
                    || ws.keymap.is_clicked_binding(&inv.call);
                let draft = ws.command_window.as_mut().expect("validated history");
                draft.editor.edit(|vim, _| {
                    let count = if counted {
                        vim.take_window_count().flatten().unwrap_or(1)
                    } else {
                        1
                    };
                    vim.step_history(redo, count);
                    nanobug::vim::Action::None
                });
                ws.finish_command_window_action(
                    nanobug::vim::Action::None,
                    [ScrollInput::Reveal; 2],
                    ui.window,
                    ui.cx,
                );
                Execution::success(())
            },
        )?;
    }
    registry.register_named::<super::super::vim_commands::Suggestion, ()>(
        "command_history.spell",
        Definition::new("commands.vim_spell_choose", TargetKind::Project)
            .permission("edit.vim")
            .sources([OriginKind::User])
            .risk(Risk::Medium)
            .parameter(Parameter::new("index", Type::Unsigned)),
        |ws, inv, args| {
            if owner(ws, inv.target.project)
                && ws
                    .command_window
                    .as_ref()
                    .is_some_and(|h| h.editor.vim().can_choose_spelling(args.index))
            {
                Ok(())
            } else {
                Err(Failure::unavailable("history_inactive"))
            }
        },
        |ws, ui, _, args| {
            let edit = ws
                .command_window
                .as_mut()
                .expect("active history")
                .editor
                .edit(|vim, _| {
                    vim.choose_spelling(args.index);
                    nanobug::vim::Action::None
                });
            ws.finish_command_window_action(
                edit.action,
                [ScrollInput::Reveal; 2],
                ui.window,
                ui.cx,
            );
            Execution::success(())
        },
    )?;
    let mut definition = Definition::new("command_window.edit", TargetKind::Project)
        .permission("edit.vim")
        .sources([OriginKind::User])
        .repeat(Repeat::Allowed)
        .risk(Risk::Medium)
        .parameter(Parameter::new(
            "operation",
            Type::choices(EditorCommand::ALL.iter().map(|cmd| cmd.id)),
        ));
    for &(alias, operation) in MOVES {
        definition = definition.alias(Alias::new(alias, json!({"operation": operation})));
    }
    for cmd in EditorCommand::ALL {
        definition = definition.preset_name(json!({"operation": cmd.id}), cmd.title);
    }
    registry.register_named::<Edit, ()>(
        "command_history.edit",
        definition,
        |ws, inv, args| {
            let command = EditorCommand::named(&args.operation).expect("validated Vim operation");
            if !owner(ws, inv.target.project)
                || !ws
                    .command_window
                    .as_ref()
                    .is_some_and(|h| h.editor.vim().accepts_command(command))
            {
                return Err(Failure::unavailable("history_inactive"));
            }
            if command.id == "vim.prompt.submit" {
                super::super::vim_commands::require_user_draft(inv)?;
            }
            Ok(())
        },
        |ws, ui, inv, args| {
            let command = EditorCommand::named(&args.operation).expect("validated Vim operation");
            let area = ws.command_window_rect();
            let directory = ws.ex_current_dir().to_owned();
            let draft = ws.command_window.as_mut().expect("active history");
            if draft.editor.register().is_recording_macro() {
                draft.editor.edit(|vim, register| {
                    vim.record_local_command(command, register);
                    nanobug::vim::Action::None
                });
            }
            let yank = draft.editor.register().yank_revision();
            let input = draft
                .editor
                .execute_vim_command(command, area, &ws.spacing, &directory);
            if draft.editor.register().yank_revision() != yank
                && inv.call.permits("clipboard.write")
            {
                ui.cx.write_to_clipboard(gpui::ClipboardItem::new_string(
                    draft.editor.register().text.clone(),
                ));
            }
            ws.dispatch_vim(inv, |ws| {
                ws.finish_command_window_action(
                    input.edit.action,
                    [
                        input
                            .view_top
                            .map_or(ScrollInput::Reveal, ScrollInput::PositionWithTail),
                        input
                            .view_left
                            .map_or(ScrollInput::Reveal, ScrollInput::PositionWithTail),
                    ],
                    ui.window,
                    ui.cx,
                )
            })
        },
    )?;
    registry.register_named::<NoArgs, ()>(
        "command_history.paste",
        Definition::new("commands.paste", TargetKind::Project)
            .permission("clipboard.read")
            .permission("edit.input")
            .sources([OriginKind::User])
            .risk(Risk::Medium),
        |ws, inv, _| {
            (owner(ws, inv.target.project)
                && ws
                    .command_window
                    .as_ref()
                    .is_some_and(|h| h.editor.vim().accepts_text()))
            .then_some(())
            .ok_or_else(|| Failure::unavailable("history_inactive"))
        },
        |ws, ui, _, _| {
            if let Some(text) = ui.cx.read_from_clipboard().and_then(|item| item.text()) {
                ws.command_window
                    .as_mut()
                    .expect("active history")
                    .editor
                    .composition_mut()
                    .clear();
                ws.commit_command_window_text(&text, false, ui.window, ui.cx);
            }
            Execution::success(())
        },
    )?;
    for (id, title, resume) in [
        ("command_history.run", "command_window.run", Resume::Run),
        (
            "command_history.return",
            "command_window.return",
            Resume::Prompt,
        ),
        ("command_history.close", "vim_window.close", Resume::Cancel),
    ] {
        registry.register_named::<NoArgs, ()>(
            id,
            // Submitting the selected draft is the same prompt operation as
            // pressing Enter. It has no Ex argument supplied by a caller.
            Definition::new(title, TargetKind::Project)
                .permission("edit.vim")
                .risk(if matches!(resume, Resume::Run) {
                    Risk::Medium
                } else {
                    Risk::Low
                }),
            move |ws, inv, _| {
                if owner(ws, inv.target.project)
                    && ws.command_window.as_ref().is_some_and(|history| {
                        let project = ws.projects.active();
                        if !matches!(resume, Resume::Cancel)
                            && (project.focus != super::Focus::Editor
                                || !history.belongs_to(
                                    project.plugin_scope,
                                    project.active_editor_id(),
                                    &project.editor,
                                ))
                        {
                            return false;
                        }
                        let vim = history.editor.vim();
                        !matches!(resume, Resume::Run)
                            || (history.editor.composition().is_empty()
                                && !vim.awaiting_key()
                                && !matches!(vim.mode, Mode::Command | Mode::Search))
                    })
                {
                    if matches!(resume, Resume::Run)
                        && ws
                            .command_window
                            .as_ref()
                            .is_some_and(|history| history.prompt == ':')
                    {
                        super::super::vim_commands::require_user_draft(inv)?;
                    }
                    Ok(())
                } else {
                    Err(Failure::unavailable("history_inactive"))
                }
            },
            move |ws, ui, request, _| {
                ws.dispatch_vim(request, |ws| {
                    ws.finish_command_window(resume, ui.window, ui.cx)
                })
            },
        )?;
    }
    Ok(())
}
