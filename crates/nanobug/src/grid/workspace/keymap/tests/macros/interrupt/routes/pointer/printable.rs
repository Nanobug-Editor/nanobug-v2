//! Text from an abandoned pointer choice goes back to its original editor once.
use super::*;

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_released_click_never_selects_a_replacement_text_prefix() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            ws.replace_keymap(insert_map()?, cx);
            keys(ws, w, cx, "i space")
        })??;
        let position = row_position(handle, app, "Right", false).await?;
        native_test::press(handle, app, position)?;
        handle.update(app, |ws, w, cx| -> Result<()> {
            ensure!(ws.projects.active().editor.vim().doc.text == "abcd");
            ws.replace_keymap(insert_map()?, cx);
            ensure!(ws.projects.active().editor.vim().doc.text == " abcd");
            keys(ws, w, cx, "space")
        })??;
        ensure!(position == row_position(handle, app, "Right", false).await?);
        native_test::release(handle, app, position)?;
        handle.update(app, |ws, w, cx| -> Result<()> {
            let editor = &ws.projects.active().editor;
            ensure!(
                !editor.buffer().pinned()
                    && editor.vim().doc.text == " abcd"
                    && ws.sequence_hint_area().is_some(),
                "an old release reached the new shortcut: pinned {}, text {:?}, hint {}",
                editor.buffer().pinned(),
                editor.vim().doc.text,
                ws.sequence_hint_area().is_some()
            );
            keys(ws, w, cx, "right escape")?;
            ensure!(ws.projects.active().editor.buffer().pinned());
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_macro_keeps_group_text_separate_on_mismatch() -> Result<()> {
    check_release("mismatch")
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_macro_keeps_group_text_separate_on_timeout() -> Result<()> {
    check_release("timeout")
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_macro_keeps_group_text_separate_on_cancel() -> Result<()> {
    check_release("cancel")
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_macro_keeps_group_text_separate_on_rebind() -> Result<()> {
    check_release("rebind")
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_macro_keeps_group_text_separate_on_outside_click() -> Result<()> {
    check_release("outside")
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_group_text_reaches_the_original_document_before_save_and_switch() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            ws.replace_keymap(insert_map()?, cx);
            keys(ws, w, cx, "i space")
        })??;
        click_row(handle, app, "b", true).await?;
        handle.update(app, |ws, w, cx| -> Result<()> {
            keys(ws, w, cx, "j ctrl-s")?;
            let file = ws.projects.active().root.join("README.md");
            ensure!(std::fs::read_to_string(file)? == " jabcd");
            keys(ws, w, cx, "space")
        })??;
        click_row(handle, app, "b", true).await?;
        handle.update(app, |ws, w, cx| -> Result<()> {
            keys(ws, w, cx, "j")?;
            ws.open_start_tab(w, cx);
            ws.select_tab(0, w, cx);
            ws.sync(w, cx);
            let editor = &ws.projects.active().editor;
            ensure!(editor.vim().doc.text == " j jabcd" && !editor.buffer().pinned());
            Ok(())
        })?
    })
}

fn check_release(reason: &'static str) -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            ws.replace_keymap(insert_map()?, cx);
            keys(ws, w, cx, "q b i space")
        })??;
        click_row(handle, app, "b", true).await?;
        // The parent binds Space j and Space Right. Neither is the user's gesture.
        let text = if reason == "mismatch" {
            " abcd"
        } else {
            " jabcd"
        };
        if reason != "mismatch" {
            handle.update(app, |ws, w, cx| keys(ws, w, cx, "j"))??;
        }
        handle.update(app, |ws, _, _| -> Result<()> {
            ensure!(ws.projects.active().editor.vim().doc.text == "abcd");
            Ok(())
        })??;
        if matches!(reason, "cancel" | "outside") {
            native_test::wait_for_hint(handle, app).await?;
            let position = handle.update(app, |ws, _, _| {
                let area = ws.sequence_hint_area().unwrap();
                if reason == "outside" {
                    return ws.metrics.at(area.x as f32 - 1.5, area.y as f32 + 1.5);
                }
                ws.metrics.at(
                    (area.x + area.w / 2 - 4) as f32 + 0.5,
                    (area.y + area.h - 2) as f32 + 0.5,
                )
            })?;
            native_test::click(handle, app, position)?;
        }
        handle.update(app, |ws, w, cx| -> Result<()> {
            if reason == "timeout" {
                ws.expire_registered_prefix(Instant::now() + Duration::from_secs(8), w, cx);
            } else if reason == "rebind" {
                ws.replace_keymap(insert_map()?, cx);
            }
            if reason != "mismatch" {
                ensure!(ws.projects.active().editor.vim().doc.text == text);
            }
            for (stage, input) in [("selection", "right escape q"), ("replay", "u 0 shift-2 b")] {
                keys(ws, w, cx, input)?;
                let editor = &ws.projects.active().editor;
                ensure!(
                    editor.vim().doc.text == text && !editor.buffer().pinned(),
                    "{reason} {stage} left {:?}, pinned {}",
                    editor.vim().doc.text,
                    editor.buffer().pinned()
                );
            }
            keys(ws, w, cx, "u")?;
            ensure!(ws.projects.active().editor.vim().doc.text == "abcd");
            Ok(())
        })?
    })
}
