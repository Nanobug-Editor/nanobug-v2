use super::*;
use gpui::{ScrollDelta, ScrollEvent, point, px, size};
use nanobug::{
    animation::scroll::ScrollInput,
    commands::{Call, Source},
};
use serde_json::json;
use std::time::{Duration, Instant};

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_history_menu_wheel_at_large_text_does_not_retarget_activation() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path().join("project");
    std::fs::create_dir(&root)?;
    let file = root.join("draft.txt");
    std::fs::write(&file, "current\n")?;
    let store = Arc::new(HistoryStore::open(temp.path().join("history"))?);
    store.capture(&root, &file, b"original\n", HistorySource::Checkpoint, None)?;
    let options = Options::take(
        &mut vec![
            "--no-plugins".into(),
            "--plugin-profile".into(),
            temp.path().join("profile").into_os_string(),
        ],
        temp.path(),
    )?;
    native_test::run_async(
        root,
        options,
        move |ws| ws.file_history.store = Some(store),
        async move |handle, app| {
            let _keep = temp;
            prepare_layout(handle, app).await?;
            app.update_window(handle.into(), |_, w, _| w.resize(size(px(800.), px(480.))))?;
            app.background_executor()
                .timer(Duration::from_millis(150))
                .await;
            app.update_window(handle.into(), |_, w, cx| w.draw(cx).clear(cx))?;
            handle
                .update(app, |ws, w, cx| {
                    let mut appearance = ws.appearance;
                    appearance.base_size = 24.;
                    appearance.zoom = 1.5;
                    ws.apply_appearance(appearance, w, cx);
                    ws.open(file, w, cx);
                    ws.execute_command("history.open", json!({}), Call::user(Source::Menu), w, cx)
                })?
                .wait()
                .await?;
            handle.update(app, |ws, w, cx| -> Result<()> {
                let binding = json!({"focus":"native","keys":"F8 F9","command":"history.activate","timeout_ms":3000});
                ws.execute_command(
                    "keymap.edit",
                    json!({"scope":"session","binding":binding}),
                    Call::user(Source::Menu),
                    w,
                    cx
                ).into_ready().unwrap()?;
                press(ws, "m", w, cx)
            })??;
            app.update_window(handle.into(), |_, w, cx| w.draw(cx).clear(cx))?;
            handle.update(app, |ws, w, cx| -> Result<()> {
                let panel = ws.native_overlay().context("history")?;
                ensure!(panel.selected_menu_action() == Some("scope_file"));
                let bounds = panel
                    .menu_masks(ws.metrics, w, cx)
                    .first()
                    .context("painted history menu")?
                    .bounds;
                press(ws, "f8", w, cx)?;
                ensure!(ws.registered_hint().is_some());
                ws.scroll(
                    &ScrollEvent {
                        position: bounds.center(),
                        delta: ScrollDelta::Lines(point(0., -4.)),
                        ..Default::default()
                    },
                    w,
                    cx,
                );
                let p = ws.native_overlay().unwrap();
                ensure!(
                    p.scrolling() || p.selected_menu_action() != Some("scope_file"),
                    "menu fits at maximum text size, bounds {bounds:?}, lh {}",
                    ws.metrics.lh
                );
                Ok(())
            })??;
            let deadline = Instant::now() + Duration::from_secs(4);
            while handle.update(app, |ws, w, cx| {
                ws.scroll_frame([ScrollInput::Advance; 3], w, cx);
                ws.native_overlay().unwrap().scrolling()
            })? {
                ensure!(Instant::now() < deadline, "history menu did not settle");
                app.background_executor()
                    .timer(Duration::from_millis(12))
                    .await;
            }
            handle.update(app, |ws, w, cx| -> Result<()> {
                let changed = ws
                    .native_overlay()
                    .unwrap()
                    .selected_menu_action()
                    .context("new menu item")?
                    .to_owned();
                ensure!(changed != "scope_file");
                press(ws, "f9", w, cx)?;
                ensure!(
                    ws.native_overlay().unwrap().menu_open(),
                    "old prefix activated {changed}"
                );
                ensure!(ws.projects.active().editor.vim().doc.text == "current\n");
                Ok(())
            })?
        },
    )
}
