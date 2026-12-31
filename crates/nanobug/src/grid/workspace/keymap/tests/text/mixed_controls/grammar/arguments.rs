//! A recorded control can reach a Vim argument even when no shortcut can start there.
use super::*;

pub(super) fn rebound_motion(command: &str, delayed: bool) -> Vec<Value> {
    let mut bindings = vec![
        json!({"keys":"i j k", "mode":"normal", "command":"vim.operator.delete"}),
        json!({"keys":"F9", "mode":"normal", "when":"vim.position == \"operator\"", "command":command}),
        json!({"keys":"b", "mode":"normal", "command":"vim.motion.right"}),
    ];
    if delayed {
        // Delay the operator until the next key rules out its longer sibling.
        bindings.push(json!({"keys":"i j k F8", "mode":"normal", "command":"vim.delete_char"}));
    }
    bindings
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_find_accepts_its_own_literal_and_undoes_multiple_iterations_together() -> Result<()> {
    use gpui::EntityInputHandler;
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            session_keys(ws, json!([parent(), control("k F9 b l")]), w, cx)?;
            keys(ws, w, cx, "q a i j k f9 b escape q")?;
            check_edit(ws, w, cx, "record", "jkbabcd", false)?;
            keys(ws, w, cx, "i")?;
            ws.replace_text_in_range(None, "ab", w, cx);
            keys(ws, w, cx, "escape 0")?;
            ensure!(ws.projects.active().editor.vim().doc.text == "ababcd");
            for delayed in [false, true] {
                session_keys(ws, json!(rebound_motion("vim.motion.find", delayed)), w, cx)?;
                keys(ws, w, cx, "i j k f9")?;
                ws.replace_text_in_range(None, "b", w, cx);
                ensure!(ws.projects.active().editor.vim().doc.text == "abcd");
                keys(ws, w, cx, "u 0")?;
                ensure!(ws.projects.active().editor.vim().doc.text == "ababcd");
                keys(ws, w, cx, "2 shift-2 a")?;
                let editor = &ws.projects.active().editor;
                ensure!(
                    editor.vim().doc.text == "cd" && editor.register().text == "ab",
                    "repeated find got {:?}, register {:?}",
                    editor.vim().doc.text,
                    editor.register().text
                );
                keys(ws, w, cx, "u 0")?;
                ensure!(ws.projects.active().editor.vim().doc.text == "ababcd");
            }
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_omitted_invalid_suffix_ends_the_rebound_search_prompt() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            let motion = |command| json!([
                {"keys":"F9", "mode":"normal", "when":"vim.position == \"operator\"", "command":command},
                {"keys":"F10", "mode":"normal", "unbind":true},
                {"keys":"b", "mode":"normal", "command":"vim.motion.right"},
                {"keys":"Enter", "mode":"normal", "command":"vim.motion.right"}
            ]);
            session_keys(ws, motion("vim.object.inner"), w, cx)?;
            for stage in ["q a d f9 f10 b enter q", "shift-2 a"] {
                keys(ws, w, cx, stage)?;
                let vim = ws.projects.active().editor.vim();
                ensure!(vim.doc.text == "abcd" && vim.doc.cursor == 2 && vim.mode == Mode::Normal,
                    "{stage} got {:?}, cursor {}, {:?}", vim.doc.text, vim.doc.cursor, vim.mode);
                keys(ws, w, cx, "0")?;
                session_keys(ws, motion("vim.motion.search"), w, cx)?;
            }
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_text_release_preserves_an_operator_search_already_open_while_recording() -> Result<()> {
    use gpui::EntityInputHandler;
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            session_keys(
                ws,
                json!([
                    {"keys":"c c", "mode":"search", "text":true, "command":"buffer.pin"},
                    control("d F9 l")
                ]),
                w,
                cx,
            )?;
            for path in ["commit", "mismatch"] {
                keys(ws, w, cx, "q a d / c")?;
                if path == "commit" {
                    ws.replace_text_in_range(None, "d", w, cx);
                } else {
                    keys(ws, w, cx, "d f9")?;
                }
                for input in ["enter q", "shift-2 a"] {
                    keys(ws, w, cx, input)?;
                    check_edit(ws, w, cx, format_args!("{path} {input}"), "cd", false)?;
                }
            }
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_cancelled_register_expression_leaves_the_next_command_in_normal_mode() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            session_keys(
                ws,
                json!([
                    parent(),
                    control("k F9 = l"),
                    masked_escape(),
                    hint_action()
                ]),
                w,
                cx,
            )?;
            keys(ws, w, cx, "q a i j k f9 = escape m escape q")?;
            check_edit(ws, w, cx, "record", "jk=+abcd", false)?;
            session_keys(
                ws,
                json!([
                    {"keys":"i j k F9", "mode":"normal", "command":"vim.select_register"},
                    {"keys":"m", "mode":"normal", "command":"vim.motion.right"}
                ]),
                w,
                cx,
            )?;
            check_right_motion(ws, w, cx, "register expression", "shift-2 a")
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_cancelled_find_cannot_consume_the_next_motion_as_an_argument() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            let mut action = hint_action();
            action["keys"] = json!("b");
            for input in ["q a i j k f9 escape b escape q", "q a i j k f9 b escape q"] {
                session_keys(
                    ws,
                    json!([
                        parent(),
                        control("k F9 l"),
                        masked_escape(),
                        action,
                        insert("b", "+")
                    ]),
                    w,
                    cx,
                )?;
                keys(ws, w, cx, input)?;
                check_edit(ws, w, cx, input, "jk+abcd", false)?;
                for motion in [
                    "vim.motion.find",
                    "vim.motion.find_back",
                    "vim.motion.till",
                    "vim.motion.till_back",
                    "vim.motion.mark",
                    "vim.motion.mark_line",
                    "vim.motion.local_mark",
                    "vim.motion.local_mark_line",
                    "vim.motion.search",
                    "vim.motion.search_back",
                ] {
                    for delayed in [false, true] {
                        session_keys(ws, json!(rebound_motion(motion, delayed)), w, cx)?;
                        if motion == "vim.motion.find" {
                            check_right_motion(ws, w, cx, motion, "i j k f9 escape b")?;
                        }
                        check_right_motion(ws, w, cx, motion, "shift-2 a")?;
                    }
                }
                for command in [
                    "vim.replace_char",
                    "vim.virtual_replace_char",
                    "vim.set_mark",
                    "vim.select_register",
                    "vim.macro.select",
                ] {
                    session_keys(
                        ws,
                        json!([
                            {"keys":"i j k F9", "mode":"normal", "command":command},
                            {"keys":"b", "mode":"normal", "command":"vim.motion.right"}
                        ]),
                        w,
                        cx,
                    )?;
                    check_right_motion(ws, w, cx, command, "shift-2 a")?;
                }
                for command in ["vim.literal_input", "vim.digraph", "vim.insert.register"] {
                    session_keys(
                        ws,
                        json!([
                            {"keys":"j k F9", "mode":"insert", "command":command},
                            insert("b", "+")
                        ]),
                        w,
                        cx,
                    )?;
                    keys(ws, w, cx, "shift-2 a")?;
                    check_edit(ws, w, cx, command, "+abcd", false)?;
                    keys(ws, w, cx, ".")?;
                    check_edit(ws, w, cx, format_args!("repeat {command}"), "+abcd", false)?;
                }
            }
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_cancelled_operator_search_cannot_submit_the_next_gesture() -> Result<()> {
    use gpui::EntityInputHandler;
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            keys(ws, w, cx, "l l r")?;
            ws.replace_text_in_range(None, "m", w, cx);
            keys(ws, w, cx, "0")?;
            ensure!(ws.projects.active().editor.vim().doc.text == "abmd");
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
            keys(ws, w, cx, "q a i j k f9 escape m enter escape q")?;
            let vim = ws.projects.active().editor.vim();
            ensure!(vim.doc.text == "jk+\nabmd", "recorded {:?}", vim.doc.text);
            keys(ws, w, cx, "u 0")?;
            ensure!(ws.projects.active().editor.vim().doc.text == "abmd");
            let right = json!({"keys":"m", "mode":"normal", "command":"vim.motion.right"});
            for delayed in [false, true] {
                for search in ["vim.motion.search", "vim.motion.search_back"] {
                    let mut bindings = rebound_motion(search, delayed);
                    bindings.push(right.clone());
                    bindings.push(
                        json!({"keys":"Enter", "mode":"normal", "command":"vim.motion.right"}),
                    );
                    session_keys(ws, json!(bindings), w, cx)?;
                    for input in ["i j k f9 escape m enter", "shift-2 a"] {
                        check_motion(ws, w, cx, search, input, ("abmd", 2))?;
                    }
                }
                let mut bindings = rebound_motion("vim.motion.search", delayed);
                bindings.push(right.clone());
                session_keys(ws, json!(bindings), w, cx)?;
                keys(ws, w, cx, "i j k f9")?;
                ws.replace_text_in_range(None, "m", w, cx);
                keys(ws, w, cx, "enter")?;
                let editor = &ws.projects.active().editor;
                ensure!(editor.register().text == "ab" && editor.vim().doc.text == "md");
                keys(ws, w, cx, "u 0")?;
                ensure!(ws.projects.active().editor.vim().doc.text == "abmd");
            }
            // A search without an operator is an ordinary field. It should
            // consume both the text and Enter, leaving the deletion uncalled.
            session_keys(
                ws,
                json!([
                    {"keys":"i j k F9", "mode":"normal", "command":"vim.motion.search"},
                    right,
                    {"keys":"Enter", "mode":"normal", "command":"vim.delete_char"}
                ]),
                w,
                cx,
            )?;
            check_motion(ws, w, cx, "search", "shift-2 a", ("abmd", 2))
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_cancelled_operator_search_restores_a_preview_before_the_next_motion() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            session_keys(
                ws,
                json!([parent(), control("k F9 c l"), masked_escape()]),
                w,
                cx,
            )?;
            keys(ws, w, cx, "q a i j k f9 c escape enter escape q")?;
            check_edit(ws, w, cx, "record", "jkc\nabcd", false)?;
            let mut bindings = rebound_motion("vim.motion.search", true);
            bindings.push(json!({"keys":"Enter", "mode":"normal", "command":"vim.motion.right"}));
            session_keys(ws, json!(bindings), w, cx)?;
            check_right_motion(ws, w, cx, "preview", "shift-2 a")?;
            bindings
                .push(json!({"keys":"c c", "mode":"search", "text":true, "command":"buffer.pin"}));
            session_keys(ws, json!(bindings), w, cx)?;
            check_right_motion(ws, w, cx, "delayed preview", "shift-2 a")
        })?
    })
}
