use super::*;

fn open_list_with_close_shortcut(
    ws: &mut Workspace,
    w: &mut Window,
    cx: &mut Context<Workspace>,
) -> Result<()> {
    super::super::fields::session_keys(
        ws,
        json!([
            {"keys":"F8","modal":"keymap","command":"palette.close"},
            {"keys":"F8 F9","modal":"keymap","command":"palette.move","args":{"rows":1}}
        ]),
        w,
        cx,
    )?;
    open(ws, json!({"command":"buffer.pin"}), w, cx)
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_center_prefix_is_scoped_to_the_binding_being_edited() -> Result<()> {
    use crate::grid::keymap::Location;
    use std::time::{Duration, Instant};

    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            open_list_with_close_shortcut(ws, w, cx)?;
            input(ws, "tab f8", w, cx)?;
            let target = ws.palette.as_ref().unwrap().navigation_target();
            for (action, scope) in [("global", Location::Global), ("project", Location::Project)] {
                ensure!(ws.keymap.resolver.prefix().is_some());
                ws.execute_command(
                    "keymap.control",
                    json!({"action": action}),
                    Call::user(Source::Pointer),
                    w,
                    cx,
                )
                .into_ready()
                .unwrap()?;
                let list = ws.palette.as_ref().unwrap();
                ensure!(list.center_scope() == Some(scope) && list.navigation_target() == target);
            }
            ws.expire_registered_prefix(Instant::now() + Duration::from_secs(5), w, cx);
            ensure!(
                ws.shortcut_modal() == Some("keymap"),
                "the global shortcut closed the project bindings"
            );
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_center_prefix_stops_between_list_and_draft() -> Result<()> {
    use std::time::{Duration, Instant};

    run_key_test(async move |handle, app| {
        let row = handle.update(app, |ws, w, cx| -> Result<_> {
            open_list_with_close_shortcut(ws, w, cx)?;
            input(ws, "tab f8", w, cx)?;
            ensure!(ws.keymap.resolver.prefix().is_some() && !ws.accepts_native_text());
            let area = ws.palette_area().unwrap();
            Ok(ws.metrics.at(area.x as f32 + 8.5, area.y as f32 + 4.5))
        })??;
        native_test::click(handle, app, row)?;
        ensure!(handle.update(app, |ws, _, _| ws.keymap.resolver.prefix().is_some())?);
        native_test::click_count(handle, app, row, 2)?;
        let back = handle.update(app, |ws, w, cx| -> Result<_> {
            ensure!(ws.palette.as_ref().and_then(|p| p.draft()).is_some());
            ws.expire_registered_prefix(Instant::now() + Duration::from_secs(5), w, cx);
            ensure!(
                ws.palette.as_ref().and_then(|p| p.draft()).is_some(),
                "the list shortcut closed the new draft"
            );
            input(ws, "f8", w, cx)?;
            ensure!(ws.keymap.resolver.prefix().is_some() && !ws.accepts_native_text());
            let area = ws.palette_area().unwrap();
            Ok(ws.metrics.at(area.x as f32 - 0.5, area.y as f32 + 2.5))
        })??;
        native_test::click(handle, app, back)?;
        handle.update(app, |ws, w, cx| -> Result<()> {
            ensure!(
                ws.palette.as_ref().is_some_and(|p| p.draft().is_none())
                    && !ws.accepts_native_text()
            );
            ws.expire_registered_prefix(Instant::now() + Duration::from_secs(5), w, cx);
            ensure!(
                ws.shortcut_modal() == Some("keymap"),
                "the draft shortcut closed its parent list"
            );
            ensure!(!w.is_window_active());
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_center_prefix_cannot_edit_the_next_draft_field() -> Result<()> {
    run_key_test(async move |handle, app| {
        let keys = handle.update(app, |ws, w, cx| -> Result<_> {
            super::super::fields::session_keys(
                ws,
                json!([
                    {"keys":"F8 F9","modal":"keymap","command":"palette.text",
                        "args":{"action":"backspace"}}
                ]),
                w,
                cx,
            )?;
            open(ws, json!({"command":"buffer.pin"}), w, cx)?;
            input(ws, "enter r f11", w, cx)?;
            click(ws, 3, 2, w, cx)?;
            input(ws, "down enter", w, cx)?;
            ensure!(ws.accepts_native_text());
            ws.replace_text_in_range(None, "vim.enabled", w, cx);
            let area = ws.palette_area().unwrap();
            Ok(ws
                .metrics
                .at((area.x + area.w - 6) as f32, area.y as f32 + 4.5))
        })??;
        for same_field in [false, true] {
            handle.update(app, |ws, w, cx| -> Result<()> {
                input(ws, "f8", w, cx)?;
                ensure!(ws.keymap.resolver.prefix().is_some());
                Ok(())
            })??;
            native_test::click(handle, app, keys)?;
            handle.update(app, |ws, w, cx| -> Result<()> {
                ensure!(ws.palette.as_ref().is_some_and(|p| p.editing_keys()));
                input(ws, "f9", w, cx)?;
                let value = ws.palette_body.read(cx).row_labels(0).concat();
                ensure!(
                    value.contains("F1") && value.contains("F11") != same_field,
                    "unexpected Keys field after moving the caret (same_field={same_field}): {value}"
                );
                ensure!(!w.is_window_active());
                Ok(())
            })??;
        }
        Ok(())
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_center_recording_retires_the_browse_shortcut_timer() -> Result<()> {
    use std::time::{Duration, Instant};

    run_key_test(async move |handle, app| {
        let (record, deadline) = handle.update(app, |ws, w, cx| -> Result<_> {
            open_list_with_close_shortcut(ws, w, cx)?;
            input(ws, "enter f8", w, cx)?;
            ensure!(ws.keymap.resolver.prefix().is_some() && !ws.accepts_native_text());
            let area = ws.palette_area().unwrap();
            Ok((
                ws.metrics.at(area.x as f32 + 3.5, area.y as f32 + 2.5),
                ws.keymap.resolver.deadline().unwrap(),
            ))
        })??;
        native_test::click(handle, app, record)?;
        ensure!(handle.update(app, |ws, _, _| {
            ws.palette.as_ref().is_some_and(|p| p.recording())
        })?);
        app.background_executor()
            .timer(deadline.saturating_duration_since(Instant::now()) + Duration::from_millis(50))
            .await;
        handle.update(app, |ws, w, cx| -> Result<()> {
            ensure!(
                ws.palette.as_ref().is_some_and(|p| p.recording()),
                "the previous shortcut closed the recording draft"
            );
            ensure!(ws.keymap.resolver.prefix().is_none() && ws.sequence_hint_area().is_none());
            input(ws, "f9", w, cx)?;
            Ok(())
        })??;
        native_test::click(handle, app, record)?;
        handle.update(app, |ws, w, cx| -> Result<()> {
            let draft = ws.palette.as_ref().and_then(|p| p.draft());
            ensure!(draft.is_some_and(|d| d.entry.keys == "F9"));
            input(ws, "down enter", w, cx)?;
            ensure!(ws.accepts_native_text());
            ensure!(!w.is_window_active());
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_center_keeps_empty_and_whitespace_arguments_distinct_and_excludes_secrets() -> Result<()>
{
    let temp = tempfile::tempdir()?;
    let data = temp.path().join("profile/data");
    fs::create_dir_all(data.join("commands"))?;
    fs::write(
        data.join("commands/user.toml"),
        r#"
[[commands]]
id="user.lock"
name="Pin with a protected input"
inputs=[{name="token",kind={sensitive={inner="string",permission="credentials/sample/token"}},required=true}]
steps=[{command="buffer.pin"}]
"#,
    )?;
    run_config_test(temp.path(), async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            let path = data.join("keymaps/user.toml");
            let value = || -> Result<Option<String>> {
                let document = fs::read_to_string(&path)?;
                let file = toml::from_str::<toml::Table>(&document)?;
                Ok(file["bindings"][0]
                    .get("args")
                    .and_then(|a| a.get("text"))
                    .and_then(toml::Value::as_str)
                    .map(str::to_owned))
            };
            open(ws, json!({"command":"edit.replace_selection"}), w, cx)?;
            input(ws, "enter r f8", w, cx)?;
            click(ws, 3, 2, w, cx)?;
            input(ws, "down down enter enter ctrl-s escape", w, cx)?;
            ensure!(value()?.as_deref() == Some(""), "empty string lost");
            input(ws, "v l f8", w, cx)?;
            ensure!(
                ws.projects.active().editor.vim().doc.text == "cd",
                "empty argument did not remove selection"
            );
            open(ws, json!({"command":"edit.replace_selection"}), w, cx)?;
            input(ws, "enter down down enter", w, cx)?;
            ws.replace_text_in_range(None, "   ", w, cx);
            input(ws, "ctrl-s escape", w, cx)?;
            ensure!(value()?.as_deref() == Some("   "), "literal spaces lost");
            open(ws, json!({"command":"edit.replace_selection"}), w, cx)?;
            input(ws, "enter down down x ctrl-s escape", w, cx)?;
            ensure!(value()?.is_none(), "explicit reset did not remove preset");
            open(ws, json!({"command":"user.lock"}), w, cx)?;
            input(ws, "enter r f9", w, cx)?;
            click(ws, 3, 2, w, cx)?;
            input(ws, "down down enter", w, cx)?;
            ensure!(
                !ws.accepts_native_text(),
                "sensitive arguments must not be editable here"
            );
            ws.replace_text_in_range(None, "synthetic-marker", w, cx);
            input(ws, "ctrl-s escape", w, cx)?;
            let saved = fs::read_to_string(path)?;
            ensure!(
                saved.contains("user.lock")
                    && !saved.contains("synthetic-marker")
                    && !saved.contains("token")
            );
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_center_captures_interrupts_without_stopping_a_background_job() -> Result<()> {
    use super::super::palette::visible_palette;
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            let background = background_job(ws);
            super::super::fields::session_keys(
                ws,
                json!([
                    {"keys":"F8","modal":"key_inspector","command":"execution.cancel"},
                    {"keys":"F9 F10","modal":"key_inspector","command":"execution.cancel"},
                    {"keys":"F8","modal":"keymap","command":"execution.cancel"},
                    {"keys":"F9 F10","modal":"keymap","command":"execution.cancel"},
                    {"keys":"F8","focus":"editor","command":"execution.cancel"},
                    {"keys":"F9 F10","focus":"editor","command":"execution.cancel"}
                ]),
                w,
                cx,
            )?;
            for (sequence, expected) in [("f8", "F8"), ("f9 f10", "F9 F10"), ("ctrl-c", "Ctrl+C")] {
                ws.execute_command(
                    "keymap.diagnose",
                    json!({}),
                    Call::user(Source::Menu),
                    w,
                    cx,
                )
                .into_ready()
                .unwrap()?;
                input(ws, sequence, w, cx)?;
                ensure!(
                    !background.is_cancelled(),
                    "{sequence} ran during diagnosis"
                );
                let report = visible_palette(ws, cx);
                ensure!(
                    report.contains(nanobug::i18n::text("palette.report"))
                        && report.contains(expected),
                    "{report}"
                );
                input(ws, "f8 f9 f10", w, cx)?;
                ensure!(!background.is_cancelled() && visible_palette(ws, cx) == report);
                input(ws, "escape", w, cx)?;
            }
            open(ws, json!({"command":"buffer.pin"}), w, cx)?;
            input(ws, "enter r f8 f9 f10 ctrl-break", w, cx)?;
            ensure!(
                !background.is_cancelled(),
                "capturing a draft interrupted a job"
            );
            click(ws, 3, 2, w, cx)?;
            let draft = ws.palette.as_ref().and_then(|p| p.draft()).unwrap();
            ensure!(
                draft.entry.keys == "F8 F9 F10 Ctrl+Break",
                "{}",
                draft.entry.keys
            );
            input(ws, "escape escape", w, cx)?;
            ensure!(!ws.modal_open() && !background.is_cancelled());
            input(ws, "f9 f10", w, cx)?;
            ensure!(background.is_cancelled());
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_center_records_without_dispatching_then_runs_the_sequence_after_restart() -> Result<()> {
    let temp = tempfile::tempdir()?;
    for first in [true, false] {
        run_config_test(temp.path(), async move |handle, app| {
            handle.update(app, |ws, w, cx| -> Result<()> {
                if first {
                    open(ws, json!({}), w, cx)?;
                    ensure!(
                        ws.accepts_native_text(),
                        "shortcut search has no text focus"
                    );
                    ws.replace_text_in_range(None, "buffer.pin", w, cx);
                    key(ws, "enter", false, w, cx)?;
                    ensure!(!ws.accepts_native_text());
                    key(ws, "r", false, w, cx)?;
                    for stroke in ["alt-f", "escape", "f8"] {
                        key(ws, stroke, false, w, cx)?;
                        key(ws, stroke, true, w, cx)?;
                    }
                    ensure!(
                        ws.fullscreen_editor().is_none()
                            && !ws.projects.active().editor.buffer().pinned()
                    );
                    click(ws, 3, 2, w, cx)?;
                    key(ws, "ctrl-s", false, w, cx)?;
                    key(ws, "escape", false, w, cx)?;
                    ensure!(!ws.modal_open());
                }
                for stroke in ["alt-f", "escape", "f8"] {
                    key(ws, stroke, false, w, cx)?;
                }
                ensure!(
                    ws.fullscreen_editor().is_none()
                        && ws.projects.active().editor.buffer().pinned(),
                    "recording did not become a usable binding"
                );
                Ok(())
            })?
        })?;
    }
    Ok(())
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_center_validates_conditions_and_edits_typed_parameters_in_place() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let path = temp.path().join("profile/data/keymaps/user.toml");
    run_config_test(temp.path(), async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            ws.execute_command("buffer.pin", json!({}), Call::user(Source::Menu), w, cx)
                .into_ready()
                .unwrap()?;
            open(ws, json!({"command":"buffer.pin"}), w, cx)?;
            input(ws, "enter r f9", w, cx)?;
            click(ws, 3, 2, w, cx)?;
            input(ws, "down enter", w, cx)?;
            ensure!(ws.accepts_native_text(), "no when field");
            ws.execute_command(
                "keymap.edit",
                json!({"scope":"session","bindings":[
                    {"keys":"Ctrl+v","modal":"keymap","unbind":true},
                    {"keys":"Backspace","modal":"keymap","unbind":true},
                    {"keys":"F7","modal":"keymap","command":"palette.text",
                     "args":{"action":"select_all"}},
                    {"keys":"F8","modal":"keymap","command":"palette.paste"}
                ]}),
                Call::user(Source::Menu),
                w,
                cx,
            )
            .into_ready()
            .unwrap()?;
            ws.replace_text_in_range(None, "vim.enabled &&", w, cx);
            input(ws, "ctrl-s", w, cx)?;
            ensure!(
                ws.accepts_native_text() && ws.notifications.latest().is_some() && !path.exists(),
                "bad condition was saved or lost"
            );
            cx.write_to_clipboard(gpui::ClipboardItem::new_string(
                r#"focus == "editor" && mode == "normal""#.into(),
            ));
            input(ws, "ctrl-a ctrl-v backspace ctrl-s", w, cx)?;
            ensure!(
                ws.accepts_native_text() && !path.exists(),
                "unbound form edits changed the condition"
            );
            input(ws, "f7 f8", w, cx)?;
            input(ws, "enter down enter ctrl-s escape", w, cx)?;
            ensure!(!ws.modal_open());
            input(ws, "i f9 escape", w, cx)?;
            ensure!(
                ws.projects.active().editor.buffer().pinned(),
                "when condition was ignored"
            );
            input(ws, "f9", w, cx)?;
            ensure!(
                !ws.projects.active().editor.buffer().pinned(),
                "boolean parameter did not reach the command"
            );
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_center_recording_finishes_by_keyboard_alone_and_rejects_diagnosing_the_draft()
-> Result<()> {
    use std::time::Duration;
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            open(ws, json!({"command":"buffer.pin"}), w, cx)?;
            input(ws, "enter r f11", w, cx)?;
            key(ws, "f11", true, w, cx)?;
            ensure!(!ws.accepts_native_text());
            Ok(())
        })??;
        super::super::palette::capture(handle, app, "center-recording").await?;
        app.background_executor()
            .timer(Duration::from_millis(1700))
            .await;
        handle.update(app, |ws, w, cx| -> Result<()> {
            let page = super::super::palette::visible_palette(ws, cx);
            ensure!(
                page.contains("F11") && !page.contains(nanobug::i18n::text("key_center.stop")),
                "capture did not finish after idle"
            );
            input(ws, "ctrl-d ctrl-s escape f11", w, cx)?;
            ensure!(
                ws.projects.active().editor.buffer().pinned() && !ws.modal_open(),
                "the editor was discarded or held repeats leaked"
            );
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses an isolated native Windows workspace"]
fn native_center_finds_and_restores_explorer_picker_and_history_bindings() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let path = temp.path().join("profile/data/keymaps/user.toml");
    run_config_test(temp.path(), async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            for command in [
                "explorer.mark",
                "explorer.filter",
                "picker.filter",
                "files.rename",
                "history.compare",
            ] {
                open(ws, json!({"command":command}), w, cx)?;
                let page = super::super::palette::visible_palette(ws, cx);
                ensure!(
                    page.contains(command),
                    "center did not find {command}: {page}"
                );
                input(ws, "tab a r f9", w, cx)?;
                click(ws, 3, 2, w, cx)?;
                input(ws, "ctrl-s escape", w, cx)?;
                let saved = fs::read_to_string(&path)?;
                ensure!(
                    saved.contains(command) && saved.contains("F9"),
                    "assignment missing {command}: {saved}"
                );
                open(ws, json!({"keys":"F9","command":command}), w, cx)?;
                input(ws, "tab d escape", w, cx)?;
                ensure!(!fs::read_to_string(&path)?.contains("F9"));
            }
            Ok(())
        })?
    })
}
