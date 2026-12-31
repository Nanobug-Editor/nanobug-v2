mod routes;

use super::super::native_test;
use super::*;
use nanobug::commands::{Completion, Execution, Status};

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_background_stop_retires_delayed_actions_and_keeps_pending_text() -> Result<()> {
    check_stop_boundary("execution.cancel")
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_background_stop_keeps_ordinary_text_separate_during_replay() -> Result<()> {
    check_stop_boundary("buffer.pin")
}

fn check_stop_boundary(binding: &'static str) -> Result<()> {
    use gpui::{point, px};
    run_key_test(async move |handle, app| {
        for stop in ["ctrl-c", "ctrl-break", "button", "alt-s"] {
            let press_stop = |app: &mut gpui::AsyncApp| -> Result<()> {
                if stop == "button" {
                    let position = handle.update(app, |ws, _, _| {
                        let area = ws.footer_bounds();
                        point(area.right() - px(4. * ws.metrics.cw), area.center().y)
                    })?;
                    native_test::click(handle, app, position)
                } else {
                    handle.update(app, |ws, w, cx| key(ws, stop, false, w, cx))?
                }
            };
            let first = handle.update(app, |ws, w, cx| -> Result<_> {
                let mut map = defaults();
                let mut short = Binding::new(Layer::User, "F8", "buffer.pin")?;
                short.timeout = Some(Duration::from_millis(90));
                map.extend([
                    short,
                    Binding::new(Layer::User, "F8 F9", "execution.cancel")?,
                    Binding::new(Layer::User, "j j", binding)?.mode("insert"),
                ]);
                ws.replace_keymap(Keymap::new(map), cx);
                let first = super::super::background_job(ws);
                ws.sync(w, cx);
                keys(ws, w, cx, "f8")?;
                Ok(first)
            })??;
            press_stop(app)?;
            let next = handle.update(app, |ws, w, cx| -> Result<_> {
                ensure!(first.is_cancelled(), "{stop} was not received");
                let next = super::super::background_job(ws);
                if stop != "button" {
                    key(ws, stop, true, w, cx)?;
                }
                std::thread::sleep(Duration::from_millis(100));
                keys(ws, w, cx, "f9")?;
                ensure!(!next.is_cancelled(), "{stop} reached the next job");
                ensure!(
                    !ws.projects.active().editor.buffer().pinned(),
                    "{stop} left an active short command"
                );
                keys(ws, w, cx, "q a i j")?;
                ensure!(ws.projects.active().editor.vim().doc.text == "abcd");
                Ok(next)
            })??;
            press_stop(app)?;
            handle.update(app, |ws, w, cx| -> Result<()> {
                ensure!(
                    next.is_cancelled() && ws.projects.active().editor.vim().doc.text == "jabcd"
                );
                keys(ws, w, cx, "j escape q")?;
                ensure!(ws.projects.active().editor.vim().doc.text == "jjabcd");
                ws.running_shells.clear();
                let mut after = defaults();
                after.push(Binding::new(Layer::User, "j j", "buffer.pin")?.mode("insert"));
                ws.replace_keymap(Keymap::new(after), cx);
                keys(ws, w, cx, "u 0 shift-2 a")?;
                let editor = &ws.projects.active().editor;
                ensure!(
                    !editor.buffer().pinned() && editor.vim().doc.text == "jjabcd",
                    "lost input boundary after {stop} with {binding}, got {:?}",
                    editor.vim().doc.text
                );
                keys(ws, w, cx, "u 0")?;
                ensure!(ws.projects.active().editor.vim().doc.text == "abcd");
                Ok(())
            })??;
        }
        Ok(())
    })
}

// Hold a recorded operation at the same external completion boundary as an async command.
fn waiting_macro(
    ws: &mut Workspace,
    window: &mut Window,
    cx: &mut Context<Workspace>,
    extra: impl IntoIterator<Item = Binding>,
) -> Result<(Execution, Completion<()>)> {
    play_until_pending(ws, window, cx, "q a l x q u 0", extra)
}

fn waiting_insert(
    ws: &mut Workspace,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> Result<(Execution, Completion<()>)> {
    play_until_pending(
        ws,
        window,
        cx,
        "q a i left escape q",
        [
            Binding::new(Layer::User, "Left", "timer.await")?.mode("insert"),
            Binding::new(Layer::User, "j j", "execution.cancel")?.mode("insert"),
        ],
    )
}

fn play_until_pending(
    ws: &mut Workspace,
    window: &mut Window,
    cx: &mut Context<Workspace>,
    recording: &'static str,
    extra: impl IntoIterator<Item = Binding>,
) -> Result<(Execution, Completion<()>)> {
    use nanobug::commands::{Definition, NoArgs, Risk, TargetKind};
    use std::sync::{Arc, mpsc};
    let (send, receive) = mpsc::channel();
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
    keys(ws, window, cx, recording)?;
    let mut bindings = defaults();
    bindings.extend([
        Binding::new(Layer::User, "l", "timer.await")?,
        Binding::new(Layer::User, "F8 F9", "execution.cancel")?,
    ]);
    bindings.extend(extra);
    ws.replace_keymap(Keymap::new(bindings), cx);
    let job = ws.execute_command(
        "vim.macro.play",
        json!({"register":"a"}),
        Call::user(Source::Keyboard),
        window,
        cx,
    );
    Ok((job, receive.try_recv()?))
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_waiting_macro_records_the_real_ordinary_chord_for_later_rebinding() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, window, cx| -> Result<()> {
            let (job, pending) = play_until_pending(
                ws,
                window,
                cx,
                "q a l x q u 0 q b",
                [Binding::new(Layer::User, "F8 F10", "buffer.pin")?],
            )?;
            keys(ws, window, cx, "f8 x f8 f10 q")?;
            ensure!(job.status() == Status::Cancelled && pending.is_cancelled());
            pending.finish(Ok(()));
            ensure!(ws.projects.active().editor.buffer().pinned());
            ensure!(ws.projects.active().editor.vim().doc.text == "abcd");
            let mut keys_now = defaults();
            keys_now.push(Binding::new(Layer::User, "F8 F10", "vim.delete_char")?);
            ws.replace_keymap(Keymap::new(keys_now), cx);
            keys(ws, window, cx, "shift-2 b")?;
            ensure!(
                ws.projects.active().editor.vim().doc.text == "bcd",
                "playback did not use the newly bound chord"
            );
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_waiting_macro_records_text_and_its_mismatching_suffix_once() -> Result<()> {
    recorded_waiting_input(false)
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_waiting_macro_records_the_timeout_of_a_printable_stop() -> Result<()> {
    recorded_waiting_input(true)
}

fn check_recorded_keys(ws: &mut Workspace, expected: &[&str]) -> Result<()> {
    use nanobug::vim::MacroInput;
    let editor = &mut ws.projects.active_mut().editor;
    let mut frame = editor.take_macro_frame(Some('b')).unwrap();
    let mut recorded = Vec::new();
    while let Some(input) = editor.next_macro_input(&mut frame) {
        recorded.push(match input {
            MacroInput::Key(name, _) => name,
            MacroInput::HeldText { key, .. } => format!("<held {key}>"),
            MacroInput::Timeout => "<timeout>".into(),
            MacroInput::FlushText => "<flush>".into(),
            MacroInput::CancelPending => "<cancel>".into(),
            _ => anyhow::bail!("unexpected macro event"),
        });
    }
    ensure!(
        recorded == expected,
        "recorded {recorded:?}, expected {expected:?}"
    );
    Ok(())
}

fn recorded_waiting_input(expired: bool) -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            let mut stop = Binding::new(Layer::User, "j j", "execution.cancel")?.mode("insert");
            if expired {
                stop.timeout = Some(Duration::ZERO);
            }
            let (job, pending) = play_until_pending(
                ws,
                w,
                cx,
                "q a i left escape q q b l h",
                [
                    Binding::new(Layer::User, "Left", "timer.await")?.mode("insert"),
                    stop,
                ],
            )?;
            keys(ws, w, cx, "j right escape q")?;
            ensure!(job.status() == Status::Cancelled && pending.is_cancelled());
            pending.finish(Ok(()));
            let editor = &mut ws.projects.active_mut().editor;
            ensure!(editor.vim().doc.text == "jabcd" && editor.vim().mode == Mode::Normal);
            let mut expected = vec!["l", "h", "j"];
            if expired {
                expected.push("<timeout>");
            }
            expected.extend(["Right", "Escape"]);
            check_recorded_keys(ws, &expected)?;
            // Recreate the input mode supplied by the other macro. An ordinary
            // mismatch commits j before Right moves within that new revision.
            let mut original = defaults();
            original.extend([
                Binding::new(Layer::User, "l h", "vim.enter_insert")?.mode("normal"),
                Binding::new(Layer::User, "j j", "execution.cancel")?.mode("insert"),
            ]);
            ws.replace_keymap(Keymap::new(original), cx);
            keys(ws, w, cx, "u 0")?;
            ws.execute_command(
                "vim.macro.play",
                json!({"register":"b"}),
                Call::user(Source::Keyboard),
                w,
                cx,
            )
            .into_ready()
            .unwrap()?;
            let doc = &ws.projects.active().editor.vim().doc;
            ensure!(doc.text == "jabcd" && doc.cursor == 1);
            // Only a recorded timeout prevents the new j Right binding from running.
            let mut map = defaults();
            map.extend([
                Binding::new(Layer::User, "l h", "vim.enter_insert")?.mode("normal"),
                Binding::new(Layer::User, "j Right", "buffer.pin")?.mode("insert"),
            ]);
            ws.replace_keymap(Keymap::new(map), cx);
            keys(ws, w, cx, "u 0 shift-2 b")?;
            let editor = &ws.projects.active().editor;
            ensure!(editor.buffer().pinned() != expired);
            if expired {
                ensure!(editor.vim().doc.text == "jabcd");
                keys(ws, w, cx, "u")?;
            }
            ensure!(ws.projects.active().editor.vim().doc.text == "abcd");
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_waiting_macro_keeps_text_on_a_failed_printable_interrupt_prefix() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, window, cx| -> Result<()> {
            let (job, pending) = waiting_insert(ws, window, cx)?;
            ensure!(ws.accepts_native_text());
            keys(ws, window, cx, "j")?;
            ensure!(
                job.status() == Status::Running
                    && ws.projects.active().editor.vim().doc.text == "abcd"
            );
            keys(ws, window, cx, "right")?;
            ensure!(
                ws.projects.active().editor.vim().doc.text == "jabcd",
                "lost text while waiting for the printable interrupt"
            );
            ensure!(job.status() == Status::Cancelled && pending.is_cancelled());
            pending.finish(Ok(()));
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_waiting_macro_cannot_turn_printable_text_into_a_normal_mode_deletion() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, window, cx| -> Result<()> {
            let (job, pending) = waiting_insert(ws, window, cx)?;
            keys(ws, window, cx, "j x")?;
            ensure!(
                ws.accepts_native_text() && ws.projects.active().editor.vim().doc.text == "jabcd",
                "printable suffix escaped the insert target"
            );
            ws.replace_text_in_range(None, "x", window, cx);
            ensure!(job.status() == Status::Cancelled && pending.is_cancelled());
            pending.finish(Ok(()));
            keys(ws, window, cx, "escape")?;
            ensure!(ws.projects.active().editor.vim().doc.text == "jxabcd");
            keys(ws, window, cx, "u")?;
            ensure!(ws.projects.active().editor.vim().doc.text == "abcd");
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_waiting_macro_returns_pending_text_when_the_final_async_step_finishes() -> Result<()> {
    run_key_test(async move |handle, app| {
        let job = handle.update(app, |ws, window, cx| -> Result<_> {
            let (job, pending) = play_until_pending(
                ws,
                window,
                cx,
                "q a i escape q q b l h",
                [
                    Binding::new(Layer::User, "Escape", "timer.await")?.mode("insert"),
                    Binding::new(Layer::User, "j j", "execution.cancel")?.mode("insert"),
                ],
            )?;
            keys(ws, window, cx, "j")?;
            ensure!(
                job.status() == Status::Running
                    && ws.projects.active().editor.vim().doc.text == "abcd"
            );
            pending.finish(Ok(()));
            Ok(job)
        })??;
        // An incomplete printable prefix cannot cancel an already finished job.
        job.wait_guarded().await?;
        handle.update(app, |ws, w, cx| -> Result<()> {
            ensure!(
                ws.projects.active().editor.vim().doc.text == "jabcd",
                "lost user text at macro completion"
            );
            let mut map = defaults();
            map.extend([
                Binding::new(Layer::User, "l h", "vim.enter_insert")?.mode("normal"),
                Binding::new(Layer::User, "j j", "buffer.pin")?.mode("insert"),
            ]);
            ws.replace_keymap(Keymap::new(map), cx);
            keys(ws, w, cx, "j escape q")?;
            ensure!(ws.projects.active().editor.vim().doc.text == "jjabcd");
            check_recorded_keys(ws, &["l", "h", "j", "<flush>", "j", "Escape"])?;
            keys(ws, w, cx, "u 0 shift-2 b")?;
            let editor = &ws.projects.active().editor;
            ensure!(!editor.buffer().pinned() && editor.vim().doc.text == "jjabcd");
            keys(ws, w, cx, "u")?;
            ensure!(ws.projects.active().editor.vim().doc.text == "abcd");
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_waiting_macro_omits_the_completed_printable_stop() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            let (job, pending) = play_until_pending(
                ws,
                w,
                cx,
                "q a i left escape q q b l h",
                [
                    Binding::new(Layer::User, "Left", "timer.await")?.mode("insert"),
                    Binding::new(Layer::User, "j j", "execution.cancel")?.mode("insert"),
                ],
            )?;
            keys(ws, w, cx, "j j q")?;
            ensure!(job.status() == Status::Cancelled && pending.is_cancelled());
            pending.finish(Ok(()));
            ensure!(ws.projects.active().editor.vim().doc.text == "abcd");
            check_recorded_keys(ws, &["l", "h"])
        })?
    })
}

#[test]
#[ignore = "posts auto-repeat only to the isolated offscreen workspace"]
fn native_waiting_macro_printable_auto_repeat_does_not_complete_an_interrupt() -> Result<()> {
    use gpui::AppContext;
    use windows_sys::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_KEYDOWN, WM_KEYUP};
    run_key_test(async move |handle, app| {
        let (hwnd, job, pending) = handle.update(app, |ws, window, cx| -> Result<_> {
            let (job, pending) = play_until_pending(
                ws,
                window,
                cx,
                "q a i left escape q q b l h",
                [
                    Binding::new(Layer::User, "Left", "timer.await")?.mode("insert"),
                    Binding::new(Layer::User, "j j", "execution.cancel")?.mode("insert"),
                ],
            )?;
            Ok((text::hwnd(window)?, job, pending))
        })??;
        app.update_window(handle.into(), |_, window, cx| window.draw(cx).clear(cx))?;
        for (msg, flags) in [
            (WM_KEYDOWN, 1isize),
            (WM_KEYDOWN, 0x40000001),
            (WM_KEYDOWN, 0x40000001),
            (WM_KEYUP, 0xc0000001u32 as isize),
        ] {
            ensure!(unsafe { PostMessageW(hwnd as _, msg, b'J' as usize, flags) } != 0);
        }
        let deadline = Instant::now() + Duration::from_secs(3);
        loop {
            let (typing, actual) = handle.update(app, |ws, _, _| {
                (
                    ws.accepts_native_text(),
                    ws.projects
                        .active()
                        .editor
                        .vim()
                        .doc
                        .text
                        .to_ascii_lowercase(),
                )
            })?;
            ensure!(typing, "auto-repeat completed the stop binding");
            if actual == "jjjabcd" {
                break;
            }
            ensure!(Instant::now() < deadline, "held j produced {actual:?}");
            app.background_executor()
                .timer(Duration::from_millis(15))
                .await;
        }
        ensure!(job.status() == Status::Cancelled && pending.is_cancelled());
        pending.finish(Ok(()));
        handle.update(app, |ws, window, cx| -> Result<()> {
            keys(ws, window, cx, "escape q")?;
            let typed = ws.projects.active().editor.vim().doc.text.clone();
            check_recorded_keys(ws, &["l", "h", "j", "<held j>", "<held j>", "Escape"])?;
            let mut map = defaults();
            map.extend([
                Binding::new(Layer::User, "l h", "vim.enter_insert")?.mode("normal"),
                Binding::new(Layer::User, "j j", "buffer.pin")?.mode("insert"),
            ]);
            ws.replace_keymap(Keymap::new(map), cx);
            keys(ws, window, cx, "u 0")?;
            ws.execute_command(
                "vim.macro.play",
                json!({"register":"b"}),
                Call::user(Source::Keyboard),
                window,
                cx,
            )
            .into_ready()
            .unwrap()?;
            let editor = &ws.projects.active().editor;
            ensure!(
                !editor.buffer().pinned() && editor.vim().doc.text == typed,
                "held key replayed as {:?}, pinned {}",
                editor.vim().doc.text,
                editor.buffer().pinned()
            );
            keys(ws, window, cx, "u")?;
            ensure!(ws.projects.active().editor.vim().doc.text == "abcd");
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_waiting_macro_cannot_use_a_dead_key_to_complete_an_interrupt() -> Result<()> {
    use gpui::{KeyDownEvent, Keystroke};
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, window, cx| -> Result<()> {
            let (job, pending) = waiting_insert(ws, window, cx)?;
            keys(ws, window, cx, "j")?;
            ws.key_down(
                &KeyDownEvent {
                    keystroke: Keystroke {
                        key: "j".into(),
                        key_char: Some("ĵ".into()),
                        ..Default::default()
                    },
                    is_held: false,
                    prefer_character_input: true,
                },
                window,
                cx,
            );
            ensure!(
                ws.accepts_native_text(),
                "dead key matched the stop binding"
            );
            ws.replace_text_in_range(None, "ĵ", window, cx);
            ensure!(ws.projects.active().editor.vim().doc.text == "jĵabcd");
            ensure!(job.status() == Status::Cancelled && pending.is_cancelled());
            pending.finish(Ok(()));
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_waiting_macro_cannot_finish_a_physical_prefix_from_replay() -> Result<()> {
    run_key_test(async move |handle, app| {
        let (job, pending) = handle.update(app, |ws, window, cx| -> Result<_> {
            let (job, pending) = waiting_macro(
                ws,
                window,
                cx,
                [Binding::new(Layer::User, "F8 x", "buffer.pin")?],
            )?;
            keys(ws, window, cx, "f8")?;
            ensure!(job.status() == Status::Running);
            Ok((job, pending))
        })??;
        native_test::wait_for_hint(handle, app).await?;
        pending.finish(Ok(()));
        job.wait_guarded().await?;
        handle.update(app, |ws, window, cx| -> Result<()> {
            ensure!(ws.sequence_hint_area().is_none());
            let editor = &ws.projects.active().editor;
            ensure!(!editor.buffer().pinned() && editor.vim().doc.text == "bcd");
            keys(ws, window, cx, "x")?;
            let editor = &ws.projects.active().editor;
            ensure!(!editor.buffer().pinned() && editor.vim().doc.text == "cd");
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_waiting_macro_keeps_a_late_key_out_of_the_prompt_opened_at_expiry() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, window, cx| -> Result<()> {
            let mut short = Binding::new(Layer::User, "F8", "edit.replace_selection")?;
            short.timeout = Some(Duration::ZERO);
            let (job, pending) = waiting_macro(ws, window, cx, [short])?;
            keys(ws, window, cx, "f8 enter")?;
            ensure!(job.status() == Status::Cancelled && pending.is_cancelled());
            pending.finish(Ok(()));
            ensure!(ws.command_prompt.is_some() && ws.accepts_native_text());
            ws.replace_text_in_range(None, "中", window, cx);
            keys(ws, window, cx, "enter")?;
            ensure!(
                ws.command_prompt.is_none()
                    && ws.projects.active().editor.vim().doc.text == "中abcd"
            );
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_waiting_macro_discards_an_unfinished_interrupt_on_pane_change() -> Result<()> {
    run_key_test(async move |handle, app| {
        let (job, pending) = handle.update(app, |ws, window, cx| -> Result<_> {
            let (job, pending) = waiting_macro(
                ws,
                window,
                cx,
                [Binding::new(Layer::User, "F8 x", "buffer.pin")?],
            )?;
            keys(ws, window, cx, "f8")?;
            Ok((job, pending))
        })??;
        native_test::wait_for_hint(handle, app).await?;
        handle.update(app, |ws, window, cx| -> Result<()> {
            ws.projects.active_mut().focus_pane(Focus::Manager);
            ws.sync(window, cx);
            ensure!(ws.sequence_hint_area().is_none());
            ws.projects.active_mut().focus_pane(Focus::Editor);
            ws.sync(window, cx);
            ensure!(ws.sequence_hint_area().is_none());
            ensure!(job.status() == Status::Cancelled && pending.is_cancelled());
            pending.finish(Ok(()));
            keys(ws, window, cx, "x")?;
            let editor = &ws.projects.active().editor;
            ensure!(!editor.buffer().pinned() && editor.vim().doc.text == "bcd");
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_waiting_macro_shows_read_only_physical_candidates_until_takeover() -> Result<()> {
    use nanobug::i18n;
    run_key_test(async move |handle, app| {
        let (job, pending) = handle.update(app, |ws, window, cx| -> Result<_> {
            let mut short = Binding::new(Layer::User, "F8", "vim.delete_char")?;
            short.timeout = Some(Duration::from_millis(1000));
            let waiting = waiting_macro(
                ws,
                window,
                cx,
                [
                    short,
                    Binding::new(Layer::User, "F8 F10", "buffer.pin")?,
                    Binding::new(Layer::User, "F8 Ctrl+c", "edit.undo")?,
                ],
            )?;
            keys(ws, window, cx, "f8")?;
            ensure!(ws.sequence_hint_area().is_none() && waiting.0.status() == Status::Running);
            Ok(waiting)
        })??;
        let rows = native_test::response_hint_rows(handle, app).await?;
        let delay = i18n::format("shortcut_feedback.timeout", &[("ms", &1000)]);
        let position = handle.update(app, |ws, _, _| -> Result<_> {
            ensure!(
                rows[0].contains("F8") && rows[0].contains(&delay),
                "{rows:?}"
            );
            for (key, command) in [
                (delay.as_str(), "vim.delete_char"),
                ("F9", "execution.cancel"),
                ("F10", "buffer.pin"),
            ] {
                let title = ws.command_title(command).unwrap();
                ensure!(
                    rows.iter().any(|r| r.starts_with(key) && r.contains(title)),
                    "{key} {title}: {rows:?}"
                );
            }
            ensure!(!rows.concat().contains("Ctrl"));
            let area = ws.sequence_hint_area().unwrap();
            Ok(ws.metrics.at((area.x + 3) as f32, area.y as f32 + 1.5))
        })??;
        native_test::click(handle, app, position)?;
        handle.update(app, |ws, window, cx| -> Result<()> {
            ensure!(ws.sequence_hint_area().is_some() && job.status() == Status::Running);
            ensure!(!ws.projects.active().editor.buffer().pinned());
            keys(ws, window, cx, "escape")?;
            ensure!(ws.sequence_hint_area().is_none() && job.status() == Status::Running);
            keys(ws, window, cx, "f8")?;
            ensure!(
                ws.sequence_hint_area().is_none(),
                "stale hint bypassed opening delay"
            );
            Ok(())
        })??;
        native_test::wait_for_hint(handle, app).await?;
        handle.update(app, |ws, window, cx| -> Result<()> {
            keys(ws, window, cx, "f10")?;
            ensure!(
                ws.sequence_hint_area().is_none()
                    && job.status() == Status::Cancelled
                    && pending.is_cancelled()
            );
            let editor = &ws.projects.active().editor;
            ensure!(editor.buffer().pinned() && editor.vim().doc.text == "abcd");
            pending.finish(Ok(()));
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_waiting_macro_dispatches_the_whole_shared_interrupt_binding() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, window, cx| -> Result<()> {
            let (job, pending) = waiting_macro(
                ws,
                window,
                cx,
                [
                    Binding::new(Layer::User, "F8 F10", "buffer.pin")?,
                    Binding::new(Layer::User, "F10", "vim.delete_char")?,
                ],
            )?;
            keys(ws, window, cx, "f8")?;
            ensure!(job.status() == Status::Running && !pending.is_cancelled());
            keys(ws, window, cx, "f10")?;
            ensure!(job.status() == Status::Cancelled && pending.is_cancelled());
            let editor = &ws.projects.active().editor;
            ensure!(editor.buffer().pinned(), "lost F8 F10 during an async wait");
            ensure!(editor.vim().doc.text == "abcd", "replayed standalone F10");
            pending.finish(Ok(()));
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_waiting_macro_discards_an_invalid_interrupt_without_replaying_its_suffix() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, window, cx| -> Result<()> {
            let (job, pending) = waiting_macro(ws, window, cx, [])?;
            keys(ws, window, cx, "f8 x")?;
            ensure!(
                ws.projects.active().editor.vim().doc.text == "abcd",
                "invalid suffix deleted text"
            );
            ensure!(
                ws.notifications
                    .latest()
                    .is_some_and(|toast| toast.matches_message(
                        crate::grid::render::MessageLevel::Warning,
                        nanobug::i18n::text("shortcut_feedback.invalid"),
                    ))
            );
            keys(ws, window, cx, "f8 escape")?;
            ensure!(job.status() == Status::Running && !pending.is_cancelled());
            keys(ws, window, cx, "f8 f9")?;
            ensure!(job.status() == Status::Cancelled && pending.is_cancelled());
            pending.finish(Ok(()));
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_waiting_macro_runs_a_short_ordinary_binding_when_the_interrupt_expires() -> Result<()> {
    run_key_test(async move |handle, app| {
        let (job, pending) = handle.update(app, |ws, window, cx| -> Result<_> {
            let mut pin = Binding::new(Layer::User, "F8", "buffer.pin")?;
            pin.timeout = Some(Duration::from_millis(1000));
            let waiting = waiting_macro(ws, window, cx, [pin])?;
            keys(ws, window, cx, "f8")?;
            key(ws, "f8", true, window, cx)?;
            ensure!(waiting.0.status() == Status::Running);
            ensure!(!ws.projects.active().editor.buffer().pinned());
            Ok(waiting)
        })??;
        native_test::wait_for_hint(handle, app).await?;
        let until = Instant::now() + Duration::from_secs(2);
        while job.status() == Status::Running {
            ensure!(Instant::now() < until, "lost F8 at the interrupt deadline");
            app.background_executor()
                .timer(Duration::from_millis(10))
                .await;
        }
        ensure!(job.status() == Status::Cancelled && pending.is_cancelled());
        pending.finish(Ok(()));
        handle.update(app, |ws, _, _| -> Result<()> {
            let editor = &ws.projects.active().editor;
            ensure!(editor.buffer().pinned() && editor.vim().doc.text == "abcd");
            ensure!(ws.sequence_hint_area().is_none());
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_waiting_macro_keeps_an_ordinary_only_branch_until_its_last_key() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, window, cx| -> Result<()> {
            let (job, pending) = waiting_macro(
                ws,
                window,
                cx,
                [
                    Binding::new(Layer::User, "F8 F10 F11", "file.save")?,
                    Binding::new(Layer::User, "F10", "vim.delete_char")?,
                    Binding::new(Layer::User, "F11", "vim.delete_char")?,
                ],
            )?;
            let generation = ws.projects.active().editor.vim().doc.save_generation();
            keys(ws, window, cx, "f8 f10")?;
            key(ws, "f11", true, window, cx)?;
            ensure!(
                job.status() == Status::Running,
                "ordinary continuation was lost"
            );
            ensure!(ws.projects.active().editor.vim().doc.text == "abcd");
            keys(ws, window, cx, "f11")?;
            key(ws, "f11", true, window, cx)?;
            ensure!(job.status() == Status::Cancelled && pending.is_cancelled());
            let doc = &ws.projects.active().editor.vim().doc;
            ensure!(doc.save_generation() == generation + 1 && doc.text == "abcd");
            ensure!(std::fs::read_to_string(doc.path.as_ref().unwrap())? == "abcd");
            pending.finish(Ok(()));
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_waiting_macro_expires_an_unfinished_interrupt_without_answering_it() -> Result<()> {
    run_key_test(async move |handle, app| {
        let (job, pending) = handle.update(app, |ws, window, cx| -> Result<_> {
            let mut stop = Binding::new(Layer::User, "Ctrl+F8 F6", "execution.cancel")?;
            stop.timeout = Some(Duration::from_millis(45));
            let waiting = waiting_macro(ws, window, cx, [stop])?;
            keys(ws, window, cx, "ctrl-f8")?;
            Ok(waiting)
        })??;
        let until = Instant::now() + Duration::from_secs(2);
        while !handle.update(app, |ws, _, _| {
            ws.notifications.latest().is_some_and(|toast| {
                toast.matches_message(
                    crate::grid::render::MessageLevel::Warning,
                    nanobug::i18n::text("shortcut_feedback.expired"),
                )
            })
        })? {
            ensure!(Instant::now() < until, "missing interrupt timeout warning");
            app.background_executor()
                .timer(Duration::from_millis(10))
                .await;
        }
        handle.update(app, |ws, window, cx| -> Result<()> {
            ensure!(job.status() == Status::Running && !pending.is_cancelled());
            keys(ws, window, cx, "f8 f9")?;
            ensure!(job.status() == Status::Cancelled && pending.is_cancelled());
            pending.finish(Ok(()));
            Ok(())
        })?
    })
}
