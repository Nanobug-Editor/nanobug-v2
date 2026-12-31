//! Sequence controls keep staged text attached to the original insertion point.
use super::*;

async fn wait_for_completion(
    handle: gpui::WindowHandle<Workspace>,
    app: &mut gpui::AsyncApp,
) -> Result<()> {
    let until = Instant::now() + Duration::from_secs(4);
    while handle.update(app, |ws, _, _| {
        ws.shortcut_context()
            .fact("host.completion_pending")
            .is_some()
    })? {
        ensure!(Instant::now() < until, "automatic completion still pending");
        app.background_executor()
            .timer(Duration::from_millis(12))
            .await;
    }
    Ok(())
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_text_prefix_back_cannot_revive_a_group_after_completion_changes() -> Result<()> {
    use gpui::EntityInputHandler;
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            ws.replace_keymap(insert_map()?, cx);
            keys(ws, w, cx, "i")?;
            ws.replace_text_in_range(None, "x", w, cx);
            keys(ws, w, cx, "space b")?;
            ensure!(
                ws.shortcut_context()
                    .fact("host.completion_pending")
                    .is_some()
            );
            Ok(())
        })??;
        wait_for_completion(handle, app).await?;
        row_position(handle, app, "F12", false).await?;
        let back = handle.update(app, |ws, _, _| back_position(ws))?;
        native_test::click(handle, app, back)?;
        handle.update(app, |ws, _, _| -> Result<()> {
            let editor = &ws.projects.active().editor;
            ensure!(
                editor.vim().doc.text == "x babcd" && ws.sequence_hint_area().is_none(),
                "stale back left {:?}, hint {}",
                editor.vim().doc.text,
                ws.sequence_hint_area().is_some()
            );
            ensure!(!editor.buffer().pinned() && editor.vim().mode == Mode::Insert);
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_text_prefix_back_release_cannot_target_a_new_group_after_switching_tabs() -> Result<()> {
    use crate::grid::workspace::keymap::tests::fields::session_keys;
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            // Switching projects rebuilds the map from the session settings.
            session_keys(
                ws,
                json!([
                    {"keys":"<Leader> b F12","mode":"insert","command":"buffer.pin",
                     "args":{"pinned":true},"timeout_ms":4000}
                ]),
                w,
                cx,
            )?;
            keys(ws, w, cx, "i space b")
        })??;
        let leaf = row_position(handle, app, "F12", false).await?;
        let back = handle.update(app, |ws, _, _| back_position(ws))?;
        native_test::press(handle, app, back)?;
        handle.update(app, |ws, w, cx| -> Result<()> {
            ensure!(ws.projects.active().editor.vim().doc.text == "abcd");
            ws.open_start_tab(w, cx);
            ws.select_tab(0, w, cx);
            ws.sync(w, cx);
            ensure!(ws.projects.active().editor.vim().doc.text == " babcd");
            ensure!(ws.projects.active().editor.vim().mode == Mode::Insert);
            Ok(())
        })??;
        // Committing " b" starts automatic completion. Wait for the original
        // editor to settle before starting a second, independent shortcut.
        wait_for_completion(handle, app).await?;
        let owner = handle.update(app, |ws, w, cx| -> Result<_> {
            keys(ws, w, cx, "space b")?;
            ensure!(ws.registered_hint().is_some());
            Ok(ws.shortcut_context())
        })??;
        ensure!(leaf == row_position(handle, app, "F12", false).await?);
        ensure!(back == handle.update(app, |ws, _, _| back_position(ws))?);
        let current = handle.update(app, |ws, _, _| ws.shortcut_context())?;
        ensure!(
            owner == current,
            "context changed before release: {owner:?} -> {current:?}"
        );
        native_test::release(handle, app, back)?;
        ensure!(leaf == row_position(handle, app, "F12", false).await?);
        handle.update(app, |ws, w, cx| -> Result<()> {
            ensure!(owner == ws.shortcut_context(), "context changed on release");
            ensure!(
                ws.projects.active().editor.vim().doc.text == " babcd",
                "text inserted on release"
            );
            keys(ws, w, cx, "f12")?;
            let editor = &ws.projects.active().editor;
            ensure!(
                editor.buffer().pinned() && editor.vim().doc.text == " babcd",
                "new group after tab switch left {:?}, pinned {}",
                editor.vim().doc.text,
                editor.buffer().pinned()
            );
            keys(ws, w, cx, "escape")?;
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_text_prefix_unavailable_controls_cannot_consume_the_active_group() -> Result<()> {
    use nanobug::commands::Origin;
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            ws.replace_keymap(insert_map()?, cx);
            keys(ws, w, cx, "i space b")?;
            let denied = Call::restricted(Origin::User(Source::Pointer), ["edit.input"]);
            let back = ws.execute_command("sequence.back", json!({}), denied, w, cx);
            ensure!(back.status() == Status::Denied);
            let page = ws.execute_command(
                "sequence.page_down",
                json!({}),
                Call::user(Source::Keyboard),
                w,
                cx,
            );
            ensure!(page.status() == Status::Unavailable);
            keys(ws, w, cx, "f12")?;
            let editor = &ws.projects.active().editor;
            ensure!(editor.buffer().pinned() && editor.vim().doc.text == "abcd");
            keys(ws, w, cx, "space b")?;
            ws.execute_command(
                "buffer.pin",
                json!({"pinned":false}),
                Call::user(Source::Menu),
                w,
                cx,
            )
            .into_ready()
            .unwrap()?;
            let editor = &ws.projects.active().editor;
            ensure!(!editor.buffer().pinned() && editor.vim().doc.text == " babcd");
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_text_prefix_rebound_cancel_closes_once_and_keeps_insert_mode() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            let mut bindings = insert_map()?.bindings().cloned().collect::<Vec<_>>();
            bindings.push(Binding::new(Layer::User, "F8 F9", "sequence.cancel")?.modal("sequence"));
            ws.replace_keymap(Keymap::new(bindings), cx);
            keys(ws, w, cx, "q b i space b j backspace f8 f9")?;
            let vim = ws.projects.active().editor.vim();
            ensure!(vim.mode == Mode::Insert && vim.doc.text == " babcd");
            ensure!(
                ws.notifications.latest().is_none(),
                "cancelling a live prefix issued a warning"
            );
            keys(ws, w, cx, "escape q u 0 shift-2 b")?;
            let editor = &ws.projects.active().editor;
            ensure!(editor.vim().doc.text == " babcd" && !editor.buffer().pinned());
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_text_prefix_late_back_release_cannot_cancel_an_expired_shortcut() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            let mut bindings = insert_map()?.bindings().cloned().collect::<Vec<_>>();
            let mut short = Binding::new(Layer::User, "<Leader> b", "buffer.pin")?
                .mode("insert")
                .args(json!({"pinned": true}));
            short.timeout = Some(Duration::from_millis(900));
            bindings.push(short);
            ws.replace_keymap(Keymap::new(bindings), cx);
            keys(ws, w, cx, "i space b")
        })??;
        native_test::wait_for_hint(handle, app).await?;
        let (back, due) = handle.update(app, |ws, _, _| {
            (
                back_position(ws),
                ws.registered_hint().unwrap().deadline.unwrap(),
            )
        })?;
        native_test::press(handle, app, back)?;
        // Keep the foreground busy until the outer timer is due, then deliver
        // MouseUp before the scheduled callback gets another turn.
        std::thread::sleep(due.saturating_duration_since(Instant::now()));
        native_test::release(handle, app, back)?;
        handle.update(app, |ws, w, cx| -> Result<()> {
            ws.expire_registered_prefix(Instant::now(), w, cx);
            let editor = &ws.projects.active().editor;
            ensure!(
                editor.buffer().pinned() && editor.vim().doc.text == "abcd",
                "late release left {:?}, pinned {}",
                editor.vim().doc.text,
                editor.buffer().pinned()
            );
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_text_prefix_back_writes_only_the_remaining_physical_text() -> Result<()> {
    use gpui::{KeyDownEvent, Keystroke};
    run_key_test(async move |handle, app| {
        for clicked in [false, true] {
            for finish in ["timeout", "mismatch", "escape", "root"] {
                handle.update(app, |ws, w, cx| -> Result<()> {
                    let mut bindings = insert_map()?.bindings().cloned().collect::<Vec<_>>();
                    let mut deep = Binding::new(Layer::User, "<Leader> b F11 j F12", "buffer.pin")?
                        .mode("insert");
                    deep.timeout = Some(Duration::from_secs(4));
                    bindings.push(deep);
                    ws.replace_keymap(Keymap::new(bindings), cx);
                    keys(ws, w, cx, "q b i space")
                })??;
                if clicked {
                    click_row(handle, app, "b", true).await?;
                }
                handle.update(app, |ws, w, cx| -> Result<()> {
                    if !clicked {
                        // The layout's text need not match the canonical physical key.
                        ws.key_down(
                            &KeyDownEvent {
                                keystroke: Keystroke {
                                    key: "b".into(),
                                    key_char: Some("Β".into()),
                                    ..Default::default()
                                },
                                is_held: false,
                                prefer_character_input: false,
                            },
                            w,
                            cx,
                        );
                    }
                    keys(ws, w, cx, "f11 j backspace backspace")?;
                    ensure!(ws.projects.active().editor.vim().doc.text == "abcd");
                    match finish {
                        "timeout" => {
                            ws.expire_registered_prefix(
                                Instant::now() + Duration::from_secs(8),
                                w,
                                cx,
                            );
                        }
                        "mismatch" => keys(ws, w, cx, "right")?,
                        "root" => {
                            keys(ws, w, cx, "backspace backspace")?;
                            let vim = ws.projects.active().editor.vim();
                            ensure!(vim.mode == Mode::Insert && vim.doc.text == " abcd");
                        }
                        _ => {}
                    }
                    let expected = if clicked || finish == "root" {
                        " abcd"
                    } else {
                        " Βabcd"
                    };
                    for (stage, input) in [("live", "escape q"), ("replay", "u 0 shift-2 b")] {
                        keys(ws, w, cx, input)?;
                        let editor = &ws.projects.active().editor;
                        ensure!(
                            editor.vim().doc.text == expected
                                && editor.vim().mode == Mode::Normal
                                && !editor.buffer().pinned(),
                            "{stage} clicked={clicked} {finish} left {:?}, expected {expected:?}",
                            editor.vim().doc.text,
                        );
                    }
                    keys(ws, w, cx, "u 0")?;
                    ensure!(ws.projects.active().editor.vim().doc.text == "abcd");
                    Ok(())
                })??;
            }
        }
        Ok(())
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_text_prefix_back_keeps_physical_parent_keys_after_rebinding() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            for gesture in ["backspace", "f8", "f9 f10", "f11 f11"] {
                let mut bindings = insert_map()?.bindings().cloned().collect::<Vec<_>>();
                if gesture != "backspace" {
                    bindings.extend([
                        Binding::unbind(Layer::User, "Backspace")?.modal("sequence"),
                        Binding::new(Layer::User, "F8", "sequence.back")?.modal("sequence"),
                        Binding::new(Layer::User, "F9 F10", "sequence.back")?.modal("sequence"),
                        Binding::new(Layer::User, "F11 F11", "sequence.back")?.modal("sequence"),
                    ]);
                }
                ws.replace_keymap(Keymap::new(bindings), cx);
                keys(ws, w, cx, "q b i space b")?;
                if gesture != "backspace" {
                    keys(ws, w, cx, "backspace")?;
                }
                keys(ws, w, cx, gesture)?;
                key(
                    ws,
                    gesture.split_ascii_whitespace().last().unwrap(),
                    true,
                    w,
                    cx,
                )?;
                keys(ws, w, cx, "right escape q")?;
                let editor = &ws.projects.active().editor;
                ensure!(
                    editor.vim().doc.text == "abcd" && editor.buffer().pinned(),
                    "{gesture} left {:?}, pinned {}",
                    editor.vim().doc.text,
                    editor.buffer().pinned()
                );
                let mut rebound = defaults();
                rebound.push(
                    Binding::new(Layer::User, "<Leader> Right", "buffer.pin")?
                        .mode("insert")
                        .args(json!({"pinned": false})),
                );
                ws.replace_keymap(Keymap::new(rebound), cx);
                keys(ws, w, cx, "shift-2 b")?;
                let editor = &ws.projects.active().editor;
                ensure!(editor.vim().doc.text == "abcd" && !editor.buffer().pinned());
            }
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_text_prefix_click_back_keeps_the_parent_for_keyboard_and_replay() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            ws.replace_keymap(insert_map()?, cx);
            keys(ws, w, cx, "q b i space")
        })??;
        click_row(handle, app, "b", true).await?;
        native_test::wait_for_hint(handle, app).await?;
        let back = handle.update(app, |ws, _, _| back_position(ws))?;
        native_test::click(handle, app, back)?;
        handle.update(app, |ws, w, cx| -> Result<()> {
            for (stage, input) in [("selection", "right escape q"), ("replay", "shift-2 b")] {
                keys(ws, w, cx, input)?;
                let editor = &ws.projects.active().editor;
                ensure!(
                    editor.vim().doc.text == "abcd" && editor.buffer().pinned(),
                    "{stage} left {:?}, pinned {}",
                    editor.vim().doc.text,
                    editor.buffer().pinned()
                );
                ws.execute_command(
                    "buffer.pin",
                    json!({"pinned": false}),
                    Call::user(Source::Menu),
                    w,
                    cx,
                )
                .into_ready()
                .unwrap()?;
            }
            Ok(())
        })?
    })
}
