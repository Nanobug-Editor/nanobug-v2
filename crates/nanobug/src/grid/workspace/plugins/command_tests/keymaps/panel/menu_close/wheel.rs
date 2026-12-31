use super::*;
use gpui::{ScrollDelta, ScrollEvent, point};
use nanobug::animation::scroll::ScrollInput;

#[test]
#[ignore = "requires Windows GPUI, matching runtime and NANOBUG_COMMAND_BRIDGE_WASM"]
fn native_panel_menu_wheel_routes_activation_to_the_live_parent_only() -> Result<()> {
    check_menu_wheel(true)
}

#[test]
#[ignore = "requires Windows GPUI, matching runtime and NANOBUG_COMMAND_BRIDGE_WASM"]
fn native_panel_menu_wheel_cannot_retarget_an_armed_action_on_the_same_level() -> Result<()> {
    check_menu_wheel(false)
}

fn check_menu_wheel(expand: bool) -> Result<()> {
    let (folder, options, ns) = panel_fixture()?;
    run_manager_test(
        folder.path().join("project"),
        options,
        false,
        async move |handle, app| {
            native_test::prepare_project_layout(handle, app).await?;
            let mut panel = declaration("list", 1, Some(7));
            let mut items = vec![
                json!({"id":"submenu","label":"Submenu","mnemonic":"S","kind":{"kind":"submenu","menu":"more"}}),
            ];
            items.extend((1..=24).map(|i| {
                json!({
                    "id":format!("item{i}"), "label":format!("Item {i}"),"enabled": i!=6,
                    "kind":{"kind":"action","action":"menu-use","argument":{"slot":i}}
                })
            }));
            let levels = &mut panel["context_menu"]["tree"]["levels"];
            levels["root"]["items"] = json!(items);
            levels["more"] = json!({"title":"Child","items":[
                {"id":"child","label":"Child","mnemonic":"M","kind":{"kind":"action","action":"menu-use","argument":{"slot":0}}}
            ]});
            let shown = publish(handle, app, &ns, panel).await?;
            let revision = shown.surface.frame.panel.as_ref().unwrap().revision;
            for binding in [
                json!({"keys":"Down","focus":"native","unbind":true}),
                json!({"keys":"F8 F9","focus":"native","command":"panel.menu","args":{"to":"accept"},"timeout_ms":3000}),
            ] {
                run(handle, app, "keymap.edit", json!({"binding":binding})).await??;
            }
            handle.update(app, |ws, w, cx| -> Result<()> {
                let p = ws.native_overlay().unwrap();
                ensure!(p.menu_open() && p.focus() == "list" && ws.native_overlay_focused());
                let position = p
                    .menu_masks(ws.metrics, w, cx)
                    .first()
                    .context("painted panel menu")?
                    .bounds
                    .center();
                if expand {
                    key(ws, "right", w, cx)?;
                    ensure!(ws.native_overlay().unwrap().menu_level() == Some((7, "more")));
                } else {
                    key(ws, "j", w, cx)?;
                }
                key(ws, "f8", w, cx)?;
                ensure!(ws.registered_hint().is_some(), "panel prefix was not armed");
                for lines in [-0.5, -4.5] {
                    ws.scroll(
                        &ScrollEvent {
                            position,
                            delta: ScrollDelta::Lines(point(0., lines)),
                            ..Default::default()
                        },
                        w,
                        cx,
                    );
                    if lines == -0.5 {
                        ensure!(
                            ws.registered_hint().is_some()
                                && !ws.native_overlay().unwrap().scrolling()
                        );
                    }
                }
                ensure!(
                    ws.native_overlay().unwrap().scrolling(),
                    "panel menu did not start scrolling"
                );
                Ok(())
            })??;
            let deadline = Instant::now() + Duration::from_secs(4);
            while handle.update(app, |ws, w, cx| {
                ws.scroll_frame([ScrollInput::Advance; 3], w, cx);
                ws.native_overlay().unwrap().scrolling()
            })? {
                ensure!(Instant::now() < deadline, "panel menu did not settle");
                app.background_executor()
                    .timer(Duration::from_millis(12))
                    .await;
            }
            handle.update(app, |ws, w, cx| -> Result<()> {
                ensure!(ws.native_overlay().unwrap().menu_level() == Some((7, "root")));
                ensure!(
                    ws.registered_hint().is_none(),
                    "the previous selection retained a prefix"
                );
                key(ws, "f9", w, cx)?;
                ensure!(
                    ws.native_overlay().unwrap().menu_open(),
                    "old prefix activated the newly scrolled panel menu item"
                );
                ensure!(
                    ws.execute_command(
                        "panel.menu",
                        json!({"to":"down","wheel_rows":5}),
                        Call::user(Source::Pointer),
                        w,
                        cx
                    )
                    .into_ready()
                    .unwrap()
                    .is_err(),
                    "a stale wheel hit could be replayed"
                );
                key(ws, "enter", w, cx)?;
                let p = ws.native_overlay().unwrap();
                ensure!(!p.menu_open() && p.focus() == "list" && ws.native_overlay_focused());
                ensure!(p.selection_context()["id"] == "b");
                Ok(())
            })??;
            let observed = run(handle, app, &command_id(&ns, "notices"), json!({})).await??;
            let arg = &observed[0][1];
            let slot = arg["menu_payload"]["slot"]
                .as_u64()
                .context("missing menu payload")?;
            ensure!(
                observed.as_array().unwrap().len() == 1
                    && observed[0][0] == "menu-use"
                    && observed[0][2] == true
                    && (5..=10).contains(&slot)
                    && slot != 6
                    && arg["menu_entry"] == format!("item{slot}")
                    && arg["menu_instance"] == 7
                    && arg["menu_source"] == "list"
                    && arg["menu_target"] == json!({"pinned":"b"})
                    && arg["pane"] == "@menu"
                    && arg["panel_revision"] == revision,
                "{observed}"
            );
            Ok(())
        },
    )
}
