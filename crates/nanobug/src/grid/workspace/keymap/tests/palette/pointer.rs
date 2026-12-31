use super::*;
use gpui::{ScrollDelta, ScrollEvent, point};

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_palette_click_never_retargets_an_unfinished_execute_binding() -> Result<()> {
    run_key_test(async move |handle, app| {
        let position = handle.update(app, |ws, w, cx| -> Result<_> {
            fields::session_keys(
                ws,
                json!([{"keys":"F8 F9","modal":"palette","command":"palette.execute"}]),
                w,
                cx,
            )?;
            key(ws, "ctrl-shift-p", false, w, cx)?;
            ws.replace_text_in_range(None, "buffer. pin", w, cx);
            let area = ws.palette_area().unwrap();
            let body = ws.palette.as_ref().unwrap().body(area);
            let row = (0..body.h)
                .find(|&i| {
                    ws.palette_body
                        .read(cx)
                        .row_labels(i)
                        .concat()
                        .contains("buffer.pin")
                })
                .ok_or_else(|| anyhow::anyhow!("no pin target in {}", visible_palette(ws, cx)))?;
            if row == 0 {
                key(ws, "down", false, w, cx)?;
            }
            ensure!(ws.palette.as_ref().unwrap().selected().unwrap().id != "buffer.pin");
            key(ws, "f8", false, w, cx)?;
            ensure!(ws.registered_hint().is_some());
            Ok(ws
                .metrics
                .at(body.x as f32 + 2., (body.y + row) as f32 + 0.5))
        })??;
        click(handle, app, position)?;
        handle.update(app, |ws, w, cx| -> Result<()> {
            ensure!(ws.palette.as_ref().unwrap().selected().unwrap().id == "buffer.pin");
            key(ws, "f9", false, w, cx)?;
            ensure!(
                !ws.projects.active().editor.buffer().pinned() && ws.palette.is_some(),
                "the old prefix executed the newly clicked command"
            );
            key(ws, "enter", false, w, cx)?;
            ensure!(ws.projects.active().editor.buffer().pinned() && ws.palette.is_none());
            Ok(())
        })?
    })
}

