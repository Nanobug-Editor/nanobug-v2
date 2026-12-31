//! Dot repeat across text release, cancelled arguments and a temporary Normal command.
use super::*;

fn record_argument(
    ws: &mut Workspace,
    w: &mut Window,
    cx: &mut Context<Workspace>,
    sequence: &str,
    input: &'static str,
    expected: &str,
) -> Result<()> {
    let mut action = hint_action();
    action["keys"] = json!("b");
    session_keys(
        ws,
        json!([
            parent(),
            control(sequence),
            masked_escape(),
            action,
            insert("b", "+")
        ]),
        w,
        cx,
    )?;
    keys(ws, w, cx, input)?;
    check_edit(ws, w, cx, input, expected, false)
}

fn rebound_insert(command: &str) -> Value {
    json!([parent(), {"keys":"k", "mode":"insert", "command":command}, insert("b", "+")])
}

fn check_insert_argument(input: &'static str) -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            record_argument(ws, w, cx, "k F9 l", input, "jk+abcd")?;
            for command in [
                "vim.digraph",
                "vim.literal_input",
                "vim.insert.register",
                "vim.insert.control",
                "vim.insert.completion",
                "vim.insert.once",
            ] {
                session_keys(ws, rebound_insert(command), w, cx)?;
                for step in ["shift-2 a", "."] {
                    keys(ws, w, cx, step)?;
                    check_edit(ws, w, cx, format_args!("{command} {step}"), "j+abcd", false)?;
                }
            }
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_repeat_keeps_text_flushed_before_a_cancelled_insert_argument() -> Result<()> {
    check_insert_argument("q a i j k escape b escape q")
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_repeat_keeps_text_flushed_before_an_invalid_argument_suffix() -> Result<()> {
    check_insert_argument("q a i j k f9 escape b escape q")
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_repeat_keeps_the_completed_argument_before_a_second_cancelled_one() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            for (command, sequence, input, recorded, expected) in [
                (
                    "vim.digraph",
                    "k a e k l",
                    "q a i j k a e k escape b escape q",
                    "jkaek+abcd",
                    "jæ+abcd",
                ),
                (
                    "vim.literal_input",
                    "k 0 6 5 k l",
                    "q a i j k 0 6 5 k escape b escape q",
                    "jk065k+abcd",
                    "jA+abcd",
                ),
            ] {
                record_argument(ws, w, cx, sequence, input, recorded)?;
                session_keys(ws, rebound_insert(command), w, cx)?;
                for step in ["shift-2 a", "."] {
                    keys(ws, w, cx, step)?;
                    check_edit(ws, w, cx, format_args!("{command} {step}"), expected, false)?;
                }
            }
            Ok(())
        })?
    })
}

fn check_insert_once(input: &'static str, live: &'static str, start: &'static str) -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            record_argument(ws, w, cx, "k F9 l", input, "jk+abcd")?;
            for (mode, expected) in [("insert", "+abcd"), ("replace", "+bcd")] {
                let mut bindings = vec![
                    json!({"keys":"j", "mode":mode, "command":"vim.insert.once"}),
                    json!({"keys":"k", "mode":"normal", "command":start}),
                    json!({"keys":"F9", "mode":"normal", "when":"vim.position == \"operator\"", "command":"vim.motion.search"}),
                    json!({"keys":"b", "mode":"normal", "command":"vim.delete_char"}),
                    json!({"keys":"b", "mode":mode, "command":"text.commit", "args":{"text":"+"}}),
                ];
                if mode == "replace" {
                    bindings.push(json!({"keys":"i", "mode":"normal", "command":"vim.replace"}));
                }
                session_keys(ws, json!(bindings), w, cx)?;
                for input in [live, ".", "shift-2 a", "."] {
                    keys(ws, w, cx, input)?;
                    check_edit(ws, w, cx, format_args!("{mode} {input}"), expected, false)?;
                }
            }
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_cancelled_find_resumes_insert_before_the_next_rebound_key() -> Result<()> {
    check_insert_once(
        "q a i j k escape b escape q",
        "i j k escape b escape",
        "vim.motion.find",
    )
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_invalid_find_suffix_resumes_insert_before_the_next_rebound_key() -> Result<()> {
    check_insert_once(
        "q a i j k f9 escape b escape q",
        "i j k escape b escape",
        "vim.motion.find",
    )
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_cancelled_operator_search_resumes_insert_before_the_next_rebound_key() -> Result<()> {
    check_insert_once(
        "q a i j k f9 escape b escape q",
        "i j k f9 escape b escape",
        "vim.operator.delete",
    )
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_repeat_keeps_text_before_a_nested_register_expression() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            record_argument(
                ws,
                w,
                cx,
                "k = 1 l",
                "q a i j k = escape b escape q",
                "jk=+abcd",
            )?;
            session_keys(ws, rebound_insert("vim.insert.register"), w, cx)?;
            for step in ["shift-2 a", "."] {
                keys(ws, w, cx, step)?;
                check_edit(ws, w, cx, step, "j+abcd", false)?;
            }
            keys(ws, w, cx, "2 shift-2 a")
        })??;
        wait_for_counted_playback(handle, app).await?;
        handle.update(app, |ws, w, cx| -> Result<()> {
            check_edit(ws, w, cx, "2@a", "jj++abcd", false)?;
            keys(ws, w, cx, ".")?;
            check_edit(ws, w, cx, "repeat after 2@a", "j+abcd", false)
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_rebound_macro_cannot_write_an_unowned_expression_draft() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            record_argument(
                ws,
                w,
                cx,
                "k = 1 l",
                "q a i j k = 1 escape b escape q",
                "jk=1+abcd",
            )?;
            session_keys(ws, rebound_insert("vim.insert.register"), w, cx)?;
            let result = ws.execute_command(
                "vim.macro.play",
                json!({"register":"a"}),
                Call::user(Source::Keyboard),
                w,
                cx,
            );
            ensure!(
                result.status() == nanobug::commands::Status::Denied,
                "got {:?}",
                result.status()
            );
            let vim = ws.projects.active().editor.vim();
            ensure!(vim.doc.text == "jabcd" && vim.mode == Mode::Insert);
            keys(ws, w, cx, "escape")?;
            check_edit(ws, w, cx, "denied expression", "jabcd", false)
        })?
    })
}
