//! Rebinding a toolbar gesture can hand a shortcut to Vim before its recorded end.
mod arguments;
mod insert_replay;
mod prompts;

use super::*;
use nanobug::vim::Mode;

// Counted playback may yield to the event loop between iterations.
async fn wait_for_counted_playback(
    handle: gpui::WindowHandle<Workspace>,
    app: &mut gpui::AsyncApp,
) -> Result<()> {
    use std::time::{Duration, Instant};
    let until = Instant::now() + Duration::from_secs(10);
    while handle.update(app, |ws, _, _| ws.playback.is_some())? {
        ensure!(Instant::now() < until, "2@a never finished");
        app.background_executor()
            .timer(Duration::from_millis(10))
            .await;
    }
    Ok(())
}

fn check_right_motion(
    ws: &mut Workspace,
    w: &mut Window,
    cx: &mut Context<Workspace>,
    stage: &str,
    input: &'static str,
) -> Result<()> {
    check_motion(ws, w, cx, stage, input, ("abcd", 1))
}

fn check_motion(
    ws: &mut Workspace,
    w: &mut Window,
    cx: &mut Context<Workspace>,
    stage: &str,
    input: &'static str,
    (text, cursor): (&str, usize),
) -> Result<()> {
    let editor = &ws.projects.active().editor;
    let previous = editor.register().text.clone();
    let history = editor.vim().doc.history_position();
    keys(ws, w, cx, input)?;
    let editor = &ws.projects.active().editor;
    let vim = editor.vim();
    ensure!(
        vim.doc.text == text
            && vim.doc.cursor == cursor
            && !vim.awaiting_key()
            && vim.mode == Mode::Normal
            && ws.projects.active().focus == Focus::Editor
            && editor.register().text == previous
            && vim.doc.history_position() == history,
        "{stage} {input} got {:?}, cursor {}, {:?}, register {:?}, history {:?}",
        vim.doc.text,
        vim.doc.cursor,
        vim.mode,
        editor.register().text,
        vim.doc.history_position()
    );
    keys(ws, w, cx, "0")
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_cancelled_motion_alias_releases_the_rebound_operator() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            for (stage, gesture) in [
                ("cancelled", "q a i j k f9 escape m escape q"),
                ("mismatched", "q a i j k f9 m escape q"),
            ] {
                session_keys(
                    ws,
                    json!([
                        parent(),
                        control("k F9 l"),
                        masked_escape(),
                        hint_action(),
                        insert("m", "+")
                    ]),
                    w,
                    cx,
                )?;
                keys(ws, w, cx, gesture)?;
                check_edit(ws, w, cx, stage, "jk+abcd", false)?;
                session_keys(
                    ws,
                    json!([
                        {"keys":"i j", "mode":"normal", "command":"vim.operator.delete"},
                        {"keys":"k F9 l", "mode":"normal", "command":"vim.motion.right"},
                        {"keys":"m", "mode":"normal", "command":"vim.motion.right"}
                    ]),
                    w,
                    cx,
                )?;
                check_right_motion(ws, w, cx, stage, "i j k f9 escape m")?;
                check_right_motion(ws, w, cx, stage, "shift-2 a")?;
            }
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_cancelled_control_ends_a_suffix_already_owned_by_vim() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            session_keys(ws, json!([parent(), control("k F9 l"), masked_escape(), hint_action()]), w, cx)?;
            keys(ws, w, cx, "q a i j k f9 escape m escape q")?;
            check_edit(ws, w, cx, "record", "jk+abcd", false)?;
            for (position, binding, motion) in [
                ("operator", "vim.operator.delete", "vim.motion.right"),
                ("inner", "vim.object.inner", "vim.object.inner_word"),
                ("around", "vim.object.around", "vim.object.around_word"),
            ] {
                let mut bindings = vec![
                    json!({"keys":"m", "mode":"normal", "when":"vim.position == \"command\"", "command":"vim.motion.right"}),
                    json!({"keys":"m", "mode":"normal", "when":format!("vim.position == \"{position}\""), "command":motion}),
                ];
                if position == "operator" {
                    bindings.push(json!({"keys":"i j k F9", "mode":"normal", "command":binding}));
                } else {
                    bindings.push(json!({"keys":"i j", "mode":"normal", "command":"vim.operator.delete"}));
                    bindings.push(json!({"keys":"k F9", "mode":"normal", "command":binding}));
                }
                session_keys(ws, json!(bindings), w, cx)?;
                check_right_motion(ws, w, cx, position, "i j k f9 escape m")?;
                check_right_motion(ws, w, cx, position, "shift-2 a")?;
            }
            // The toolbar alone owns k F9 here. Cancelling it leaves
            // the original j m motion and its operator intact.
            session_keys(ws, json!([
                {"keys":"i", "mode":"normal", "command":"vim.operator.delete"},
                {"keys":"j m", "mode":"normal", "command":"vim.motion.right"},
                {"keys":"k F9 l", "modal":"sequence", "command":"sequence.cancel"}
            ]), w, cx)?;
            keys(ws, w, cx, "shift-2 a")?;
            ensure!(ws.projects.active().editor.register().text == "a");
            check_edit(ws, w, cx, "untouched parent", "bcd", false)
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_function_key_can_only_continue_the_rebound_operator() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            session_keys(ws, json!([parent(), control("k F9 m l")]), w, cx)?;
            keys(ws, w, cx, "q a i j k f9 m escape q")?;
            check_edit(ws, w, cx, "record", "jkmabcd", false)?;
            let delete = json!({"keys":"i j k", "mode":"normal", "command":"vim.operator.delete"});
            let right = json!({"keys":"m", "mode":"normal", "command":"vim.motion.right"});
            let standalone = json!({"keys":"F9", "mode":"normal", "command":"vim.delete_char"});
            // Once Vim has the operator, a non-motion F9 can't be skipped
            // (joining the delete to m) or retried as a separate deletion.
            session_keys(ws, json!([delete, right, standalone]), w, cx)?;
            check_right_motion(ws, w, cx, "invalid F9", "shift-2 a")?;
            let motion = json!({"keys":"F9", "mode":"normal", "command":"vim.motion.right",
                                "when":"vim.position == \"operator\""});
            let sibling = json!({"keys":"i j k F8", "mode":"normal", "command":"vim.delete_char"});
            for (stage, bindings) in [
                ("direct", json!([delete, right, motion])),
                ("deferred", json!([delete, right, motion, sibling])),
            ] {
                session_keys(ws, bindings, w, cx)?;
                for input in ["i j k f9 m", "shift-2 a"] {
                    keys(ws, w, cx, input)?;
                    let editor = &ws.projects.active().editor;
                    ensure!(
                        editor.vim().doc.cursor == 1 && editor.register().text == "a",
                        "{stage} {input} wrong motion"
                    );
                    check_edit(ws, w, cx, format_args!("{stage} {input}"), "bcd", false)?;
                }
            }
            session_keys(
                ws,
                json!([delete, right, motion, sibling,
                    {"keys":"i j k F9", "mode":"normal", "unbind":true}
                ]),
                w,
                cx,
            )?;
            check_right_motion(ws, w, cx, "masked F9", "shift-2 a")?;
            session_keys(
                ws,
                json!([delete, right, standalone,
                    {"keys":"i j k F9 m", "mode":"normal", "command":"vim.delete_char"}
                ]),
                w,
                cx,
            )?;
            keys(ws, w, cx, "2 shift-2 a")?;
            check_edit(ws, w, cx, "manual override twice", "cd", false)
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_control_timeout_cannot_leave_an_operator_for_the_next_motion() -> Result<()> {
    use std::time::Duration;
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            let mut slow = control("k F9 l");
            slow["timeout_ms"] = json!(100);
            session_keys(ws, json!([parent(), slow, insert("m", "+")]), w, cx)?;
            keys(ws, w, cx, "q a i j k f9")?;
            std::thread::sleep(Duration::from_millis(120));
            ws.expire_sequence_deadlines(w, cx);
            ensure!(ws.projects.active().editor.vim().doc.text == "jkabcd");
            keys(ws, w, cx, "m escape q")?;
            check_edit(ws, w, cx, "record", "jk+abcd", false)?;
            let right = json!({"keys":"m", "mode":"normal", "command":"vim.motion.right"});
            let longer = json!({"keys":"i j k F9 x", "mode":"normal", "command":"vim.delete_char"});
            for command in ["vim.operator.delete", "vim.replace_char", "vim.motion.find"] {
                let short = json!({"keys":"i j k F9", "mode":"normal", "command":command});
                session_keys(ws, json!([short, right]), w, cx)?;
                check_right_motion(ws, w, cx, "immediate", "shift-2 a")?;
                session_keys(ws, json!([short, right, longer]), w, cx)?;
                check_right_motion(ws, w, cx, "short at timeout", "shift-2 a")?;
            }
            for command in ["vim.motion.find", "vim.motion.search"] {
                let mut bindings = arguments::rebound_motion(command, true);
                bindings.push(right.clone());
                session_keys(ws, json!(bindings), w, cx)?;
                check_right_motion(ws, w, cx, command, "shift-2 a")?;
            }
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_closing_a_nontext_parent_cancels_its_rebound_operator() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            let parent = json!({"keys":"F7 F12", "mode":"normal", "command":"vim.motion.right"});
            let pin = json!({"keys":"k", "modal":"sequence", "command":"buffer.pin",
                             "args":{"pinned":true}});
            let right = json!({"keys":"m", "mode":"normal", "command":"vim.motion.right"});
            session_keys(ws, json!([parent, pin, right]), w, cx)?;
            check_right_motion(ws, w, cx, "record", "q a f7 k escape m q")?;
            ensure!(ws.projects.active().editor.buffer().pinned());
            for command in [
                "vim.operator.delete",
                "vim.replace_char",
                "vim.macro.select",
            ] {
                session_keys(
                    ws,
                    json!([right,
                        {"keys":"F7 k", "mode":"normal", "command":command}
                    ]),
                    w,
                    cx,
                )?;
                check_right_motion(ws, w, cx, command, "shift-2 a")?;
            }
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_rebound_cancel_preserves_a_named_register_and_a_standalone_count() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            session_keys(
                ws,
                json!([
                    {"keys":"j 2 j", "mode":"insert", "command":"buffer.pin", "timeout_ms":4000},
                    control("k F9 l"), masked_escape(), hint_action()
                ]),
                w,
                cx,
            )?;
            keys(ws, w, cx, "q a i j 2 k f9 escape m escape q")?;
            check_edit(ws, w, cx, "record", "j2k+abcd", false)?;
            session_keys(
                ws,
                json!([
                    {"keys":"i", "mode":"normal", "command":"vim.select_register"},
                    {"keys":"k F9 l", "mode":"normal", "command":"vim.motion.right"},
                    {"keys":"m", "mode":"normal", "command":"vim.delete_char"}
                ]),
                w,
                cx,
            )?;
            for input in ["i j 2 k f9 escape m", "shift-2 a"] {
                keys(ws, w, cx, input)?;
                let editor = &ws.projects.active().editor;
                ensure!(
                    editor.vim().doc.text == "cd" && !editor.vim().awaiting_key(),
                    "{input} got {:?}",
                    editor.vim().doc.text
                );
                keys(ws, w, cx, "shift-' j shift-p")?;
                ensure!(
                    ws.projects.active().editor.vim().doc.text == "abcd",
                    "{input} register j"
                );
                // Overwrite j with a different value before the next deletion.
                keys(ws, w, cx, "0 shift-' j y l 0")?;
            }
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_back_only_keeps_a_parent_that_still_owns_the_rebound_prefix() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            let pin = json!({"keys":"k", "modal":"sequence", "command":"buffer.pin",
                             "args":{"pinned":true}});
            let right = json!({"keys":"F10", "mode":"normal", "command":"vim.motion.right"});
            session_keys(
                ws,
                json!([pin,
                    {"keys":"<Leader> b F12", "mode":"normal", "command":"vim.delete_char"},
                    {"keys":"<Leader> F10", "mode":"normal", "command":"vim.motion.right"}
                ]),
                w,
                cx,
            )?;
            check_right_motion(ws, w, cx, "record", "q a space b k backspace f10 q")?;
            ensure!(ws.projects.active().editor.buffer().pinned());
            check_right_motion(ws, w, cx, "unchanged", "shift-2 a")?;
            session_keys(
                ws,
                json!([right,
                    {"keys":"<Leader> b k", "mode":"normal", "command":"vim.operator.delete"}
                ]),
                w,
                cx,
            )?;
            check_right_motion(ws, w, cx, "rebound", "shift-2 a")
        })?
    })
}
