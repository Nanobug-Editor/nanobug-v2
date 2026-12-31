//! A rebind can move a borrowed gesture into the main resolver or even out of insert mode.
use super::*;
use nanobug::vim::Mode;

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_rebound_control_keys_only_complete_a_chord_in_the_same_gesture() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            // In both scopes m writes +. Only an uninterrupted chord may write =.
            for (gesture, mut bindings, live, rebound) in [
                ("j k f9 m", vec![control("k F9 m l")], "jkmabcd", "=abcd"),
                (
                    "j k f9 escape m",
                    vec![control("k F9 l"), masked_escape()],
                    "jk+abcd",
                    "jk+abcd",
                ),
                ("j k f9 m", vec![control("k F9 l")], "jk+abcd", "jk+abcd"),
                // After rebinding, k F9 goes to the field but n F8 goes back to the toolbar.
                (
                    "j k f9 n f8 escape m",
                    vec![control("k F9 n F8 l"), control("n F8 l"), masked_escape()],
                    "jkn+abcd",
                    "jkn+abcd",
                ),
                (
                    "j k f9 escape k f9 escape m",
                    vec![control("k F9 l"), masked_escape(), insert("k F9 m", "!")],
                    "jkk+abcd",
                    "jkk+abcd",
                ),
            ] {
                bindings.extend([parent(), hint_action(), insert("m", "+")]);
                session_keys(ws, json!(bindings), w, cx)?;
                keys(ws, w, cx, "q a i")?;
                keys(ws, w, cx, gesture)?;
                for step in ["escape q", "shift-2 a"] {
                    keys(ws, w, cx, step)?;
                    check_edit(ws, w, cx, format_args!("{gesture} {step}"), live, false)?;
                }
                bindings.push(insert("j k F9 m", "="));
                session_keys(ws, json!(bindings), w, cx)?;
                keys(ws, w, cx, "shift-2 a")?;
                check_edit(
                    ws,
                    w,
                    cx,
                    format_args!("replaying {gesture}"),
                    rebound,
                    false,
                )?;
            }
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_removing_the_parent_does_not_merge_two_control_gestures() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            let base = [
                control("k F9 l"),
                masked_escape(),
                hint_action(),
                insert("m", "+"),
            ];
            let exposed = insert("k F9 m", "=");
            let mut original = base.to_vec();
            original.extend([parent(), exposed.clone()]);
            session_keys(ws, json!(original), w, cx)?;
            keys(ws, w, cx, "q a i j k f9 escape m escape q")?;
            check_edit(ws, w, cx, "record", "jk+abcd", false)?;
            for (stage, mut bindings, expected) in [
                ("remove only j j", vec![exposed], "jk+abcd"),
                ("short", vec![insert("j k F9", "=")], "=+abcd"),
                (
                    "short waiting for more",
                    vec![insert("j k F9", "="), insert("j k F9 m", "!")],
                    "jk+abcd",
                ),
                ("longer", vec![insert("j k F9 m x", "=")], "jk+abcd"),
                (
                    "untouched parent",
                    vec![parent(), insert("j m", "%")],
                    "k%abcd",
                ),
                (
                    "mask",
                    vec![
                        parent(),
                        json!({"keys":"j k F9 m","mode":"insert","unbind":true}),
                    ],
                    "jk+abcd",
                ),
            ] {
                bindings.extend_from_slice(&base);
                session_keys(ws, json!(bindings), w, cx)?;
                keys(ws, w, cx, "shift-2 a")?;
                check_edit(ws, w, cx, stage, expected, false)?;
            }
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_returning_from_a_group_preserves_control_boundaries_after_rebinding() -> Result<()> {
    run_key_test(async move |handle, app| {
        let group = json!({"keys":"<Leader> b F12", "mode":"insert", "command":"buffer.pin", "timeout_ms":4000});
        let mut bindings = vec![group, control("k F9 l"), hint_action(), insert("m", "+")];
        handle.update(app, |ws, w, cx| -> Result<()> {
            session_keys(ws, json!(bindings), w, cx)?;
            keys(ws, w, cx, "q a i space k f9")
        })??;
        native_test::click_hint_row(handle, app, "b", true).await?;
        handle.update(app, |ws, w, cx| -> Result<()> {
            for step in ["backspace m escape q", "shift-2 a"] {
                keys(ws, w, cx, step)?;
                check_edit(ws, w, cx, step, " k+abcd", false)?;
            }
            bindings.push(insert("<Leader> k F9 m", "="));
            session_keys(ws, json!(bindings), w, cx)?;
            keys(ws, w, cx, "shift-2 a")?;
            check_edit(ws, w, cx, "new parent", " k+abcd", false)
        })?
    })
}