fn wheel(ws: &mut Workspace, rows: f32, w: &mut Window, cx: &mut Context<Workspace>) {
    let area = ws.palette_area().unwrap();
    ws.scroll(
        &ScrollEvent {
            position: ws.metrics.at((area.x + 4) as f32, (area.y + 5) as f32),
            delta: ScrollDelta::Lines(point(0., rows)),
            ..Default::default()
        },
        w,
        cx,
    );
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_palette_click_and_wheel_keep_a_prefix_when_the_row_stays_put() -> Result<()> {
    run_key_test(async move |handle, app| {
        for modal in ["palette", "keymap"] {
            let position = handle.update(app, |ws, w, cx| -> Result<_> {
                fields::session_keys(
                    ws,
                    json!([{
                        "keys":"F8 F9","modal":modal,"command":"palette.close","timeout_ms":3000
                    }]),
                    w,
                    cx,
                )?;
                if modal == "palette" {
                    key(ws, "ctrl-shift-p", false, w, cx)?;
                } else {
                    ws.execute_command("keymap.open", json!({}), Call::user(Source::Menu), w, cx)
                        .into_ready()
                        .unwrap()?;
                    if ws.accepts_native_text() {
                        key(ws, "tab", false, w, cx)?;
                    }
                    ensure!(!ws.accepts_native_text());
                }
                key(ws, "home", false, w, cx)?;
                key(ws, "f8", false, w, cx)?;
                ensure!(
                    ws.registered_hint().is_some(),
                    "prefix not armed on {modal}"
                );
                let body = ws
                    .palette
                    .as_ref()
                    .unwrap()
                    .body(ws.palette_area().unwrap());
                Ok(ws.metrics.at(body.x as f32 + 2., body.y as f32 + 0.5))
            })??;
            click(handle, app, position)?;
            handle.update(app, |ws, w, cx| -> Result<()> {
                ensure!(
                    ws.registered_hint().is_some(),
                    "same-row click cancelled {modal} prefix"
                );
                wheel(ws, 2., w, cx);
                ensure!(
                    ws.registered_hint().is_some(),
                    "wheel at top cancelled {modal} prefix"
                );
                key(ws, "f9", false, w, cx)?;
                ensure!(ws.palette.is_none(), "prefix was not completed on {modal}");
                Ok(())
            })??;
        }
        Ok(())
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_palette_wheel_drops_a_prefix_armed_before_the_next_animation_frame() -> Result<()> {
    check_prefix_during_scroll(false)
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_palette_wheel_keeps_search_text_typed_before_the_next_animation_frame() -> Result<()> {
    check_prefix_during_scroll(true)
}

fn check_prefix_during_scroll(text: bool) -> Result<()> {
    use nanobug::animation::scroll::ScrollInput;
    use std::time::{Duration, Instant};
    run_key_test(async move |handle, app| {
        let original = handle.update(app, |ws, w, cx| -> Result<_> {
            fields::session_keys(
                ws,
                json!([
                    {"keys":"F8 F9","modal":"palette","command":"palette.close","timeout_ms":3000},
                    {"keys":"m m","modal":"palette","command":"palette.close","text":true,"timeout_ms":3000}
                ]),
                w,
                cx,
            )?;
            key(ws, "ctrl-shift-p", false, w, cx)?;
            wheel(ws, -10., w, cx);
            key(ws, if text { "m" } else { "f8" }, false, w, cx)?;
            ensure!(ws.registered_hint().is_some() && ws.palette.as_ref().unwrap().scrolling());
            Ok(ws.palette.as_ref().unwrap().selected().unwrap().id.clone())
        })??;
        let deadline = Instant::now() + Duration::from_secs(4);
        while handle.update(app, |ws, w, cx| {
            ws.scroll_frame([ScrollInput::Advance; 3], w, cx);
            ws.palette.as_ref().unwrap().scrolling()
        })? {
            ensure!(Instant::now() < deadline);
            app.background_executor()
                .timer(Duration::from_millis(12))
                .await;
        }
        handle.update(app, |ws, w, cx| -> Result<()> {
            if text {
                ws.flush_pending_text(w, cx);
                ensure!(
                    ws.popup_panel.read(cx).row_labels(1).concat() == "m",
                    "an animation frame discarded pending search text"
                );
                ensure!(ws.projects.active().editor.vim().doc.text == "abcd");
                return Ok(());
            }
            ensure!(ws.palette.as_ref().unwrap().selected().unwrap().id != original);
            key(ws, "f9", false, w, cx)?;
            ensure!(
                ws.palette.is_some(),
                "a prefix survived a later animation frame changing the row"
            );
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_palette_wheel_commits_the_search_prefix_before_moving_the_selection() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            fields::session_keys(
                ws,
                json!([
                    {"keys":"m m","modal":"palette","text":true,"command":"palette.close"},
                    {"keys":"Down","modal":"palette","unbind":true},
                    {"keys":"F8","modal":"palette","command":"palette.move","args":{"rows":1}}
                ]),
                w,
                cx,
            )?;
            key(ws, "ctrl-shift-p", false, w, cx)?;
            ws.replace_text_in_range(None, "vim.", w, cx);
            key(ws, "m", false, w, cx)?;
            ensure!(
                ws.registered_hint().is_some(),
                "explicit text prefix did not arm"
            );
            wheel(ws, -0.5, w, cx);
            ensure!(ws.popup_panel.read(cx).row_labels(1).concat() == "vim.");
            wheel(ws, -15.5, w, cx);
            ensure!(
                ws.popup_panel.read(cx).row_labels(1).concat() == "vim.m",
                "the wheel moved through stale unfiltered results: {:?}, waiting: {}",
                ws.popup_panel.read(cx).row_labels(1),
                ws.registered_hint().is_some()
            );
            ensure!(ws.projects.active().editor.vim().doc.text == "abcd");
            ensure!(ws.projects.active().editor.buffer().scroll.y().target() == 0);
            Ok(())
        })?
    })
}

fn numbered_commands() -> Result<tempfile::TempDir> {
    let temp = tempfile::tempdir()?;
    let commands = temp.path().join("profile/data/commands");
    fs::create_dir_all(&commands)?;
    let catalog = (0..40)
        .map(|i| format!(
            "[[commands]]\nid='user.wheel{i:02}'\nname='Wheel {i:02}'\nsteps=[{{command='edit.replace_selection',args={{text={{value='{i:02}'}}}}}}]\n"
        ))
        .collect::<String>();
    fs::write(commands.join("user.toml"), catalog)?;
    Ok(temp)
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_palette_double_click_cannot_execute_a_row_replaced_by_pending_search_text() -> Result<()>
{
    check_search_click(false)
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_palette_double_click_stops_after_the_first_press_replaces_the_row() -> Result<()> {
    check_search_click(true)
}

fn check_search_click(first_press: bool) -> Result<()> {
    let temp = numbered_commands()?;
    run_config_test(temp.path(), async move |handle, app| {
        let position = handle.update(app, |ws, w, cx| -> Result<_> {
            fields::session_keys(
                ws,
                json!([{"keys":"1 1","modal":"palette","text":true,"command":"palette.close"}]),
                w,
                cx,
            )?;
            key(ws, "ctrl-shift-p", false, w, cx)?;
            ws.replace_text_in_range(None, "user.wheel", w, cx);
            key(ws, "1", false, w, cx)?;
            ensure!(ws.registered_hint().is_some());
            ensure!(ws.palette.as_ref().unwrap().selected().unwrap().id == "user.wheel00");
            let body = ws
                .palette
                .as_ref()
                .unwrap()
                .body(ws.palette_area().unwrap());
            Ok(ws.metrics.at(body.x as f32 + 2., body.y as f32 + 0.5))
        })??;
        if first_press {
            click(handle, app, position)?;
            handle.update(app, |ws, _, cx| -> Result<()> {
                ensure!(ws.popup_panel.read(cx).row_labels(1).concat() == "user.wheel1");
                ensure!(ws.palette.as_ref().unwrap().selected().unwrap().id == "user.wheel10");
                Ok(())
            })??;
        }
        native_test::click_count(handle, app, position, 2)?;
        handle.update(app, |ws, _, cx| -> Result<()> {
            ensure!(
                ws.projects.active().editor.vim().doc.text == "abcd",
                "double click executed a replacement row: {}",
                ws.projects.active().editor.vim().doc.text
            );
            ensure!(ws.popup_panel.read(cx).row_labels(1).concat() == "user.wheel1");
            ensure!(ws.palette.as_ref().unwrap().selected().unwrap().id != "user.wheel00");
            Ok(())
        })??;
        // The next independent gesture still selects and activates its own stable row.
        click(handle, app, position)?;
        native_test::click_count(handle, app, position, 2)?;
        handle.update(app, |ws, _, _| -> Result<()> {
            ensure!(ws.palette.is_none() && ws.projects.active().editor.vim().doc.text == "10abcd");
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_palette_wheel_and_rebound_navigation_execute_the_same_visible_row() -> Result<()> {
    use nanobug::animation::scroll::ScrollInput;
    use std::time::{Duration, Instant};
    let temp = numbered_commands()?;
    run_config_test(temp.path(), async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            fields::session_keys(
                ws,
                json!([
                    {"keys":"Down","modal":"palette","unbind":true},
                    {"keys":"F8","modal":"palette","command":"palette.move","args":{"rows":8}}
                ]),
                w,
                cx,
            )?;
            key(ws, "ctrl-shift-p", false, w, cx)?;
            ws.replace_and_mark_text_in_range(None, "输入", Some(2..2), w, cx);
            wheel(ws, -10., w, cx);
            ensure!(ws.has_active_composition() && !ws.palette.as_ref().unwrap().scrolling());
            ws.replace_text_in_range(None, "user.wheel", w, cx);
            ensure!(ws.palette.as_ref().unwrap().selected().unwrap().id == "user.wheel00");
            wheel(ws, -2., w, cx);
            wheel(ws, -3., w, cx);
            ensure!(ws.palette.as_ref().unwrap().scrolling());
            Ok(())
        })??;
        let deadline = Instant::now() + Duration::from_secs(4);
        while handle.update(app, |ws, w, cx| {
            ws.scroll_frame([ScrollInput::Advance; 3], w, cx);
            ws.palette.as_ref().unwrap().scrolling()
        })? {
            ensure!(Instant::now() < deadline, "palette did not settle");
            app.background_executor()
                .timer(Duration::from_millis(12))
                .await;
        }
        handle.update(app, |ws, w, cx| -> Result<()> {
            ensure!(
                ws.palette_body
                    .read(cx)
                    .row_labels(3)
                    .concat()
                    .contains("user.wheel08")
            );
            key(ws, "enter", false, w, cx)?;
            ensure!(ws.projects.active().editor.vim().doc.text == "08abcd");
            key(ws, "u", false, w, cx)?;
            key(ws, "ctrl-shift-p", false, w, cx)?;
            ws.replace_text_in_range(None, "user.wheel", w, cx);
            key(ws, "down", false, w, cx)?;
            key(ws, "f8", false, w, cx)?;
            key(ws, "enter", false, w, cx)?;
            ensure!(ws.projects.active().editor.vim().doc.text == "08abcd");
            ensure!(ws.projects.active().editor.buffer().scroll.y().target() == 0);
            Ok(())
        })?
    })
}
