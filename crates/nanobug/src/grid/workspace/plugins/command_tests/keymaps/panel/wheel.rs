//! Exercise the Windows input owner and observe the actual SDK callback payload.
use super::*;
use gpui::{AppContext as _, MouseButton, MouseDownEvent, ScrollDelta, ScrollEvent, point};
use nanobug::animation::scroll::ScrollInput;

fn context_click(
    ws: &mut Workspace,
    w: &mut gpui::Window,
    cx: &mut gpui::Context<Workspace>,
) -> Result<()> {
    let panel = ws.native_overlay().context("list")?;
    let (x, y, _, _, visible) = panel.caret(&ws.spacing, ws.metrics).context("list caret")?;
    ensure!(visible);
    let event = MouseDownEvent {
        button: MouseButton::Right,
        position: ws.metrics.at(x + 2.5, y + 0.5),
        click_count: 1,
        ..Default::default()
    };
    ws.right_mouse_down(&event, w, cx);
    Ok(())
}

#[test]
#[ignore = "requires Windows GPUI, matching runtime and NANOBUG_COMMAND_BRIDGE_WASM"]
fn native_panel_wheel_sends_the_same_row_by_key_and_context_click() -> Result<()> {
    let (folder, options, ns) = panel_fixture()?;
    native_test::run_async(
        folder.path().join("project"),
        options,
        |_| {},
        async move |handle, app| {
            start_session(handle, app).await?;
            native_test::prepare_project_layout(handle, app).await?;
            let open = command_id(&ns, "publish-panel");
            wait(handle, app, |ws| {
                ws.command_registry().definition(&open).is_some()
            })
            .await?;
            let rows: Vec<_> = (0..80).map(|i| {
                json!({"id": i.to_string(), "text": format!("Entry {i}"), "disabled": i == 24})
            }).collect();
            let panel = json!({
                "id":"wheel", "revision":1, "focus":"list", "layout":{"type":"pane","id":"list"},
                "selection_groups":{"list":"list"}, "metadata_actions":["inspect"],
                "panes":[{"id":"list","title":"Entries","bindings":[
                    {"key":"m","action":"inspect"},{"key":"ContextMenu","action":"inspect"}
                ],"content":{"type":"list","selected":"0","rows":rows}}]
            });
            ensure!(run(handle, app, &open, json!({"panel":panel})).await?? == true);
            wait(handle, app, |ws| {
                ws.native_overlay_focused() && ws.native_overlay().is_some()
            })
            .await?;
            let inspect = handle.update(app, |ws, _, _| -> Result<_> {
                ws.keymap
                    .resolver
                    .map()
                    .resolve(&"m".parse()?, &ws.shortcut_context())
                    .and_then(|binding| binding.command.clone())
                    .context("registered inspect binding")
            })??;
            let binding = json!({"keys":"F8 F9","focus":"native","command":inspect});
            run(handle, app, "keymap.edit", json!({"binding":binding})).await??;
            // Paint the published list and its initial selection before handing it any input.
            app.update_window(handle.into(), |_, window, cx| window.draw(cx).clear(cx))?;
            handle.update(app, |ws, w, cx| -> Result<()> {
                key(ws, "j", w, cx)?;
                key(ws, "f8", w, cx)?;
                ensure!(ws.keymap.resolver.prefix().is_some());
                let panel = ws.native_overlay().context("list")?;
                ensure!(panel.selection_context()["id"] == "1");
                let area = panel.pane_area("list").context("visible list")?;
                let position = ws.metrics.at(area.x as f32 + 3., area.y as f32 + 3.);
                ws.scroll(
                    &ScrollEvent {
                        position,
                        delta: ScrollDelta::Lines(point(0., -20.)),
                        ..Default::default()
                    },
                    w,
                    cx,
                );
                let state = ws
                    .native_overlay()
                    .and_then(|panel| panel.list_navigation("list"));
                ensure!(
                    matches!(state, Some((_, _, 20))),
                    "wheel target {state:?} in {area:?}"
                );
                Ok(())
            })??;
            // The window is hidden. Pump the same animation path as a native repaint.
            let deadline = Instant::now() + Duration::from_secs(3);
            loop {
                let settled = handle.update(app, |ws, w, cx| {
                    ws.scroll_frame([ScrollInput::Advance; 3], w, cx);
                    ws.native_overlay().is_some_and(|panel| !panel.scrolling())
                })?;
                if settled {
                    break;
                }
                ensure!(Instant::now() < deadline, "list did not settle");
                app.background_executor()
                    .timer(Duration::from_millis(12))
                    .await;
            }
            let read = command_id(&ns, "notices");
            handle.update(app, |ws, w, cx| key(ws, "f9", w, cx))??;
            let wheel = run(handle, app, &read, json!({})).await??;
            ensure!(
                wheel == json!([]),
                "old prefix reached the scrolled row {wheel}"
            );
            for id in ["missing", "24"] {
                ensure!(
                    run(handle, app, "panel.select", json!({"id":id}))
                        .await?
                        .is_err()
                );
            }
            handle.update(app, |ws, w, cx| -> Result<()> {
                let denied = ws.execute_command(
                    "panel.select",
                    json!({"id":"0"}),
                    Call::background(["panel.select"]),
                    w,
                    cx,
                );
                ensure!(denied.into_ready().is_some_and(|result| result.is_err()));
                ensure!(ws.native_overlay().context("list")?.selection_context()["id"] == "23");
                key(ws, "m", w, cx)
            })??;
            let expected = json!([["inspect", "23", ["23"]]]);
            let observed = run(handle, app, &read, json!({})).await??;
            ensure!(observed == expected, "keyboard delivered {observed}");
            app.update_window(handle.into(), |_, window, cx| window.draw(cx).clear(cx))?;
            handle.update(app, context_click)??;
            let observed = run(handle, app, &read, json!({})).await??;
            ensure!(observed == expected, "context click delivered {observed}");

            app.update_window(handle.into(), |_, window, cx| window.draw(cx).clear(cx))?;
            handle.update(app, |ws, w, cx| -> Result<()> {
                key(ws, "f8", w, cx)?;
                ensure!(ws.keymap.resolver.prefix().is_some());
                let panel = ws.native_overlay().context("list")?;
                let (x, y, _, _, _) = panel.caret(&ws.spacing, ws.metrics).context("caret")?;
                let event = MouseDownEvent {
                    button: MouseButton::Left,
                    position: ws.metrics.at(x + 2.5, y + 2.5),
                    click_count: 1,
                    ..Default::default()
                };
                ws.mouse_down(&event, w, cx);
                ensure!(ws.native_overlay().context("list")?.selection_context()["id"] == "25");
                key(ws, "f9", w, cx)
            })??;
            let click = run(handle, app, &read, json!({})).await??;
            ensure!(
                click == json!([]),
                "old prefix reached the clicked row {click}"
            );
            handle.update(app, |ws, w, cx| key(ws, "f8", w, cx))??;
            run(handle, app, "panel.select", json!({"id":"23"})).await??;
            handle.update(app, |ws, w, cx| key(ws, "f9", w, cx))??;
            let selected = run(handle, app, &read, json!({})).await??;
            ensure!(
                selected == json!([]),
                "old prefix reached a command target {selected}"
            );

            // The publisher can withdraw this target while the caret stays on the same row.
            let mut disabled = panel;
            disabled["revision"] = json!(2);
            disabled["panes"][0]["content"]["rows"][23]["disabled"] = json!(true);
            ensure!(run(handle, app, &open, json!({"panel":disabled})).await?? == true);
            wait(handle, app, |ws| {
                ws.native_overlay().is_some_and(|p| p.frame().revision == 2)
            })
            .await?;
            app.update_window(handle.into(), |_, window, cx| window.draw(cx).clear(cx))?;
            handle.update(app, context_click)??;
            handle.update(app, |ws, w, cx| -> Result<()> {
                ensure!(ws.native_overlay().context("list")?.selection_context()["id"] == "23");
                key(ws, "m", w, cx)
            })??;
            let observed = run(handle, app, &read, json!({})).await??;
            ensure!(observed == json!([]), "disabled row delivered {observed}");
            run(handle, app, "panel.select", json!({"id":"25"})).await??;
            handle.update(app, |ws, w, cx| -> Result<()> {
                key(ws, "f8", w, cx)?;
                ws.sync(w, cx);
                ensure!(ws.keymap.resolver.prefix().is_some());
                key(ws, "f9", w, cx)
            })??;
            let observed = run(handle, app, &read, json!({})).await??;
            ensure!(observed == json!([["inspect", "25", ["25"]]]), "{observed}");
            Ok(())
        },
    )
}
