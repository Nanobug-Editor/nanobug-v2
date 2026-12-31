//! Page through the displayed choices without typing their prefix.
mod clock;
use super::*;

fn paged_map() -> Result<Keymap> {
    let mut bindings = insert_map()?.bindings().cloned().collect::<Vec<_>>();
    bindings.push(Binding::new(Layer::User, "F8 F9", "sequence.page_up")?.modal("sequence"));
    for n in 0..100 {
        let mut binding = Binding::new(
            Layer::User,
            &format!("<Leader> b {} {}", n / 10, n % 10),
            "buffer.pin",
        )?
        .mode("insert");
        binding.timeout = Some(Duration::from_secs(4));
        bindings.push(binding);
    }
    Ok(Keymap::new(bindings))
}

fn check_page(ws: &Workspace, cx: &Context<Workspace>, expected: usize) -> Result<()> {
    let editor = &ws.projects.active().editor;
    ensure!(
        editor.vim().doc.text == "abcd" && !editor.buffer().pinned(),
        "paging left {:?}, pinned {}",
        editor.vim().doc.text,
        editor.buffer().pinned()
    );
    let Some(area) = ws.sequence_hint_area() else {
        anyhow::bail!("lost hint on page {expected}");
    };
    let footer = ws.popup_panel.read(cx).row_labels(area.h - 3).concat();
    ensure!(
        footer.contains(&format!("{expected}/")),
        "expected page {expected}, got {footer:?}"
    );
    Ok(())
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_text_prefix_continuations_override_matching_page_and_back_controls() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            let mut bindings = paged_map()?.bindings().cloned().collect::<Vec<_>>();
            for key in ["Backspace", "PageDown", "F8 F10", "Escape"] {
                let mut binding =
                    Binding::new(Layer::User, &format!("<Leader> b {key}"), "buffer.pin")?
                        .mode("insert")
                        .args(json!({"pinned":true}));
                binding.timeout = Some(Duration::from_secs(4));
                bindings.push(binding);
            }
            ws.replace_keymap(Keymap::new(bindings), cx);
            keys(ws, w, cx, "i")
        })??;
        for input in ["backspace", "pagedown", "f8 f10", "escape"] {
            handle.update(app, |ws, w, cx| keys(ws, w, cx, "space b"))??;
            native_test::wait_for_hint(handle, app).await?;
            handle.update(app, |ws, w, cx| -> Result<()> {
                check_page(ws, cx, 1)?;
                keys(ws, w, cx, input)?;
                let editor = &ws.projects.active().editor;
                ensure!(
                    editor.buffer().pinned()
                        && editor.vim().doc.text == "abcd"
                        && editor.vim().mode == Mode::Insert,
                    "lost explicit suffix {input}"
                );
                ws.execute_command(
                    "buffer.pin",
                    json!({"pinned":false}),
                    Call::user(Source::Menu),
                    w,
                    cx,
                )
                .into_ready()
                .unwrap()?;
                Ok(())
            })??;
        }
        Ok(())
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_text_prefix_click_back_leaves_an_unfinished_page_binding_behind() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            ws.replace_keymap(paged_map()?, cx);
            keys(ws, w, cx, "i space b")
        })??;
        native_test::wait_for_hint(handle, app).await?;
        let back = handle.update(app, |ws, w, cx| -> Result<_> {
            keys(ws, w, cx, "pagedown f8")?;
            check_page(ws, cx, 2)?;
            Ok(back_position(ws))
        })??;
        native_test::click(handle, app, back)?;
        handle.update(app, |ws, w, cx| -> Result<()> {
            keys(ws, w, cx, "right escape")?;
            let editor = &ws.projects.active().editor;
            ensure!(
                editor.buffer().pinned() && editor.vim().doc.text == "abcd",
                "incomplete page control reached parent: {:?}, pinned {}",
                editor.vim().doc.text,
                editor.buffer().pinned()
            );
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_text_prefix_back_press_cannot_follow_a_page_change() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            ws.replace_keymap(paged_map()?, cx);
            keys(ws, w, cx, "i space b")
        })??;
        native_test::wait_for_hint(handle, app).await?;
        let back = handle.update(app, |ws, _, _| back_position(ws))?;
        native_test::press(handle, app, back)?;
        handle.update(app, |ws, w, cx| -> Result<()> {
            check_page(ws, cx, 1)?;
            key(ws, "pagedown", false, w, cx)?;
            check_page(ws, cx, 2)
        })??;
        native_test::release(handle, app, back)?;
        handle.update(app, |ws, w, cx| -> Result<()> {
            check_page(ws, cx, 2)?;
            keys(ws, w, cx, "f12 escape")?;
            let editor = &ws.projects.active().editor;
            ensure!(editor.buffer().pinned() && editor.vim().doc.text == "abcd");
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_text_prefix_pages_keep_the_choice_and_do_not_replay_as_edits() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            ws.replace_keymap(paged_map()?, cx);
            keys(ws, w, cx, "q b i space b")
        })??;
        native_test::wait_for_hint(handle, app).await?;
        handle.update(app, |ws, w, cx| -> Result<()> {
            check_page(ws, cx, 1)?;
            key(ws, "pagedown", false, w, cx)?;
            check_page(ws, cx, 2)?;
            key(ws, "pagedown", true, w, cx)?;
            check_page(ws, cx, 3)?;
            keys(ws, w, cx, "f8 f9")?;
            check_page(ws, cx, 2)?;
            key(ws, "pageup", false, w, cx)?;
            check_page(ws, cx, 1)?;
            key(ws, "pageup", true, w, cx)?;
            check_page(ws, cx, 1)?;
            keys(ws, w, cx, "f12 escape q")?;
            ensure!(ws.projects.active().editor.buffer().pinned());
            ws.execute_command(
                "buffer.pin",
                json!({"pinned":false}),
                Call::user(Source::Menu),
                w,
                cx,
            )
            .into_ready()
            .unwrap()?;
            keys(ws, w, cx, "shift-2 b")?;
            let editor = &ws.projects.active().editor;
            ensure!(editor.buffer().pinned() && editor.vim().doc.text == "abcd");
            Ok(())
        })?
    })
}
