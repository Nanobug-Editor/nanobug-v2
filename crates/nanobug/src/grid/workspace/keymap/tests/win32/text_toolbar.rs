//! The toolbar and the active field share the physical input stream.
use super::*;
use crate::grid::workspace::{
    keymap::tests::{key, macros::keys},
    native_test,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{VK_K, VK_SPACE};

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_held_toolbar_text_replays_as_one_key_and_its_actual_repeats() -> Result<()> {
    use crate::grid::workspace::keymap::tests::macros::keys;
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            session_keys(
                ws,
                json!([
                    {"keys":"j k", "mode":"insert", "command":"buffer.pin", "timeout_ms":20000},
                    {"keys":"x x", "mode":"insert", "command":"buffer.pin", "timeout_ms":20000},
                    {"keys":"j F9", "modal":"sequence", "text":true,
                     "command":"sequence.cancel", "timeout_ms":20000}
                ]),
                w,
                cx,
            )?;
            keys(ws, w, cx, "q a i")
        })??;
        let input = Input::new(handle, app)?;
        input.keys(&[VK_X])?;
        input.hold_j()?;
        input.expect_inserted(app, "xjjjabcd").await?;
        handle.update(app, |ws, w, cx| -> Result<()> {
            keys(ws, w, cx, "escape q u 0 shift-2 a")?;
            let editor = &ws.projects.active().editor;
            ensure!(
                editor.vim().doc.text.eq_ignore_ascii_case("xjjjabcd") && !editor.buffer().pinned(),
                "replay got {:?}, pinned {}",
                editor.vim().doc.text,
                editor.buffer().pinned()
            );
            keys(ws, w, cx, "u 0")?;
            ensure!(ws.projects.active().editor.vim().doc.text == "abcd");
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_unbound_printable_key_after_a_group_click_reaches_the_original_text_field() -> Result<()>
{
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            let mut bindings = vec![json!({
                "keys":"k m l", "modal":"sequence", "text":true,
                "command":"sequence.cancel", "timeout_ms":4000
            })];
            for n in 0..100 {
                bindings.push(json!({
                    "keys":format!("<Leader> b {} {}", n / 10, n % 10),
                    "mode":"insert", "command":"buffer.pin", "timeout_ms":4000
                }));
            }
            session_keys(ws, json!(bindings), w, cx)?;
            keys(ws, w, cx, "q b i space k m")
        })??;
        native_test::click_hint_row(handle, app, "b", true).await?;
        native_test::wait_for_hint(handle, app).await?;
        handle.update(app, |ws, w, cx| keys(ws, w, cx, "pagedown pageup"))??;
        // A KeyDownEvent alone never supplies the character for an unbound key.
        let input = Input::new(handle, app)?;
        input.keys(&[VK_X])?;
        input.expect_inserted(app, " kmxabcd").await?;
        handle.update(app, |ws, w, cx| keys(ws, w, cx, "escape q u 0 shift-2 b"))??;
        input.expect_inserted(app, " kmxabcd").await
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_toolbar_bindings_do_not_remove_filename_or_palette_search_characters() -> Result<()> {
    use crate::grid::{
        windows::manager::ManagerAction,
        workspace::keymap::tests::{Call, Source, palette::visible_palette},
    };
    run_key_test(async move |handle, app| {
        for control in [
            json!({"keys":"k l", "modal":"sequence", "command":"sequence.cancel", "timeout_ms":300}),
            json!({"keys":"k l", "modal":"sequence", "text":true, "command":"sequence.cancel", "timeout_ms":120}),
            json!({"keys":"k", "modal":"sequence", "text":true, "unbind":true}),
        ] {
            for palette in [false, true] {
                handle.update(app, |ws, w, cx| -> Result<()> {
                    session_keys(
                        ws,
                        json!([
                            {"keys":"j j","modal":"explorer_dialog","text":true,"command":"buffer.pin","timeout_ms":4000},
                            {"keys":"j j","modal":"palette","text":true,"command":"palette.close","timeout_ms":4000},
                            control
                        ]),
                        w,
                        cx,
                    )?;
                    if palette {
                        key(ws, "ctrl-shift-p", false, w, cx)?;
                    } else {
                        ws.open_manager_menu(None, w, cx);
                        ws.activate_manager_action(ManagerAction::NewFile, Call::user(Source::Menu), w, cx);
                    }
                    ws.replace_text_in_range(None, "field-", w, cx);
                    Ok(())
                })??;
                let input = Input::new(handle, app)?;
                for (sequence, expected) in [
                    (&[VK_J, VK_K][..], "field-jk"),
                    (&[VK_J, VK_K, VK_X][..], "field-jkjkx"),
                ] {
                    input.keys(sequence)?;
                    let deadline = Instant::now() + Duration::from_secs(2);
                    loop {
                        let actual = handle
                            .update(app, |ws, _, cx| {
                                if palette {
                                    visible_palette(ws, cx)
                                } else {
                                    ws.manager_dialog.as_ref().unwrap().value.clone()
                                }
                            })?
                            .to_ascii_lowercase();
                        if actual.contains(expected) {
                            break;
                        }
                        ensure!(
                            Instant::now() < deadline,
                            "control {control}, palette={palette}: expected {expected:?}, got {actual:?}"
                        );
                        app.background_executor()
                            .timer(Duration::from_millis(15))
                            .await;
                    }
                }
                handle.update(app, |ws, w, cx| -> Result<()> {
                    key(ws, "escape", false, w, cx)?;
                    let editor = &ws.projects.active().editor;
                    ensure!(editor.vim().doc.text == "abcd" && !editor.buffer().pinned());
                    Ok(())
                })??;
            }
        }
        Ok(())
    })
}

impl Input {
    fn hold_j(&self) -> Result<()> {
        self.post(WM_KEYDOWN, VK_J, 1)?;
        self.repeat_and_release_j()
    }

    fn repeat_and_release_j(&self) -> Result<()> {
        for _ in 0..2 {
            self.post(WM_KEYDOWN, VK_J, 0x40000001)?;
        }
        self.post(WM_KEYUP, VK_J, 0xc0000001u32 as isize)
    }

    async fn expect_inserted(&self, app: &mut AsyncApp, expected: &str) -> Result<()> {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let (text, pinned) = self.handle.update(app, |ws, _, _| {
                let editor = &ws.projects.active().editor;
                (
                    editor.vim().doc.text.to_ascii_lowercase(),
                    editor.buffer().pinned(),
                )
            })?;
            ensure!(!pinned, "unexpected pin while typing {expected:?}");
            if text == expected {
                return Ok(());
            }
            ensure!(
                Instant::now() < deadline,
                "got {text:?}, expected {expected:?}"
            );
            app.background_executor()
                .timer(Duration::from_millis(15))
                .await;
        }
    }
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_printable_toolbar_prefix_does_not_delay_insert_text() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            session_keys(
                ws,
                json!([
                    {"keys":"j j", "focus":"editor", "mode":"insert",
                     "command":"buffer.pin", "timeout_ms":4000},
                    {"keys":"k l", "modal":"sequence", "command":"sequence.cancel",
                     "timeout_ms":300}
                ]),
                w,
                cx,
            )?;
            key(ws, "i", false, w, cx)
        })??;
        let input = Input::new(handle, app)?;
        input.keys(&[VK_J, VK_K])?;
        input.expect_inserted(app, "jkabcd").await?;
        input.keys(&[VK_J, VK_K, VK_X])?;
        input.expect_inserted(app, "jkjkxabcd").await
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_unavailable_short_control_returns_text_before_the_parent_timeout() -> Result<()> {
    run_key_test(async move |handle, app| {
        let input = Input::new(handle, app)?;
        for command in ["sequence.page_down", "sequence.page_up", "sequence.back"] {
            handle.update(app, |ws, w, cx| -> Result<()> {
                session_keys(
                    ws,
                    json!([
                        {"keys":"j j", "mode":"insert", "command":"buffer.pin", "timeout_ms":4000},
                        {"keys":"k", "modal":"sequence", "text":true,
                         "command":command, "timeout_ms":30},
                        {"keys":"k l", "modal":"sequence", "text":true, "command":"sequence.cancel"}
                    ]),
                    w,
                    cx,
                )?;
                key(ws, "i", false, w, cx)
            })??;
            let start = Instant::now();
            input.keys(&[VK_J, VK_K])?;
            input.expect_inserted(app, "jkabcd").await?;
            ensure!(
                start.elapsed() < Duration::from_secs(4),
                "waited for the parent on {command}"
            );
            handle.update(app, |ws, w, cx| keys(ws, w, cx, "escape u 0"))??;
        }
        Ok(())
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_unavailable_control_returns_its_last_key_to_the_active_field() -> Result<()> {
    run_key_test(async move |handle, app| {
        let input = Input::new(handle, app)?;
        for command in ["sequence.page_down", "sequence.back", "sequence.page_up"] {
            handle.update(app, |ws, w, cx| -> Result<()> {
                session_keys(
                    ws,
                    json!([
                        {"keys":"j j", "mode":"insert", "command":"buffer.pin", "timeout_ms":4000},
                        {"keys":"k l", "modal":"sequence", "text":true, "command":command},
                        {"keys":"k F8", "modal":"sequence", "text":true, "command":command},
                        {"keys":"l", "modal":"sequence", "text":true, "command":command},
                        {"keys":"x", "modal":"sequence", "text":true, "command":command, "immediate":true},
                        {"keys":"x l", "modal":"sequence", "text":true, "command":"sequence.cancel"},
                        {"keys":"F8", "mode":"insert", "command":"text.commit", "args":{"text":"!"}}
                    ]),
                    w,
                    cx,
                )?;
                key(ws, "i", false, w, cx)
            })??;
            input.keys(&[VK_J, VK_K, VK_L])?;
            input.expect_inserted(app, "jklabcd").await?;
            input.keys(&[VK_J, VK_K, VK_F8])?;
            input.expect_inserted(app, "jkljk!abcd").await?;
            input.keys(&[VK_J, VK_X])?;
            input.expect_inserted(app, "jkljk!jxabcd").await?;
            input.keys(&[VK_J, VK_L])?;
            input.expect_inserted(app, "jkljk!jxjlabcd").await?;
            handle.update(app, |ws, w, cx| keys(ws, w, cx, "escape u 0"))??;
        }
        Ok(())
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_toolbar_command_checks_the_field_after_committing_its_prefix() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            session_keys(
                ws,
                json!([
                    {"keys":"j j", "mode":"insert", "command":"buffer.pin", "timeout_ms":4000},
                    {"keys":"k l", "modal":"sequence", "text":true, "command":"edit.undo"},
                    {"keys":"k m", "modal":"sequence", "text":true, "command":"palette.close"},
                    {"keys":"m", "mode":"insert", "command":"buffer.pin"}
                ]),
                w,
                cx,
            )?;
            // There is no undo history until the editor receives the first j.
            keys(ws, w, cx, "i j k l")?;
            let editor = &ws.projects.active().editor;
            ensure!(editor.vim().doc.text == "abcd" && editor.vim().doc.can_undo(true));
            // A failed command still owns its final key. Never reinterpret m as pin.
            keys(ws, w, cx, "j k m")?;
            let editor = &ws.projects.active().editor;
            ensure!(editor.vim().doc.text == "jabcd" && !editor.buffer().pinned());
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_printable_toolbar_does_not_steal_repeat_or_preserve_the_outer_binding() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            session_keys(
                ws,
                json!([
                    {"keys":"j k", "focus":"editor", "mode":"insert",
                     "command":"buffer.pin", "timeout_ms":20000},
                    {"keys":"j F9", "modal":"sequence", "command":"sequence.cancel"}
                ]),
                w,
                cx,
            )?;
            key(ws, "i", false, w, cx)
        })??;
        let input = Input::new(handle, app)?;
        input.hold_j()?;
        input.expect_inserted(app, "jjjabcd").await?;
        input.keys(&[VK_K])?;
        input.expect_inserted(app, "jjjkabcd").await
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_explicit_toolbar_yields_to_a_hold_in_either_text_prefix() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            session_keys(
                ws,
                json!([
                    {"keys":"j k", "mode":"insert", "command":"buffer.pin", "timeout_ms":20000},
                    {"keys":"x x", "mode":"insert", "command":"buffer.pin", "timeout_ms":20000},
                    {"keys":"j F9", "modal":"sequence", "text":true,
                     "command":"sequence.cancel", "timeout_ms":20000}
                ]),
                w,
                cx,
            )?;
            key(ws, "i", false, w, cx)
        })??;
        let input = Input::new(handle, app)?;
        // Nested j and top-level j are both valid printable prefixes.
        input.keys(&[VK_X])?;
        input.hold_j()?;
        input.expect_inserted(app, "xjjjabcd").await?;
        input.keys(&[VK_K])?;
        input.expect_inserted(app, "xjjjkabcd").await?;
        input.hold_j()?;
        input.expect_inserted(app, "xjjjkjjjabcd").await?;
        input.keys(&[VK_K])?;
        input.expect_inserted(app, "xjjjkjjjkabcd").await
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_toolbar_timeout_before_auto_repeat_still_allows_held_text() -> Result<()> {
    run_key_test(async move |handle, app| {
        let input = Input::new(handle, app)?;
        for (first, outer, inner, short, pending, repeated, after_k) in [
            (VK_X, 20000, 30, None, "xjabcd", "xjjjabcd", "xjjjkabcd"),
            (VK_J, 20000, 30, None, "jjabcd", "jjjjabcd", "jjjjkabcd"),
            (
                VK_X,
                20000,
                30,
                Some("sequence.page_down"),
                "xjabcd",
                "xjjjabcd",
                "xjjjkabcd",
            ),
            (
                VK_X,
                20000,
                30,
                Some("sequence.cancel"),
                "xabcd",
                "xabcd",
                "xkabcd",
            ),
            (VK_X, 600, 20000, None, "xjabcd", "xjjjabcd", "xjjjkabcd"),
        ] {
            handle.update(app, |ws, w, cx| -> Result<()> {
                let mut bindings = vec![
                    json!({"keys":"j k", "mode":"insert", "command":"buffer.pin", "timeout_ms":outer}),
                    json!({"keys":"x x", "mode":"insert", "command":"buffer.pin", "timeout_ms":outer}),
                    json!({"keys":"j F9", "modal":"sequence", "text":true,
                           "command":"sequence.cancel", "timeout_ms":inner}),
                ];
                if let Some(command) = short {
                    bindings.push(json!({"keys":"j", "modal":"sequence", "text":true,
                                         "command":command, "timeout_ms":inner}));
                }
                session_keys(ws, json!(bindings), w, cx)?;
                key(ws, "i", false, w, cx)
            })??;
            input.keys(&[first])?;
            input.post(WM_KEYDOWN, VK_J, 1)?;
            // A short sequence deadline can run before Windows sends the first repeat.
            input.expect_inserted(app, pending).await?;
            input.repeat_and_release_j()?;
            input.expect_inserted(app, repeated).await?;
            // The next physical k must arrive without completing any old j k.
            input.keys(&[VK_K])?;
            input.expect_inserted(app, after_k).await?;
            handle.update(app, |ws, w, cx| keys(ws, w, cx, "escape u 0"))??;
        }
        Ok(())
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_held_printable_only_waits_for_a_short_control_that_can_run() -> Result<()> {
    run_key_test(async move |handle, app| {
        let input = Input::new(handle, app)?;
        for (command, expected) in [
            ("sequence.cancel", "xabcd"),
            ("sequence.page_down", "xjjjabcd"),
        ] {
            handle.update(app, |ws, w, cx| -> Result<()> {
                session_keys(
                    ws,
                    json!([
                        {"keys":"x x", "mode":"insert", "command":"buffer.pin", "timeout_ms":20000},
                        {"keys":"j k", "mode":"insert", "command":"buffer.pin", "timeout_ms":20000},
                        {"keys":"j", "modal":"sequence", "text":true, "command":command, "timeout_ms":20000},
                        {"keys":"j F9", "modal":"sequence", "text":true, "command":"sequence.cancel"}
                    ]),
                    w,
                    cx,
                )?;
                key(ws, "i", false, w, cx)
            })??;
            input.keys(&[VK_X])?;
            input.hold_j()?;
            if command == "sequence.cancel" {
                input.keys(&[VK_F9])?;
            }
            input.expect_inserted(app, expected).await?;
            handle.update(app, |ws, w, cx| keys(ws, w, cx, "escape u 0"))??;
        }
        Ok(())
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_outer_short_command_preserves_repeats_of_the_released_control_text() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            session_keys(
                ws,
                json!([
                    {"keys":"x", "mode":"insert", "command":"text.commit", "args":{"text":"!"}, "timeout_ms":600},
                    {"keys":"x x", "mode":"insert", "command":"buffer.pin"},
                    {"keys":"j k", "mode":"insert", "command":"buffer.pin"},
                    {"keys":"j F9", "modal":"sequence", "text":true,
                     "command":"sequence.cancel", "timeout_ms":20000}
                ]),
                w,
                cx,
            )?;
            key(ws, "i", false, w, cx)
        })??;
        let input = Input::new(handle, app)?;
        input.keys(&[VK_X])?;
        input.post(WM_KEYDOWN, VK_J, 1)?;
        input.expect_inserted(app, "j!abcd").await?;
        input.repeat_and_release_j()?;
        input.expect_inserted(app, "j!jjabcd").await
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_toolbar_modes_leave_printable_keys_to_the_active_field() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            session_keys(
                ws,
                json!([
                    {"keys":"j j", "mode":"insert", "command":"buffer.pin", "timeout_ms":4000},
                    {"keys":"<Leader> F12", "mode":"insert", "command":"buffer.pin", "timeout_ms":4000},
                    {"keys":"k", "modal":"sequence", "mode":"browse",
                     "command":"sequence.cancel", "primary":true},
                    {"keys":"<Leader> l", "modal":"sequence", "mode":"leader",
                     "command":"sequence.cancel", "primary":true},
                    {"keys":"x", "modal":"sequence", "text":false, "command":"sequence.cancel"},
                    {"keys":"l", "modal":"sequence", "text":true, "command":"sequence.cancel"}
                ]),
                w,
                cx,
            )?;
            key(ws, "i", false, w, cx)?;
            key(ws, "j", false, w, cx)
        })??;
        let input = Input::new(handle, app)?;
        native_test::wait_for_hint(handle, app).await?;
        handle.update(app, |ws, _, cx| -> Result<()> {
            let row = ws.sequence_hint_area().unwrap().h - 2;
            let footer = ws.sequence_hint_panel().read(cx).row_labels(row).concat();
            ensure!(footer.contains(": l"), "wrong cancel binding {footer:?}");
            Ok(())
        })??;
        input.keys(&[VK_K])?;
        input.expect_inserted(app, "jkabcd").await?;
        input.keys(&[VK_J, VK_X])?;
        input.expect_inserted(app, "jkjxabcd").await?;
        input.keys(&[VK_SPACE, VK_SPACE, VK_J, VK_L])?;
        input.expect_inserted(app, "jkjx  jabcd").await
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_explicit_toolbar_text_is_recoverable_and_rebinds_in_a_macro() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            session_keys(
                ws,
                json!([
                    {"keys":"j j", "mode":"insert", "command":"buffer.pin", "timeout_ms":4000},
                    {"keys":"k l", "modal":"sequence", "text":true,
                     "command":"sequence.cancel", "timeout_ms":4000}
                ]),
                w,
                cx,
            )?;
            for name in ["q", "a", "i", "j", "k"] {
                key(ws, name, false, w, cx)?;
            }
            ensure!(ws.projects.active().editor.vim().doc.text == "abcd");
            Ok(())
        })??;
        let input = Input::new(handle, app)?;
        input.keys(&[VK_X])?;
        input.expect_inserted(app, "jkxabcd").await?;
        handle.update(app, |ws, w, cx| -> Result<()> {
            for name in ["escape", "q", "u", "0", "shift-2", "a"] {
                key(ws, name, false, w, cx)?;
            }
            ensure!(
                ws.projects
                    .active()
                    .editor
                    .vim()
                    .doc
                    .text
                    .eq_ignore_ascii_case("jkxabcd")
            );
            key(ws, "u", false, w, cx)?;
            session_keys(
                ws,
                json!([{"keys":"j k", "mode":"insert", "command":"buffer.pin"}]),
                w,
                cx,
            )?;
            for name in ["0", "shift-2", "a"] {
                key(ws, name, false, w, cx)?;
            }
            let editor = &ws.projects.active().editor;
            ensure!(
                editor.buffer().pinned() && editor.vim().doc.text.eq_ignore_ascii_case("xabcd")
            );
            Ok(())
        })?
    })
}
