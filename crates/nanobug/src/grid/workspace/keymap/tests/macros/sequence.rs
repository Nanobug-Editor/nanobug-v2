//! Commands bound in the non-text sequence toolbar preserve the outer gesture.
use super::super::{fields::session_keys, macros::keys, *};
use std::time::Duration;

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

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_control_timeout_cannot_expire_a_parent_after_rebinding() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            let short = json!({"keys":"F7", "mode":"normal",
                               "command":"vim.delete_char", "timeout_ms":4000});
            let long = json!({"keys":"F7 F12", "mode":"normal", "command":"vim.motion.right"});
            let pin = json!({"keys":"k", "modal":"sequence", "command":"buffer.pin",
                             "args":{"pinned":true}, "timeout_ms":100});
            let cancel = json!({"keys":"k l", "modal":"sequence", "command":"sequence.cancel"});
            session_keys(ws, json!([short, long, pin, cancel]), w, cx)?;
            keys(ws, w, cx, "q a f7 k")?;
            std::thread::sleep(Duration::from_millis(120));
            let mut immediate = pin.clone();
            immediate["immediate"] = json!(true);
            for (stage, bindings, input) in [
                ("record", None, "escape q"),
                ("unchanged", None, "shift-2 a"),
                ("live", Some(json!([short, long, pin])), "f7 k escape"),
                ("replay", None, "shift-2 a"),
                (
                    "immediate live",
                    Some(json!([short, long, immediate, cancel])),
                    "f7 k escape",
                ),
                ("immediate replay", None, "shift-2 a"),
            ] {
                if let Some(map) = bindings {
                    session_keys(ws, map, w, cx)?;
                }
                keys(ws, w, cx, input)?;
                let editor = &ws.projects.active().editor;
                ensure!(
                    editor.buffer().pinned() && editor.vim().doc.text == "abcd",
                    "{stage} got {:?}, pinned {}",
                    editor.vim().doc.text,
                    editor.buffer().pinned()
                );
                unpin(ws, w, cx)?;
            }
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_control_timeout_follows_a_new_outer_chord_and_undoes_once() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            let parent = json!({"keys":"F7 F12", "mode":"normal",
                                "command":"vim.motion.right", "timeout_ms":4000});
            let pin = json!({"keys":"k F9", "modal":"sequence", "command":"buffer.pin",
                             "args":{"pinned":true}, "timeout_ms":100});
            let cancel = json!({"keys":"k F9 l", "modal":"sequence", "command":"sequence.cancel"});
            session_keys(ws, json!([parent, pin, cancel]), w, cx)?;
            keys(ws, w, cx, "q a f7 k f9")?;
            std::thread::sleep(Duration::from_millis(120));
            keys(ws, w, cx, "escape q")?;
            let editor = &ws.projects.active().editor;
            ensure!(editor.buffer().pinned() && editor.vim().doc.text == "abcd");
            unpin(ws, w, cx)?;
            session_keys(
                ws,
                json!([parent, pin, cancel,
                    {"keys":"F7 k F9", "mode":"normal", "command":"vim.delete_char", "timeout_ms":4000},
                    {"keys":"F7 k F9 m", "mode":"normal", "command":"vim.motion.right"}
                ]),
                w,
                cx,
            )?;
            for (input, expected) in [("2 shift-2 a", "cd"), ("u", "abcd"), ("ctrl-r", "cd")] {
                keys(ws, w, cx, input)?;
                let editor = &ws.projects.active().editor;
                ensure!(
                    !editor.buffer().pinned() && editor.vim().doc.text == expected,
                    "{input} got {:?}, pinned {}",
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
fn native_control_timeout_preserves_a_later_parent_deadline_on_replay() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            let short = json!({"keys":"F7", "mode":"normal",
                               "command":"vim.delete_char", "timeout_ms":300});
            let long = json!({"keys":"F7 F12", "mode":"normal", "command":"vim.motion.right"});
            let pin = json!({"keys":"k", "modal":"sequence", "command":"buffer.pin",
                             "args":{"pinned":true}, "timeout_ms":30});
            session_keys(
                ws,
                json!([short, long, pin,
                    {"keys":"k l", "modal":"sequence", "command":"sequence.cancel"}
                ]),
                w,
                cx,
            )?;
            keys(ws, w, cx, "q a f7 k")?;
            // Both deadlines have passed. The next l must move the cursor,
            // even before the end of the macro could flush a leftover prefix.
            std::thread::sleep(Duration::from_millis(320));
            for input in ["l q", "shift-2 a"] {
                if input == "shift-2 a" {
                    session_keys(ws, json!([short, long, pin]), w, cx)?;
                }
                keys(ws, w, cx, input)?;
                let editor = &ws.projects.active().editor;
                ensure!(
                    editor.buffer().pinned()
                        && editor.vim().doc.text == "bcd"
                        && editor.vim().doc.cursor == 1,
                    "{input} got {:?}, cursor {}, pinned {}",
                    editor.vim().doc.text,
                    editor.vim().doc.cursor,
                    editor.buffer().pinned()
                );
                unpin(ws, w, cx)?;
                keys(ws, w, cx, "u 0")?;
                ensure!(ws.projects.active().editor.vim().doc.text == "abcd");
            }
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_nontext_control_replays_before_either_cancellation_or_a_parent_command() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            let parent = json!({"keys":"F7 F12", "mode":"normal", "command":"vim.delete_char"});
            let sibling = json!({"keys":"F7 x", "mode":"normal", "command":"vim.motion.right"});
            let control = json!({"keys":"k", "modal":"sequence",
                                 "command":"buffer.pin", "args":{"pinned":true}});
            for (finish, expected) in [("escape", "abcd"), ("f12", "bcd"), ("escape x", "bcd")] {
                session_keys(ws, json!([parent, sibling, control]), w, cx)?;
                keys(ws, w, cx, "q a f7 k")?;
                keys(ws, w, cx, finish)?;
                for stage in ["q", "shift-2 a"] {
                    keys(ws, w, cx, stage)?;
                    let editor = &ws.projects.active().editor;
                    ensure!(
                        editor.buffer().pinned() && editor.vim().doc.text == expected,
                        "{finish}, {stage} got {:?}, pinned {}",
                        editor.vim().doc.text,
                        editor.buffer().pinned()
                    );
                    unpin(ws, w, cx)?;
                    if expected != "abcd" {
                        keys(ws, w, cx, "u 0")?;
                        ensure!(ws.projects.active().editor.vim().doc.text == "abcd");
                    }
                }
            }
            session_keys(
                ws,
                json!([parent, sibling, control,
                    {"keys":"F7 k", "mode":"normal", "command":"vim.motion.right"}
                ]),
                w,
                cx,
            )?;
            keys(ws, w, cx, "shift-2 a")?;
            let editor = &ws.projects.active().editor;
            ensure!(editor.vim().doc.text == "acd" && !editor.buffer().pinned());
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_nontext_control_preserves_group_back_and_a_surviving_count() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            session_keys(
                ws,
                json!([
                    {"keys":"<Leader> b F12", "mode":"normal", "command":"vim.motion.right"},
                    {"keys":"<Leader> F10", "mode":"normal", "command":"vim.delete_char"},
                    {"keys":"k", "modal":"sequence", "text":false, "command":"buffer.pin"}
                ]),
                w,
                cx,
            )?;
            for (sequence, expected) in [
                ("space b k backspace f10", "bcd"),
                ("2 space b k escape x", "cd"),
            ] {
                keys(ws, w, cx, "q a")?;
                keys(ws, w, cx, sequence)?;
                for stage in ["q", "shift-2 a"] {
                    keys(ws, w, cx, stage)?;
                    let editor = &ws.projects.active().editor;
                    ensure!(
                        editor.buffer().pinned() && editor.vim().doc.text == expected,
                        "{sequence}, {stage} got {:?}, pinned {}",
                        editor.vim().doc.text,
                        editor.buffer().pinned()
                    );
                    unpin(ws, w, cx)?;
                    keys(ws, w, cx, "u 0")?;
                    ensure!(ws.projects.active().editor.vim().doc.text == "abcd");
                }
            }
            Ok(())
        })?
    })
}
