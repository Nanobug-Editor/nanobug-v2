use super::*;
use gpui::{ScrollDelta, ScrollEvent, point};
use nanobug::animation::scroll::ScrollInput;
use std::time::{Duration, Instant};

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_menu_wheel_over_a_parent_retargets_only_a_new_activation() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            key(ws, "shift-a", false, w, cx)?;
            ws.replace_text_in_range(None, &"x".repeat(32), w, cx);
            key(ws, "escape", false, w, cx)?;
            key(ws, "0", false, w, cx)?;
            for command in std::iter::once("nnoremenu PopUp.Parent.Child l".into())
                .chain((1..=24).map(|i| format!("nnoremenu PopUp.Item{i:02} {i}l")))
            {
                key(ws, ":", false, w, cx)?;
                ws.replace_text_in_range(None, &command, w, cx);
                key(ws, "enter", false, w, cx)?;
            }
            fields::session_keys(
                ws,
                json!([
                    {"keys":"F8 F9","modal":"menu","command":"menu.activate","timeout_ms":3000},
                    {"keys":"Down","modal":"menu","unbind":true},
                    {"keys":"F10","modal":"menu","command":"menu.move","args":{"to":"next"}},
                    {"keys":"F11","command":"menu.open","args":{"kind":"popup"}}
                ]),
                w,
                cx,
            )?;
            key(ws, "f11", false, w, cx)?;
            let body = native_test::check_menu_cursor(ws, cx, 0)?;
            let position = body.center();
            key(ws, "right", false, w, cx)?;
            ensure!(!ws.cursor_menu().unwrap().root_active());
            key(ws, "f8", false, w, cx)?;
            ensure!(ws.registered_hint().is_some(), "menu prefix was not armed");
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
                        ws.registered_hint().is_some() && !ws.cursor_menu().unwrap().scrolling()
                    );
                }
            }
            ensure!(
                ws.cursor_menu().unwrap().scrolling(),
                "parent did not start scrolling"
            );
            Ok(())
        })??;
        let deadline = Instant::now() + Duration::from_secs(4);
        while handle.update(app, |ws, w, cx| {
            ws.scroll_frame([ScrollInput::Advance; 3], w, cx);
            ws.cursor_menu().unwrap().scrolling()
        })? {
            ensure!(Instant::now() < deadline, "menu did not settle");
            app.background_executor()
                .timer(Duration::from_millis(12))
                .await;
        }
        handle.update(app, |ws, w, cx| -> Result<()> {
            ensure!(ws.cursor_menu().unwrap().root_active());
            let (_, row, offset) = ws
                .cursor_menu()
                .unwrap()
                .row_position(ws.vim_menu_viewport(), &ws.spacing)
                .unwrap();
            ensure!(
                (1..=10).contains(&row) && (1.0..=5.).contains(&offset) && offset.fract() == 0.,
                "unexpected parent row {row} offset {offset}"
            );
            native_test::check_menu_cursor(ws, cx, row)?;
            for source in [Source::Keyboard, Source::Pointer] {
                ensure!(
                    ws.execute_command(
                        "menu.move",
                        json!({"to":"next","wheel_rows":5}),
                        Call::user(source),
                        w,
                        cx
                    )
                    .into_ready()
                    .unwrap()
                    .is_err(),
                    "no live wheel hit"
                );
            }
            key(ws, "f9", false, w, cx)?;
            ensure!(
                ws.cursor_menu().is_some(),
                "old prefix activated the newly scrolled parent item"
            );
            key(ws, "enter", false, w, cx)?;
            ensure!(ws.projects.active().editor.vim().doc.cursor == row);
            key(ws, "0", false, w, cx)?;
            key(ws, "f11", false, w, cx)?;
            key(ws, "down", false, w, cx)?;
            for _ in 0..row {
                key(ws, "f10", false, w, cx)?;
            }
            key(ws, "enter", false, w, cx)?;
            ensure!(ws.projects.active().editor.vim().doc.cursor == row);
            ensure!(ws.projects.active().editor.buffer().scroll.y().target() == 0);
            Ok(())
        })?
    })
}