fn check_normal_replay(
    ws: &mut Workspace,
    w: &mut Window,
    cx: &mut Context<Workspace>,
    cursor: usize,
) -> Result<()> {
    keys(ws, w, cx, "shift-2 a")?;
    let editor = &ws.projects.active().editor;
    ensure!(
        editor.vim().doc.text == "abcd"
            && editor.buffer().pinned()
            && editor.vim().mode == Mode::Normal
            && editor.vim().doc.cursor == cursor,
        "replay left {:?}, pinned {}, {:?}, cursor {}",
        editor.vim().doc.text,
        editor.buffer().pinned(),
        editor.vim().mode,
        editor.vim().doc.cursor
    );
    Ok(())
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_inner_timeout_after_a_rebound_prefix_cannot_join_the_next_command() -> Result<()> {
    use std::time::Duration;
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            session_keys(ws, json!([
                parent(), insert("m", "+"),
                {"keys":"k n l", "modal":"sequence", "text":true,
                 "command":"sequence.cancel", "timeout_ms":100}
            ]), w, cx)?;
            keys(ws, w, cx, "q a i j k n")?;
            std::thread::sleep(Duration::from_millis(120));
            ws.expire_sequence_deadlines(w, cx);
            ensure!(ws.projects.active().editor.vim().doc.text == "jknabcd");
            keys(ws, w, cx, "m escape q")?;
            check_edit(ws, w, cx, "record", "jkn+abcd", false)?;
            // k advanced the field. The new toolbar action on n must not
            // turn the old timeout into either deletion.
            session_keys(ws, json!([
                {"keys":"i j k", "mode":"normal", "command":"vim.delete_char", "timeout_ms":4000},
                {"keys":"i j k m", "mode":"normal", "command":"vim.delete_char"},
                {"keys":"n", "modal":"sequence", "command":"buffer.pin", "args":{"pinned":true}},
                {"keys":"m", "mode":"normal", "command":"vim.motion.right"}
            ]), w, cx)?;
            check_normal_replay(ws, w, cx, 1)
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_cancelled_control_rebound_in_normal_mode_cannot_delete_across_gestures() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            session_keys(ws, json!([parent(), control("k F9 l"), masked_escape(), hint_action()]), w, cx)?;
            keys(ws, w, cx, "q a i j k f9 escape m escape q")?;
            check_edit(ws, w, cx, "record", "jk+abcd", false)?;
            // The rebound i now starts a normal-mode shortcut. Neither the
            // short delete nor the longer one may run at the recorded Esc.
            session_keys(ws, json!([
                {"keys":"i j k F9", "mode":"normal", "command":"vim.delete_char", "timeout_ms":4000},
                {"keys":"i j k F9 m", "mode":"normal", "command":"vim.delete_char"},
                {"keys":"m", "mode":"normal", "command":"buffer.pin", "args":{"pinned":true}}
            ]), w, cx)?;
            check_normal_replay(ws, w, cx, 0)
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_rebound_control_requires_an_actual_function_key_continuation() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            session_keys(ws, json!([parent(), control("k F9 m l")]), w, cx)?;
            keys(ws, w, cx, "q a i j k f9 m escape q")?;
            check_edit(ws, w, cx, "record", "jkmabcd", false)?;
            // No continuation accepts F9. Do not drop it from a chord or retry it alone.
            session_keys(
                ws,
                json!([
                    {"keys":"i j k m", "mode":"normal", "command":"vim.delete_char"},
                    {"keys":"F9", "mode":"normal", "command":"vim.delete_char"},
                    {"keys":"m", "mode":"normal", "command":"buffer.pin", "args":{"pinned":true}}
                ]),
                w,
                cx,
            )?;
            check_normal_replay(ws, w, cx, 0)
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_clicked_command_keeps_abandoned_keys_separate_in_normal_mode() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            session_keys(
                ws,
                json!([
                    {"keys":"<Leader> F12", "mode":"insert", "command":"buffer.pin",
                     "args":{"pinned":true}, "timeout_ms":4000},
                    control("k F9 l"), masked_escape(), control("m n")
                ]),
                w,
                cx,
            )?;
            keys(ws, w, cx, "q a i space k f9 escape m")
        })??;
        native_test::click_hint_row(handle, app, "F12", false).await?;
        handle.update(app, |ws, w, cx| -> Result<()> {
            keys(ws, w, cx, "escape q")?;
            check_edit(ws, w, cx, "record", "kmabcd", true)?;
            // The clicked command replaces the physical Leader key.
            for prefix in [
                json!({"keys":"i k F9 m", "mode":"normal", "command":"vim.delete_char"}),
                json!({"keys":"i k F9", "mode":"normal", "command":"vim.operator.delete"}),
                json!({"keys":"i k F9", "mode":"normal", "command":"vim.replace_char"}),
                json!({"keys":"i k F9", "mode":"normal", "command":"vim.select_register"}),
            ] {
                session_keys(
                    ws,
                    json!([
                        prefix, {"keys":"m", "mode":"normal", "command":"vim.motion.right"}
                    ]),
                    w,
                    cx,
                )?;
                check_normal_replay(ws, w, cx, 1)?;
                ws.execute_command(
                    "buffer.pin",
                    json!({"pinned":false}),
                    Call::user(Source::Menu),
                    w,
                    cx,
                )
                .into_ready()
                .unwrap()?;
                keys(ws, w, cx, "0")?;
            }
            Ok(())
        })?
    })
}
