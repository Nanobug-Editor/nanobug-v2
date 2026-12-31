//! A visible toolbar key must still be usable at the current outer prefix.
use super::{Result, ensure, fields::session_keys, json, macros::keys, native_test, run_key_test};
use nanobug::{i18n, vim::Mode};

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_text_hint_yields_the_cancel_key_to_the_field_and_keeps_escape() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            session_keys(
                ws,
                json!([
                    {"keys":"j j", "mode":"insert", "command":"buffer.pin", "timeout_ms":4000},
                    {"keys":"j", "modal":"sequence", "text":true,
                     "command":"sequence.cancel", "primary":true}
                ]),
                w,
                cx,
            )?;
            keys(ws, w, cx, "i j")
        })??;
        native_test::wait_for_hint(handle, app).await?;
        handle.update(app, |ws, w, cx| -> Result<()> {
            let row = ws.sequence_hint_area().unwrap().h - 2;
            let footer = ws.sequence_hint_panel().read(cx).row_labels(row).concat();
            keys(ws, w, cx, "j")?;
            let editor = &ws.projects.active().editor;
            ensure!(editor.buffer().pinned() && editor.vim().doc.text == "abcd");
            keys(ws, w, cx, "j escape")?;
            let vim = ws.projects.active().editor.vim();
            ensure!(vim.mode == Mode::Normal && vim.doc.text == "jabcd");
            ensure!(
                footer == i18n::text("vim_hint.cancel"),
                "wrong cancel binding {footer:?}"
            );
            Ok(())
        })?
    })
}

