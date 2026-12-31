//! Escape while a text shortcut is waiting for a multi-key hint control.
use super::{fields::session_keys, macros::keys, *};
use gpui::EntityInputHandler;
use nanobug::vim::Mode;
use serde_json::Value;
use std::time::{Duration, Instant};

fn editor_bindings(extra: impl IntoIterator<Item = Value>) -> Value {
    let mut bindings = vec![
        json!({"keys":"<Leader> b F12", "mode":"insert", "command":"buffer.pin",
               "args":{"pinned":true}, "timeout_ms":4000}),
        json!({"keys":"<Leader> b", "mode":"insert", "command":"buffer.pin",
               "args":{"pinned":true}, "timeout_ms":4000}),
        json!({"keys":"F8 F9", "modal":"sequence", "command":"sequence.back"}),
    ];
    bindings.extend(extra);
    Value::Array(bindings)
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_nested_escape_rejects_the_outer_continuation() -> Result<()> {
    cancel_before_outer_action(false)
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_nested_escape_rejects_the_outer_timeout() -> Result<()> {
    cancel_before_outer_action(true)
}

fn cancel_before_outer_action(timeout: bool) -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            session_keys(ws, editor_bindings([]), w, cx)?;
            keys(ws, w, cx, "i space b f8")?;
            ensure!(ws.projects.active().editor.vim().doc.text == "abcd");
            keys(ws, w, cx, "escape")?;
            let vim = ws.projects.active().editor.vim();
            let after_escape = (vim.doc.text.clone(), vim.mode);
            if timeout {
                ws.expire_registered_prefix(Instant::now() + Duration::from_secs(8), w, cx);
            } else {
                keys(ws, w, cx, "f12")?;
            }
            let editor = &ws.projects.active().editor;
            ensure!(
                after_escape.0 == " babcd"
                    && after_escape.1 == Mode::Normal
                    && editor.vim().doc.text == " babcd"
                    && !editor.buffer().pinned(),
                "Escape left {after_escape:?}, then timeout={timeout} left {:?}, pinned {}",
                editor.vim().doc.text,
                editor.buffer().pinned()
            );
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_nested_escape_keeps_a_masked_control_from_dismissing_the_field() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            for (mask, input) in [
                ("Escape", "space b escape"),
                ("F8 Escape", "space b f8 escape"),
                ("Escape", "space b f8 escape"),
            ] {
                let unbind = json!({"keys":mask, "modal":"sequence", "unbind":true});
                session_keys(ws, editor_bindings([unbind]), w, cx)?;
                keys(ws, w, cx, "i")?;
                keys(ws, w, cx, input)?;
                keys(ws, w, cx, "f12")?;
                let editor = &ws.projects.active().editor;
                ensure!(
                    editor.vim().mode == Mode::Insert
                        && editor.vim().doc.text == "abcd"
                        && editor.buffer().pinned(),
                    "mask {mask} during {input} left {:?} in {:?}, pinned {}",
                    editor.vim().doc.text,
                    editor.vim().mode,
                    editor.buffer().pinned()
                );
                keys(ws, w, cx, "escape")?;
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
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_restarted_control_consumes_only_its_own_keys_after_masked_escape() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            session_keys(
                ws,
                json!([
                    {"keys":"j j", "mode":"insert", "command":"buffer.pin", "timeout_ms":4000},
                    {"keys":"k l", "modal":"sequence", "text":true,
                     "command":"sequence.cancel", "timeout_ms":4000},
                    {"keys":"k F9 m l", "modal":"sequence", "text":true,
                     "command":"sequence.cancel", "timeout_ms":4000},
                    {"keys":"Escape", "modal":"sequence", "unbind":true},
                    {"keys":"F8 F9", "modal":"sequence", "command":"sequence.cancel"},
                    {"keys":"F10", "modal":"sequence", "command":"sequence.cancel"}
                ]),
                w,
                cx,
            )?;
            for (tail, expected) in [
                ("f10", "jkabcd"),
                ("f8 f9", "jkabcd"),
                ("k l", "jkabcd"),
                ("k f9 m l", "jkabcd"),
                ("k f9 m escape k l", "jkkmabcd"),
                ("k escape k l", "jkkabcd"),
            ] {
                keys(ws, w, cx, "q a i j k escape")?;
                ensure!(ws.projects.active().editor.vim().doc.text == "abcd");
                keys(ws, w, cx, tail)?;
                let editor = &ws.projects.active().editor;
                ensure!(
                    editor.vim().mode == Mode::Insert
                        && editor.vim().doc.text == expected
                        && !editor.buffer().pinned(),
                    "after {tail} got {:?}, expected {expected:?}",
                    editor.vim().doc.text
                );
                keys(ws, w, cx, "escape q u 0 shift-2 a")?;
                let editor = &ws.projects.active().editor;
                ensure!(
                    editor.vim().mode == Mode::Normal
                        && editor.vim().doc.text == expected
                        && !editor.buffer().pinned(),
                    "replaying {tail} got {:?}, expected {expected:?}",
                    editor.vim().doc.text
                );
                keys(ws, w, cx, "u 0")?;
            }
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_nested_escape_preserves_explicit_controls_and_their_continuations() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            for (binding, tail) in [
                ("F8 Escape", "escape"),
                ("F8 Escape F11", "escape f11"),
                ("Escape", "escape"),
            ] {
                let back = json!({"keys":binding, "modal":"sequence", "command":"sequence.back"});
                session_keys(ws, editor_bindings([back]), w, cx)?;
                keys(ws, w, cx, "i space b f8")?;
                key(ws, "f8", true, w, cx)?;
                keys(ws, w, cx, tail)?;
                let vim = ws.projects.active().editor.vim();
                ensure!(
                    vim.doc.text == "abcd" && vim.mode == Mode::Insert,
                    "{binding}"
                );
                // One back leaves only the space. Close the remaining group by pointer command.
                ws.execute_command(
                    "sequence.cancel",
                    json!({}),
                    Call::user(Source::Pointer),
                    w,
                    cx,
                )
                .into_ready()
                .unwrap()?;
                let editor = &ws.projects.active().editor;
                ensure!(
                    editor.vim().doc.text == " abcd" && !editor.buffer().pinned(),
                    "{binding}"
                );
                keys(ws, w, cx, "escape u 0")?;
            }
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_nested_escape_replays_only_text_actually_typed_in_the_group() -> Result<()> {
    run_key_test(async move |handle, app| {
        for clicked in [false, true] {
            handle.update(app, |ws, w, cx| -> Result<()> {
                let deeper = json!({"keys":"<Leader> b j F12", "mode":"insert",
                                    "command":"buffer.pin", "timeout_ms":4000});
                session_keys(ws, editor_bindings([deeper]), w, cx)?;
                keys(ws, w, cx, "q b i space")
            })??;
            if clicked {
                native_test::click_hint_row(handle, app, "b", true).await?;
            }
            handle.update(app, |ws, w, cx| -> Result<()> {
                if !clicked {
                    keys(ws, w, cx, "b")?;
                }
                keys(ws, w, cx, "j f8 escape")?;
                let expected = if clicked { " jabcd" } else { " bjabcd" };
                for input in ["q", "u 0 shift-2 b"] {
                    keys(ws, w, cx, input)?;
                    let editor = &ws.projects.active().editor;
                    ensure!(
                        editor.vim().mode == Mode::Normal
                            && editor.vim().doc.text == expected
                            && !editor.buffer().pinned(),
                        "clicked={clicked} after {input} got {:?} in {:?}",
                        editor.vim().doc.text,
                        editor.vim().mode
                    );
                }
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
fn native_nested_escape_closes_palette_search_and_returns_to_the_editor() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            session_keys(
                ws,
                json!([
                    {"keys":"<Leader> b F12", "modal":"palette", "text":true,
                     "command":"palette.close", "timeout_ms":4000},
                    {"keys":"F8 F9", "modal":"sequence", "command":"sequence.back"}
                ]),
                w,
                cx,
            )?;
            keys(ws, w, cx, "ctrl-shift-p")?;
            ws.replace_text_in_range(None, "buffer.pin", w, cx);
            keys(ws, w, cx, "space b f8")?;
            ensure!(ws.palette.is_some() && ws.registered_hint().is_some());
            keys(ws, w, cx, "escape")?;
            ensure!(ws.palette.is_none());
            keys(ws, w, cx, "l")?;
            let editor = &ws.projects.active().editor;
            ensure!(editor.vim().doc.cursor == 1 && editor.vim().doc.text == "abcd");
            ensure!(!editor.buffer().pinned());
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_nested_escape_commits_filename_text_before_the_fields_rebound_key() -> Result<()> {
    use crate::grid::windows::manager::ManagerAction;
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            session_keys(
                ws,
                json!([
                    {"keys":"<Leader> b F12", "modal":"explorer_dialog", "text":true,
                     "command":"buffer.pin", "timeout_ms":4000},
                    {"keys":"F8 F9", "modal":"sequence", "command":"sequence.back"},
                    {"keys":"Escape", "modal":"explorer_dialog", "command":"files.text",
                     "args":{"action":"left"}},
                    {"keys":"F10", "modal":"explorer_dialog", "command":"files.cancel"}
                ]),
                w,
                cx,
            )?;
            ws.open_manager_menu(None, w, cx);
            ws.activate_manager_action(ManagerAction::NewFile, Call::user(Source::Menu), w, cx);
            ws.replace_text_in_range(None, "file", w, cx);
            keys(ws, w, cx, "space b f8")?;
            ensure!(ws.manager_dialog.as_ref().unwrap().value == "file");
            keys(ws, w, cx, "escape")?;
            ws.replace_text_in_range(None, "!", w, cx);
            let name = &ws.manager_dialog.as_ref().unwrap().value;
            ensure!(name == "file !b", "Escape moved within {name:?}");
            keys(ws, w, cx, "f10")?;
            ensure!(ws.manager_dialog.is_none());
            let editor = &ws.projects.active().editor;
            ensure!(editor.vim().doc.text == "abcd" && !editor.buffer().pinned());
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_nested_escape_in_normal_mode_only_cancels_the_control() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            session_keys(
                ws,
                json!([
                    {"keys":"<Leader> b F12", "mode":"normal", "command":"buffer.pin",
                     "args":{"pinned":true}, "timeout_ms":4000},
                    {"keys":"F8 F9", "modal":"sequence", "command":"sequence.back"}
                ]),
                w,
                cx,
            )?;
            keys(ws, w, cx, "space b f8 escape f12")?;
            let editor = &ws.projects.active().editor;
            ensure!(editor.buffer().pinned() && editor.vim().doc.text == "abcd");
            Ok(())
        })?
    })
}
