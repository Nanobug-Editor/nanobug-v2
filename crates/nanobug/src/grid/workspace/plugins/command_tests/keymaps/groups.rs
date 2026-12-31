//! A registered plugin command gives nested Leader prefixes a group caption.
use super::*;
use crate::grid::workspace::layout::Focus;

#[test]
#[ignore = "requires offscreen Windows GPUI, matching runtime and NANOBUG_COMMAND_BRIDGE_WASM"]
fn native_macro_keeps_both_group_clicks_when_vim_accepts_only_the_operator() -> Result<()> {
    check_nested_motion(true, true)
}

#[test]
#[ignore = "requires offscreen Windows GPUI, matching runtime and NANOBUG_COMMAND_BRIDGE_WASM"]
fn native_macro_keeps_a_selected_counted_motion_after_a_typed_leader_operator() -> Result<()> {
    check_nested_motion(false, true)
}

#[test]
#[ignore = "requires offscreen Windows GPUI, matching runtime and NANOBUG_COMMAND_BRIDGE_WASM"]
fn native_macro_keeps_a_typed_motion_after_a_clicked_leader_operator() -> Result<()> {
    check_nested_motion(true, false)
}

fn check_nested_motion(click_operator: bool, click_motion: bool) -> Result<()> {
    let (folder, options) = fixture()?;
    let root = folder.path().join("project");
    fs::write(root.join("README.md"), "abcd")?;
    let namespace = install(
        &folder.path().join("plugins"),
        "Publisher",
        "experiments.commands='commands-1'\n[settings.publish]\ntitle='publish'\ndefault=true",
        "",
    )?;
    let id = command_id(&namespace, "runtime");
    native_test::run_async(
        root,
        options,
        |ws| ws.projects.active_mut().focus_pane(Focus::Editor),
        async move |handle, app| {
            native_test::prepare_project_layout(handle, app).await?;
            start_session(handle, app).await?;
            wait(handle, app, |ws| {
                ws.command_registry().definition(&id).is_some()
            })
            .await?;
            for binding in [
                json!({"keys":"<Leader> b", "command":"vim.operator.delete", "focus":"editor", "timeout_ms":4000}),
                json!({"keys":"<Leader> b 2 F7 F9", "command":id, "focus":"editor", "timeout_ms":4000}),
                json!({"keys":"F7 F8", "command":"vim.motion.right", "focus":"editor", "when":r#"vim.position == "operator""#}),
            ] {
                run(handle, app, "keymap.edit", json!({"binding":binding})).await??;
            }
            if !click_operator {
                // Even a stray physical F8 would be a valid continuation.
                // The selected alias must still finish the accepted operator.
                run(
                    handle,
                    app,
                    "keymap.edit",
                    json!({"binding":{
                        "keys":"F8", "command":"vim.motion.right", "focus":"editor",
                        "when":r#"vim.position == "operator""#
                    }}),
                )
                .await??;
            }
            let requests = handle.update(app, |ws, w, cx| -> Result<_> {
                for stroke in ["q", "b", "space"] {
                    key(ws, stroke, w, cx)?;
                }
                Ok(ws.plugins.request_id)
            })??;
            if click_operator {
                native_test::click_hint_row(handle, app, "b", true).await?;
            } else {
                handle.update(app, |ws, w, cx| key(ws, "b", w, cx))??;
            }
            handle.update(app, |ws, w, cx| key(ws, "2", w, cx))??;
            if click_motion {
                native_test::click_hint_row(handle, app, "F7", true).await?;
            } else {
                handle.update(app, |ws, w, cx| key(ws, "f7", w, cx))??;
            }
            handle.update(app, |ws, w, cx| -> Result<()> {
                for (stage, input) in [("selection", "f8 q"), ("replay", "u 0 shift-2 b")] {
                    for stroke in input.split_ascii_whitespace() {
                        key(ws, stroke, w, cx)?;
                    }
                    let editor = &ws.projects.active().editor;
                    ensure!(
                        editor.vim().doc.text == "cd"
                            && editor.vim().doc.cursor == 0
                            && editor.register().text == "ab"
                            && !editor.vim().awaiting_key()
                            && ws.plugins.request_id == requests,
                        "{stage} left {:?}, register {:?}, pending {}, plugin requests {} -> {}",
                        editor.vim().doc.text,
                        editor.register().text,
                        editor.vim().awaiting_key(),
                        requests,
                        ws.plugins.request_id
                    );
                }
                Ok(())
            })?
        },
    )
}
