use super::*;

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_macro_counted_undo_uses_recorded_keys_and_keeps_the_callers_grants() -> Result<()> {
    use nanobug::commands::{Origin, Status};
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, window, cx| -> Result<()> {
            keys(ws, window, cx, "x x q a 2 u q")?;
            ensure!(ws.projects.active().editor.vim().doc.text == "abcd");
            for source in [
                Source::Keyboard,
                Source::Palette,
                Source::Menu,
                Source::Pointer,
            ] {
                keys(ws, window, cx, "2 ctrl-r")?;
                ensure!(ws.projects.active().editor.vim().doc.text == "cd");
                match source {
                    Source::Keyboard => keys(ws, window, cx, "shift-2 a")?,
                    Source::Palette => {
                        keys(ws, window, cx, "ctrl-shift-p")?;
                        ws.replace_text_in_range(None, "vim.macro.play", window, cx);
                        keys(ws, window, cx, "enter")?;
                        ensure!(ws.palette.is_none());
                    }
                    _ => {
                        ws.execute_command(
                            "vim.macro.play",
                            json!({"register":"a"}),
                            Call::user(source),
                            window,
                            cx,
                        )
                        .into_ready()
                        .unwrap()?;
                    }
                }
                let vim = ws.projects.active().editor.vim();
                ensure!(
                    vim.doc.text == "abcd" && !vim.awaiting_key(),
                    "{source:?} left {:?}, pending count: {}",
                    vim.doc.text,
                    vim.has_command_count()
                );
            }
            keys(ws, window, cx, "2 ctrl-r")?;
            let job = ws.execute_command(
                "vim.macro.play",
                json!({"register":"a"}),
                Call::restricted(Origin::User(Source::Palette), ["edit.vim"]),
                window,
                cx,
            );
            ensure!(job.status() == Status::Denied);
            let vim = ws.projects.active().editor.vim();
            ensure!(vim.doc.text == "cd" && !vim.awaiting_key());
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_counted_history_and_macro_play_are_independent_of_binding_length() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, window, cx| -> Result<()> {
            let mut map = defaults();
            map.extend([
                Binding::new(Layer::User, "F8 F9", "edit.undo")?,
                Binding::new(Layer::User, "F8 F10", "edit.redo")?,
                Binding::new(Layer::User, "F8 F11", "vim.macro.play")?
                    .args(json!({"register":"a"})),
                Binding::new(Layer::User, "F8 F12", "buffer.pin")?,
                Binding::new(Layer::User, "F7", "buffer.unpin")?,
            ]);
            ws.replace_keymap(Keymap::new(map), cx);
            keys(ws, window, cx, "x x 2 u")?;
            ensure!(ws.projects.active().editor.vim().doc.text == "abcd");
            keys(ws, window, cx, "2 ctrl-r 2 f8 f9")?;
            let vim = ws.projects.active().editor.vim();
            ensure!(
                vim.doc.text == "abcd" && !vim.awaiting_key(),
                "counted undo left {:?}",
                vim.doc.text
            );
            keys(ws, window, cx, "2 f8 f10")?;
            ensure!(ws.projects.active().editor.vim().doc.text == "cd");
            keys(ws, window, cx, "2 u q a x q u 0 2 f8 f11")?;
            ensure!(ws.projects.active().editor.vim().doc.text == "cd");
            keys(ws, window, cx, "u")?;
            ensure!(ws.projects.active().editor.vim().doc.text == "abcd");
            for binding in ["2 f8 f12", "2 f7"] {
                keys(ws, window, cx, binding)?;
                ensure!(
                    !ws.projects.active().editor.vim().awaiting_key(),
                    "{binding} left a count"
                );
            }
            keys(ws, window, cx, "x")?;
            ensure!(ws.projects.active().editor.vim().doc.text == "bcd");
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_macro_100_nested_calls_share_one_undo_and_redo() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, window, cx| -> Result<()> {
            keys(ws, window, cx, "q b i")?;
            ws.commit_text("!", window, cx);
            keys(ws, window, cx, "escape q q a shift-2 b shift-2 b q")?;
            ensure!(ws.projects.active().editor.vim().doc.text == "!!!abcd");
            keys(ws, window, cx, "1 0 0 shift-2 a")
        })??;
        let until = Instant::now() + Duration::from_secs(10);
        while handle.update(app, |ws, _, _| ws.playback.is_some())? {
            ensure!(Instant::now() < until, "100@a never finished");
            app.background_executor()
                .timer(Duration::from_millis(10))
                .await;
        }
        handle.update(app, |ws, window, cx| -> Result<()> {
            let expected = format!("{}abcd", "!".repeat(203));
            ensure!(ws.projects.active().editor.vim().doc.text == expected);
            keys(ws, window, cx, "u")?;
            ensure!(ws.projects.active().editor.vim().doc.text == "!!!abcd");
            keys(ws, window, cx, "ctrl-r")?;
            ensure!(ws.projects.active().editor.vim().doc.text == expected);
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_macro_configured_depth_event_boundary_and_tail_recursion_stop_the_whole_call()
-> Result<()> {
    let temp = tempfile::tempdir()?;
    let data = temp.path().join("profile/data");
    std::fs::create_dir_all(&data)?;
    std::fs::write(
        data.join("settings.toml"),
        "[keymap]\nmacro_max_depth = 2\nmacro_max_events = 9\n",
    )?;
    run_config_test(temp.path(), async move |handle, app| {
        handle.update(app, |ws, window, cx| -> Result<()> {
            let call =
                |ws: &mut Workspace, name: &str, w: &mut Window, c: &mut Context<Workspace>| {
                    ws.execute_command(
                        "vim.macro.play",
                        json!({"register":name}),
                        Call::user(Source::Menu),
                        w,
                        c,
                    )
                };
            keys(ws, window, cx, "q a x shift-2 a h q u 0")?;
            let job = call(ws, "a", window, cx);
            ensure!(
                job.into_ready()
                    .is_some_and(|r| r.is_err_and(|e| e.code == "macro_depth")),
                "expected a nesting error"
            );
            ensure!(ws.projects.active().editor.vim().doc.text == "cd");
            keys(ws, window, cx, "u q b x shift-2 b q u 0")?;
            ensure!(ws.projects.active().editor.vim().doc.text == "abcd");
            let job = call(ws, "b", window, cx);
            ensure!(
                job.into_ready()
                    .is_some_and(|r| r.is_err_and(|e| e.code == "macro_events")),
                "expected tail recursion to stop on its event budget"
            );
            ensure!(ws.projects.active().editor.vim().doc.text == "d");
            keys(ws, window, cx, "u q c l q 9")?;
            ensure!(
                call(ws, "c", window, cx)
                    .into_ready()
                    .is_some_and(|r| r.is_ok())
            );
            keys(ws, window, cx, "0 1 0 shift-2 c")?;
            ensure!(
                ws.notifications
                    .latest()
                    .is_some_and(|toast| toast.matches_message(
                        crate::grid::render::MessageLevel::Warning,
                        nanobug::i18n::text("shortcut_feedback.macro_events"),
                    ))
            );
            keys(ws, window, cx, "0 x")?;
            ensure!(ws.projects.active().editor.vim().doc.text == "bcd");
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_macro_navigation_and_explicit_undo_boundaries() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, window, cx| -> Result<()> {
            let original = ws.projects.active().editor.vim().doc.path.clone().unwrap();
            let second = original.with_file_name("other.txt");
            std::fs::write(&second, "second")?;
            let mut bindings = defaults();
            bindings.push(Binding::new(Layer::User, "F8", "buffer.pin")?);
            ws.replace_keymap(Keymap::new(bindings), cx);
            keys(ws, window, cx, "q a x f8 x q u u 0")?;
            let mut bindings = defaults();
            bindings.push(
                Binding::new(Layer::User, "F8", "file.open")?
                    .args(json!({"path":second,"mode":"jump"})),
            );
            ws.replace_keymap(Keymap::new(bindings), cx);
            let mut execute = |ws: &mut Workspace, id: &str, args| {
                ws.execute_command(id, args, Call::user(Source::Menu), window, cx)
                    .into_ready()
                    .expect("inline")
            };
            execute(ws, "vim.macro.play", json!({"register":"a"}))?;
            let matches = |ws: &Workspace, first: &str, second: &str| {
                let editor = &ws.projects.active().editor;
                editor.buffers()[0].vim.doc.text == first && editor.vim().doc.text == second
            };
            ensure!(
                matches(ws, "bcd", "econd"),
                "did not follow the macro's own navigation"
            );
            execute(ws, "workspace.undo_group", json!({}))?;
            ensure!(matches(ws, "abcd", "second"));
            execute(ws, "workspace.redo_group", json!({}))?;
            ensure!(matches(ws, "bcd", "econd"));
            execute(ws, "workspace.undo_group", json!({}))?;
            keys(ws, window, cx, "q b x x u x q u u 0")?;
            ensure!(matches(ws, "abcd", "second"));
            keys(ws, window, cx, "shift-2 b")?;
            ensure!(
                matches(ws, "abcd", "econd"),
                "u must undo the previous segment"
            );
            keys(ws, window, cx, "u")?;
            ensure!(matches(ws, "abcd", "second"));
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_macro_default_budgets_count_nested_and_repeated_input_and_preserve_undo() -> Result<()> {
    run_key_test(async move |handle, app| {
        let job = handle.update(app, |ws, window, cx| -> Result<_> {
            keys(ws, window, cx, "q a i")?;
            ws.commit_text("!", window, cx);
            keys(ws, window, cx, "escape shift-2 a h q u 0")?;
            Ok(ws.execute_command(
                "vim.macro.play",
                json!({"register":"a"}),
                Call::user(Source::Keyboard),
                window,
                cx,
            ))
        })??;
        ensure!(
            job.wait_guarded()
                .await
                .is_err_and(|e| e.code == "macro_depth")
        );
        let job = handle.update(app, |ws, window, cx| -> Result<_> {
            ensure!(
                ws.projects.active().editor.vim().doc.text == format!("{}abcd", "!".repeat(16))
            );
            // Vim clamps a single prefix at 10,000. Use a two-event body
            // to exercise the independent playback limit on both sides.
            keys(ws, window, cx, "u q b l h q 5 0 0 0")?;
            ensure!(ws.projects.active().editor.vim().doc.text == "abcd");
            Ok(ws.execute_command(
                "vim.macro.play",
                json!({"register":"b"}),
                Call::user(Source::Keyboard),
                window,
                cx,
            ))
        })??;
        job.wait_guarded().await?;
        let job = handle.update(app, |ws, window, cx| -> Result<_> {
            keys(ws, window, cx, "0 5 0 0 1")?;
            Ok(ws.execute_command(
                "vim.macro.play",
                json!({"register":"b"}),
                Call::user(Source::Keyboard),
                window,
                cx,
            ))
        })??;
        ensure!(
            job.wait_guarded()
                .await
                .is_err_and(|e| e.code == "macro_events")
        );
        Ok(())
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_macro_visual_lines_and_special_last_register_keep_vim_semantics() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, window, cx| -> Result<()> {
            keys(ws, window, cx, "i")?;
            ws.commit_text("aa\naa\n", window, cx);
            keys(
                ws,
                window,
                cx,
                "escape g g 0 q a x q u 0 shift-v j shift-2 a",
            )?;
            ensure!(
                ws.projects.active().editor.vim().doc.text == "a\na\nabcd",
                "linewise replay failed: {:?}",
                ws.projects.active().editor.vim().doc.text
            );
            keys(ws, window, cx, "u")?;
            ensure!(ws.projects.active().editor.vim().doc.text == "aa\naa\nabcd");
            keys(ws, window, cx, "g g 0 shift-;")?;
            ws.commit_text("s/a/A/", window, cx);
            keys(ws, window, cx, "enter j shift-2 shift-; j shift-2 shift-2")?;
            ensure!(
                ws.projects.active().editor.vim().doc.text == "Aa\nAa\nAbcd",
                "@@ after @: failed: {:?}",
                ws.projects.active().editor.vim().doc.text
            );
            Ok(())
        })?
    })
}
