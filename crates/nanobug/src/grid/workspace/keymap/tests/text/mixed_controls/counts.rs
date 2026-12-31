//! A recorded toolbar gesture can edit a Vim count after rebinding.
use super::*;

fn check_dot(
    ws: &mut Workspace,
    w: &mut Window,
    cx: &mut Context<Workspace>,
    remaining: &str,
    removed: &str,
) -> Result<()> {
    keys(ws, w, cx, ".")?;
    let editor = &ws.projects.active().editor;
    ensure!(
        editor.register().text == removed,
        "dot left {:?}, register {:?}",
        editor.vim().doc.text,
        editor.register().text
    );
    check_edit(ws, w, cx, "dot", remaining, false)
}

fn compare_count_edit(bindings: Value) -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            session_keys(ws, json!([parent(), control("k 2 Delete m l")]), w, cx)?;
            keys(ws, w, cx, "q a i j k 2 delete m escape q")?;
            check_edit(ws, w, cx, "record", "jk2mabcd", false)?;
            session_keys(ws, bindings, w, cx)?;
            for input in ["i j k 2 delete m", "shift-2 a"] {
                keys(ws, w, cx, input)?;
                let editor = &ws.projects.active().editor;
                ensure!(
                    editor.register().text == "a" && !editor.vim().awaiting_key(),
                    "{input} got {:?}, register {:?}",
                    editor.vim().doc.text,
                    editor.register().text
                );
                check_edit(ws, w, cx, input, "bcd", false)?;
                check_dot(ws, w, cx, "bcd", "a")?;
            }
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_rebound_delete_edits_the_deferred_motion_count() -> Result<()> {
    compare_count_edit(json!([
        {"keys":"i j k", "mode":"normal", "command":"vim.operator.delete", "timeout_ms":4000},
        {"keys":"i j k 2 F8", "mode":"normal", "command":"vim.delete_char"},
        {"keys":"m", "mode":"normal", "command":"vim.motion.right"}
    ]))
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_rebound_delete_edits_the_live_motion_count() -> Result<()> {
    compare_count_edit(json!([
        {"keys":"i j k", "mode":"normal", "command":"vim.operator.delete"},
        {"keys":"m", "mode":"normal", "command":"vim.motion.right"}
    ]))
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_rebound_delete_edits_the_leading_command_count() -> Result<()> {
    compare_count_edit(json!([
        {"keys":"i j k", "mode":"normal", "command":"vim.motion.line_start"},
        {"keys":"m", "mode":"normal", "command":"vim.delete_char"}
    ]))
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_rebound_count_key_claimed_by_navigation_does_not_reach_the_new_document() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            let original = ws.projects.active().editor.vim().doc.path.clone().unwrap();
            let second = original.with_file_name("other.txt");
            std::fs::write(&second, "other")?;
            session_keys(ws, json!([parent(), control("k 2 Delete m l")]), w, cx)?;
            keys(ws, w, cx, "q a i j k 2 delete m escape q")?;
            check_edit(ws, w, cx, "record", "jk2mabcd", false)?;
            session_keys(
                ws,
                json!([
                    {"keys":"i j k", "mode":"normal", "command":"vim.operator.delete"},
                    {"keys":"i j k 2 Delete", "mode":"normal", "command":"file.open",
                     "args":{"path":second,"mode":"jump"}},
                    {"keys":"m", "mode":"normal", "command":"vim.motion.right"}
                ]),
                w,
                cx,
            )?;
            keys(ws, w, cx, "shift-2 a")?;
            let editor = &ws.projects.active().editor;
            ensure!(
                editor.buffers()[0].vim.doc.text == "abcd"
                    && editor.vim().doc.path.as_ref() == Some(&second)
                    && editor.vim().doc.text == "other"
                    && editor.vim().doc.cursor == 1
                    && !editor.vim().awaiting_key(),
                "navigation left {:?} at {}",
                editor.vim().doc.text,
                editor.vim().doc.cursor
            );
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_rebound_count_releases_digit_and_delete_aliases_only_when_empty() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            for (gesture, live, original, remaining, removed, cursor) in [
                // 20 becomes 2. Neither 0 nor Delete is the motion yet.
                (
                    "k 2 0 Delete m l",
                    "i j k 2 0 delete m",
                    "jk20mabcd",
                    "cd",
                    "ab",
                    0,
                ),
                // The count is gone. The alias completes the delete, then m moves.
                (
                    "k 2 Delete Delete m l",
                    "i j k 2 delete delete m",
                    "jk2mabcd",
                    "bcd",
                    "a",
                    1,
                ),
                (
                    "k 2 Delete 0 m l",
                    "i j k 2 delete 0 m",
                    "jk20mabcd",
                    "bcd",
                    "a",
                    1,
                ),
            ] {
                session_keys(ws, json!([parent(), control(gesture)]), w, cx)?;
                keys(ws, w, cx, "q a")?;
                keys(ws, w, cx, live)?;
                keys(ws, w, cx, "escape q")?;
                check_edit(ws, w, cx, gesture, original, false)?;
                for deferred in [false, true] {
                    let mut bindings = vec![
                        json!({"keys":"i j k", "mode":"normal", "command":"vim.operator.delete"}),
                        json!({"keys":"m", "mode":"normal", "command":"vim.motion.right"}),
                        json!({"keys":"0", "mode":"normal", "command":"vim.motion.right",
                               "when":"vim.position == \"operator\""}),
                        json!({"keys":"Delete", "mode":"normal", "command":"vim.motion.right",
                               "when":"vim.position == \"operator\""}),
                    ];
                    if deferred {
                        bindings.push(json!({"keys":"i j k 2 0 F8", "mode":"normal",
                                             "command":"vim.delete_char"}));
                    }
                    session_keys(ws, json!(bindings), w, cx)?;
                    for input in [live, "shift-2 a"] {
                        keys(ws, w, cx, input)?;
                        let editor = &ws.projects.active().editor;
                        ensure!(
                            editor.vim().doc.cursor == cursor
                                && editor.register().text == removed
                                && !editor.vim().awaiting_key(),
                            "deferred={deferred} {gesture} {input} got {:?} at {}, register {:?}",
                            editor.vim().doc.text,
                            editor.vim().doc.cursor,
                            editor.register().text
                        );
                        check_edit(ws, w, cx, input, remaining, false)?;
                        check_dot(ws, w, cx, remaining, removed)?;
                    }
                }
            }
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_rebound_count_respects_overrides_masks_and_invalid_continuations() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            let manual =
                json!({"keys":"i j k 2 Delete", "mode":"normal", "command":"vim.motion.right"});
            let mask = json!({"keys":"i j k 2 Delete", "mode":"normal", "unbind":true});
            let delete = json!({"keys":"Delete", "mode":"normal", "command":"vim.delete_char"});
            let invalid = json!({"keys":"F9", "mode":"normal", "command":"vim.delete_char"});
            for (gesture, live, binding, cursor) in [
                ("k 2 Delete m l", "i j k 2 delete m", manual, 2),
                ("k 2 Delete m l", "i j k 2 delete m", mask, 1),
                // No count remains for the second Delete. Neither it nor
                // an invalid F9 may be retried as a standalone deletion.
                (
                    "k 2 Delete Delete m l",
                    "i j k 2 delete delete m",
                    delete,
                    1,
                ),
                ("k 2 F9 m l", "i j k 2 f9 m", invalid, 1),
            ] {
                session_keys(ws, json!([parent(), control(gesture)]), w, cx)?;
                keys(ws, w, cx, "q a")?;
                keys(ws, w, cx, live)?;
                keys(ws, w, cx, "escape q")?;
                check_edit(ws, w, cx, gesture, "jk2mabcd", false)?;
                session_keys(
                    ws,
                    json!([
                        {"keys":"i j k", "mode":"normal", "command":"vim.operator.delete"},
                        {"keys":"i j k 2 F8", "mode":"normal", "command":"vim.delete_char"},
                        {"keys":"m", "mode":"normal", "command":"vim.motion.right"},
                        binding
                    ]),
                    w,
                    cx,
                )?;
                // A motion or an abandoned count must not replace the last edit.
                keys(ws, w, cx, "x u 0")?;
                for input in [live, "shift-2 a"] {
                    let editor = &ws.projects.active().editor;
                    let register = editor.register().text.clone();
                    let history = editor.vim().doc.history_position();
                    keys(ws, w, cx, input)?;
                    let editor = &ws.projects.active().editor;
                    let vim = editor.vim();
                    ensure!(
                        vim.doc.text == "abcd"
                            && vim.doc.cursor == cursor
                            && !vim.awaiting_key()
                            && editor.register().text == register
                            && vim.doc.history_position() == history,
                        "{gesture} {input} got {:?} at {}, register {:?}",
                        vim.doc.text,
                        vim.doc.cursor,
                        editor.register().text
                    );
                    keys(ws, w, cx, "0")?;
                    check_dot(ws, w, cx, "bcd", "a")?;
                }
            }
            Ok(())
        })?
    })
}
