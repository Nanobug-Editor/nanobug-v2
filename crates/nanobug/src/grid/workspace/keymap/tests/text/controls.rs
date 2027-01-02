//! Explicitly scoped controls may defer physical text with their parent.
use super::super::{fields::session_keys, macros::keys, *};
use nanobug::vim::Mode;
use std::time::{Duration, Instant};

#[test]
#[ignore = "uses a native offscreen Windows workspace and ConPTY"]
fn native_hint_border_and_middle_title_cancel_pending_text_and_terminal_once() -> Result<()> {
    use anyhow::Context as _;
    use gpui::{AppContext, MouseButton, MouseDownEvent, MouseUpEvent, PlatformInput};
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| session_keys(ws, json!([
            {"keys":"j j", "mode":"insert", "command":"buffer.pin", "timeout_ms":6000},
            {"keys":"F8","command":"terminal.toggle_panel"},
            {"keys":"F11","focus":"terminal","command":"terminal.once"},
            {"keys":"F9 F10","focus":"terminal","command":"terminal.input","timeout_ms":6000}
        ]), w, cx))??;
        for (input, middle, expected) in [
            ("i j", false, "jabcd"),
            ("j", true, "jjabcd"),
            ("escape f8 f11 f9", false, ""),
            ("f11 f9", true, ""),
        ] {
            handle.update(app, |ws, w, cx| keys(ws, w, cx, input))??;
            native_test::wait_for_hint(handle, app).await?;
            app.update_window(handle.into(), |_, w, cx| w.draw(cx).clear(cx))?;
            let point = handle.update(app, |ws, _, cx| -> Result<_> {
                let area = ws.sequence_hint_area().unwrap();
                if middle {
                    return (0..area.w)
                        .map(|x| {
                            ws.metrics
                                .at((area.x + x) as f32 + 0.5, area.y as f32 + 0.5)
                        })
                        .find(|p| ws.popup_panel.read(cx).title_at(area, *p, ws.metrics))
                        .context("missing painted sequence title");
                }
                Ok(ws.metrics.at(area.x as f32 + 0.5, area.y as f32 + 1.5))
            })??;
            if middle {
                app.update_window(handle.into(), |_, w, cx| {
                    w.dispatch_event(
                        PlatformInput::MouseDown(MouseDownEvent {
                            button: MouseButton::Middle,
                            position: point,
                            click_count: 1,
                            ..Default::default()
                        }),
                        cx,
                    );
                    w.dispatch_event(
                        PlatformInput::MouseUp(MouseUpEvent {
                            button: MouseButton::Middle,
                            position: point,
                            click_count: 1,
                            ..Default::default()
                        }),
                        cx,
                    );
                })?;
            } else {
                native_test::click(handle, app, point)?;
            }
            handle.update(app, |ws, _, _| -> Result<()> {
                ensure!(
                    ws.sequence_hint_area().is_none() && ws.keymap.resolver.prefix().is_none(),
                    "{input}"
                );
                ensure!(ws.pending_text_opening().is_none());
                if expected.is_empty() {
                    ensure!(
                        ws.terminal_input_editor().is_some(),
                        "did not return to PTY after {input}"
                    );
                } else {
                    let editor = &ws.projects.active().editor;
                    ensure!(
                        !editor.buffer().pinned() && editor.vim().doc.text == expected,
                        "{input} {:?}",
                        editor.vim().doc.text
                    );
                }
                Ok(())
            })??;
        }
        Ok(())
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_pending_toolbar_text_survives_group_navigation_and_returns_to_the_editor() -> Result<()> {
    run_key_test(async move |handle, app| {
        let mut bindings = vec![
            json!({"keys":"<Leader> Right", "mode":"insert", "command":"buffer.pin",
                   "args":{"pinned":true}, "timeout_ms":4000}),
            json!({"keys":"k m l", "modal":"sequence", "text":true,
                   "command":"sequence.cancel", "timeout_ms":4000}),
            json!({"keys":"F9", "modal":"sequence", "command":"sequence.cancel"}),
            json!({"keys":"x", "mode":"insert", "command":"text.commit",
                   "args":{"text":"!"}}),
        ];
        for n in 0..100 {
            bindings.push(json!({
                "keys":format!("<Leader> b {} {}", n / 10, n % 10),
                "mode":"insert", "command":"buffer.pin", "timeout_ms":4000
            }));
        }
        handle.update(app, |ws, w, cx| session_keys(ws, json!(bindings), w, cx))??;
        for (finish, expected, pinned) in [
            ("f9", " kmabcd", false),
            ("1 f9", " km1abcd", false),
            ("x", " km!abcd", false),
            ("backspace right", "kmabcd", true),
        ] {
            handle.update(app, |ws, w, cx| keys(ws, w, cx, "q b i space k m"))??;
            native_test::click_hint_row(handle, app, "b", true).await?;
            native_test::wait_for_hint(handle, app).await?;
            handle.update(app, |ws, w, cx| -> Result<()> {
                keys(ws, w, cx, "pagedown")?;
                let area = ws.sequence_hint_area().unwrap();
                let footer = ws.popup_panel.read(cx).row_labels(area.h - 3).concat();
                ensure!(
                    footer.contains("2/"),
                    "expected second page, got {footer:?}"
                );
                keys(ws, w, cx, "pageup")?;
                keys(ws, w, cx, finish)?;
                for stage in ["escape q", "u 0 shift-2 b"] {
                    keys(ws, w, cx, stage)?;
                    let editor = &ws.projects.active().editor;
                    ensure!(
                        editor.buffer().pinned() == pinned && editor.vim().doc.text == expected,
                        "{finish}, {stage} expected {expected:?} left {:?}, pinned {}",
                        editor.vim().doc.text,
                        editor.buffer().pinned()
                    );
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
                if !pinned {
                    let mut updated = bindings.clone();
                    updated.push(json!({"keys":"k m","mode":"insert","command":"text.commit",
                                        "args":{"text":"+"}}));
                    session_keys(ws, json!(updated), w, cx)?;
                    keys(ws, w, cx, "u 0 shift-2 b")?;
                    let editor = &ws.projects.active().editor;
                    ensure!(
                        !editor.buffer().pinned()
                            && editor.vim().doc.text == expected.replace("km", "+"),
                        "{finish} lost the binding of the unused keys: {:?}",
                        editor.vim().doc.text
                    );
                    session_keys(ws, json!(bindings), w, cx)?;
                }
                keys(ws, w, cx, "u 0")
            })??;
        }
        Ok(())
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_pending_control_keys_follow_the_current_field_and_all_outer_bindings() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            let short =
                json!({"keys":"j", "mode":"insert", "command":"buffer.pin", "timeout_ms":250});
            let long = json!({"keys":"j j", "mode":"insert", "command":"buffer.pin"});
            let control = json!({"keys":"k m l", "modal":"sequence", "text":true,
                                 "command":"sequence.cancel", "timeout_ms":4000});
            let commit = json!({"keys":"k", "mode":"insert", "command":"text.commit",
                                "args":{"text":"!"}});
            let all = json!({"keys":"j k m", "mode":"insert", "command":"buffer.pin"});
            let original = json!([short, long, control]);
            session_keys(ws, original.clone(), w, cx)?;
            keys(ws, w, cx, "q b i j k m")?;
            let due = ws.registered_hint().unwrap().deadline.unwrap();
            ensure!(Instant::now() < due);
            std::thread::sleep(due.saturating_duration_since(Instant::now()));
            keys(ws, w, cx, "escape q")?;
            for (bindings, expected, pinned) in [
                (original, "kmabcd", true),
                (json!([]), "jkmabcd", false),
                (json!([short, long, commit]), "j!mabcd", false),
                (json!([control, all]), "abcd", true),
            ] {
                ws.execute_command(
                    "buffer.pin",
                    json!({"pinned":false}),
                    Call::user(Source::Menu),
                    w,
                    cx,
                )
                .into_ready()
                .unwrap()?;
                keys(ws, w, cx, "u 0")?;
                session_keys(ws, bindings, w, cx)?;
                keys(ws, w, cx, "shift-2 b")?;
                let editor = &ws.projects.active().editor;
                ensure!(
                    editor.buffer().pinned() == pinned && editor.vim().doc.text == expected,
                    "expected {expected:?}, got {:?}, pinned {}",
                    editor.vim().doc.text,
                    editor.buffer().pinned()
                );
            }
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_selected_outer_shortcuts_preserve_unmatched_control_keys_on_replay() -> Result<()> {
    use gpui::EntityInputHandler;

    run_key_test(async move |handle, app| {
        for (before_group, finish) in [
            (true, "key"),
            (true, "click"),
            (true, "timeout"),
            (false, "click"),
            (false, "timeout"),
        ] {
            handle.update(app, |ws, w, cx| -> Result<()> {
                session_keys(
                    ws,
                    json!([
                        {"keys":"<Leader> b", "mode":"insert", "command":"buffer.pin",
                         "args":{"pinned":true}, "timeout_ms":900},
                        {"keys":"<Leader> b F12", "mode":"insert", "command":"buffer.pin",
                         "args":{"pinned":true}, "timeout_ms":4000},
                        {"keys":"k m l", "modal":"sequence", "text":true,
                         "command":"sequence.cancel", "timeout_ms":4000}
                    ]),
                    w,
                    cx,
                )?;
                keys(ws, w, cx, "q b i space")?;
                if before_group {
                    keys(ws, w, cx, "k m")?;
                }
                Ok(())
            })??;
            native_test::click_hint_row(handle, app, "b", true).await?;
            if !before_group {
                handle.update(app, |ws, w, cx| keys(ws, w, cx, "k m"))??;
            }
            if finish == "click" {
                native_test::click_hint_row(handle, app, "F12", false).await?;
            }
            handle.update(app, |ws, w, cx| -> Result<()> {
                if finish == "key" {
                    keys(ws, w, cx, "f12")?;
                } else if finish == "timeout" {
                    let due = ws.registered_hint().unwrap().deadline.unwrap();
                    std::thread::sleep(due.saturating_duration_since(Instant::now()));
                    ws.expire_sequence_deadlines(w, cx);
                }
                ws.replace_and_mark_text_in_range(None, "km", Some(2..2), w, cx);
                ws.replace_text_in_range(None, "km", w, cx);
                for (stage, rebind, expected) in [
                    ("escape q", false, "kmkmabcd"),
                    ("u 0 shift-2 b", false, "kmkmabcd"),
                    ("u 0 shift-2 b", true, "!kmabcd"),
                ] {
                    if rebind {
                        session_keys(
                            ws,
                            json!([{
                                "keys":"k m", "mode":"insert", "command":"text.commit",
                                "args":{"text":"!"}
                            }]),
                            w,
                            cx,
                        )?;
                    }
                    keys(ws, w, cx, stage)?;
                    let editor = &ws.projects.active().editor;
                    ensure!(
                        editor.buffer().pinned() && editor.vim().doc.text == expected,
                        "before_group={before_group}, {finish}, {stage} expected {expected:?} left {:?}, pinned {}",
                        editor.vim().doc.text,
                        editor.buffer().pinned()
                    );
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
                keys(ws, w, cx, "u 0")
            })??;
        }
        Ok(())
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_earlier_outer_shortcut_preserves_control_text_and_its_physical_order() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            let file = ws.projects.active().root.join("README.md");
            session_keys(
                ws,
                json!([
                    {"keys":"j", "mode":"insert", "command":"file.save", "timeout_ms":250},
                    {"keys":"j j", "mode":"insert", "command":"buffer.pin"},
                    {"keys":"k l", "modal":"sequence", "text":true,
                     "command":"sequence.cancel", "timeout_ms":4000}
                ]),
                w,
                cx,
            )?;
            keys(ws, w, cx, "q a i j k")?;
            let due = ws.registered_hint().unwrap().deadline.unwrap();
            ensure!(Instant::now() < due && fs::read_to_string(&file)? == "abcd");
            std::thread::sleep(due.saturating_duration_since(Instant::now()));
            for stage in ["escape q", "u 0 shift-2 a"] {
                keys(ws, w, cx, stage)?;
                let doc = &ws.projects.active().editor.vim().doc;
                ensure!(
                    doc.text == "kabcd" && !doc.modified() && fs::read_to_string(&file)? == "kabcd",
                    "{stage} left {:?}, disk {:?}, modified {}",
                    doc.text,
                    fs::read_to_string(&file)?,
                    doc.modified()
                );
            }
            keys(ws, w, cx, "u 0")?;
            session_keys(
                ws,
                json!([{"keys":"j k","mode":"insert","command":"buffer.pin"}]),
                w,
                cx,
            )?;
            keys(ws, w, cx, "shift-2 a")?;
            let editor = &ws.projects.active().editor;
            ensure!(editor.buffer().pinned() && editor.vim().doc.text == "abcd");
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_earlier_text_control_deadline_keeps_only_the_unmatched_characters() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            for (short, expected) in [(false, "jkabcd"), (true, "jabcd")] {
                let mut bindings = vec![
                    json!({"keys":"j", "mode":"insert", "command":"buffer.pin", "timeout_ms":400}),
                    json!({"keys":"j j", "mode":"insert", "command":"buffer.pin"}),
                    json!({"keys":"k l", "modal":"sequence", "text":true,
                           "command":"sequence.cancel", "timeout_ms":30}),
                ];
                if short {
                    bindings.push(json!({"keys":"k", "modal":"sequence", "text":true,
                                         "command":"sequence.cancel", "timeout_ms":30}));
                }
                session_keys(ws, serde_json::Value::Array(bindings), w, cx)?;
                keys(ws, w, cx, "q a i j k")?;
                let due = ws.registered_hint().unwrap().deadline.unwrap();
                ensure!(Instant::now() + Duration::from_millis(30) < due);
                // Resume after both clocks would have fired. Only the earlier
                // control can resolve, even with a valid outer short command.
                std::thread::sleep(due.saturating_duration_since(Instant::now()));
                for stage in ["escape q", "u 0 shift-2 a"] {
                    keys(ws, w, cx, stage)?;
                    let editor = &ws.projects.active().editor;
                    ensure!(
                        !editor.buffer().pinned() && editor.vim().doc.text == expected,
                        "{stage} with short={short} left {:?}, pinned {}",
                        editor.vim().doc.text,
                        editor.buffer().pinned()
                    );
                }
                keys(ws, w, cx, "u 0")?;
            }
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_control_text_is_consumed_only_on_success_and_follows_the_original_field() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            session_keys(
                ws,
                json!([
                    {"keys":"j j", "mode":"insert", "command":"buffer.pin", "timeout_ms":4000},
                    {"keys":"j F9", "modal":"sequence", "text":true,"command":"sequence.cancel"},
                    {"keys":"k Space l", "modal":"sequence", "text":true,
                     "command":"sequence.cancel","timeout_ms":4000}
                ]),
                w,
                cx,
            )?;
            for (tail, mode, expected) in [
                ("escape", Mode::Normal, "jβ abcd"),
                ("left", Mode::Insert, "jβ abcd"),
                ("switch", Mode::Insert, "jβ abcd"),
                ("l", Mode::Insert, "jabcd"),
            ] {
                keys(ws, w, cx, "i j")?;
                ws.key_down(
                    &KeyDownEvent {
                        keystroke: Keystroke {
                            key: "k".into(),
                            key_char: Some("β".into()),
                            ..Default::default()
                        },
                        is_held: false,
                        prefer_character_input: false,
                    },
                    w,
                    cx,
                );
                key(ws, "space", false, w, cx)?;
                ensure!(ws.projects.active().editor.vim().doc.text == "abcd");
                if tail == "switch" {
                    ws.open_start_tab(w, cx);
                    ws.select_tab(0, w, cx);
                    ws.sync(w, cx);
                } else {
                    key(ws, tail, false, w, cx)?;
                }
                let editor = &ws.projects.active().editor;
                let vim = editor.vim();
                ensure!(
                    vim.doc.text == expected && vim.mode == mode && !editor.buffer().pinned(),
                    "{tail} left {:?} in {:?}",
                    vim.doc.text,
                    vim.mode
                );
                if tail == "left" {
                    ensure!(vim.doc.cursor == "jβ".len());
                }
                if mode == Mode::Insert {
                    key(ws, "escape", false, w, cx)?;
                }
                keys(ws, w, cx, "u 0")?;
            }
            keys(ws, w, cx, "i j j")?;
            let editor = &ws.projects.active().editor;
            ensure!(editor.buffer().pinned() && editor.vim().doc.text == "abcd");
            Ok(())
        })?
    })
}
