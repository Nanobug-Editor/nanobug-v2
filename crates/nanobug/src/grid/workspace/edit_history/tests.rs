use super::super::{Workspace, layout::Focus, native_test};
use anyhow::{Result, ensure};
use gpui::{Context, KeyDownEvent, Keystroke, Window};
use nanobug::{
    commands::{
        Call, CommandResult, Definition, Execution, History, NoArgs, Origin, Risk, Source, Status,
        TargetKind,
    },
    plugins::session::Options,
};
use serde_json::json;
use std::{fs, path::Path, sync::Arc};

fn run(
    test: impl FnOnce(&Path, &mut Workspace, &mut Window, &mut Context<Workspace>) -> Result<()>
    + 'static,
) -> Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path().join("project");
    fs::create_dir(&root)?;
    fs::write(root.join("README.md"), "abcd")?;
    let options = Options::take(&mut vec!["--no-plugins".into()], temp.path())?;
    native_test::run_async(
        root.clone(),
        options,
        |ws| ws.projects.active_mut().focus_pane(Focus::Editor),
        async move |handle, app| {
            let _temp = temp;
            native_test::prepare_project_layout(handle, app).await?;
            handle.update(app, |ws, window, cx| test(&root, ws, window, cx))?
        },
    )
}

fn press(
    ws: &mut Workspace,
    key: &'static str,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> Result<()> {
    ws.key_down(
        &KeyDownEvent {
            keystroke: Keystroke::parse(key)?,
            is_held: false,
            prefer_character_input: false,
        },
        window,
        cx,
    );
    Ok(())
}

