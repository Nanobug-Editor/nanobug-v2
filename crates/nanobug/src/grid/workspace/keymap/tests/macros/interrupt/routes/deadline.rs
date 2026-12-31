use super::*;

fn overlapping_operator(timeout: Duration) -> Result<Vec<Binding>> {
    let mut bindings = operator_bindings()?;
    let mut long = Binding::new(Layer::User, "d F7 F9", "execution.cancel")?.focus("editor");
    long.timeout = Some(timeout);
    bindings.push(long);
    Ok(bindings)
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_waiting_macro_replays_a_counted_multikey_motion_at_the_deadline() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            keys(ws, w, cx, "c c")?;
            ws.replace_text_in_range(None, "one two three four five", w, cx);
            keys(ws, w, cx, "escape 0")?;
            let motion = Binding::new(Layer::User, "F7 F8", "vim.motion.word_forward")?
                .focus("editor")
                .when(r#"vim.position == "operator""#)?;
            let mut long =
                Binding::new(Layer::User, "d 2 F7 F8 F9", "execution.cancel")?.focus("editor");
            long.timeout = Some(Duration::from_millis(30));
            // Keep the earlier shared prefix live. Only F8 has a short delay.
            let sibling = Binding::new(Layer::User, "d 2 F7 F6", "buffer.pin")?.focus("editor");
            let (job, pending) =
                play_until_pending(ws, w, cx, "q a l x q u 0 q b", [motion, long, sibling])?;
            keys(ws, w, cx, "d 2 f7 f8")?;
            ensure!(job.status() == Status::Running && !pending.is_cancelled());
            // A busy UI receives the next physical key before its queued timer.
            std::thread::sleep(Duration::from_millis(50));
            keys(ws, w, cx, "q")?;
            let editor = &ws.projects.active().editor;
            ensure!(
                editor.vim().doc.text == "three four five" && editor.register().text == "one two ",
                "d 2 F7 F8 left {:?}",
                editor.vim().doc.text
            );
            ensure!(job.status() == Status::Cancelled && pending.is_cancelled());
            pending.finish(Ok(()));
            check_recorded_keys(ws, &["d", "2", "F7", "F8", "<timeout>"])?;
            keys(ws, w, cx, "u 0 shift-2 b")?;
            ensure!(ws.projects.active().editor.vim().doc.text == "three four five");
            keys(ws, w, cx, ".")?;
            ensure!(ws.projects.active().editor.vim().doc.text == "five");
            keys(ws, w, cx, "u u 0 2 d 2 f7 f8")?;
            ws.expire_registered_prefix(Instant::now() + Duration::from_secs(4), w, cx);
            ensure!(ws.projects.active().editor.vim().doc.text == "five");
            keys(ws, w, cx, "u 0 d 2 w")?;
            ensure!(ws.projects.active().editor.vim().doc.text == "three four five");
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_operator_deadline_hint_lets_the_user_choose_the_short_action() -> Result<()> {
    run_key_test(async move |handle, app| {
        let delay = nanobug::i18n::format("shortcut_feedback.timeout", &[("ms", &4000)]);
        for busy in [false, true] {
            let job = handle.update(app, |ws, w, cx| -> Result<_> {
                let mut bindings = defaults();
                bindings.extend(overlapping_operator(Duration::from_secs(4))?);
                ws.replace_keymap(Keymap::new(bindings), cx);
                let job = busy.then(|| background_job(ws));
                keys(ws, w, cx, "d f7")?;
                Ok(job)
            })??;
            native_test::wait_for_hint(handle, app).await?;
            let position = handle.update(app, |ws, _, cx| -> Result<_> {
                let area = ws.sequence_hint_area().unwrap();
                let title = ws.command_title("vim.motion.word_forward").unwrap();
                let panel = ws.popup_panel.read(cx);
                let rows: Vec<_> = (0..area.h).map(|y| panel.row_labels(y)).collect();
                ensure!(
                    rows.iter()
                        .any(|row| row.first().is_some_and(|s| s == "F9")),
                    "{rows:?}"
                );
                let row = rows.iter().position(|row| {
                    row.first() == Some(&delay) && row.last().is_some_and(|name| name == title)
                });
                ensure!(row.is_some(), "missing short action in {rows:?}");
                Ok(ws
                    .metrics
                    .at(area.x as f32 + 3.5, (area.y + row.unwrap()) as f32 + 0.5))
            })??;
            native_test::click(handle, app, position)?;
            handle.update(app, |ws, w, cx| -> Result<()> {
                let editor = &ws.projects.active().editor;
                ensure!(editor.vim().doc.text.is_empty() && editor.register().text == "abcd");
                ensure!(job.is_none_or(|job| !job.is_cancelled()));
                ws.running_shells.clear();
                keys(ws, w, cx, "u 0")?;
                ensure!(ws.projects.active().editor.vim().doc.text == "abcd");
                Ok(())
            })??;
        }
        Ok(())
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_waiting_macro_keeps_its_selected_register_out_of_the_live_operator() -> Result<()> {
    run_key_test(async move |handle, app| {
        let (job, pending) = handle.update(app, |ws, w, cx| -> Result<_> {
            keys(ws, w, cx, "shift-' b y l")?;
            let waiting =
                play_until_pending(ws, w, cx, "q a shift-' b l x q u 0", operator_bindings()?)?;
            let vim = ws.projects.active().editor.vim();
            ensure!(
                vim.awaiting_key()
                    && vim.command_position() == "command"
                    && !vim.has_command_count()
            );
            ensure!(
                vim.doc.cursor == 0 && vim.doc.text == "abcd",
                "playback started at {} on {:?}",
                vim.doc.cursor,
                vim.doc.text
            );
            keys(ws, w, cx, "d")?;
            Ok(waiting)
        })??;
        let rows = native_test::response_hint_rows(handle, app).await?;
        handle.update(app, |ws, w, cx| -> Result<()> {
            let title = ws.command_title("vim.motion.word_forward").unwrap();
            ensure!(
                rows.iter()
                    .any(|row| row.contains("F7") && row.contains(title)),
                "{rows:?}"
            );
            keys(ws, w, cx, "f7")?;
            ensure!(
                job.status() == Status::Cancelled && pending.is_cancelled(),
                "the live F7 was advertised but the macro kept its selected register"
            );
            pending.finish(Ok(()));
            let editor = &ws.projects.active().editor;
            ensure!(
                editor.vim().doc.text.is_empty() && editor.register().text == "abcd",
                "text {:?}, register {:?}, slot {:?}, awaiting {}",
                editor.vim().doc.text,
                editor.register().text,
                editor.vim().command_position(),
                editor.vim().awaiting_key()
            );
            keys(ws, w, cx, "shift-' b p")?;
            ensure!(
                ws.projects.active().editor.vim().doc.text == "a",
                "live delete inherited register b"
            );
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_operator_deadline_records_and_replays_the_user_gesture_with_or_without_a_job()
-> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            keys(ws, w, cx, "c c")?;
            ws.replace_text_in_range(None, "one two three", w, cx);
            keys(ws, w, cx, "escape 0")?;
            let mut bindings = defaults();
            bindings.extend(overlapping_operator(Duration::from_secs(4))?);
            ws.replace_keymap(Keymap::new(bindings), cx);
            for busy in [false, true] {
                let job = busy.then(|| background_job(ws));
                keys(ws, w, cx, "q b 2 d f7")?;
                ensure!(ws.projects.active().editor.vim().doc.text == "one two three");
                ws.expire_registered_prefix(Instant::now() + Duration::from_secs(8), w, cx);
                let editor = &ws.projects.active().editor;
                ensure!(
                    editor.vim().doc.text == "three" && editor.register().text == "one two ",
                    "2 d F7 left {:?}, busy={busy}",
                    editor.vim().doc.text
                );
                keys(ws, w, cx, "q")?;
                check_recorded_keys(ws, &["2", "d", "F7", "<timeout>"])?;
                keys(ws, w, cx, "u 0 shift-2 b")?;
                ensure!(ws.projects.active().editor.vim().doc.text == "three");
                keys(ws, w, cx, "u 0")?;
                ensure!(ws.projects.active().editor.vim().doc.text == "one two three");
                ensure!(job.is_none_or(|job| !job.is_cancelled()));
                ws.running_shells.clear();
            }
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_waiting_macro_yields_to_the_advertised_operator_at_its_deadline() -> Result<()> {
    run_key_test(async move |handle, app| {
        let (job, pending) = handle.update(app, |ws, w, cx| -> Result<_> {
            let waiting = play_until_pending(
                ws,
                w,
                cx,
                "q a l x q u 0 q b",
                overlapping_operator(Duration::from_secs(1))?,
            )?;
            keys(ws, w, cx, "d")?;
            Ok(waiting)
        })??;
        let rows = native_test::response_hint_rows(handle, app).await?;
        handle.update(app, |ws, w, cx| -> Result<()> {
            let title = ws.command_title("vim.motion.word_forward").unwrap();
            ensure!(
                rows.iter()
                    .any(|row| row.contains("F7") && row.contains(title)),
                "{rows:?}"
            );
            keys(ws, w, cx, "f7")?;
            ensure!(job.status() == Status::Running && !pending.is_cancelled());
            ensure!(ws.projects.active().editor.vim().doc.text == "abcd");
            Ok(())
        })??;
        let until = Instant::now() + Duration::from_secs(2);
        while job.status() == Status::Running {
            ensure!(
                Instant::now() < until,
                "d F7 timed out without taking over playback"
            );
            app.background_executor()
                .timer(Duration::from_millis(10))
                .await;
        }
        ensure!(job.status() == Status::Cancelled && pending.is_cancelled());
        pending.finish(Ok(()));
        handle.update(app, |ws, w, cx| -> Result<()> {
            let editor = &ws.projects.active().editor;
            ensure!(editor.vim().doc.text.is_empty() && editor.register().text == "abcd");
            ensure!(!editor.vim().awaiting_key() && ws.sequence_hint_area().is_none());
            keys(ws, w, cx, "q")?;
            check_recorded_keys(ws, &["d", "F7", "<timeout>"])?;
            keys(ws, w, cx, "u 0 shift-2 b")?;
            ensure!(ws.projects.active().editor.vim().doc.text.is_empty());
            keys(ws, w, cx, "u")?;
            ensure!(ws.projects.active().editor.vim().doc.text == "abcd");
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_operator_deadline_respects_its_owner_and_explicit_assignments() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            let mut bindings = defaults();
            bindings.extend(overlapping_operator(Duration::from_secs(4))?);
            let job = background_job(ws);
            let due = || Instant::now() + Duration::from_secs(10);
            for action in [
                "d f7 x",
                "d f7 escape",
                "focus",
                "replace",
                "mask",
                "override",
                "immediate",
            ] {
                let mut current = bindings.clone();
                match action {
                    "mask" => {
                        current.push(Binding::unbind(Layer::Session, "d F7")?.focus("editor"))
                    }
                    "override" | "immediate" => {
                        let mut pin =
                            Binding::new(Layer::Session, "d F7", "buffer.pin")?.focus("editor");
                        pin.immediate = action == "immediate";
                        current.push(pin);
                    }
                    _ => {}
                }
                ws.replace_keymap(Keymap::new(current), cx);
                if action.starts_with("d ") {
                    keys(ws, w, cx, action)?;
                } else {
                    keys(ws, w, cx, "d f7")?;
                }
                ensure!(
                    ws.projects.active().editor.buffer().pinned() == (action == "immediate"),
                    "{action}"
                );
                match action {
                    "focus" => ws.select_pane(Focus::Manager),
                    "replace" => ws.replace_keymap(Keymap::new(bindings.clone()), cx),
                    _ => {}
                }
                ws.expire_registered_prefix(due(), w, cx);
                if action == "focus" {
                    ws.select_pane(Focus::Editor);
                    ws.sync(w, cx);
                }
                let editor = &ws.projects.active().editor;
                ensure!(
                    editor.vim().doc.text == "abcd"
                        && !editor.vim().awaiting_key()
                        && !job.is_cancelled(),
                    "{action}"
                );
                ensure!(
                    editor.buffer().pinned() == matches!(action, "override" | "immediate"),
                    "{action}"
                );
                if editor.buffer().pinned() {
                    ws.execute_command(
                        "buffer.pin",
                        json!({"pinned":false}),
                        Call::user(Source::Menu),
                        w,
                        cx,
                    )
                    .into_ready()
                    .unwrap()?;
                }
            }
            ws.replace_keymap(Keymap::new(bindings), cx);
            keys(ws, w, cx, "d f7 f9")?;
            ws.expire_registered_prefix(due(), w, cx);
            ensure!(job.is_cancelled() && ws.projects.active().editor.vim().doc.text == "abcd");
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_waiting_macro_does_not_execute_a_short_action_on_mismatch_click_or_stop() -> Result<()> {
    run_key_test(async move |handle, app| {
        let (job, pending, other) = handle.update(app, |ws, w, cx| -> Result<_> {
            let other = background_job(ws);
            let (job, pending) =
                waiting_macro(ws, w, cx, overlapping_operator(Duration::from_secs(4))?)?;
            keys(ws, w, cx, "d f7 x d f7 escape d f7")?;
            ensure!(job.status() == Status::Running && !pending.is_cancelled());
            Ok((job, pending, other))
        })??;
        let rows = native_test::response_hint_rows(handle, app).await?;
        let position = handle.update(app, |ws, _, _| -> Result<_> {
            let delay = nanobug::i18n::format("shortcut_feedback.timeout", &[("ms", &4000)]);
            let title = ws.command_title("vim.motion.word_forward").unwrap();
            ensure!(rows.iter().any(|row| row.starts_with("F9")), "{rows:?}");
            let row = rows
                .iter()
                .position(|row| row.starts_with(&delay) && row.contains(title));
            ensure!(row.is_some(), "{rows:?}");
            let area = ws.sequence_hint_area().unwrap();
            Ok(ws
                .metrics
                .at(area.x as f32 + 3.5, (area.y + row.unwrap()) as f32 + 0.5))
        })??;
        native_test::click(handle, app, position)?;
        handle.update(app, |ws, w, cx| -> Result<()> {
            ensure!(job.status() == Status::Running && !pending.is_cancelled());
            keys(ws, w, cx, "f9")?;
            ensure!(job.status() == Status::Cancelled && pending.is_cancelled());
            pending.finish(Ok(()));
            ensure!(!other.is_cancelled() && ws.projects.active().editor.vim().doc.text == "abcd");
            keys(ws, w, cx, "d f7 ctrl-c")?;
            ws.expire_registered_prefix(Instant::now() + Duration::from_secs(8), w, cx);
            ensure!(other.is_cancelled() && ws.projects.active().editor.vim().doc.text == "abcd");
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_operator_deadline_consumes_the_short_action_before_a_late_tail_key() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            let mut bindings = overlapping_operator(Duration::from_millis(65))?;
            bindings.push(Binding::new(Layer::User, "F9", "buffer.pin")?.focus("editor"));
            let other = background_job(ws);
            let (job, pending) = waiting_macro(ws, w, cx, bindings)?;
            keys(ws, w, cx, "d f7")?;
            ensure!(job.status() == Status::Running && !pending.is_cancelled());
            std::thread::sleep(Duration::from_millis(90));
            keys(ws, w, cx, "f9")?;
            ensure!(job.status() == Status::Cancelled && pending.is_cancelled());
            pending.finish(Ok(()));
            let editor = &ws.projects.active().editor;
            ensure!(
                editor.vim().doc.text.is_empty()
                    && editor.buffer().pinned()
                    && !other.is_cancelled()
            );
            Ok(())
        })?
    })
}
