//! An overdue toolbar action and its owning text prefix share the same timeline.
use super::*;

fn timed_map(command: &str, short: bool) -> Result<Keymap> {
    let mut bindings = paged_map()?.bindings().cloned().collect::<Vec<_>>();
    let mut control = Binding::new(Layer::User, "F8", command)?.modal("sequence");
    control.timeout = Some(Duration::from_millis(20));
    bindings.push(control);
    if short {
        let mut pin = Binding::new(Layer::User, "<Leader> b", "buffer.pin")?
            .mode("insert")
            .args(json!({"pinned": true}));
        pin.timeout = Some(Duration::from_millis(900));
        bindings.push(pin);
    }
    Ok(Keymap::new(bindings))
}

fn unpin(ws: &mut Workspace, w: &mut Window, cx: &mut Context<Workspace>) -> Result<()> {
    ws.execute_command(
        "buffer.pin",
        json!({"pinned":false}),
        Call::user(Source::Menu),
        w,
        cx,
    )
    .into_ready()
    .unwrap()?;
    ensure!(!ws.projects.active().editor.buffer().pinned());
    Ok(())
}

// Offset the start time of the same physical prefix in a single UI update,
// keeping the map, input owner and text intact. Neither timer can run here.
fn resume_until(ws: &mut Workspace, due: Instant) -> Result<()> {
    let context = ws.shortcut_context();
    let owner = &mut ws.keymap.resolver;
    let prefix = owner.prefix().unwrap().clone();
    ensure!(owner.resume_prefix(prefix, &context, due - owner.delay().unwrap()));
    ensure!(owner.deadline() == Some(due));
    Ok(())
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_text_prefix_late_page_timeout_preserves_the_outer_short_command() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            ws.replace_keymap(timed_map("sequence.page_down", true)?, cx);
            keys(ws, w, cx, "i space b")
        })??;
        native_test::wait_for_hint(handle, app).await?;
        handle.update(app, |ws, w, cx| -> Result<()> {
            check_page(ws, cx, 1)?;
            let due = ws.registered_hint().unwrap().deadline.unwrap();
            keys(ws, w, cx, "f8")?;
            ensure!(ws.keymap.hint_controls.deadline().unwrap() < due);
            // The window is busy. Neither timer runs before the outer shortcut is due.
            std::thread::sleep(due.saturating_duration_since(Instant::now()));
            ws.expire_sequence_deadlines(w, cx);
            let editor = &ws.projects.active().editor;
            ensure!(
                editor.buffer().pinned() && editor.vim().doc.text == "abcd",
                "late page left {:?}, pinned {}",
                editor.vim().doc.text,
                editor.buffer().pinned()
            );
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_text_prefix_late_back_expires_the_resumed_parent_before_the_next_key() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            let mut bindings = insert_map()?.bindings().cloned().collect::<Vec<_>>();
            let mut back = Binding::new(Layer::User, "F8", "sequence.back")?.modal("sequence");
            back.timeout = Some(Duration::from_millis(20));
            let mut parent = Binding::new(Layer::User, "<Leader>", "buffer.pin")?
                .mode("insert")
                .args(json!({"pinned": true}));
            parent.timeout = Some(Duration::from_millis(200));
            bindings.extend([
                back,
                Binding::new(Layer::User, "F8 F9", "sequence.cancel")?.modal("sequence"),
                parent,
            ]);
            ws.replace_keymap(Keymap::new(bindings), cx);
            keys(ws, w, cx, "q b i space b f8")?;
            let due = ws.keymap.hint_controls.deadline().unwrap() + Duration::from_millis(200);
            ensure!(due < ws.registered_hint().unwrap().deadline.unwrap());
            // The parent also became due while the back action waited for the UI.
            std::thread::sleep(due.saturating_duration_since(Instant::now()));
            keys(ws, w, cx, "escape q")?;
            let editor = &ws.projects.active().editor;
            ensure!(
                editor.buffer().pinned()
                    && editor.vim().doc.text == "abcd"
                    && editor.vim().mode == Mode::Normal,
                "late back left {:?}, pinned {}, mode {:?}",
                editor.vim().doc.text,
                editor.buffer().pinned(),
                editor.vim().mode
            );
            unpin(ws, w, cx)?;
            keys(ws, w, cx, "shift-2 b")?;
            let editor = &ws.projects.active().editor;
            ensure!(editor.buffer().pinned() && editor.vim().doc.text == "abcd");
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_sequence_cancel_must_expire_strictly_before_the_outer_binding() -> Result<()> {
    run_key_test(async move |handle, app| {
        for (input, typing) in [("i space b f8", true), ("space b f8", false)] {
            for offset in [-1, 0, 1] {
                handle.update(app, |ws, w, cx| -> Result<()> {
                    let mut bindings = timed_map("sequence.cancel", true)?
                        .bindings()
                        .cloned()
                        .collect::<Vec<_>>();
                    for sequence in ["<Leader> b", "<Leader> b F12"] {
                        bindings.push(
                            Binding::new(Layer::User, sequence, "buffer.pin")?
                                .mode("normal")
                                .args(json!({"pinned": true})),
                        );
                    }
                    ws.replace_keymap(Keymap::new(bindings), cx);
                    keys(ws, w, cx, input)?;
                    let control = ws.keymap.hint_controls.deadline().unwrap();
                    let step = Duration::from_millis(1);
                    let outer = match offset {
                        -1 => control - step,
                        0 => control,
                        _ => control + step,
                    };
                    resume_until(ws, outer)?;
                    std::thread::sleep(
                        control.max(outer).saturating_duration_since(Instant::now()),
                    );
                    ws.expire_sequence_deadlines(w, cx);
                    let editor = &ws.projects.active().editor;
                    let cancelled_text = offset > 0 && typing;
                    ensure!(
                        editor.buffer().pinned() == (offset <= 0)
                            && editor.vim().doc.text
                                == if cancelled_text { " babcd" } else { "abcd" }
                            && ws.registered_hint().is_none(),
                        "{input} at offset {offset} left {:?}, pinned {}",
                        editor.vim().doc.text,
                        editor.buffer().pinned()
                    );
                    if typing {
                        keys(ws, w, cx, "escape")?;
                    }
                    if cancelled_text {
                        keys(ws, w, cx, "u 0")?;
                    }
                    unpin(ws, w, cx)
                })??;
            }
        }
        Ok(())
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_text_prefix_late_page_without_a_short_binding_records_the_outer_timeout() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            ws.replace_keymap(timed_map("sequence.page_down", false)?, cx);
            keys(ws, w, cx, "q b i space b")
        })??;
        native_test::wait_for_hint(handle, app).await?;
        handle.update(app, |ws, w, cx| -> Result<()> {
            check_page(ws, cx, 1)?;
            keys(ws, w, cx, "f8")?;
            let due = ws.keymap.hint_controls.deadline().unwrap() + Duration::from_millis(1);
            resume_until(ws, due)?;
            std::thread::sleep(due.saturating_duration_since(Instant::now()));
            keys(ws, w, cx, "escape q")?;
            let editor = &ws.projects.active().editor;
            ensure!(!editor.buffer().pinned() && editor.vim().doc.text == " babcd");
            keys(ws, w, cx, "u 0")?;
            // Only an actual timeout, not a forced text flush, can pick up a new short binding.
            ws.replace_keymap(timed_map("sequence.page_down", true)?, cx);
            keys(ws, w, cx, "shift-2 b")?;
            let editor = &ws.projects.active().editor;
            ensure!(editor.buffer().pinned() && editor.vim().doc.text == "abcd");
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_text_prefix_early_page_keeps_the_original_timeout_and_replay() -> Result<()> {
    run_key_test(async move |handle, app| {
        for short in [true, false] {
            handle.update(app, |ws, w, cx| -> Result<()> {
                ws.replace_keymap(timed_map("sequence.page_down", short)?, cx);
                keys(ws, w, cx, "q b i space b")
            })??;
            native_test::wait_for_hint(handle, app).await?;
            let due = handle.update(app, |ws, w, cx| -> Result<_> {
                check_page(ws, cx, 1)?;
                let due = ws.registered_hint().unwrap().deadline.unwrap();
                keys(ws, w, cx, "f8")?;
                Ok(due)
            })??;
            // Give the scheduled control callback a turn before the outer timeout.
            while handle.update(app, |ws, _, cx| check_page(ws, cx, 2).is_err())? {
                ensure!(Instant::now() < due, "the early page did not appear");
                app.background_executor()
                    .timer(Duration::from_millis(10))
                    .await;
            }
            handle.update(app, |ws, w, cx| -> Result<()> {
                ensure!(ws.registered_hint().unwrap().deadline == Some(due));
                ws.expire_registered_prefix(due, w, cx);
                keys(ws, w, cx, "escape q")?;
                for replay in [false, true] {
                    if replay {
                        keys(ws, w, cx, "shift-2 b")?;
                    }
                    let editor = &ws.projects.active().editor;
                    ensure!(
                        editor.buffer().pinned() == short
                            && editor.vim().doc.text == if short { "abcd" } else { " babcd" }
                            && editor.vim().mode == Mode::Normal,
                        "short={short}, replay={replay} left {:?}, pinned {}",
                        editor.vim().doc.text,
                        editor.buffer().pinned()
                    );
                    if short {
                        unpin(ws, w, cx)?;
                    } else {
                        keys(ws, w, cx, "u 0")?;
                        ensure!(ws.projects.active().editor.vim().doc.text == "abcd");
                    }
                }
                Ok(())
            })??;
        }
        Ok(())
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_text_prefix_expiring_controls_cannot_follow_a_focus_change() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            ws.replace_keymap(timed_map("sequence.back", true)?, cx);
            keys(ws, w, cx, "i space b f8")?;
            let due = ws.keymap.hint_controls.deadline().unwrap();
            ws.select_pane(Focus::Manager);
            ws.sync(w, cx);
            std::thread::sleep(due.saturating_duration_since(Instant::now()));
            ws.expire_sequence_deadlines(w, cx);
            let project = ws.projects.active();
            ensure!(project.focus == Focus::Manager && ws.registered_hint().is_none());
            ensure!(!project.editor.buffer().pinned() && project.editor.vim().doc.text == " babcd");
            ws.select_pane(Focus::Editor);
            ws.sync(w, cx);
            keys(ws, w, cx, "space b f12 escape")?;
            let editor = &ws.projects.active().editor;
            ensure!(editor.buffer().pinned() && editor.vim().doc.text == " babcd");
            Ok(())
        })?
    })
}
