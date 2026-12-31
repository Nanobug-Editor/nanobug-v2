use super::*;

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_interrupt_waits_for_longer_bindings_and_preserves_ordinary_typeahead() -> Result<()> {
    use nanobug::commands::Status;
    run_key_test(async move |handle, app| {
        for complete in [true, false] {
            let job = handle.update(app, |ws, window, cx| -> Result<_> {
                let mut bindings = defaults();
                let mut stop = Binding::new(Layer::User, "F8 F9", "execution.cancel")?;
                stop.timeout = Some(Duration::from_millis(60));
                bindings.extend([stop, Binding::new(Layer::User, "F8 F9 F10", "buffer.pin")?]);
                ws.replace_keymap(Keymap::new(bindings), cx);
                let job = ws.execute_command(
                    "vim.wait",
                    json!({"millis": if complete { 50 } else { 600 }}),
                    Call::user(Source::Keyboard),
                    window,
                    cx,
                );
                keys(ws, window, cx, "x f8")?;
                key(ws, "f8", true, window, cx)?;
                keys(ws, window, cx, "f9")?;
                ensure!(
                    job.status() == Status::Running,
                    "short interrupt fired early"
                );
                if complete {
                    keys(ws, window, cx, "f10 l")?;
                }
                ensure!(!ws.projects.active().editor.buffer().pinned());
                Ok(job)
            })??;
            let result = job.wait_guarded().await;
            if complete {
                result?;
            } else {
                ensure!(
                    result.is_err_and(|e| e.status == Status::Cancelled),
                    "short interrupt did not fire on timeout"
                );
            }
            handle.update(app, |ws, window, cx| -> Result<()> {
                let editor = &ws.projects.active().editor;
                if complete {
                    ensure!(editor.buffer().pinned(), "the longer binding was lost");
                    ensure!(editor.vim().doc.text == "bcd" && editor.vim().doc.cursor == 1);
                    keys(ws, window, cx, "u 0")?;
                    ws.run_user_command(
                        "buffer.unpin",
                        json!({}),
                        Call::user(Source::Menu),
                        window,
                        cx,
                    );
                } else {
                    ensure!(editor.vim().doc.text == "abcd" && !editor.buffer().pinned());
                }
                Ok(())
            })??;
        }
        Ok(())
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_filter_cancellation_and_changed_targets_discard_late_output() -> Result<()> {
    use nanobug::commands::Status;
    run_key_test(async move |handle, app| {
        for (interrupt, expected) in [("f8", Status::Cancelled), ("x", Status::Unavailable)] {
            let job = handle.update(app, |ws, window, cx| -> Result<_> {
                let mut bindings = defaults();
                bindings.push(Binding::new(Layer::User, "F8", "execution.cancel")?);
                ws.replace_keymap(Keymap::new(bindings), cx);
                keys(ws, window, cx, "shift-;")?;
                ws.replace_text_in_range(None, "1!echo delayed", window, cx);
                let job = ws.execute_command(
                    "vim.prompt.submit",
                    json!({}),
                    Call::user(Source::Keyboard),
                    window,
                    cx,
                );
                if ws.command_prompt.is_some() {
                    keys(ws, window, cx, "y")?;
                }
                ensure!(job.status() == Status::Running && ws.command_prompt.is_none());
                // Even if cmd has already exited, the UI has not yet accepted its result.
                keys(ws, window, cx, interrupt)?;
                Ok(job)
            })??;
            let result = job.wait_guarded().await;
            ensure!(
                result.err().is_some_and(|error| error.status == expected),
                "{interrupt}"
            );
            handle.update(app, |ws, _, _| -> Result<()> {
                ensure!(
                    ws.projects.active().editor.vim().doc.text
                        == if interrupt == "f8" { "abcd" } else { "bcd" }
                );
                Ok(())
            })??;
        }
        Ok(())
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_ex_rebound_cancel_stops_sourced_sleep_and_disposes_typeahead() -> Result<()> {
    use nanobug::commands::Status;
    run_key_test(async move |handle, app| {
        for key in ["f8", "ctrl-c", "ctrl-break", "escape", "f8 f9"] {
            let job = handle.update(app, |ws, window, cx| -> Result<_> {
                let mut bindings = defaults();
                let binding = if key == "f8 f9" { "F8 F9" } else { "F8" };
                bindings.push(Binding::new(Layer::User, binding, "execution.cancel")?);
                ws.replace_keymap(Keymap::new(bindings), cx);
                keys(ws, window, cx, "shift-;")?;
                let script = ws
                    .projects
                    .active()
                    .editor
                    .vim()
                    .doc
                    .path
                    .as_ref()
                    .unwrap()
                    .with_file_name("stop.vim");
                std::fs::write(script, "sleep 3\nnormal! x\n")?;
                let input = if key == "escape" {
                    "sleep 3 | normal! x"
                } else {
                    "source stop.vim"
                };
                ws.replace_text_in_range(None, input, window, cx);
                let job = ws.execute_command(
                    "vim.prompt.submit",
                    json!({}),
                    Call::user(Source::Keyboard),
                    window,
                    cx,
                );
                ensure!(
                    job.status() == Status::Running && ws.editor_sleep.is_some(),
                    "{key}: {:?} {}",
                    job.status(),
                    ws.projects.active().status
                );
                keys(ws, window, cx, "x")?;
                keys(ws, window, cx, key)?;
                ensure!(ws.editor_sleep.is_none(), "sleep still active after {key}");
                Ok(job)
            })??;
            ensure!(job.wait_guarded().await.unwrap_err().status == Status::Cancelled);
            handle.update(app, |ws, _, _| -> Result<()> {
                ensure!(ws.projects.active().editor.vim().doc.text == "abcd");
                Ok(())
            })??;
        }
        Ok(())
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_macro_waits_for_consecutive_sourced_sleeps_before_releasing_input() -> Result<()> {
    use nanobug::commands::Status;
    run_key_test(async move |handle, app| {
        let job = handle.update(app, |ws, window, cx| -> Result<_> {
            let outer = ws
                .projects
                .active()
                .editor
                .vim()
                .doc
                .path
                .as_ref()
                .unwrap()
                .with_file_name("outer.vim");
            std::fs::write(&outer, "normal! 0\n")?;
            keys(ws, window, cx, "q a shift-;")?;
            ws.replace_text_in_range(None, "source outer.vim", window, cx);
            keys(ws, window, cx, "enter x q u 0")?;
            std::fs::write(
                outer.with_file_name("inner.vim"),
                "sleep 20m\ns/abcd/inner/\n",
            )?;
            std::fs::write(outer, "source inner.vim\nsleep 30m\ns/inner/outer/\n")?;
            let job = ws.execute_command(
                "vim.macro.play",
                json!({"register":"a"}),
                Call::user(Source::Keyboard),
                window,
                cx,
            );
            ensure!(job.status() == Status::Running && ws.editor_sleep.is_some());
            keys(ws, window, cx, "l")?;
            Ok(job)
        })??;
        job.wait_guarded().await?;
        handle.update(app, |ws, window, cx| -> Result<()> {
            let doc = &ws.projects.active().editor.vim().doc;
            ensure!(
                doc.text == "uter" && doc.cursor == 1,
                "{:?} at {}",
                doc.text,
                doc.cursor
            );
            keys(ws, window, cx, "u")?;
            ensure!(ws.projects.active().editor.vim().doc.text == "abcd");
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_ex_nested_shell_failure_stops_the_outer_script_unless_caught() -> Result<()> {
    use nanobug::commands::{Origin, Status};
    run_key_test(async move |handle, app| {
        for (script, expected, status) in [
            ("!exit /b 4", "abcd", Status::Denied),
            ("!exit /b 4", "abcd", Status::Failed),
            (
                "try\n!exit /b 4\ncatch\nnormal! x\nendtry",
                "d",
                Status::Success,
            ),
            ("silent! !exit /b 4", "cd", Status::Success),
        ] {
            let job = handle.update(app, |ws, window, cx| -> Result<_> {
                let root = ws
                    .projects
                    .active()
                    .editor
                    .vim()
                    .doc
                    .path
                    .as_ref()
                    .unwrap()
                    .parent()
                    .unwrap();
                std::fs::write(root.join("inner.vim"), format!("{script}\nnormal! x\n"))?;
                std::fs::write(root.join("outer.vim"), "source inner.vim\nnormal! x\n")?;
                keys(ws, window, cx, "shift-;")?;
                ws.replace_text_in_range(None, "source outer.vim", window, cx);
                let call = if status == Status::Denied {
                    Call::restricted(Origin::User(Source::Keyboard), ["edit.vim", "vim.source"])
                } else {
                    Call::user(Source::Keyboard)
                };
                let job = ws.execute_command("vim.prompt.submit", json!({}), call, window, cx);
                if ws.command_prompt.is_some() {
                    ensure!(status != Status::Denied);
                    keys(ws, window, cx, "y")?;
                    ensure!(ws.command_prompt.is_none());
                }
                Ok(job)
            })??;
            let result = job.wait_guarded().await;
            let state = result
                .err()
                .map_or(Status::Success, |failure| failure.status);
            ensure!(state == status, "{script:?}: {state:?}");
            handle.update(app, |ws, window, cx| -> Result<()> {
                ensure!(
                    ws.projects.active().editor.vim().doc.text == expected,
                    "{script:?}: {:?}",
                    ws.projects.active().editor.vim().doc.text
                );
                if expected == "d" {
                    keys(ws, window, cx, "u u u")?;
                    ensure!(ws.projects.active().editor.vim().doc.text == "abcd");
                }
                Ok(())
            })??;
        }
        Ok(())
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_macro_waits_for_nested_filter_and_undoes_the_full_script() -> Result<()> {
    use nanobug::commands::Status;
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, window, cx| -> Result<()> {
            let root = ws
                .projects
                .active()
                .editor
                .vim()
                .doc
                .path
                .as_ref()
                .unwrap()
                .parent()
                .unwrap();
            // Record a real script invocation and an independent edit. Replace the
            // script before replay, so no risk approval is cached by the recording.
            std::fs::write(root.join("outer.vim"), "normal! 0\n")?;
            keys(ws, window, cx, "q a shift-;")?;
            ws.replace_text_in_range(None, "source outer.vim", window, cx);
            keys(ws, window, cx, "enter x q u 0")?;
            ensure!(ws.projects.active().editor.vim().doc.text == "abcd");
            Ok(())
        })??;
        let job = handle.update(app, |ws, window, cx| -> Result<_> {
            let root = ws
                .projects
                .active()
                .editor
                .vim()
                .doc
                .path
                .as_ref()
                .unwrap()
                .parent()
                .unwrap();
            std::fs::write(
                root.join("inner.vim"),
                "1!echo filtered\ns/filtered/inner/\n",
            )?;
            std::fs::write(root.join("outer.vim"), "source inner.vim\ns/inner/outer/\n")?;
            let job = ws.execute_command(
                "vim.macro.play",
                json!({"register":"a"}),
                Call::user(Source::Keyboard),
                window,
                cx,
            );
            ensure!(
                job.status() == Status::Running && ws.command_prompt.is_some(),
                "expected filter approval, got {:?}",
                job.status()
            );
            ensure!(ws.projects.active().editor.vim().doc.text == "abcd");
            keys(ws, window, cx, "y")?;
            Ok(job)
        })??;
        job.wait_guarded().await?;
        handle.update(app, |ws, window, cx| -> Result<()> {
            ensure!(ws.projects.active().editor.vim().doc.text == "uter");
            keys(ws, window, cx, "u")?;
            ensure!(ws.projects.active().editor.vim().doc.text == "abcd");
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_ex_clipboard_always_waits_for_a_fresh_user_decision() -> Result<()> {
    use nanobug::commands::Status;
    run_key_test(async move |handle, app| {
        for (before, after, answer, status) in [
            ("abcd", "abcd", "escape", Status::Cancelled),
            ("abcd", "first", "y", Status::Success),
            ("first", "second", "y", Status::Success),
        ] {
            let job = handle.update(app, |ws, window, cx| -> Result<_> {
                cx.write_to_clipboard(ClipboardItem::new_string(format!("s/{before}/{after}/")));
                keys(ws, window, cx, "shift-;")?;
                ws.replace_text_in_range(None, "@+", window, cx);
                let job = ws.execute_command(
                    "vim.prompt.submit",
                    json!({}),
                    Call::user(Source::Keyboard),
                    window,
                    cx,
                );
                ensure!(
                    job.status() == Status::Running && ws.command_prompt.is_some(),
                    "confirmation {before}: {:?}",
                    job.status()
                );
                ensure!(ws.projects.active().editor.vim().doc.text == before);
                keys(ws, window, cx, answer)?;
                Ok(job)
            })??;
            match job.wait_guarded().await {
                Ok(_) => ensure!(status == Status::Success),
                Err(error) => ensure!(error.status == status, "{:?}", error.status),
            }
            handle.update(app, |ws, _, _| -> Result<()> {
                ensure!(ws.projects.active().editor.vim().doc.text == after);
                Ok(())
            })??;
        }
        Ok(())
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_ex_shell_requires_process_permission_before_start_and_reports_exit() -> Result<()> {
    use nanobug::commands::{Origin, Status};
    run_key_test(async move |handle, app| {
        let (job, marker) = handle.update(app, |ws, window, cx| -> Result<_> {
            let marker = ws
                .projects
                .active()
                .editor
                .vim()
                .doc
                .path
                .as_ref()
                .unwrap()
                .with_file_name("attempted.txt");
            keys(ws, window, cx, "shift-;")?;
            ws.replace_text_in_range(None, "!echo submitted>attempted.txt", window, cx);
            let denied = ws.execute_command(
                "vim.prompt.submit",
                json!({}),
                Call::restricted(Origin::User(Source::Keyboard), ["edit.vim"]),
                window,
                cx,
            );
            ensure!(denied.status() == Status::Denied, "{:?}", denied.status());
            ensure!(!marker.exists() && ws.command_prompt.is_none());
            keys(ws, window, cx, "shift-;")?;
            ws.replace_text_in_range(
                None,
                "!echo submitted>attempted.txt & exit /b 7",
                window,
                cx,
            );
            let job = ws.execute_command(
                "vim.prompt.submit",
                json!({}),
                Call::user(Source::Keyboard),
                window,
                cx,
            );
            ensure!(job.status() == Status::Running && ws.command_prompt.is_some());
            ensure!(!marker.exists());
            keys(ws, window, cx, "y")?;
            Ok((job, marker))
        })??;
        ensure!(job.wait_guarded().await.unwrap_err().status == Status::Failed);
        ensure!(std::fs::read_to_string(marker)?.trim() == "submitted");
        Ok(())
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_ex_nested_write_waits_for_confirmation_and_all_script_frames() -> Result<()> {
    use nanobug::commands::Status;
    run_key_test(async move |handle, app| {
        let (job, file) = handle.update(app, |ws, window, cx| -> Result<_> {
            let file = ws.projects.active().editor.vim().doc.path.clone().unwrap();
            let root = file.parent().unwrap();
            std::fs::write(root.join("inner.vim"), "write!\ns/b/B/\n")?;
            std::fs::write(root.join("outer.vim"), "source inner.vim\ns/B/Z/\n")?;
            keys(ws, window, cx, "x shift-;")?;
            ws.replace_text_in_range(None, "source outer.vim", window, cx);
            let job = ws.execute_command(
                "vim.prompt.submit",
                json!({}),
                Call::user(Source::Keyboard),
                window,
                cx,
            );
            ensure!(ws.command_prompt.is_some());
            ensure!(job.status() == Status::Running, "{:?}", job.status());
            ensure!(ws.projects.active().editor.vim().doc.text == "bcd");
            ensure!(std::fs::read_to_string(&file)? == "abcd");
            keys(ws, window, cx, "y")?;
            Ok((job, file))
        })??;
        job.wait_guarded().await?;
        ensure!(std::fs::read_to_string(file)? == "bcd");
        ensure!(
            handle.update(app, |ws, _, _| ws.projects.active().editor.vim().doc.text
                == "Zcd")?
        );
        Ok(())
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_macro_waits_for_fresh_answers_and_rejects_cancelled_input() -> Result<()> {
    use nanobug::commands::Status;
    run_key_test(async move |handle, app| {
        let job = handle.update(app, |ws, window, cx| -> Result<_> {
            let mut bindings = defaults();
            bindings.push(Binding::new(Layer::User, "F8", "edit.replace_selection")?);
            ws.replace_keymap(Keymap::new(bindings), cx);
            keys(ws, window, cx, "q a f8")?;
            ensure!(ws.command_prompt.is_some());
            ws.replace_text_in_range(None, "old", window, cx);
            keys(ws, window, cx, "enter 0 x q u u")?;
            ensure!(ws.projects.active().editor.vim().doc.text == "abcd");
            let job = ws.execute_command(
                "vim.macro.play",
                json!({"register":"a"}),
                Call::user(Source::Menu),
                window,
                cx,
            );
            ensure!(
                job.status() == Status::Running && ws.command_prompt.is_some(),
                "macro did not wait: {:?}",
                job.status()
            );
            ensure!(ws.projects.active().editor.vim().doc.text == "abcd");
            ws.replace_text_in_range(None, "new", window, cx);
            keys(ws, window, cx, "enter")?;
            Ok(job)
        })??;
        job.wait_guarded().await?;
        let cancelled = handle.update(app, |ws, window, cx| -> Result<_> {
            ensure!(ws.projects.active().editor.vim().doc.text == "ewabcd");
            keys(ws, window, cx, "u")?;
            ensure!(ws.projects.active().editor.vim().doc.text == "abcd");
            let job = ws.execute_command(
                "vim.macro.play",
                json!({"register":"a"}),
                Call::user(Source::Menu),
                window,
                cx,
            );
            ensure!(job.status() == Status::Running && ws.command_prompt.is_some());
            keys(ws, window, cx, "escape")?;
            Ok(job)
        })??;
        ensure!(cancelled.wait_guarded().await.unwrap_err().status == Status::Cancelled);
        ensure!(
            handle.update(app, |ws, _, _| ws.projects.active().editor.vim().doc.text
                == "abcd")?
        );
        Ok(())
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_macro_substitute_confirmation_requires_a_human_and_groups_the_answer() -> Result<()> {
    use nanobug::commands::Status;
    run_key_test(async move |handle, app| {
        let job = handle.update(app, |ws, window, cx| -> Result<_> {
            keys(ws, window, cx, "q a shift-;")?;
            ws.replace_text_in_range(None, "s/a/A/c", window, cx);
            keys(ws, window, cx, "enter y l x q u u 0")?;
            ensure!(ws.projects.active().editor.vim().doc.text == "abcd");
            let mut bindings = defaults();
            bindings.push(Binding::new(Layer::User, "F8 F9", "execution.cancel")?);
            ws.replace_keymap(Keymap::new(bindings), cx);
            let job = ws.execute_command(
                "vim.macro.play",
                json!({"register":"a"}),
                Call::user(Source::Menu),
                window,
                cx,
            );
            ensure!(
                job.status() == Status::Running
                    && ws
                        .projects
                        .active()
                        .editor
                        .vim()
                        .substitute_confirmation_active(),
                "macro did not await confirmation: {:?}",
                job.status()
            );
            ensure!(ws.projects.active().editor.vim().doc.text == "abcd");
            keys(ws, window, cx, "f8 y")?;
            let vim = ws.projects.active().editor.vim();
            ensure!(
                job.status() == Status::Running
                    && vim.substitute_confirmation_active()
                    && vim.doc.text == "abcd",
                "the suffix of an invalid sequence answered a substitution"
            );
            keys(ws, window, cx, "y")?;
            Ok(job)
        })??;
        job.wait_guarded().await?;
        handle.update(app, |ws, window, cx| -> Result<_> {
            ensure!(ws.projects.active().editor.vim().doc.text == "Acd");
            keys(ws, window, cx, "u")?;
            ensure!(ws.projects.active().editor.vim().doc.text == "abcd");
            let job = ws.execute_command(
                "vim.macro.play",
                json!({"register":"a"}),
                Call::user(Source::Menu),
                window,
                cx,
            );
            ensure!(job.status() == Status::Running);
            keys(ws, window, cx, "escape")?;
            ensure!(
                job.status() == Status::Cancelled
                    && ws.projects.active().editor.vim().doc.text == "abcd"
            );
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_macro_stops_only_its_own_pending_operation_and_undoes_partial_work() -> Result<()> {
    use gpui::{MouseButton, MouseDownEvent, point, px};
    use nanobug::commands::{Definition, NoArgs, Risk, Status, TargetKind};
    use std::sync::{Arc, mpsc};
    run_key_test(async move |handle, app| {
        let (send, receive) = mpsc::channel();
        let unrelated = handle.update(app, |ws, window, cx| -> Result<_> {
            // Hold an external completion at a deterministic time boundary.
            Arc::make_mut(&mut ws.command_registry).register_named::<NoArgs, ()>(
                "timer.await",
                Definition::new("Wait for clock", TargetKind::Document).risk(Risk::Low),
                |_, _, _| Ok(()),
                move |_, _, inv, _| {
                    let (job, finish) = inv.pending();
                    send.send(finish).unwrap();
                    job
                },
            )?;
            let mut bindings = defaults();
            bindings.push(Binding::new(Layer::User, "F8", "buffer.pin")?);
            ws.replace_keymap(Keymap::new(bindings), cx);
            keys(ws, window, cx, "q a x x f8 x q u u u 0")?;
            let mut bindings = defaults();
            bindings.push(Binding::new(Layer::User, "F8", "timer.await")?);
            bindings.push(Binding::new(Layer::User, "F11", "execution.cancel")?);
            bindings.push(Binding::new(Layer::User, "F9 F10", "execution.cancel")?);
            ws.replace_keymap(Keymap::new(bindings), cx);
            Ok(ws.execute_command(
                "timer.await",
                json!({}),
                Call::user(Source::Menu),
                window,
                cx,
            ))
        })??;
        let other = receive.try_recv()?;
        for stop in [
            "ctrl-c",
            "ctrl-break",
            "f11",
            "f9 f10",
            "command",
            "button",
            "caller",
        ] {
            let job = handle.update(app, |ws, window, cx| -> Result<_> {
                let job = ws.execute_command(
                    "vim.macro.play",
                    json!({"register":"a"}),
                    Call::user(Source::Keyboard),
                    window,
                    cx,
                );
                ensure!(
                    job.status() == Status::Running
                        && ws.projects.active().editor.vim().doc.text == "cd"
                );
                match stop {
                    "f11" => {
                        key(ws, "f11", true, window, cx)?;
                        ensure!(
                            job.status() == Status::Running,
                            "a held cancel interrupted a new job"
                        );
                        keys(ws, window, cx, "f11")?;
                    }
                    "f9 f10" => {
                        keys(ws, window, cx, "f9")?;
                        ensure!(
                            job.status() == Status::Running,
                            "interrupted on a partial key"
                        );
                        keys(ws, window, cx, "f10")?;
                    }
                    "command" => {
                        ws.execute_command(
                            "execution.cancel",
                            json!({}),
                            Call::user(Source::Menu),
                            window,
                            cx,
                        )
                        .into_ready()
                        .unwrap()?;
                    }
                    "button" => {
                        let label = ws.footer_panel.read(cx).row_labels(0).join("");
                        ensure!(
                            label.contains("Stop") || label.contains("停止"),
                            "no stop button {label:?}"
                        );
                        let area = ws.footer_bounds();
                        ws.mouse_down(
                            &MouseDownEvent {
                                button: MouseButton::Left,
                                click_count: 1,
                                position: point(
                                    area.right() - px(4. * ws.metrics.cw),
                                    area.center().y,
                                ),
                                ..Default::default()
                            },
                            window,
                            cx,
                        );
                    }
                    "caller" => {
                        ensure!(job.cancel());
                    }
                    _ => keys(ws, window, cx, stop)?,
                }
                Ok(job)
            })??;
            let pending = receive.try_recv()?;
            let until = Instant::now() + Duration::from_secs(2);
            while job.status() == Status::Running {
                ensure!(Instant::now() < until, "{stop} did not stop pending work");
                app.background_executor()
                    .timer(Duration::from_millis(10))
                    .await;
            }
            ensure!(
                pending.is_cancelled() && job.status() == Status::Cancelled,
                "{stop}: {:?}",
                job.status()
            );
            pending.finish(Ok(()));
            ensure!(!other.is_cancelled());
            handle.update(app, |ws, window, cx| -> Result<()> {
                ensure!(ws.projects.active().editor.vim().doc.text == "cd");
                keys(ws, window, cx, "u")?;
                ensure!(ws.projects.active().editor.vim().doc.text == "abcd");
                Ok(())
            })??;
        }
        other.finish(Ok(()));
        unrelated.wait_guarded().await?;
        Ok(())
    })
}

#[test]
#[ignore = "posts VK_CANCEL only to the isolated offscreen workspace"]
fn native_macro_long_repeat_yields_to_real_win32_ctrl_break() -> Result<()> {
    use gpui::AppContext;
    use nanobug::commands::Status;
    use windows_sys::Win32::UI::{
        Input::KeyboardAndMouse::VK_CANCEL,
        WindowsAndMessaging::{PostMessageW, WM_KEYDOWN, WM_KEYUP},
    };
    run_key_test(async move |handle, app| {
        let (hwnd, job) = handle.update(app, |ws, window, cx| -> Result<_> {
            keys(ws, window, cx, "q a i")?;
            ws.commit_text("!", window, cx);
            keys(ws, window, cx, "escape q 1 0 0")?;
            let job = ws.execute_command(
                "vim.macro.play",
                json!({"register":"a"}),
                Call::user(Source::Keyboard),
                window,
                cx,
            );
            ensure!(
                job.status() == Status::Running,
                "counted macro monopolized the UI thread"
            );
            Ok((text::hwnd(window)?, job))
        })??;
        app.update_window(handle.into(), |_, window, cx| window.draw(cx).clear(cx))?;
        for (msg, flags) in [(WM_KEYDOWN, 1isize), (WM_KEYUP, 0xc0000001u32 as isize)] {
            ensure!(unsafe { PostMessageW(hwnd as _, msg, VK_CANCEL as usize, flags) } != 0);
        }
        let deadline = Instant::now() + Duration::from_secs(3);
        while job.status() == Status::Running {
            ensure!(Instant::now() < deadline, "Ctrl+Break did not arrive");
            app.background_executor()
                .timer(Duration::from_millis(10))
                .await;
        }
        ensure!(job.status() == Status::Cancelled);
        handle.update(app, |ws, window, cx| -> Result<()> {
            let length = ws.projects.active().editor.vim().doc.text.len();
            ensure!((6..105).contains(&length));
            keys(ws, window, cx, "u")?;
            ensure!(ws.projects.active().editor.vim().doc.text == "!abcd");
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_macro_async_success_failure_grants_deadline_and_focus_switch() -> Result<()> {
    use nanobug::commands::{Definition, Failure, NoArgs, Origin, Risk, Status, TargetKind};
    use std::sync::{Arc, mpsc};
    let temp = tempfile::tempdir()?;
    let data = temp.path().join("profile/data");
    std::fs::create_dir_all(&data)?;
    std::fs::write(
        data.join("settings.toml"),
        "[keymap]\nmacro_timeout_ms = 250\n",
    )?;
    run_config_test(temp.path(), async move |handle, app| {
        let (send, receive) = mpsc::channel();
        handle.update(app, |ws, window, cx| -> Result<()> {
            Arc::make_mut(&mut ws.command_registry).register_named::<NoArgs, ()>(
                "timer.await",
                Definition::new("Wait for clock", TargetKind::Document)
                    .risk(Risk::Low)
                    .permission("timer.await"),
                |_, _, _| Ok(()),
                move |_, _, inv, _| {
                    let (job, finish) = inv.pending();
                    send.send(finish).unwrap();
                    job
                },
            )?;
            let mut bindings = defaults();
            bindings.push(Binding::new(Layer::User, "F8", "buffer.pin")?);
            ws.replace_keymap(Keymap::new(bindings), cx);
            keys(ws, window, cx, "q a x f8 x q u u 0")?;
            let mut bindings = defaults();
            bindings.push(Binding::new(Layer::User, "F8", "timer.await")?);
            ws.replace_keymap(Keymap::new(bindings), cx);
            let restricted = Call::restricted(Origin::Macro, ["edit.vim"]);
            let denied = ws.execute_command(
                "vim.macro.play",
                json!({"register":"a"}),
                restricted,
                window,
                cx,
            );
            ensure!(denied.status() == Status::Denied && receive.try_recv().is_err());
            ensure!(ws.projects.active().editor.vim().doc.text == "bcd");
            keys(ws, window, cx, "u")?;
            Ok(())
        })??;
        for (case, expected) in [
            ("ok", Status::Success),
            ("busy_ui", Status::Success),
            ("late_completion", Status::Failed),
            ("error", Status::Failed),
            ("timeout", Status::Failed),
            ("stale", Status::Unavailable),
            ("switch", Status::Cancelled),
        ] {
            let job = handle.update(app, |ws, window, cx| -> Result<_> {
                let job = ws.execute_command(
                    "vim.macro.play",
                    json!({"register":"a"}),
                    Call::user(Source::Keyboard),
                    window,
                    cx,
                );
                ensure!(
                    job.status() == Status::Running
                        && ws.projects.active().editor.vim().doc.text == "bcd"
                );
                if case == "stale" {
                    ws.execute_command(
                        "vim.delete_char",
                        json!({}),
                        Call::background(["edit.vim"]),
                        window,
                        cx,
                    )
                    .into_ready()
                    .unwrap()?;
                } else if case == "switch" {
                    ws.projects.active_mut().focus_pane(Focus::Manager);
                    ws.sync(window, cx);
                    ws.projects.active_mut().focus_pane(Focus::Editor);
                    ws.sync(window, cx);
                }
                Ok(job)
            })??;
            let pending = receive.try_recv()?;
            match case {
                "ok" | "stale" => pending.finish(Ok(())),
                "busy_ui" | "late_completion" => {
                    // Keep the foreground task occupied past the configured 250 ms.
                    // In both cases the UI observes two ready futures on its first poll.
                    let until = Instant::now() + Duration::from_millis(250);
                    if case == "busy_ui" {
                        pending.finish(Ok(()));
                        std::thread::sleep(until.saturating_duration_since(Instant::now()));
                    } else {
                        std::thread::sleep(until.saturating_duration_since(Instant::now()));
                        pending.finish(Ok(()));
                    }
                }
                "error" => pending.finish(Err(Failure::failed("clock_failed"))),
                _ => {
                    let deadline = Instant::now() + Duration::from_secs(2);
                    while job.status() == Status::Running {
                        ensure!(Instant::now() < deadline, "still waiting after {case}");
                        app.background_executor()
                            .timer(Duration::from_millis(10))
                            .await;
                    }
                    ensure!(pending.is_cancelled());
                    pending.finish(Ok(()));
                }
            }
            let response = job.wait_guarded().await;
            ensure!(
                response
                    .as_ref()
                    .err()
                    .map_or(Status::Success, |e| e.status)
                    == expected,
                "unexpected response for {case}"
            );
            if matches!(case, "timeout" | "late_completion") {
                ensure!(response.is_err_and(|e| e.code == "macro_timeout"));
            }
            handle.update(app, |ws, window, cx| -> Result<()> {
                ensure!(
                    ws.projects.active().editor.vim().doc.text
                        == if matches!(case, "ok" | "busy_ui" | "stale") {
                            "cd"
                        } else {
                            "bcd"
                        }
                );
                if case == "stale" {
                    keys(ws, window, cx, "u")?;
                    ensure!(ws.projects.active().editor.vim().doc.text == "bcd");
                }
                keys(ws, window, cx, "u")?;
                ensure!(ws.projects.active().editor.vim().doc.text == "abcd");
                Ok(())
            })??;
        }
        Ok(())
    })
}
