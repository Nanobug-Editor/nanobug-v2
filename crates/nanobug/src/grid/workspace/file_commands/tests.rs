use super::super::{Workspace, layout::Focus, native_test};
use anyhow::{Result, ensure};
use gpui::{Context, KeyDownEvent, Keystroke, Window};
use nanobug::{
    commands::{Call, Source, Status},
    plugins::session::Options,
};
use serde_json::json;
use std::fs;

fn with_file(
    test: impl FnOnce(&mut Workspace, &mut Window, &mut Context<Workspace>) -> Result<()> + 'static,
) -> Result<()> {
    with_file_async(async move |handle, app| handle.update(app, test)?)
}

fn with_file_async(
    test: impl AsyncFnOnce(gpui::WindowHandle<Workspace>, &mut gpui::AsyncApp) -> Result<()> + 'static,
) -> Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path().join("project");
    fs::create_dir_all(&root)?;
    fs::write(root.join("README.md"), "abcd")?;
    let options = Options::take(
        &mut vec![
            "--no-plugins".into(),
            "--plugin-profile".into(),
            temp.path().join("profile").into_os_string(),
        ],
        temp.path(),
    )?;
    native_test::run_async(
        root,
        options,
        |ws| ws.projects.active_mut().focus_pane(Focus::Editor),
        async move |handle, app| {
            native_test::prepare_project_layout(handle, app).await?;
            test(handle, app).await
        },
    )
}

fn ex(ws: &mut Workspace, line: &str, window: &mut Window, cx: &mut Context<Workspace>) {
    ws.activate_input_mappings();
    ws.run_vim(
        |vim, register| vim.execute_ex_line(line, register),
        window,
        cx,
    );
    ws.sync(window, cx);
}