fn execute(
    ws: &mut Workspace,
    id: &str,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> CommandResult<serde_json::Value> {
    ws.execute_command(id, json!({}), Call::user(Source::Palette), window, cx)
        .into_ready()
        .expect("synchronous history operation")
}

#[test]
#[ignore = "opens an isolated offscreen Windows workspace"]
fn native_history_commands_respect_focus_and_share_the_vim_stack() -> Result<()> {
    run(|_, ws, window, cx| {
        press(ws, "x", window, cx)?;
        ensure!(ws.projects.active().editor.vim().doc.text == "bcd");
        ws.projects.active_mut().focus_pane(Focus::Manager);
        ensure!(
            execute(ws, "edit.undo", window, cx).is_err_and(|e| e.status == Status::Unavailable)
        );
        ensure!(ws.projects.active().editor.vim().doc.text == "bcd");
        ws.projects.active_mut().focus_pane(Focus::Editor);
        execute(ws, "edit.undo", window, cx)?;
        ensure!(ws.projects.active().editor.vim().doc.text == "abcd");
        ensure!(execute(ws, "edit.undo", window, cx).unwrap_err().status == Status::Unavailable);
        press(ws, "2", window, cx)?;
        press(ws, "u", window, cx)?;
        ensure!(!ws.projects.active().editor.vim().awaiting_key());
        press(ws, "ctrl-r", window, cx)?;
        ensure!(ws.projects.active().editor.vim().doc.text == "bcd");
        press(ws, "u", window, cx)?;
        ensure!(ws.projects.active().editor.vim().doc.text == "abcd");
        execute(ws, "edit.redo", window, cx)?;
        ensure!(ws.projects.active().editor.vim().doc.text == "bcd");
        Ok(())
    })
}

#[test]
#[ignore = "opens an isolated offscreen Windows workspace"]
fn native_history_line_and_branch_keys_share_ex_history_after_rebinding() -> Result<()> {
    use nanobug::shortcuts::bindings::{Binding, Keymap, Layer};
    run(|root, ws, window, cx| {
        let verify = |ws: &Workspace, expected: &str| -> Result<()> {
            let vim = ws.projects.active().editor.vim();
            ensure!(
                vim.doc.text == expected && !vim.awaiting_key(),
                "{expected:?}: {:?} pending={}",
                vim.doc.text,
                vim.awaiting_key()
            );
            Ok(())
        };
        for k in ["x", "x", "shift-u"] {
            press(ws, k, window, cx)?;
        }
        verify(ws, "abcd")?;
        let mut keys = super::super::keymap::defaults();
        for (old, new, id, condition) in [
            ("U", "F8", "vim.undo_line", "!vim.pending"),
            ("-", "F9", "vim.history.older", "vim.position == \"g\""),
            ("+", "F10", "vim.history.newer", "vim.position == \"g\""),
        ] {
            keys.push(
                Binding::unbind(Layer::User, old)?
                    .focus("editor")
                    .mode("normal")
                    .when(condition)?,
            );
            keys.push(
                Binding::new(Layer::User, new, id)?
                    .focus("editor")
                    .mode("normal")
                    .when(condition)?,
            );
        }
        ws.replace_keymap(Keymap::new(keys), cx);
        press(ws, "shift-u", window, cx)?;
        verify(ws, "abcd")?;
        for (suffix, expected) in [
            ("-", "abcd"),
            ("f9", "cd"),
            ("shift-=", "cd"),
            ("f10", "abcd"),
        ] {
            press(ws, "g", window, cx)?;
            press(ws, suffix, window, cx)?;
            verify(ws, expected)?;
        }
        press(ws, "f8", window, cx)?;
        verify(ws, "cd")?;
        for (line, expected) in [
            ("earlier", "abcd"),
            ("later", "cd"),
            ("undojoin | 1delete", "cd"),
        ] {
            press(ws, "shift-;", window, cx)?;
            ws.deliver_typed_text(line, window, cx);
            press(ws, "enter", window, cx)?;
            verify(ws, expected)?;
        }
        ensure!(ws.projects.active().editor.vim().ex_failed());
        press(ws, "x", window, cx)?;
        press(ws, "shift-;", window, cx)?;
        ws.deliver_typed_text("undojoin | 1delete", window, cx);
        press(ws, "enter", window, cx)?;
        verify(ws, "")?;
        press(ws, "u", window, cx)?;
        verify(ws, "cd")?;
        ensure!(fs::read_to_string(root.join("README.md"))? == "abcd");
        Ok(())
    })
}

#[test]
#[ignore = "opens an isolated offscreen Windows workspace"]
fn native_history_remapped_keys_consume_the_count_and_mask_the_originals() -> Result<()> {
    run(|_, ws, window, cx| {
        use nanobug::shortcuts::bindings::{Binding, Keymap, Layer};
        press(ws, "x", window, cx)?;
        press(ws, "x", window, cx)?;
        ensure!(ws.projects.active().editor.vim().doc.text == "cd");
        let mut bindings = super::super::keymap::defaults();
        for (old, new, id) in [("u", "F8", "edit.undo"), ("Ctrl+r", "F9", "edit.redo")] {
            bindings.push(
                Binding::unbind(Layer::User, old)?
                    .focus("editor")
                    .mode("normal"),
            );
            bindings.push(
                Binding::new(Layer::User, new, id)?
                    .focus("editor")
                    .mode("normal")
                    .when("!vim.pending || vim.has_count")?,
            );
        }
        ws.replace_keymap(Keymap::new(bindings), cx);
        press(ws, "2", window, cx)?;
        press(ws, "u", window, cx)?;
        ensure!(ws.projects.active().editor.vim().doc.text == "cd");
        ensure!(
            !ws.projects.active().editor.vim().awaiting_key(),
            "a masked undo cannot leave a count for the next command"
        );
        press(ws, "2", window, cx)?;
        press(ws, "f8", window, cx)?;
        ensure!(ws.projects.active().editor.vim().doc.text == "abcd");
        ensure!(!ws.projects.active().editor.vim().awaiting_key());
        press(ws, "ctrl-r", window, cx)?;
        ensure!(ws.projects.active().editor.vim().doc.text == "abcd");
        press(ws, "f9", window, cx)?;
        ensure!(ws.projects.active().editor.vim().doc.text == "bcd");
        press(ws, "f9", window, cx)?;
        ensure!(ws.projects.active().editor.vim().doc.text == "cd");
        ws.replace_keymap(Keymap::new(super::super::keymap::defaults()), cx);
        press(ws, "2", window, cx)?;
        press(ws, "u", window, cx)?;
        ensure!(ws.projects.active().editor.vim().doc.text == "abcd");
        press(ws, "2", window, cx)?;
        press(ws, "ctrl-r", window, cx)?;
        ensure!(ws.projects.active().editor.vim().doc.text == "cd");
        press(ws, "r", window, cx)?;
        press(ws, "u", window, cx)?;
        ensure!(ws.projects.active().editor.vim().awaits_literal_argument());
        ws.commit_text("u", window, cx);
        ensure!(ws.projects.active().editor.vim().doc.text == "ud");
        Ok(())
    })
}

#[test]
#[ignore = "opens an isolated offscreen Windows workspace"]
fn native_history_keys_still_participate_in_vim_recording_and_dot_repeat() -> Result<()> {
    run(|_, ws, window, cx| {
        for key in ["x", "q", "a", "u", "q"] {
            press(ws, key, window, cx)?;
        }
        ensure!(ws.projects.active().editor.vim().doc.text == "abcd");
        press(ws, ".", window, cx)?;
        ensure!(ws.projects.active().editor.vim().doc.text == "bcd");
        ws.run_vim(|vim, register| vim.text("@a", register), window, cx);
        ensure!(ws.projects.active().editor.vim().doc.text == "abcd");
        Ok(())
    })
}

#[test]
#[ignore = "opens an isolated offscreen Windows workspace"]
fn native_history_command_line_and_preview_do_not_edit_the_source_behind_them() -> Result<()> {
    run(|_, ws, window, cx| {
        use crate::grid::windows::editor::MarkdownViewMode;
        press(ws, "x", window, cx)?;
        ws.run_vim(|vim, register| vim.text(":", register), window, cx);
        ensure!(execute(ws, "edit.undo", window, cx).unwrap_err().status == Status::Unavailable);
        press(ws, "escape", window, cx)?;
        ensure!(
            ws.projects
                .active_mut()
                .editor
                .set_markdown_view_mode(MarkdownViewMode::Preview)
        );
        ensure!(execute(ws, "edit.undo", window, cx).unwrap_err().status == Status::Unavailable);
        ensure!(ws.projects.active().editor.vim().doc.text == "bcd");
        Ok(())
    })
}

#[test]
#[ignore = "opens an isolated offscreen Windows workspace"]
fn native_history_commands_keep_file_transfers_separate_and_lock_focus() -> Result<()> {
    run(|root, ws, window, cx| {
        let source = root.join("file.txt");
        let destination = root.join("folder");
        fs::write(&source, "disk")?;
        fs::create_dir(&destination)?;
        press(ws, "x", window, cx)?;
        let project = ws.projects.active_mut();
        project.focus_pane(Focus::Manager);
        let manager = project.manager.as_mut().unwrap();
        manager.refresh()?;
        ensure!(manager.select_path(&source.canonicalize()?));
        press(ws, "s", window, cx)?;
        press(ws, "c", window, cx)?;
        ensure!(
            ws.projects
                .active_mut()
                .manager
                .as_mut()
                .unwrap()
                .select_path(&destination.canonicalize()?)
        );
        press(ws, "v", window, cx)?;
        let copy = destination.join("file.txt");
        ensure!(fs::read_to_string(&copy)? == "disk");
        let captured = ws.command_registry().capture(
            "edit.undo",
            &json!({}),
            &Call::user(Source::Menu),
            ws,
        )?;
        ws.projects.active_mut().focus_pane(Focus::Editor);
        let result = ws.execute_command("edit.undo", json!({}), captured, window, cx);
        ensure!(result.status() == Status::Unavailable);
        ensure!(copy.exists() && ws.projects.active().editor.vim().doc.text == "bcd");
        ws.projects.active_mut().focus_pane(Focus::Manager);
        ws.key_down(
            &KeyDownEvent {
                keystroke: Keystroke::parse("u")?,
                is_held: true,
                prefer_character_input: false,
            },
            window,
            cx,
        );
        ensure!(copy.exists());
        let held = ws.execute_command(
            "edit.undo",
            json!({}),
            Call::user(Source::Keyboard).held(),
            window,
            cx,
        );
        ensure!(held.status() == Status::Unavailable && copy.exists());
        press(ws, "u", window, cx)?;
        ensure!(!copy.exists());
        press(ws, "ctrl-r", window, cx)?;
        ensure!(fs::read_to_string(&copy)? == "disk");
        execute(ws, "edit.undo", window, cx)?;
        ensure!(!copy.exists() && ws.projects.active().editor.vim().doc.text == "bcd");
        execute(ws, "edit.redo", window, cx)?;
        ensure!(fs::read_to_string(copy)? == "disk");
        ensure!(ws.projects.active().editor.vim().doc.text == "bcd");
        Ok(())
    })
}

#[test]
#[ignore = "opens an isolated offscreen Windows workspace"]
fn native_history_batch_alias_and_group_commands_share_a_checked_branch() -> Result<()> {
    run(|root, ws, window, cx| {
        fs::write(root.join("a.txt"), "a red")?;
        fs::write(root.join("b.txt"), "b red")?;
        let batch =
            |ws: &mut Workspace, line: &str, window: &mut Window, cx: &mut Context<Workspace>| {
                ws.run_vim(
                    |vim, register| vim.execute_ex_line(line, register),
                    window,
                    cx,
                );
            };
        let contents = |ws: &Workspace| {
            let mut values = ws
                .projects
                .active()
                .editor
                .buffers()
                .iter()
                .filter(|b| {
                    b.vim
                        .doc
                        .path
                        .as_ref()
                        .is_some_and(|p| p.extension().is_some_and(|e| e == "txt"))
                })
                .map(|b| b.vim.doc.text.clone())
                .collect::<Vec<_>>();
            values.sort();
            values
        };
        batch(ws, "args a.txt b.txt", window, cx);
        batch(ws, "argdo %s/red/green/g", window, cx);
        ensure!(contents(ws) == ["a green", "b green"]);
        for line in ["undo-batch", "undo-plugin"] {
            press(ws, "shift-;", window, cx)?;
            ws.deliver_typed_text(line, window, cx);
            let request = ws.execute_command(
                "vim.prompt.submit",
                json!({}),
                Call::restricted(Origin::User(Source::Keyboard), ["edit.vim"]),
                window,
                cx,
            );
            ensure!(
                contents(ws) == ["a green", "b green"],
                "{line} changed the batch without workspace.history"
            );
            ensure!(
                request.status() == Status::Denied,
                "{line}: {:?}",
                request.status()
            );
        }
        execute(ws, "workspace.undo_group", window, cx)?;
        ensure!(contents(ws) == ["a red", "b red"]);
        execute(ws, "workspace.redo_group", window, cx)?;
        ensure!(contents(ws) == ["a green", "b green"]);
        batch(ws, "undo-batch", window, cx);
        ensure!(contents(ws) == ["a red", "b red"]);
        batch(ws, "buffer a.txt", window, cx);
        press(ws, "x", window, cx)?;
        ensure!(execute(ws, "workspace.redo_group", window, cx).is_err());
        ensure!(contents(ws) == [" red", "b red"]);
        ensure!(fs::read_to_string(root.join("a.txt"))? == "a red");
        Ok(())
    })
}

#[test]
#[ignore = "opens an isolated offscreen Windows workspace"]
fn native_history_batches_merge_statements_and_keep_partial_failure() -> Result<()> {
    run(|root, ws, window, cx| {
        fs::write(root.join("a.txt"), "red")?;
        fs::write(root.join("b.txt"), "red")?;
        let ex =
            |ws: &mut Workspace, line: &str, window: &mut Window, cx: &mut Context<Workspace>| {
                ws.run_vim(
                    |vim, register| vim.execute_ex_line(line, register),
                    window,
                    cx,
                );
            };
        ex(ws, "args a.txt b.txt", window, cx);
        ex(
            ws,
            "argdo %s/red/green/g | %s/green/blue/g | %s/missing/no/g",
            window,
            cx,
        );
        ensure!(ws.projects.active().editor.vim().doc.text == "blue");
        ensure!(!ws.projects.active().status.is_empty());
        execute(ws, "workspace.undo_group", window, cx)?;
        ensure!(ws.projects.active().editor.vim().doc.text == "red");
        execute(ws, "workspace.redo_group", window, cx)?;
        ensure!(ws.projects.active().editor.vim().doc.text == "blue");
        press(ws, "u", window, cx)?;
        ensure!(ws.projects.active().editor.vim().doc.text == "red");
        Ok(())
    })
}

#[test]
#[ignore = "opens an isolated offscreen Windows workspace"]
fn native_history_closed_member_prevents_every_group_change() -> Result<()> {
    run(|root, ws, window, cx| {
        fs::write(root.join("a.txt"), "a red")?;
        fs::write(root.join("b.txt"), "b red")?;
        for line in [
            "args a.txt b.txt",
            "argdo %s/red/green/g",
            "bdelete! b.txt",
            "buffer a.txt",
        ] {
            ws.run_vim(
                |vim, register| vim.execute_ex_line(line, register),
                window,
                cx,
            );
        }
        ensure!(
            ws.projects
                .active()
                .editor
                .buffers()
                .iter()
                .all(|b| b.vim.doc.text != "b green")
        );
        ensure!(ws.projects.active().editor.vim().doc.text == "a green");
        ensure!(
            execute(ws, "workspace.undo_group", window, cx)
                .unwrap_err()
                .code
                == "stale_group"
        );
        ensure!(ws.projects.active().editor.vim().doc.text == "a green");
        ensure!(fs::read_to_string(root.join("b.txt"))? == "b red");
        Ok(())
    })
}

#[test]
#[ignore = "opens an isolated offscreen Windows workspace"]
fn native_history_window_batch_visits_each_shared_document_only_once_per_direction() -> Result<()> {
    run(|root, ws, window, cx| {
        fs::write(root.join("other.txt"), "ax")?;
        for line in ["split", "vsplit other.txt", "windo %s/a/aa/g"] {
            ws.run_vim(
                |vim, register| vim.execute_ex_line(line, register),
                window,
                cx,
            );
        }
        let texts = |ws: &Workspace| {
            let mut values = ws
                .projects
                .active()
                .editors()
                .map(|(_, editor)| editor.vim().doc.text.clone())
                .collect::<Vec<_>>();
            values.sort();
            values
        };
        ensure!(
            texts(ws) == ["aaaabcd", "aaaabcd", "aax"],
            "after editing {:?}, status {}",
            texts(ws),
            ws.projects.active().status
        );
        execute(ws, "workspace.undo_group", window, cx)?;
        ensure!(
            texts(ws) == ["abcd", "abcd", "ax"],
            "after undo {:?}",
            texts(ws)
        );
        execute(ws, "workspace.redo_group", window, cx)?;
        ensure!(
            texts(ws) == ["aaaabcd", "aaaabcd", "aax"],
            "after redo {:?}",
            texts(ws)
        );
        Ok(())
    })
}

#[test]
#[ignore = "opens an isolated offscreen Windows workspace"]
fn native_history_disk_write_is_not_undone_with_document_changes() -> Result<()> {
    run(|root, ws, window, cx| {
        install_append(ws)?;
        let call = Call::user(Source::Menu).child(Origin::Macro, ["example.write"]);
        ws.execute_command("example.append", json!({}), call, window, cx)
            .into_ready()
            .unwrap()?;
        ws.run_vim(
            |vim, register| vim.execute_ex_line("write", register),
            window,
            cx,
        );
        ensure!(fs::read_to_string(root.join("README.md"))? == "abcd!");
        ensure!(
            execute(ws, "workspace.undo_group", window, cx)
                .unwrap_err()
                .code
                == "stale_group"
        );
        execute(ws, "edit.undo", window, cx)?;
        ensure!(ws.projects.active().editor.vim().doc.text == "abcd");
        ensure!(fs::read_to_string(root.join("README.md"))? == "abcd!");
        Ok(())
    })
}

// A registered extension edits the actual target buffer, including inactive editor tabs.
fn install_append(ws: &mut Workspace) -> Result<()> {
    Arc::make_mut(&mut ws.command_registry).register_named::<NoArgs, ()>(
        "example.append",
        Definition::new("Append", TargetKind::Document)
            .history(History::Undoable("document".into()))
            .permission("example.write")
            .risk(Risk::Low),
        |_, _, _| Ok(()),
        |ws, ui, invocation, _| {
            let target = &invocation.target;
            let editor = ws
                .projects
                .project_by_scope_mut(target.project.unwrap())
                .unwrap()
                .editor_by_id_mut(target.pane.unwrap())
                .unwrap();
            let index = editor.buffer_index(target.buffer.unwrap()).unwrap();
            let result = editor.edit_buffer(index, |vim, _| {
                let end = vim.doc.text.len();
                vim.doc.replace(end..end, "!", true);
                nanobug::vim::Action::None
            });
            ws.apply_edit(result, ui.window, ui.cx);
            Execution::success(())
        },
    )?;
    Ok(())
}

#[test]
#[ignore = "opens an isolated offscreen Windows workspace"]
fn native_history_nested_handler_can_share_or_split_its_outer_edit() -> Result<()> {
    run(|_, ws, window, cx| {
        install_append(ws)?;
        for (id, split) in [("example.join", false), ("example.split", true)] {
            Arc::make_mut(&mut ws.command_registry).register_named::<NoArgs, ()>(
                id,
                Definition::new("Nested append", TargetKind::Project)
                    .history(History::Undoable("document".into()))
                    .permission("example.write")
                    .risk(Risk::Low),
                |_, _, _| Ok(()),
                move |ws, ui, invocation, _| {
                    let append = |vim: &mut nanobug::vim::Vim, _: &mut nanobug::vim::Register| {
                        let end = vim.doc.text.len();
                        vim.doc.replace(end..end, "?", true);
                        nanobug::vim::Action::None
                    };
                    ws.run_vim(append, ui.window, ui.cx);
                    let child = invocation.call.child(Origin::Macro, ["example.write"]);
                    let child = if split {
                        child.independent_step()
                    } else {
                        child
                    };
                    ws.execute_command("example.append", json!({}), child, ui.window, ui.cx)
                        .into_ready()
                        .unwrap()
                        .unwrap();
                    ws.run_vim(append, ui.window, ui.cx);
                    Execution::success(())
                },
            )?;
            let call = Call::user(Source::Menu)
                .child(Origin::Composite("nested".into()), ["example.write"]);
            ws.execute_command(id, json!({}), call, window, cx)
                .into_ready()
                .unwrap()?;
            ensure!(ws.projects.active().editor.vim().doc.text == "abcd?!?");
            if split {
                execute(ws, "workspace.undo_group", window, cx)?;
                ensure!(ws.projects.active().editor.vim().doc.text == "abcd?!");
                execute(ws, "workspace.undo_group", window, cx)?;
                ensure!(ws.projects.active().editor.vim().doc.text == "abcd?");
            }
            execute(ws, "workspace.undo_group", window, cx)?;
            ensure!(ws.projects.active().editor.vim().doc.text == "abcd");
        }
        Ok(())
    })
}

#[test]
#[ignore = "opens an isolated offscreen Windows workspace"]
fn native_history_nested_composite_and_macro_edits_share_the_root_call() -> Result<()> {
    run(|root, ws, window, cx| {
        install_append(ws)?;
        let call =
            Call::user(Source::Palette).child(Origin::Composite("test".into()), ["example.write"]);
        let nested = call.child(Origin::Macro, ["example.write"]);
        let denied = call.child(Origin::Macro, std::iter::empty::<String>());
        ws.execute_command("example.append", json!({}), call.clone(), window, cx)
            .into_ready()
            .unwrap()?;
        ws.execute_command("example.append", json!({}), nested, window, cx)
            .into_ready()
            .unwrap()?;
        ensure!(ws.projects.active().editor.vim().doc.text == "abcd!!");
        let path = root.join("other.txt");
        fs::write(&path, "second")?;
        ws.open(path, window, cx);
        ws.execute_command("example.append", json!({}), call, window, cx)
            .into_ready()
            .unwrap()?;
        ensure!(
            ws.execute_command("example.append", json!({}), denied, window, cx)
                .status()
                == Status::Denied
        );
        execute(ws, "workspace.undo_group", window, cx)?;
        ensure!(ws.projects.active().editor.buffers()[0].vim.doc.text == "abcd");
        ensure!(ws.projects.active().editor.vim().doc.text == "second");
        execute(ws, "workspace.redo_group", window, cx)?;
        ensure!(ws.projects.active().editor.buffers()[0].vim.doc.text == "abcd!!");
        ensure!(ws.projects.active().editor.vim().doc.text == "second!");
        Ok(())
    })
}

#[test]
#[ignore = "opens an isolated offscreen Windows workspace"]
fn native_history_async_commit_extends_the_invocation_only_after_revalidation() -> Result<()> {
    run(|_, ws, window, cx| {
        use nanobug::commands::{GuardedValue, Ui};
        install_append(ws)?;
        let (send, receive) = std::sync::mpsc::channel();
        Arc::make_mut(&mut ws.command_registry).register_named::<NoArgs, ()>(
            "example.later",
            Definition::new("Deferred append", TargetKind::Document)
                .history(History::Undoable("document".into()))
                .permission("example.write")
                .risk(Risk::Low),
            |_, _, _| Ok(()),
            move |_, _, invocation, _| {
                let (execution, worker) = invocation.pending();
                send.send(worker).unwrap();
                execution
            },
        )?;
        let call =
            Call::user(Source::Menu).child(Origin::Composite("later".into()), ["example.write"]);
        ws.execute_command("example.append", json!({}), call.clone(), window, cx)
            .into_ready()
            .unwrap()?;
        let registry = ws.command_registry.clone();
        let pending = registry.execute_guarded(
            "example.later",
            GuardedValue::public(json!({})),
            call.clone(),
            ws,
            Ui::new(window, cx),
        );
        ensure!(pending.status() == Status::Running);
        receive.try_recv()?.commit(ws, |ws, _| {
            ws.run_vim(
                |vim, _| {
                    let end = vim.doc.text.len();
                    vim.doc.replace(end..end, "?", true);
                    nanobug::vim::Action::None
                },
                window,
                cx,
            );
            Ok(())
        });
        pending.into_ready().unwrap()?;
        ensure!(ws.projects.active().editor.vim().doc.text == "abcd!?");
        execute(ws, "workspace.undo_group", window, cx)?;
        ensure!(ws.projects.active().editor.vim().doc.text == "abcd");
        let late = ws.execute_command("example.later", json!({}), call, window, cx);
        press(ws, "0", window, cx)?;
        press(ws, "x", window, cx)?;
        receive
            .try_recv()?
            .commit(ws, |_, _| panic!("stale document"));
        ensure!(late.into_ready().unwrap().unwrap_err().code == "stale_document");
        ensure!(ws.projects.active().editor.vim().doc.text == "bcd");
        let root = Call::user(Source::Keyboard);
        let independent = root
            .child(Origin::Macro, ["example.write"])
            .independent_step();
        let cancelled = ws.execute_command("example.later", json!({}), independent, window, cx);
        ensure!(root.cancellation().cancel());
        receive
            .try_recv()?
            .commit(ws, |_, _| panic!("cancelled write"));
        ensure!(cancelled.status() == Status::Cancelled);
        ensure!(ws.projects.active().editor.vim().doc.text == "bcd");
        ensure!(execute(ws, "workspace.undo_group", window, cx).is_err());
        Ok(())
    })
}

#[test]
#[ignore = "opens an isolated offscreen Windows workspace"]
fn native_history_guarded_replacement_waits_for_approval_before_joining_a_macro() -> Result<()> {
    run(|_, ws, window, cx| {
        use nanobug::commands::{GuardedValue, Ui};
        install_append(ws)?;
        Arc::make_mut(&mut ws.command_registry).register_named::<NoArgs, ()>(
            "example.erase",
            Definition::new("Erase the entire buffer", TargetKind::Document)
                .history(History::Undoable("document".into()))
                .permission("example.write")
                .risk(Risk::High),
            |_, _, _| Ok(()),
            |ws, ui, _, _| {
                ws.run_vim(
                    |vim, _| {
                        vim.doc.replace(0..vim.doc.text.len(), "", true);
                        nanobug::vim::Action::None
                    },
                    ui.window,
                    ui.cx,
                );
                Execution::success(())
            },
        )?;
        let registry = ws.command_registry.clone();
        let call = Call::user(Source::Keyboard).child(Origin::Macro, ["example.write"]);
        let denied = registry.execute_guarded(
            "example.erase",
            GuardedValue::public(json!({})),
            call.child(Origin::Macro, std::iter::empty::<String>()),
            ws,
            Ui::new(window, cx),
        );
        ensure!(denied.status() == Status::Denied && !ws.modal_open());
        ws.execute_command("example.append", json!({}), call.clone(), window, cx)
            .into_ready()
            .unwrap()?;
        let pending = registry.execute_guarded(
            "example.erase",
            GuardedValue::public(json!({})),
            call,
            ws,
            Ui::new(window, cx),
        );
        ensure!(pending.status() == Status::Running && ws.modal_open());
        ensure!(ws.projects.active().editor.vim().doc.text == "abcd!");
        ensure!(execute(ws, "edit.undo", window, cx).is_err());
        press(ws, "y", window, cx)?;
        ensure!(pending.status() == Status::Success && !ws.modal_open());
        ensure!(ws.projects.active().editor.vim().doc.text.is_empty());
        execute(ws, "workspace.undo_group", window, cx)?;
        ensure!(ws.projects.active().editor.vim().doc.text == "abcd");
        Ok(())
    })
}

#[test]
#[ignore = "opens an isolated offscreen Windows workspace"]
fn native_history_explicit_undo_in_another_buffer_splits_a_resumed_invocation() -> Result<()> {
    run(|root, ws, window, cx| {
        install_append(ws)?;
        let call = Call::user(Source::Menu).child(Origin::Macro, ["example.write", "edit.history"]);
        press(ws, "x", window, cx)?;
        let other = root.join("other.txt");
        fs::write(&other, "second")?;
        ws.open(other, window, cx);
        ws.execute_command("example.append", json!({}), call.clone(), window, cx)
            .into_ready()
            .unwrap()?;
        ws.run_vim(
            |vim, register| vim.execute_ex_line("buffer README.md", register),
            window,
            cx,
        );
        ensure!(ws.projects.active().editor.vim().doc.text == "bcd");
        ws.execute_command("edit.undo", json!({}), call.clone(), window, cx)
            .into_ready()
            .unwrap()?;
        ensure!(ws.projects.active().editor.vim().doc.text == "abcd");
        ws.run_vim(
            |vim, register| vim.execute_ex_line("buffer other.txt", register),
            window,
            cx,
        );
        ws.execute_command("example.append", json!({}), call, window, cx)
            .into_ready()
            .unwrap()?;
        ensure!(ws.projects.active().editor.vim().doc.text == "second!!");
        execute(ws, "workspace.undo_group", window, cx)?;
        ensure!(ws.projects.active().editor.vim().doc.text == "second!");
        execute(ws, "workspace.undo_group", window, cx)?;
        ensure!(ws.projects.active().editor.vim().doc.text == "second");
        Ok(())
    })
}

#[test]
#[ignore = "opens an isolated offscreen Windows workspace"]
fn native_history_independent_steps_can_walk_both_directions_without_absorbing_user_input()
-> Result<()> {
    run(|_, ws, window, cx| {
        install_append(ws)?;
        let call = Call::user(Source::Menu).child(Origin::Composite("a".into()), ["example.write"]);
        let independent = call.clone().independent_step();
        for step in [call.clone(), call.clone(), independent, call.clone()] {
            ws.execute_command("example.append", json!({}), step, window, cx)
                .into_ready()
                .unwrap()?;
        }
        ensure!(ws.projects.active().editor.vim().doc.text == "abcd!!!!");
        for expected in ["abcd!!!", "abcd!!", "abcd"] {
            execute(ws, "workspace.undo_group", window, cx)?;
            ensure!(ws.projects.active().editor.vim().doc.text == expected);
        }
        for expected in ["abcd!!", "abcd!!!", "abcd!!!!"] {
            execute(ws, "workspace.redo_group", window, cx)?;
            ensure!(ws.projects.active().editor.vim().doc.text == expected);
        }
        press(ws, "0", window, cx)?;
        press(ws, "x", window, cx)?;
        ws.execute_command("example.append", json!({}), call, window, cx)
            .into_ready()
            .unwrap()?;
        execute(ws, "workspace.undo_group", window, cx)?;
        ensure!(ws.projects.active().editor.vim().doc.text == "bcd!!!!");
        ensure!(execute(ws, "workspace.undo_group", window, cx).is_err());
        press(ws, "u", window, cx)?;
        ensure!(ws.projects.active().editor.vim().doc.text == "abcd!!!!");
        Ok(())
    })
}
