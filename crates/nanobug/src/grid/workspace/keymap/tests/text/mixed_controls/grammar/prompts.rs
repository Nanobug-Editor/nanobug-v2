//! A recorded text gesture may borrow a prompt or open a new one.
use super::*;

fn enter_right() -> Value {
    json!({"keys":"Enter", "mode":"normal", "command":"vim.motion.right"})
}

fn search_motion() -> Value {
    json!({"keys":"F9", "mode":"normal", "when":"vim.position == \"operator\"", "command":"vim.motion.search"})
}

fn pin(mode: &str) -> Value {
    json!({"keys":"<Leader> F12", "mode":mode, "text":true, "command":"buffer.pin",
           "args":{"pinned":true}, "timeout_ms":4000})
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_cancel_ends_the_first_operator_search_in_another_document() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            let source = ws.projects.active().editor.vim().doc.path.clone().unwrap();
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
            check_edit(ws, w, cx, "record", "jk+\nabcd", false)?;
            keys(ws, w, cx, "/ escape")?;
            let previous = ws.projects.active().editor.register().text.clone();
            for (file, input) in [
                ("typed.txt", "i j k f9 escape m enter"),
                ("other.txt", "shift-2 a"),
            ] {
                // Both runs navigate before opening the target's first search.
                let target = source.with_file_name(file);
                std::fs::write(&target, "abmd")?;
                session_keys(
                    ws,
                    json!([
                        {"keys":"i j", "mode":"normal", "command":"file.open",
                         "args":{"path":target,"mode":"jump"}},
                        {"keys":"F8", "mode":"normal", "command":"file.open",
                         "args":{"path":source,"mode":"jump"}},
                        {"keys":"k", "mode":"normal", "command":"vim.operator.delete"},
                        search_motion(),
                        {"keys":"m", "mode":"normal", "command":"vim.motion.right"},
                        enter_right()
                    ]),
                    w,
                    cx,
                )?;
                keys(ws, w, cx, input)?;
                let editor = &ws.projects.active().editor;
                let vim = editor.vim();
                ensure!(
                    vim.doc.path.as_ref() == Some(&target)
                        && vim.doc.text == "abmd"
                        && vim.doc.cursor == 2
                        && vim.mode == Mode::Normal
                        && !vim.awaiting_key()
                        && vim.doc.previous_history_position().is_none()
                        && editor.register().text == previous
                        && ws.projects.active().focus == Focus::Editor,
                    "{input} left {:?} at {}, {:?}, register {:?}",
                    vim.doc.text,
                    vim.doc.cursor,
                    vim.mode,
                    editor.register().text
                );
                keys(ws, w, cx, "f8")?;
                let vim = ws.projects.active().editor.vim();
                ensure!(vim.doc.path.as_ref() == Some(&source) && vim.doc.text == "abcd");
            }
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_cancelling_a_reopened_search_keeps_the_next_two_motions_independent() -> Result<()> {
    use std::time::Duration;
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            let rebound = json!([
                {"keys":"j", "mode":"search", "text":true, "command":"vim.leave_mode"},
                {"keys":"k", "mode":"normal", "command":"vim.operator.delete"},
                search_motion(),
                {"keys":"b", "mode":"normal", "command":"vim.motion.right"},
                enter_right()
            ]);
            for end in ["cancel", "mismatch", "timeout"] {
                let mut chord = control("k 2 Delete F9 l");
                if end == "timeout" {
                    chord["timeout_ms"] = json!(100);
                }
                let mut bindings = vec![
                    json!({"keys":"j j", "mode":"search", "text":true, "command":"buffer.pin", "timeout_ms":4000}),
                    chord, masked_escape(),
                    json!({"keys":"b", "modal":"sequence", "text":true, "command":"text.commit", "args":{"text":"b"}}),
                ];
                if end != "cancel" {
                    bindings.push(json!({"keys":"b", "mode":"search", "text":true,
                                         "command":"text.commit", "args":{"text":"b"}}));
                }
                session_keys(ws, json!(bindings), w, cx)?;
                keys(ws, w, cx, "q a d / j k 2 delete f9")?;
                if end == "cancel" {
                    keys(ws, w, cx, "escape")?;
                } else if end == "timeout" {
                    std::thread::sleep(Duration::from_millis(120));
                    ws.expire_sequence_deadlines(w, cx);
                }
                keys(ws, w, cx, "b")?;
                let vim = ws.projects.active().editor.vim();
                ensure!(vim.mode == Mode::Search && vim.command == "jk2b", "{end}: {:?}", vim.command);
                keys(ws, w, cx, "enter q")?;
                ensure!(ws.projects.active().editor.vim().doc.text == "abcd");
                session_keys(ws, rebound.clone(), w, cx)?;
                for input in ["d / j k 2 delete f9 escape b enter", "shift-2 a"] {
                    check_motion(ws, w, cx, end, input, ("abcd", 2))?;
                }
            }
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_click_keeps_the_original_operator_search_for_shadowed_text() -> Result<()> {
    run_key_test(async move |handle, app| {
        for field in [Some("c"), None, Some("c c")] {
            handle.update(app, |ws, w, cx| -> Result<()> {
                let mut bindings = vec![pin("search"), control("c l"), enter_right()];
                if let Some(keys) = field {
                    bindings.push(json!({"keys":keys, "mode":"search", "text":true,
                                         "command":"text.commit", "args":{"text":"!"}}));
                }
                session_keys(ws, json!(bindings), w, cx)?;
                keys(ws, w, cx, "q a d / space c")
            })??;
            native_test::click_hint_row(handle, app, "F12", false).await?;
            handle.update(app, |ws, w, cx| -> Result<()> {
                for input in ["enter q", "shift-2 a"] {
                    keys(ws, w, cx, input)?;
                    check_edit(ws, w, cx, format_args!("{field:?}, {input}"), "cd", true)?;
                    ensure!(ws.projects.active().editor.register().text == "ab");
                }
                Ok(())
            })??;
        }
        Ok(())
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_click_ends_the_rebound_operator_search_after_its_text() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            session_keys(ws, json!([pin("insert"), control("k F9 c l")]), w, cx)?;
            keys(ws, w, cx, "q a i space k f9 c")
        })??;
        native_test::click_hint_row(handle, app, "F12", false).await?;
        handle.update(app, |ws, w, cx| -> Result<()> {
            for input in ["enter escape q", "shift-2 a"] {
                keys(ws, w, cx, input)?;
                check_edit(ws, w, cx, input, "kc\nabcd", true)?;
            }
            keys(ws, w, cx, "2 shift-2 a")
        })??;
        wait_for_counted_playback(handle, app).await?;
        handle.update(app, |ws, w, cx| -> Result<()> {
            check_edit(ws, w, cx, "2@a", "kc\nkc\nabcd", true)?;
            for delayed in [false, true] {
                let mut bindings = vec![
                    json!({"keys":"i k", "mode":"normal", "command":"vim.operator.delete"}),
                    search_motion(), enter_right(),
                ];
                if delayed {
                    bindings.push(json!({"keys":"i k F8", "mode":"normal", "command":"vim.delete_char"}));
                }
                for buffered in [false, true] {
                    if buffered {
                        bindings.push(json!({"keys":"c c", "mode":"search", "text":true, "command":"buffer.pin"}));
                    }
                    session_keys(ws, json!(bindings), w, cx)?;
                    let stage = format!("delayed {delayed}, buffered {buffered}");
                    check_right_motion(ws, w, cx, &stage, "shift-2 a")?;
                    unpin(ws, w, cx)?;
                }
            }
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_typed_sequence_keeps_the_search_it_opened_until_cancellation() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            session_keys(ws, json!([
                {"keys":"j k c l", "mode":"insert", "command":"buffer.pin", "timeout_ms":4000},
                control("d l"), masked_escape()
            ]), w, cx)?;
            keys(ws, w, cx, "q a i j k c d escape enter escape q")?;
            check_edit(ws, w, cx, "record", "jkcd\nabcd", false)?;
            session_keys(ws, json!([
                {"keys":"i j", "mode":"normal", "command":"vim.operator.delete"},
                {"keys":"k", "mode":"normal", "when":"vim.position == \"operator\"", "command":"vim.motion.search"},
                enter_right()
            ]), w, cx)?;
            check_right_motion(ws, w, cx, "typed sequence", "shift-2 a")?;
            // Appending keeps the previous gesture intact. The public
            // register still contains just the keys the user typed.
            keys(ws, w, cx, "q shift-a l q 0")?;
            let listing = ws.projects.active_mut().editor
                .edit(|vim, register| vim.execute_ex_line("registers a", register));
            let nanobug::vim::Action::ShowListing(text) = listing.action else {
                anyhow::bail!("missing register a")
            };
            ensure!(text.lines().last().is_some_and(|line| line.ends_with("\"a   ijkcd^J\u{1b}l")),
                    "unexpected register text {text:?}");
            check_motion(ws, w, cx, "appended sequence", "shift-2 a", ("abcd", 2))
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_clicked_expression_text_requires_the_macros_own_draft() -> Result<()> {
    use nanobug::commands::Status;
    run_key_test(async move |handle, app| {
        for (owned, input) in [
            (true, "q a shift-; ctrl-r = space 2"),
            (false, "q a i ctrl-r = space 2"),
        ] {
            handle.update(app, |ws, w, cx| -> Result<()> {
                session_keys(ws, json!([
                    pin("command"), control("2 l"),
                    {"keys":"2", "mode":"command", "text":true, "command":"text.commit", "args":{"text":"8"}},
                    {"keys":"x", "mode":"command", "text":true, "command":"vim.leave_mode"}
                ]), w, cx)?;
                keys(ws, w, cx, input)
            })??;
            native_test::click_hint_row(handle, app, "F12", false).await?;
            handle.update(app, |ws, w, cx| -> Result<()> {
                let editor = &ws.projects.active().editor;
                ensure!(editor.vim().prompt() == '=' && editor.vim().command == "2");
                if owned {
                    // Escape must still cancel the expression. Only x closes
                    // the outer command line. In Normal mode x would delete.
                    check_motion(ws, w, cx, "nested expression", "escape x q", ("abcd", 0))?;
                    unpin(ws, w, cx)?;
                    check_motion(ws, w, cx, "nested expression", "shift-2 a", ("abcd", 0))?;
                    unpin(ws, w, cx)?;
                } else {
                    keys(ws, w, cx, "enter escape q")?;
                    check_edit(ws, w, cx, "record", "2abcd", true)?;
                    let job = ws.execute_command(
                        "vim.macro.play",
                        json!({"register":"a"}),
                        Call::user(Source::Keyboard),
                        w,
                        cx,
                    );
                    let editor = &ws.projects.active().editor;
                    ensure!(job.status() == Status::Denied, "{:?}", job.status());
                    ensure!(!editor.buffer().pinned() && editor.vim().doc.text == "abcd");
                }
                Ok(())
            })??;
        }
        Ok(())
    })
}

fn unpin(ws: &mut Workspace, w: &mut Window, cx: &mut Context<Workspace>) -> Result<()> {
    ensure!(ws.projects.active().editor.buffer().pinned());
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
fn native_cancellation_ends_a_reopened_register_expression() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            session_keys(ws, json!([
                {"keys":"j j", "mode":"command", "text":true, "command":"buffer.pin", "timeout_ms":4000},
                control("k = l"), masked_escape(), hint_action()
            ]), w, cx)?;
            keys(ws, w, cx, "q a shift-' = j k = escape m escape q")?;
            ensure!(ws.projects.active().editor.vim().mode == Mode::Normal);
            session_keys(ws, json!([
                {"keys":"j", "mode":"command", "text":true, "command":"vim.leave_mode"},
                {"keys":"k", "mode":"normal", "command":"vim.select_register"},
                {"keys":"m", "mode":"normal", "command":"vim.motion.right"}
            ]), w, cx)?;
            for input in ["shift-' = j k = escape m escape", "shift-2 a"] {
                check_right_motion(ws, w, cx, "reopened expression", input)?;
            }
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_leaving_a_clicked_group_keeps_the_original_search_and_its_literal_prefix() -> Result<()> {
    use gpui::EntityInputHandler;
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            keys(ws, w, cx, "l l i")?;
            ws.replace_text_in_range(None, " ", w, cx);
            keys(ws, w, cx, "escape 0")?;
            session_keys(ws, json!([
                {"keys":"<Leader> b F12", "mode":"search", "text":true, "command":"buffer.pin", "timeout_ms":4000},
                control("c l"), enter_right(),
                {"keys":"c", "mode":"search", "text":true, "command":"text.commit", "args":{"text":"!"}},
                {"keys":"F10", "modal":"sequence", "command":"sequence.cancel"}
            ]), w, cx)?;
            keys(ws, w, cx, "q a d / space c")
        })??;
        native_test::click_hint_row(handle, app, "b", true).await?;
        handle.update(app, |ws, w, cx| -> Result<()> {
            keys(ws, w, cx, "f10")?;
            ensure!(ws.projects.active().editor.vim().command == " c");
            for input in ["enter q", "shift-2 a"] {
                keys(ws, w, cx, input)?;
                let editor = &ws.projects.active().editor;
                ensure!(
                    editor.vim().doc.text == " cd"
                        && editor.register().text == "ab"
                        && !editor.buffer().pinned(),
                    "{input} got {:?}",
                    editor.vim().doc.text
                );
                keys(ws, w, cx, "u 0")?;
                ensure!(ws.projects.active().editor.vim().doc.text == "ab cd");
            }
            Ok(())
        })?
    })
}