fn key(
    ws: &mut Workspace,
    name: &'static str,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> Result<()> {
    ws.key_down(
        &KeyDownEvent {
            keystroke: Keystroke::parse(name)?,
            is_held: false,
            prefer_character_input: false,
        },
        window,
        cx,
    );
    Ok(())
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_file_forced_reload_confirms_once() -> Result<()> {
    with_file(|ws, window, cx| {
        for cmd in ["edit!", "edit! README.md"] {
            key(ws, "x", window, cx)?;
            ex(ws, cmd, window, cx);
            ensure!(
                ws.command_prompt.is_some() && ws.projects.active().editor.vim().doc.modified(),
                "{cmd} prompt={} content={} status={} message={}",
                ws.command_prompt.is_some(),
                ws.projects.active().editor.vim().doc.text,
                ws.projects.active().status,
                ws.projects.active().editor.vim().message
            );
            key(ws, "y", window, cx)?;
            ensure!(ws.command_prompt.is_none(), "{cmd} prompted twice");
            let doc = &ws.projects.active().editor.vim().doc;
            ensure!(doc.text == "abcd" && !doc.modified());
        }
        Ok(())
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_file_browse_keeps_the_call_until_a_fresh_selection() -> Result<()> {
    use nanobug::commands::Origin;
    with_file_async(async |handle, app| {
        for expected in [
            Status::Denied,
            Status::Cancelled,
            Status::Unavailable,
            Status::Success,
        ] {
            let job = handle.update(app, |ws, window, cx| -> Result<_> {
                let path = ws.projects.active().root.join("selected file.md");
                fs::write(&path, "selected")?;
                key(ws, "shift-;", window, cx)?;
                ws.deliver_typed_text("browse edit", window, cx);
                let mut grants = vec!["edit.vim"];
                if expected != Status::Denied {
                    grants.push("file.open");
                }
                let job = ws.execute_command(
                    "vim.prompt.submit",
                    json!({}),
                    Call::restricted(Origin::User(Source::Keyboard), grants),
                    window,
                    cx,
                );
                ensure!(
                    ws.file_picker.is_some(),
                    "picker missing: {:?}",
                    job.status()
                );
                ensure!(job.status() == Status::Running, "returned before selection");
                if expected == Status::Unavailable {
                    let write = ws.execute_command(
                        "file.save",
                        json!({}),
                        Call::user(Source::Direct),
                        window,
                        cx,
                    );
                    ensure!(
                        write.status() == Status::Success,
                        "{:?}",
                        write.into_ready()
                    );
                }
                ws.finish_file_picker((expected != Status::Cancelled).then_some(path), window, cx);
                Ok(job)
            })??;
            let result = job.wait().await;
            ensure!(
                result
                    .as_ref()
                    .map_or_else(|e| e.status, |_| Status::Success)
                    == expected,
                "{expected:?}: {result:?}"
            );
            handle.update(app, |ws, _, _| -> Result<()> {
                let doc = &ws.projects.active().editor.vim().doc;
                ensure!(
                    doc.text
                        == if expected == Status::Success {
                            "selected"
                        } else {
                            "abcd"
                        }
                );
                Ok(())
            })??;
        }
        Ok(())
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_file_save_toast_is_passive_upper_right_and_expires() -> Result<()> {
    use crate::grid::render::MessageLevel;
    with_file_async(async |handle, app| {
        let (focus, panes) = handle.update(app, |ws, window, cx| -> Result<_> {
            let focus = ws.projects.active().focus;
            let panes = ws.editor_rects();
            let viewport = ws.layout.visible_region(ws.active_editor_area());
            key(ws, "x", window, cx)?;
            key(ws, "ctrl-s", window, cx)?;
            key(ws, "ctrl-s", window, cx)?;
            ensure!(fs::read_to_string(ws.projects.active().root.join("README.md"))? == "bcd");
            let layers = ws.notification_layers(cx);
            ensure!(layers.len() == 1 && layers[0].1 == viewport);
            let toast = ws.notifications.latest().unwrap();
            ensure!(
                toast.matches_message(MessageLevel::Info, nanobug::i18n::text("workspace.saved"))
            );
            let (area, _) = toast.layout(viewport, viewport.w, &ws.spacing);
            ensure!(area.x + area.w + 3 == viewport.x + viewport.w && area.y == viewport.y + 1);
            ensure!(layers[0].0.bounds == area.pixels(ws.metrics));
            ensure!(ws.projects.active().focus == focus && ws.editor_rects() == panes);
            ensure!(ws.projects.active().status.is_empty());
            Ok((focus, panes))
        })??;
        app.background_executor()
            .timer(std::time::Duration::from_millis(2200))
            .await;
        handle.update(app, |ws, window, cx| -> Result<()> {
            ensure!(ws.notification_layers(cx).is_empty());
            ensure!(ws.projects.active().focus == focus && ws.editor_rects() == panes);
            key(ws, "l", window, cx)?;
            ensure!(ws.projects.active().editor.vim().doc.cursor == 1);
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_file_save_name_collision_keeps_ex_output_and_reports_once() -> Result<()> {
    use crate::grid::render::MessageLevel;
    with_file(|ws, window, cx| {
        let existing = ws.projects.active().root.join("existing.md");
        fs::write(&existing, "existing")?;
        ex(ws, "echo 'keep-output'", window, cx);
        let footer = ws.footer_panel.read(cx).row_labels(0);
        ensure!(footer.concat().contains("keep-output"));
        ws.run_user_command(
            "file.save",
            json!({"mode":"as","path":existing}),
            Call::user(Source::Menu),
            window,
            cx,
        );
        ws.sync(window, cx);
        ensure!(fs::read_to_string(&existing)? == "existing");
        ensure!(
            ws.footer_panel.read(cx).row_labels(0) == footer
                && ws.notification_layers(cx).len() == 1
                && ws.notifications.latest().is_some_and(|toast| toast
                    .matches_message(MessageLevel::Error, nanobug::i18n::text("ex.file_exists"))),
            "Name collision overwrote or duplicated feedback, footer={:?}",
            ws.projects.active().status
        );
        Ok(())
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_file_save_ex_and_close_keep_a_reported_write_failure() -> Result<()> {
    use super::super::editor_close::CloseTarget;
    with_file(|ws, window, cx| {
        let path = ws.projects.active().root.join("README.md");
        let backup = path.with_file_name("original.md");
        key(ws, "x", window, cx)?;
        fs::rename(&path, &backup)?;
        fs::create_dir(&path)?;
        let id = ws.projects.active().editor.buffer().id;
        for close in [false, true] {
            let (command, args) = if close {
                ensure!(ws.begin_close(CloseTarget::Buffer(id)));
                ("close.respond", json!({"choice":"save"}))
            } else {
                key(ws, "shift-;", window, cx)?;
                ws.deliver_typed_text("wq", window, cx);
                ("vim.prompt.submit", json!({}))
            };
            let request =
                ws.execute_command(command, args, Call::user(Source::Keyboard), window, cx);
            let result = request.into_ready();
            ensure!(
                matches!(&result, Some(Err(error)) if error.status == Status::Failed && error.code == "write_failed"),
                "{command} did not propagate the disk error: {result:?}"
            );
            ensure!(ws.editor_close.is_some() == close && !ws.main_window_removing);
            let editor = &ws.projects.active().editor;
            ensure!(editor.buffer().id == id && editor.vim().doc.modified());
            ensure!(path.is_dir() && fs::read_to_string(&backup)? == "abcd");
            ensure!(
                ws.notification_layers(cx).len() == 1 && ws.projects.active().status.is_empty(),
                "{command} duplicated a disk error, footer={:?}",
                ws.projects.active().status
            );
            if !close {
                ws.execute_command(
                    "notification.dismiss",
                    json!({}),
                    Call::user(Source::Menu),
                    window,
                    cx,
                )
                .into_ready()
                .unwrap()?;
            }
        }
        Ok(())
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_file_save_read_only_force_and_writeany_keep_overwrite_explicit() -> Result<()> {
    with_file(|ws, window, cx| {
        let file = ws.projects.active().root.join("README.md");
        let existing = file.with_file_name("existing.md");
        fs::write(&existing, "existing")?;
        ex(ws, "view", window, cx);
        ensure!(ws.projects.active().editor.vim().file_read_only());
        key(ws, "x", window, cx)?;
        ex(ws, "w", window, cx);
        ensure!(
            ws.projects.active().editor.vim().doc.modified()
                && fs::read_to_string(&file)? == "abcd"
        );
        ex(ws, "w!", window, cx);
        ensure!(ws.command_prompt.is_some());
        key(ws, "escape", window, cx)?;
        ensure!(
            ws.projects.active().editor.vim().doc.modified()
                && fs::read_to_string(&file)? == "abcd"
        );
        ex(ws, "w!", window, cx);
        key(ws, "y", window, cx)?;
        let vim = ws.projects.active().editor.vim();
        ensure!(
            !vim.file_read_only() && !vim.doc.modified() && fs::read_to_string(&file)? == "bcd"
        );
        key(ws, "x", window, cx)?;
        ex(ws, "w existing.md", window, cx);
        ensure!(fs::read_to_string(&existing)? == "existing");
        ex(ws, "set writeany", window, cx);
        ex(ws, "w existing.md", window, cx);
        ensure!(ws.command_prompt.is_some() && fs::read_to_string(&existing)? == "existing");
        key(ws, "y", window, cx)?;
        let doc = &ws.projects.active().editor.vim().doc;
        ensure!(doc.modified() && doc.path == Some(file.canonicalize()?));
        ensure!(fs::read_to_string(&file)? == "bcd" && fs::read_to_string(&existing)? == "cd");
        Ok(())
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_file_overwrite_applies_only_to_the_reviewed_destination() -> Result<()> {
    with_file(|ws, window, cx| {
        let destination = ws.projects.active().root.join("existing.md");
        fs::write(&destination, "first")?;
        let stamp = fs::metadata(&destination)?.modified()?;
        key(ws, "x", window, cx)?;
        ex(ws, "w! existing.md", window, cx);
        ensure!(ws.command_prompt.is_some());
        fs::write(&destination, "other")?;
        fs::File::options()
            .write(true)
            .open(&destination)?
            .set_modified(stamp)?;
        key(ws, "y", window, cx)?;
        ensure!(
            fs::read_to_string(&destination)? == "other",
            "overwrote a changed destination"
        );
        ensure!(ws.projects.active().editor.vim().doc.modified());
        ex(ws, "confirm w existing.md", window, cx);
        ensure!(ws.command_prompt.is_some());
        key(ws, "y", window, cx)?;
        ensure!(ws.command_prompt.is_none() && fs::read_to_string(&destination)? == "bcd");
        Ok(())
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_file_save_unnamed_fails_before_side_effects() -> Result<()> {
    use gpui::EntityInputHandler;
    with_file(|ws, window, cx| {
        ex(ws, "enew", window, cx);
        ensure!(ws.projects.active().editor.vim().doc.path.is_none());
        ex(ws, "let g:writes = 0", window, cx);
        ex(ws, "autocmd BufWritePre * let g:writes += 1", window, cx);
        key(ws, "i", window, cx)?;
        ws.replace_text_in_range(None, "a", window, cx);
        key(ws, "escape", window, cx)?;
        ensure!(ws.projects.active().editor.vim().doc.text == "a");
        let save = ws.execute_command(
            "file.save",
            json!({}),
            Call::user(Source::Palette),
            window,
            cx,
        );
        ensure!(save.into_ready().unwrap().unwrap_err().code == "missing_filename");
        ex(ws, "echo g:writes", window, cx);
        let vim = ws.projects.active().editor.vim();
        ensure!(
            vim.message == "0" && vim.doc.modified() && vim.doc.text == "a",
            "message={} modified={} text={:?}",
            vim.message,
            vim.doc.modified(),
            vim.doc.text
        );
        Ok(())
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_file_save_autocmd_cannot_acquire_navigation_grants() -> Result<()> {
    use nanobug::commands::Origin;
    with_file(|ws, window, cx| {
        let path = ws.projects.active().root.join("other.md");
        fs::write(&path, "other")?;
        let original = ws.projects.active().editor.vim().doc.opening;
        for (event, generation) in [("BufWritePre", 0), ("BufWritePost", 1)] {
            ex(ws, "autocmd!", window, cx);
            ex(ws, &format!("autocmd {event} * edit other.md"), window, cx);
            let job = ws.execute_command(
                "file.save",
                json!({}),
                Call::restricted(Origin::User(Source::Keyboard), ["file.save"]),
                window,
                cx,
            );
            ensure!(
                ws.projects.active().editor.vim().doc.opening == original,
                "a restricted save opened another document"
            );
            ensure!(job.status() == Status::Denied, "{:?}", job.into_ready());
            ensure!(ws.projects.active().editor.vim().doc.save_generation() == generation);
        }
        Ok(())
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_file_read_event_does_not_expand_a_restricted_open() -> Result<()> {
    use nanobug::commands::Origin;
    with_file(|ws, window, cx| {
        let root = ws.projects.active().root.clone();
        fs::write(root.join("other.md"), "other")?;
        ex(ws, "autocmd BufReadPost other.md write copy.md", window, cx);
        let job = ws.execute_command(
            "file.open",
            json!({"path":"other.md"}),
            Call::restricted(Origin::User(Source::Keyboard), ["file.open", "edit.vim"]),
            window,
            cx,
        );
        ws.sync(window, cx);
        ensure!(
            ws.projects.active().editor.vim().doc.text == "other",
            "{:?}",
            job.status()
        );
        ensure!(
            !root.join("copy.md").exists(),
            "a restricted open issued a write"
        );
        ex(
            ws,
            "autocmd BufReadPost granted.md write granted-copy.md",
            window,
            cx,
        );
        fs::write(root.join("granted.md"), "granted")?;
        ws.execute_command(
            "file.open",
            json!({"path":"granted.md"}),
            Call::user(Source::Keyboard),
            window,
            cx,
        )
        .into_ready()
        .unwrap()?;
        ws.sync(window, cx);
        ensure!(fs::read_to_string(root.join("granted-copy.md"))? == "granted");
        for name in ["early", "late"] {
            fs::write(root.join(format!("{name}.md")), name)?;
            ex(
                ws,
                &format!("autocmd BufReadPost {name}.md write {name}-copy.md"),
                window,
                cx,
            );
        }
        for (path, call) in [
            ("early.md", Call::user(Source::Keyboard)),
            (
                "late.md",
                Call::restricted(Origin::User(Source::Keyboard), ["file.open", "edit.vim"]),
            ),
        ] {
            ws.execute_command("file.open", json!({"path":path}), call, window, cx)
                .into_ready()
                .unwrap()?;
        }
        ws.sync(window, cx);
        ensure!(!root.join("late-copy.md").exists());
        key(ws, "x", window, cx)?;
        key(ws, "ctrl-s", window, cx)?;
        ensure!(fs::read_to_string(root.join("late.md"))? == "ate");
        Ok(())
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_file_autocmd_after_navigation_never_edits_a_replacement_opening() -> Result<()> {
    with_file(|ws, window, cx| {
        let path = ws.projects.active().root.join("other.md");
        fs::write(&path, "other")?;
        for line in [
            "autocmd User Review ++once edit other.md",
            "autocmd User Review ++once %s/other/changed/",
            "doautocmd User Review",
        ] {
            ex(ws, line, window, cx);
        }
        ensure!(
            ws.projects.active().editor.vim().doc.text == "other",
            "late handler touched replacement"
        );
        ex(ws, "doautocmd User Review", window, cx);
        ensure!(
            ws.projects.active().editor.vim().doc.text == "changed",
            "unreached ++once was consumed"
        );
        ex(ws, "autocmd User Review %s/changed/last/", window, cx);
        ex(ws, "noautocmd doautocmd User Review", window, cx);
        ensure!(ws.projects.active().editor.vim().doc.text == "changed");
        ex(ws, "doautocmd User Review", window, cx);
        ensure!(ws.projects.active().editor.vim().doc.text == "last");
        Ok(())
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_file_doautoall_visits_loaded_hidden_buffers_without_retaining_labels() -> Result<()> {
    with_file(|ws, window, cx| {
        let project = ws.projects.active_mut();
        let path = project.root.join("hidden.md");
        fs::write(&path, "hidden")?;
        let mut hidden = project.comparison_document(&path)?;
        let unloaded = project.list_unloaded_file(project.root.join("missing.md"), None);
        let opening = project.editor.vim().doc.opening;
        let tabs = project.editor.buffers().len();
        let alt = project.editor.alternate_buffer_id();
        ex(ws, "autocmd User Refresh %s/^/X/", window, cx);
        key(ws, "shift-;", window, cx)?;
        ws.deliver_typed_text("doautoall User Refresh", window, cx);
        let result = ws.execute_command(
            "vim.prompt.submit",
            json!({}),
            Call::user(Source::Keyboard),
            window,
            cx,
        );
        hidden.refresh_shared();
        ensure!(
            hidden.text == "Xhidden" && hidden.modified(),
            "loaded hidden document was skipped"
        );
        result.into_ready().unwrap()?;
        let project = ws.projects.active();
        ensure!(
            project.editor.vim().doc.opening == opening && project.editor.vim().doc.text == "Xabcd"
        );
        ensure!(!project.session_buffer_loaded(unloaded));
        ensure!(
            project.editor.buffers().len() == tabs && project.editor.alternate_buffer_id() == alt
        );
        ensure!(fs::read_to_string(path)? == "hidden");
        Ok(())
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_file_session_restores_layout_and_refuses_ex_scripts_and_changed_drafts() -> Result<()> {
    with_file(|ws, window, cx| {
        let layout = ws.projects.active().root.join("my layout.vim");
        let invoke = |ws: &mut Workspace,
                      id: &str,
                      name: &str,
                      window: &mut Window,
                      cx: &mut Context<Workspace>| {
            ws.execute_command(
                id,
                json!({"path":name}),
                Call::user(Source::Palette),
                window,
                cx,
            )
            .into_ready()
            .unwrap()
        };
        ex(ws, "split", window, cx);
        invoke(ws, "session.save", "my layout.vim", window, cx)?;
        ensure!(layout.is_file());
        ex(ws, "only", window, cx);
        ensure!(ws.projects.active().split_count() == 1);
        invoke(ws, "session.restore", "my layout.vim", window, cx)?;
        ensure!(ws.projects.active().split_count() == 2);
        ex(ws, "only", window, cx);
        fs::write(layout.with_file_name("script.vim"), "normal! x\n")?;
        ensure!(invoke(ws, "session.restore", "script.vim", window, cx).is_err());
        ensure!(ws.projects.active().editor.vim().doc.text == "abcd");
        key(ws, "x", window, cx)?;
        ensure!(invoke(ws, "session.restore", "my layout.vim", window, cx).is_err());
        ensure!(
            ws.projects.active().split_count() == 1
                && ws.projects.active().editor.vim().doc.text == "bcd"
                && ws.projects.active().editor.vim().doc.modified()
        );
        Ok(())
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_file_save_brackets_each_actual_write_and_distinguishes_copy() -> Result<()> {
    with_file(|ws, window, cx| {
        let root = ws.projects.active().root.clone();
        let file = root.join("README.md");
        let copy = root.join("copy.txt");
        let renamed = root.join("renamed.txt");
        for line in [
            "let g:writes = 0",
            "autocmd BufWritePre * let g:writes = g:writes * 10 + 1",
            "autocmd BufWritePost * let g:writes = g:writes * 10 + 2",
        ] {
            ex(ws, line, window, cx);
        }
        key(ws, "x", window, cx)?;
        key(ws, "ctrl-s", window, cx)?;
        ex(ws, "echo g:writes", window, cx);
        ensure!(
            ws.projects.active().editor.vim().message == "12",
            "save key did not emit one write pair"
        );
        key(ws, "x", window, cx)?;
        let save = ws.execute_command(
            "file.save",
            json!({"mode":"copy","path":copy}),
            Call::user(Source::Palette),
            window,
            cx,
        );
        ensure!(save.status() == Status::Success);
        ensure!(fs::read_to_string(&copy)? == "cd" && fs::read_to_string(&file)? == "bcd");
        let doc = &ws.projects.active().editor.vim().doc;
        ensure!(doc.modified() && doc.path.as_ref() == Some(&file.canonicalize()?));
        ex(ws, "saveas renamed.txt", window, cx);
        let doc = &ws.projects.active().editor.vim().doc;
        ensure!(!doc.modified() && doc.path.as_ref() == Some(&renamed.canonicalize()?));
        ensure!(fs::read_to_string(&renamed)? == "cd");
        ex(ws, "w", window, cx);
        ex(ws, "echo g:writes", window, cx);
        ensure!(ws.projects.active().editor.vim().message == "12121212");
        Ok(())
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_file_commands_delegation_keeps_paths_literal_and_rejects_ex_operands() -> Result<()> {
    use nanobug::commands::Origin;
    with_file(|ws, window, cx| {
        let root = ws.projects.active().root.clone();
        for (delegate, name) in [
            (Origin::Macro, "+2 README.md"),
            (Origin::Composite("user.open".into()), "+3 README.md"),
        ] {
            let literal = root.join(name);
            fs::write(&literal, "literal name")?;
            let call = Call::user(Source::Vim).child(delegate, ["file.open", "arguments.set"]);
            let result =
                ws.execute_command("file.open", json!({"path":name}), call.clone(), window, cx);
            ensure!(
                result.status() == Status::Success,
                "{name} {}",
                ws.projects.active().status
            );
            ensure!(
                ws.projects.active().editor.vim().doc.path == Some(literal.canonicalize()?),
                "a delegated filename was interpreted as a post-load command"
            );
            let operands = ws.execute_command(
                "arguments.set",
                json!({"operands":"README.md"}),
                call,
                window,
                cx,
            );
            ensure!(operands.status() == Status::Denied);
        }
        Ok(())
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_file_commands_navigate_read_check_and_rename_without_moving_files() -> Result<()> {
    with_file(|ws, window, cx| {
        let root = ws.projects.active().root.clone();
        fs::create_dir(root.join("two words"))?;
        fs::write(root.join("two words/file.txt"), "first\nsecond")?;
        fs::write(root.join("two words/body.txt"), "included\n")?;
        let run = |ws: &mut Workspace,
                   id: &str,
                   args,
                   window: &mut Window,
                   cx: &mut Context<Workspace>| {
            ws.execute_command(id, args, Call::user(Source::Palette), window, cx)
        };
        let result = run(
            ws,
            "workspace.set_directory",
            json!({"scope":"window","path":"two words"}),
            window,
            cx,
        );
        ensure!(
            result.status() == Status::Success,
            "failed to set directory"
        );
        let directory = run(ws, "workspace.get_directory", json!({}), window, cx)
            .into_ready()
            .unwrap()?;
        ensure!(
            std::path::Path::new(directory.as_str().unwrap()).canonicalize()?
                == root.join("two words").canonicalize()?
        );
        let open = run(
            ws,
            "file.open",
            json!({"path":"file.txt","line":2}),
            window,
            cx,
        );
        ensure!(
            open.status() == Status::Success && ws.projects.active().editor.vim().doc.cursor == 6
        );
        let check = run(ws, "file.check", json!({}), window, cx);
        ensure!(check.status() == Status::Success);
        let read = run(
            ws,
            "file.read",
            json!({"path":"body.txt","after":0}),
            window,
            cx,
        );
        ensure!(
            read.status() == Status::Success
                && ws.projects.active().editor.vim().doc.text == "included\nfirst\nsecond"
        );
        let rename = run(
            ws,
            "file.rename_buffer",
            json!({"path":"renamed.txt"}),
            window,
            cx,
        );
        ensure!(rename.status() == Status::Success);
        ensure!(
            ws.projects
                .active()
                .editor
                .vim()
                .doc
                .path
                .as_ref()
                .unwrap()
                .ends_with("renamed.txt")
        );
        ensure!(
            !root.join("two words/renamed.txt").exists()
                && fs::read_to_string(root.join("two words/file.txt"))? == "first\nsecond"
        );
        Ok(())
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_file_write_and_next_obeys_the_same_caller_for_both_steps() -> Result<()> {
    use nanobug::commands::Origin;

    with_file(|ws, window, cx| {
        let root = ws.projects.active().root.clone();
        let first = root.join("README.md");
        let second = root.join("other.txt");
        fs::write(&second, "other")?;
        ex(ws, "args README.md other.txt", window, cx);
        key(ws, "x", window, cx)?;
        for (line, grants, expected) in [
            ("wnext", vec!["edit.vim", "file.save"], Status::Denied),
            (
                "wnext",
                vec!["edit.vim", "arguments.navigate"],
                Status::Denied,
            ),
            (
                "wnext",
                vec!["edit.vim", "file.save", "arguments.navigate"],
                Status::Success,
            ),
            (
                "wprevious",
                vec!["edit.vim", "file.save", "arguments.navigate"],
                Status::Success,
            ),
        ] {
            key(ws, "shift-;", window, cx)?;
            ws.deliver_typed_text(line, window, cx);
            let request = ws.execute_command(
                "vim.prompt.submit",
                json!({}),
                Call::restricted(Origin::User(Source::Keyboard), grants),
                window,
                cx,
            );
            ensure!(
                request.status() == expected,
                "{line}: {:?}",
                request.into_ready()
            );
            let doc = &ws.projects.active().editor.vim().doc;
            if expected == Status::Denied {
                ensure!(
                    doc.modified() && fs::read_to_string(&first)? == "abcd",
                    "partially ran {line} despite missing permission"
                );
            } else if line == "wnext" {
                ensure!(doc.text == "other" && fs::read_to_string(&first)? == "bcd");
                key(ws, "x", window, cx)?;
            } else {
                ensure!(doc.text == "bcd" && fs::read_to_string(&second)? == "ther");
                ensure!(doc.save_generation() == 1);
            }
        }
        Ok(())
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_argument_commands_navigate_lists_and_keep_a_changed_hidden_buffer() -> Result<()> {
    with_file(|ws, window, cx| {
        let root = ws.projects.active().root.clone();
        let second = root.join("more words.txt");
        fs::write(&second, "second")?;
        let request = |ws: &mut Workspace,
                       id: &str,
                       args,
                       window: &mut Window,
                       cx: &mut Context<Workspace>| {
            ws.execute_command(id, args, Call::user(Source::Palette), window, cx)
                .into_ready()
                .unwrap()
        };
        request(
            ws,
            "arguments.set",
            json!({"paths":["README.md","more words.txt"]}),
            window,
            cx,
        )?;
        request(
            ws,
            "arguments.navigate",
            json!({"direction":"next"}),
            window,
            cx,
        )?;
        ensure!(ws.projects.active().editor.vim().doc.text == "second");
        key(ws, "x", window, cx)?;
        let number = ws.projects.active().editor.vim().doc.buffer_number();
        ex(ws, "previous", window, cx);
        ensure!(ws.projects.active().editor.vim().doc.text == "abcd");
        let args = json!({"selector":number.to_string()});
        ensure!(request(ws, "buffer.unload", args.clone(), window, cx).is_err());
        request(ws, "buffer.navigate", args, window, cx)?;
        ensure!(ws.projects.active().editor.vim().doc.text == "econd");
        ensure!(fs::read_to_string(&second)? == "second");
        request(ws, "arguments.open_all", json!({}), window, cx)?;
        ensure!(ws.projects.active().split_count() == 2);
        request(ws, "buffer.hide", json!({}), window, cx)?;
        ensure!(ws.projects.active().split_count() == 1);
        let project = ws.projects.active();
        ensure!(project.session_buffer(number).unwrap().vim.doc.modified());
        Ok(())
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_file_check_waits_and_never_replaces_a_later_history_window() -> Result<()> {
    use nanobug::file_history::{HistorySource, HistoryStore};
    use std::sync::Arc;

    with_file_async(async move |handle, app| {
        let tmp = tempfile::tempdir()?;
        let store = Arc::new(HistoryStore::open(tmp.path().join("history"))?);
        let (check, history) = handle.update(app, |ws, window, cx| -> Result<_> {
            let root = ws.projects.active().root.clone();
            let file = root.join("README.md");
            store.capture(&root, &file, b"original", HistorySource::Baseline, None)?;
            ws.file_history.store = Some(store);
            key(ws, "x", window, cx)?;
            fs::write(&file, "external")?;
            let call = Call::user(Source::Menu);
            let check = ws.execute_command("file.check", json!({}), call.clone(), window, cx);
            ensure!(
                check.status() == Status::Running,
                "file.check completed before the conflict read"
            );
            let history =
                ws.execute_command("history.open", json!({"source":"editor"}), call, window, cx);
            ensure!(ws.file_history.window.is_some());
            Ok((check, history))
        })??;
        history.wait().await?;
        ensure!(matches!(check.wait().await, Err(error) if error.status == Status::Unavailable));
        handle.update(app, |ws, _, _| -> Result<()> {
            ensure!(ws.file_history.window.is_some() && ws.file_changes.conflict.is_none());
            let doc = &ws.projects.active().editor.vim().doc;
            ensure!(doc.text == "bcd" && doc.modified());
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_file_check_reloads_retained_documents_without_retargeting_the_editor() -> Result<()> {
    with_file(|ws, window, cx| {
        let root = ws.projects.active().root.clone();
        let path = root.join("hidden.txt");
        fs::write(&path, "retained")?;
        let mut hidden = ws.projects.active_mut().comparison_document(&path)?;
        let opening = ws.projects.active().editor.vim().doc.opening;
        key(ws, "x", window, cx)?;
        fs::write(&path, "from disk")?;
        let result = ws.execute_command(
            "file.check",
            json!({"selector":hidden.buffer_number().to_string()}),
            Call::user(Source::Palette),
            window,
            cx,
        );
        result.into_ready().unwrap()?;
        hidden.refresh_shared();
        ensure!(
            hidden.text == "from disk" && !hidden.modified(),
            "checktime skipped a loaded hidden document"
        );
        ensure!(
            ws.projects.active().editor.vim().doc.opening == opening
                && ws.projects.active().editor.vim().doc.text == "bcd"
        );
        key(ws, ".", window, cx)?;
        ensure!(
            ws.projects.active().editor.vim().doc.text == "cd",
            "reload altered dot repeat"
        );
        Ok(())
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_file_reload_needs_observed_authority_and_preserves_drafts_and_undo() -> Result<()> {
    use nanobug::commands::{Host, Target, TargetKind};
    use nanobug::shortcuts::bindings::{Binding, Keymap, Layer};
    with_file(|ws, window, cx| {
        let file = ws.projects.active().root.join("README.md");
        let target = ws.resolve(TargetKind::File, &Target::default())?;
        let mut keys = super::super::keymap::defaults();
        keys.push(Binding::new(Layer::User, "j j", "buffer.pin")?.mode("insert"));
        ws.replace_keymap(Keymap::new(keys), cx);
        key(ws, "i", window, cx)?;
        key(ws, "j", window, cx)?;
        fs::write(&file, "external")?;
        let denied = ws.execute_command(
            "file.reload",
            json!({}),
            Call::background(["file.reload"]).with_target(target.clone()),
            window,
            cx,
        );
        ensure!(
            denied.status() == Status::Denied,
            "unobserved background reload was not rejected"
        );
        ensure!(
            ws.projects.active().editor.vim().doc.text == "abcd",
            "background request committed unrelated pending text"
        );
        key(ws, "escape", window, cx)?;
        ensure!(ws.projects.active().editor.vim().doc.text == "jabcd");
        let stale = ws.execute_command(
            "file.reload",
            json!({}),
            Call::user(Source::Menu).with_target(target),
            window,
            cx,
        );
        ensure!(stale.status() == Status::Unavailable);
        let dirty = ws.execute_command(
            "file.reload",
            json!({}),
            Call::user(Source::Menu),
            window,
            cx,
        );
        ensure!(
            dirty.status() != Status::Success
                && ws.projects.active().editor.vim().doc.text == "jabcd"
        );
        key(ws, "u", window, cx)?;
        let fresh = ws.execute_command(
            "file.reload",
            json!({}),
            Call::user(Source::Palette),
            window,
            cx,
        );
        ensure!(
            fresh.status() == Status::Success
                && ws.projects.active().editor.vim().doc.text == "external"
        );
        key(ws, "u", window, cx)?;
        ensure!(ws.projects.active().editor.vim().doc.text == "abcd");
        Ok(())
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_file_save_repository_requires_a_live_tool_grant_for_the_owning_project() -> Result<()> {
    with_file(|ws, window, cx| {
        let path = ws.projects.active().root.join("README.md");
        key(ws, "x", window, cx)?;
        for call in [Call::user(Source::Menu), Call::background(["file.save"])] {
            let result =
                ws.execute_command("file.save", json!({"scope":"repository"}), call, window, cx);
            ensure!(
                result.status() == Status::Denied,
                "untrusted scope result: {:?}",
                result.status()
            );
        }
        ensure!(
            ws.projects.active().editor.vim().doc.modified() && fs::read_to_string(path)? == "abcd"
        );
        Ok(())
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_file_save_and_close_requires_both_permissions_before_writing() -> Result<()> {
    use nanobug::commands::Origin;

    with_file(|ws, window, cx| {
        let file = ws.projects.active().root.join("README.md");
        key(ws, "x", window, cx)?;
        for scope in ["document", "all"] {
            let execution = ws.execute_command(
                "file.save_and_close",
                json!({"scope": scope}),
                Call::restricted(Origin::User(Source::Keyboard), ["file.save"]),
                window,
                cx,
            );
            ensure!(
                execution.status() == Status::Denied,
                "unexpected {scope} close result: {:?}",
                execution.status()
            );
            ensure!(fs::read_to_string(&file)? == "abcd");
            ensure!(ws.projects.active().editor.vim().doc.modified());
            ensure!(ws.editor_close.is_none());
        }
        let save = ws.execute_command(
            "file.save",
            json!({}),
            Call::restricted(Origin::User(Source::Keyboard), ["file.save"]),
            window,
            cx,
        );
        ensure!(save.status() == Status::Success && fs::read_to_string(file)? == "bcd");
        Ok(())
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_file_save_waits_for_the_other_draft_and_reports_close_cancellation() -> Result<()> {
    with_file_async(async move |handle, app| {
        let save = handle.update(app, |ws, window, cx| -> Result<_> {
            let root = ws.projects.active().root.clone();
            let second = root.join("second.txt");
            fs::write(&second, "other")?;
            key(ws, "x", window, cx)?;
            ws.projects.active_mut().editor.open(second.clone(), 0.)?;
            key(ws, "x", window, cx)?;
            let save = ws.execute_command(
                "file.save_and_close",
                json!({}),
                Call::user(Source::Palette),
                window,
                cx,
            );
            ensure!(ws.editor_close.is_some() && fs::read_to_string(&second)? == "ther");
            ensure!(
                save.status() == Status::Running,
                "save settled before the close answer"
            );
            key(ws, "escape", window, cx)?;
            ensure!(ws.editor_close.is_none());
            ensure!(fs::read_to_string(root.join("README.md"))? == "abcd");
            ensure!(ws.projects.active().editor.modified());
            ensure!(ws.projects.active().editor.vim().doc.save_generation() == 1);
            Ok(save)
        })??;
        ensure!(save.wait().await.unwrap_err().status == Status::Cancelled);
        Ok(())
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_file_save_close_via_keyboard_runs_autocmd_and_preserves_a_stale_draft() -> Result<()> {
    use super::super::editor_close::CloseTarget;
    with_file(|ws, window, cx| {
        let root = ws.projects.active().root.clone();
        let file = root.join("README.md");
        let second = root.join("second.txt");
        fs::write(&second, "another")?;
        for line in [
            "let g:pre = 0",
            "autocmd BufWritePre * let g:pre = g:pre + 1",
            "autocmd BufWritePost * let g:pre = g:pre * 10",
        ] {
            ex(ws, line, window, cx);
        }
        key(ws, "x", window, cx)?;
        let id = ws.projects.active().editor.buffer().id;
        ensure!(ws.begin_close(CloseTarget::Buffer(id)));
        ws.sync(window, cx);
        let answer = ws.execute_command(
            "close.respond",
            json!({"choice":"save"}),
            Call::plugin("guest", ["file.save", "close.respond"]),
            window,
            cx,
        );
        ensure!(answer.status() == Status::Denied);
        ensure!(fs::read_to_string(&file)? == "abcd");
        key(ws, "y", window, cx)?;
        ensure!(ws.editor_close.is_none() && fs::read_to_string(&file)? == "bcd");
        ws.projects.active_mut().editor.open(second.clone(), 0.)?;
        ex(ws, "echo g:pre", window, cx);
        ensure!(
            ws.projects.active().editor.vim().message == "10",
            "missing write callbacks"
        );
        key(ws, "x", window, cx)?;
        let id = ws.projects.active().editor.buffer().id;
        ensure!(ws.begin_close(CloseTarget::Buffer(id)));
        ws.projects.active_mut().editor.edit(|vim, _| {
            vim.doc.replace(0..0, "new", true);
            nanobug::vim::Action::None
        });
        let stale = ws.execute_command(
            "close.respond",
            json!({"choice":"save"}),
            Call::user(Source::Keyboard),
            window,
            cx,
        );
        ensure!(
            stale.status() != Status::Success,
            "a stale close decision was accepted"
        );
        ensure!(fs::read_to_string(&second)? == "another");
        ensure!(ws.projects.active().editor.vim().doc.modified());
        Ok(())
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_file_save_pre_can_edit_the_same_document_but_post_keeps_a_new_draft_open() -> Result<()> {
    with_file(|ws, window, cx| {
        let path = ws.projects.active().root.join("README.md");
        let id = ws.projects.active().editor.buffer().id;
        ex(ws, "autocmd BufWritePre * %s/abcd/disk/", window, cx);
        ex(ws, "autocmd BufWritePost * %s/disk/draft/", window, cx);
        ex(ws, "wq", window, cx);
        ensure!(
            fs::read_to_string(path)? == "disk",
            "pre-write edit was omitted"
        );
        let editor = &ws.projects.active().editor;
        ensure!(
            editor.buffer().id == id
                && editor.vim().doc.text == "draft"
                && editor.vim().doc.modified(),
            "wrong buffer closed after post-write edit"
        );
        Ok(())
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_file_save_hidden_and_shared_buffers_once_without_focus_changes() -> Result<()> {
    use nanobug::commands::Target;
    with_file(|ws, window, cx| {
        let root = ws.projects.active().root.clone();
        let file = root.join("README.md");
        let hidden = root.join("hidden.txt");
        fs::write(&hidden, "hidden")?;
        let mut companion = ws.projects.active_mut().comparison_document(&hidden)?;
        companion.replace(0..1, "H", true);
        ws.sync(window, cx);
        let old = ws.projects.active().editor.vim().doc.opening;
        let target = Target {
            project: Some(ws.projects.active().plugin_scope),
            buffer_number: Some(companion.buffer_number()),
            ..Default::default()
        };
        let request = Call::user(Source::Palette).with_target(target);
        ws.execute_command("file.save", json!({}), request, window, cx)
            .into_ready()
            .unwrap()?;
        ensure!(fs::read_to_string(&hidden)? == "Hidden");
        ensure!(ws.projects.active().editor.vim().doc.opening == old);
        companion.refresh_shared();
        companion.replace(0..1, "M", true);
        ws.sync(window, cx);
        ex(ws, "split", window, cx);
        key(ws, "x", window, cx)?;
        let current = ws.projects.active().editor.vim().doc.opening;
        let save = ws.execute_command(
            "file.save",
            json!({"scope":"project"}),
            Call::user(Source::Palette),
            window,
            cx,
        );
        save.into_ready().unwrap()?;
        ensure!(fs::read_to_string(&file)? == "bcd");
        ensure!(fs::read_to_string(&hidden)? == "Midden");
        companion.refresh_shared();
        ensure!(companion.save_generation() == 2);
        let project = ws.projects.active();
        ensure!(project.editor.vim().doc.opening == current && project.split_count() == 2);
        ensure!(
            project
                .editors()
                .all(|(_, editor)| editor.vim().doc.save_generation() == 1)
        );
        Ok(())
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_file_save_tab_menu_revalidates_the_captured_entry_and_emits_once() -> Result<()> {
    with_file(|ws, window, cx| {
        let file = ws.projects.active().root.join("README.md");
        for line in [
            "let g:writes = 0",
            "autocmd BufWritePost * let g:writes = g:writes + 1",
        ] {
            ex(ws, line, window, cx);
        }
        key(ws, "x", window, cx)?;
        key(ws, "menu", window, cx)?;
        ensure!(ws.vim_menu.is_some());
        ws.projects.active_mut().editor.edit(|vim, _| {
            vim.doc.replace(0..1, "N", true);
            nanobug::vim::Action::None
        });
        key(ws, "s", window, cx)?;
        ensure!(
            fs::read_to_string(&file)? == "abcd",
            "stale menu saved a later edit"
        );
        key(ws, "menu", window, cx)?;
        key(ws, "s", window, cx)?;
        ensure!(fs::read_to_string(&file)? == "Ncd");
        ex(ws, "echo g:writes", window, cx);
        ensure!(ws.projects.active().editor.vim().message == "1");
        Ok(())
    })
}