fn paged_leader_bindings() -> Vec<serde_json::Value> {
    (0..100)
        .map(|n| {
            json!({
                "keys":format!("<Leader> b {} {}", n / 10, n % 10),
                "mode":"insert", "command":"buffer.pin", "timeout_ms":4000
            })
        })
        .collect()
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_page_keys_fall_back_when_the_leader_owns_the_first_stroke() -> Result<()> {
    run_key_test(async move |handle, app| {
        let mut bindings = paged_leader_bindings();
        bindings.extend([
            json!({"keys":"F8 F9", "modal":"sequence", "primary":true, "command":"sequence.page_up"}),
            json!({"keys":"F7", "modal":"sequence", "primary":true, "command":"sequence.page_down"}),
            json!({"keys":"F12", "modal":"sequence", "command":"sequence.page_up"}),
            json!({"keys":"F11", "modal":"sequence", "command":"sequence.page_down"}),
        ]);
        // F8 continues the outer sequence. F7 has both a short and a longer match.
        for suffix in ["F8 F10", "F7", "F7 F10"] {
            bindings.push(json!({
                "keys":format!("<Leader> b {suffix}"), "mode":"insert",
                "command":"buffer.pin", "timeout_ms":4000
            }));
        }
        handle.update(app, |ws, w, cx| -> Result<()> {
            session_keys(ws, json!(bindings), w, cx)?;
            keys(ws, w, cx, "i space b")
        })??;
        native_test::wait_for_hint(handle, app).await?;
        handle.update(app, |ws, w, cx| -> Result<()> {
            for (input, page) in [("", 1), ("f11", 2), ("f12", 1)] {
                keys(ws, w, cx, input)?;
                let row = ws.sequence_hint_area().unwrap().h - 3;
                let status = ws.sequence_hint_panel().read(cx).row_labels(row).concat();
                ensure!(
                    status.contains(&format!("F12/F11 {page}/")),
                    "wrong page keys {status:?}"
                );
            }
            keys(ws, w, cx, "f7 f10")?;
            let editor = &ws.projects.active().editor;
            ensure!(editor.buffer().pinned() && editor.vim().doc.text == "abcd");
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_text_leader_shows_escape_and_only_the_page_count_when_paging_is_taken() -> Result<()> {
    run_key_test(async move |handle, app| {
        let mut bindings = paged_leader_bindings();
        bindings.extend([
            json!({"keys":"j F9", "modal":"sequence", "text":true,
                   "primary":true, "command":"sequence.cancel"}),
            json!({"keys":"F11", "modal":"sequence", "primary":true, "command":"sequence.back"}),
        ]);
        for suffix in ["j", "PageUp", "PageDown"] {
            bindings.push(json!({
                "keys":format!("<Leader> b {suffix}"), "mode":"insert",
                "command":"buffer.pin", "timeout_ms":4000
            }));
        }
        handle.update(app, |ws, w, cx| -> Result<()> {
            session_keys(ws, json!(bindings), w, cx)?;
            keys(ws, w, cx, "i space b")
        })??;
        native_test::wait_for_hint(handle, app).await?;
        handle.update(app, |ws, w, cx| -> Result<()> {
            let area = ws.sequence_hint_area().unwrap();
            let panel = ws.sequence_hint_panel().read(cx);
            let status = panel.row_labels(area.h - 3).concat();
            let footer = panel.row_labels(area.h - 2);
            ensure!(
                status.starts_with("1/"),
                "unexpected paging keys {status:?}"
            );
            ensure!(
                footer
                    == [
                        format!("{}: Escape", i18n::text("leader.close")),
                        format!("{}: F11", i18n::text("leader.back"))
                    ],
                "wrong fallback {footer:?}"
            );
            keys(ws, w, cx, "escape")?;
            let editor = &ws.projects.active().editor;
            ensure!(!editor.buffer().pinned() && editor.vim().mode == Mode::Normal);
            ensure!(editor.vim().doc.text == " babcd");
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_leader_footer_keeps_both_clicks_when_every_control_key_is_taken() -> Result<()> {
    run_key_test(async move |handle, app| {
        let mut bindings = vec![
            json!({"keys":"F11 F9", "modal":"sequence", "primary":true, "command":"sequence.cancel"}),
            json!({"keys":"F12", "modal":"sequence", "primary":true, "command":"sequence.back"}),
        ];
        for suffix in ["Escape", "Backspace", "F11", "F12"] {
            bindings.push(json!({
                "keys":format!("<Leader> b {suffix}"), "mode":"normal",
                "command":"buffer.pin", "timeout_ms":4000
            }));
        }
        handle.update(app, |ws, w, cx| session_keys(ws, json!(bindings), w, cx))??;
        let close = i18n::text("leader.close");
        let back = i18n::text("leader.back");
        for quarter in [1, 3] {
            handle.update(app, |ws, w, cx| keys(ws, w, cx, "space b"))??;
            native_test::wait_for_hint(handle, app).await?;
            let position = handle.update(app, |ws, _, cx| -> Result<_> {
                let area = ws.sequence_hint_area().unwrap();
                let footer = ws.sequence_hint_panel().read(cx).row_labels(area.h - 2);
                ensure!(footer == [close, back], "unreachable keys in {footer:?}");
                Ok(ws.metrics.at(
                    (area.x + area.w * quarter / 4) as f32 + 0.5,
                    (area.y + area.h - 2) as f32 + 0.5,
                ))
            })??;
            native_test::click(handle, app, position)?;
            if quarter == 3 {
                native_test::wait_for_hint(handle, app).await?;
                handle.update(app, |ws, w, cx| -> Result<()> {
                    let row = ws.sequence_hint_area().unwrap().h - 2;
                    let footer = ws.sequence_hint_panel().read(cx).row_labels(row);
                    ensure!(
                        footer == [format!("{close}: F11 F9"), format!("{back}: F12")],
                        "parent bindings did not return in {footer:?}"
                    );
                    keys(ws, w, cx, "f11 f9")
                })??;
            }
            handle.update(app, |ws, _, _| -> Result<()> {
                ensure!(ws.sequence_hint_area().is_none());
                ensure!(!ws.projects.active().editor.buffer().pinned());
                Ok(())
            })??;
        }
        Ok(())
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_vim_footer_rechecks_only_the_first_stroke_after_rebinding() -> Result<()> {
    run_key_test(async move |handle, app| {
        // An explicit continuation and an explicit mask both take priority.
        // A disabled route, another mode or a later stroke cannot take the key.
        for (primary, expected, input) in [
            ("F9 F12", "F8", "f8"),
            ("F10 F12", "F8", "f8"),
            ("F11 F9", "F11 F9", "f11 f9"),
        ] {
            handle.update(app, |ws, w, cx| -> Result<()> {
                session_keys(
                    ws,
                    json!([
                        {"keys":"d F9", "mode":"normal", "command":"buffer.pin", "timeout_ms":4000},
                        {"keys":"d F10", "mode":"normal", "unbind":true},
                        {"keys":"d F11", "mode":"insert", "command":"buffer.pin"},
                        {"keys":"d F8", "mode":"normal", "command":"buffer.pin", "enabled":false},
                        {"keys":primary, "modal":"sequence", "command":"sequence.cancel", "primary":true},
                        {"keys":"F12", "modal":"sequence", "command":"sequence.cancel", "primary":true, "enabled":false},
                        {"keys":"F7", "modal":"sequence", "command":"sequence.cancel"},
                        {"keys":"F8", "modal":"sequence", "command":"sequence.cancel"}
                    ]),
                    w,
                    cx,
                )?;
                keys(ws, w, cx, "d")
            })??;
            native_test::wait_for_hint(handle, app).await?;
            handle.update(app, |ws, w, cx| -> Result<()> {
                let row = ws.sequence_hint_area().unwrap().h - 2;
                let footer = ws.sequence_hint_panel().read(cx).row_labels(row).concat();
                ensure!(
                    footer == format!("{}: {expected}", i18n::text("vim_hint.cancel")),
                    "primary {primary} produced {footer:?}"
                );
                keys(ws, w, cx, input)?;
                let editor = &ws.projects.active().editor;
                ensure!(ws.sequence_hint_area().is_none() && !editor.buffer().pinned());
                ensure!(editor.vim().doc.text == "abcd" && !editor.vim().awaiting_key());
                Ok(())
            })??;
        }
        handle.update(app, |ws, w, cx| -> Result<()> {
            keys(ws, w, cx, "d f9 d l")?;
            let editor = &ws.projects.active().editor;
            ensure!(editor.buffer().pinned() && editor.vim().doc.text == "bcd");
            Ok(())
        })?
    })
}
