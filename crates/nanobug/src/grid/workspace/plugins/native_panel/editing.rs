//! Native text uses the editor grammar and undo tree, without addressing the editor underneath it.
use super::{NativePanel, Workspace};
use crate::grid::workspace::{command_bus::HostRegistry, vim_commands};
use nanobug::{
    animation::scroll::ScrollInput,
    commands::{
        CommandResult, Definition, Execution, Failure, History, Invocation, NoArgs, Origin,
        OriginKind, Repeat, Risk, Source, TargetKind,
    },
    shortcuts::bindings::{Binding, Layer, When},
    vim::{Action, EditorCommand, Mode},
};
use nanobug_plugin_sdk::panel::{Content, NormalMode};
use std::sync::Arc;

fn navigation(panel: &NativePanel) -> bool {
    panel.editor().is_some_and(|editor| editor.vim().mode == Mode::Normal)
        && panel.frame().panes.iter().any(|p| p.id == panel.focus()
            && matches!(&p.content, Content::Text { document } if document.normal_mode == NormalMode::Navigation))
}

fn navigation_command(command: EditorCommand) -> bool {
    matches!(
        command.id,
        "vim.motion.left"
            | "vim.motion.right"
            | "vim.motion.down"
            | "vim.motion.up"
            | "vim.motion.line_start"
            | "vim.motion.line_end"
            | "vim.motion.enter"
            | "vim.scroll.up"
            | "vim.scroll.down"
            | "vim.scroll.half_up"
            | "vim.scroll.half_down"
            | "vim.scroll.page_up"
            | "vim.scroll.page_down"
            | "vim.enter_insert"
            | "vim.leave_mode"
    )
}

fn available<'a>(ws: &'a Workspace, req: &Invocation) -> CommandResult<&'a NativePanel> {
    let panel = ws
        .native_overlay()
        .ok_or_else(|| Failure::unavailable("inactive_focus"))?;
    if !ws.keymap.vim_enabled
        || !ws.native_overlay_focused()
        || if ws.history_view_active() {
            !req.call.interactive()
                || ws.modal_open()
                || !ws.history_view_available(req.target.project)
        } else {
            !ws.current_panel(req)
        }
        || panel.menu_open()
        || panel.unlocked_editor().is_none()
        || panel.writable_binding().is_some() && ws.native_file_target().is_none()
    {
        return Err(Failure::unavailable("inactive_focus"));
    }
    Ok(panel)
}

fn definition(name: &str) -> Definition {
    Definition::new(name, TargetKind::Project)
        .sources([OriginKind::User])
        .permission("edit.vim")
        .repeat(Repeat::Allowed)
        .history(History::Conditional("document".into()))
        .risk(Risk::Medium)
}

pub(super) fn register_commands(registry: &mut HostRegistry) -> CommandResult<()> {
    for &command in EditorCommand::ALL {
        registry.register_named::<NoArgs, ()>(
            &format!("panel.{}", command.id),
            definition(command.title),
            move |ws, req, _| {
                let panel = available(ws, req)?;
                if navigation(panel) && !navigation_command(command)
                    || !panel
                        .unlocked_editor()
                        .unwrap()
                        .vim()
                        .accepts_command(command)
                {
                    return Err(Failure::unavailable("vim_unavailable"));
                }
                Ok(())
            },
            move |ws, ui, req, _| {
                let scroll = ws.native_cursor_scroll();
                let directory = ws.projects.active().root.clone();
                let effects = ws
                    .with_native_overlay(|panel, spacing, _, _, now| {
                        panel.editor_command(command, spacing, &directory, now)
                    })
                    .unwrap_or_default();
                ws.finish_native_input(effects, scroll, req.call.clone(), ui.window, ui.cx)
            },
        )?;
    }
    registry.register_named::<NoArgs, ()>(
        "panel.vim.paste",
        definition("commands.paste")
            .permission("clipboard.read")
            .permission("edit.input"),
        |ws, req, _| {
            available(ws, req)?
                .accepts_text()
                .then_some(())
                .ok_or_else(|| Failure::unavailable("inactive_focus"))
        },
        |ws, ui, req, _| {
            let Some(text) = ui.cx.read_from_clipboard().and_then(|item| item.text()) else {
                return Execution::success(());
            };
            let scroll = ws.native_cursor_scroll();
            let effects = ws.native_overlay_mut().unwrap().paste(&text);
            ws.advance_native_plugin(ScrollInput::Reveal, ScrollInput::Reveal, ui.cx);
            ws.finish_native_input(effects, scroll, req.call.clone(), ui.window, ui.cx)
        },
    )?;
    for (id, label, redo) in [
        ("panel.vim.undo", "commands.undo", false),
        ("panel.vim.redo", "commands.redo", true),
    ] {
        registry.register_named::<NoArgs, ()>(
            id,
            definition(label),
            |ws, req, _| {
                let panel = available(ws, req)?;
                let vim = panel.editor().unwrap().vim();
                if vim.mode != Mode::Normal || vim.is_read_only() || navigation(panel) {
                    return Err(Failure::unavailable("vim_unavailable"));
                }
                Ok(())
            },
            move |ws, ui, req, _| {
                let scroll = ws.native_cursor_scroll();
                let panel = ws.native_overlay_mut().unwrap();
                let editor = panel.editor_mut().unwrap();
                let previous = editor.vim().doc.revision;
                editor.edit(|vim, _| {
                    let count = if matches!(req.call.origin(), Origin::User(Source::Keyboard)) {
                        vim.take_window_count().flatten().unwrap_or(1)
                    } else {
                        1
                    };
                    vim.step_history(redo, count);
                    Action::None
                });
                if previous == editor.vim().doc.revision {
                    return Execution::failure(Failure::unavailable("empty_history"));
                }
                let effects = panel.finish_editor_command(previous);
                ws.advance_native_plugin(ScrollInput::Reveal, ScrollInput::Reveal, ui.cx);
                ws.finish_native_input(effects, scroll, req.call.clone(), ui.window, ui.cx)
            },
        )?;
    }
    Ok(())
}

pub(super) fn default_bindings(keys: &mut Vec<Binding>) {
    let mut editor = vec![];
    vim_commands::default_bindings(&mut editor);
    let scope = Arc::new("host.panel_vim".parse::<When>().unwrap());
    for mut binding in editor {
        let Some(id) = &binding.command else { continue };
        let id = if id == "text.paste" {
            "panel.vim.paste".into()
        } else if EditorCommand::named(id).is_some() {
            format!("panel.{id}")
        } else {
            continue;
        };
        binding.command = Some(id);
        binding.command_scope = Some(scope.clone());
        binding.layer = Layer::Host;
        binding.focus = Some("native".into());
        keys.push(binding);
    }
    for (key, id) in [("u", "panel.vim.undo"), ("Ctrl+r", "panel.vim.redo")] {
        keys.push(
            Binding::new(Layer::Host, key, id)
                .unwrap()
                .focus("native")
                .mode("normal")
                .when("host.panel_vim && (!vim.pending || vim.has_count)")
                .unwrap(),
        );
    }
}
