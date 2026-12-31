//! Window counts follow the active sequence when leaving a hint group.
use super::*;

fn resize_map(mode: &str) -> Result<Keymap> {
    let mut bindings = insert_map()?.bindings().cloned().collect::<Vec<_>>();
    for sequence in [
        "<Leader> b F11",
        "<Leader> F10",
        "<Leader> b j F11",
        "<Leader> b 7 F8",
        "<Leader> c F11",
        "<Leader> F9",
    ] {
        let mut args = json!({"axis":"columns","change":"grow"});
        if sequence == "<Leader> F9" {
            args["count"] = 4.into();
        }
        let mut resize = Binding::new(Layer::User, sequence, "workspace.resize")?
            .mode(mode)
            .args(args);
        resize.timeout = Some(Duration::from_secs(4));
        bindings.push(resize);
    }
    Ok(Keymap::new(bindings))
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_window_count_back_discards_the_child_digit_in_live_input_and_replay() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            keys(ws, w, cx, "ctrl-w v")?;
            ensure!(ws.projects.active().split_count() == 2);
            ws.replace_keymap(resize_map("insert")?, cx);
            for (input, delta) in [
                ("b 3 backspace f10", 1),
                ("2 b 3 backspace f10", 2),
                ("2 b delete backspace f10", 2),
                ("2 b delete 4 j 5 backspace f11", 4),
                ("2 b delete 4 j 5 backspace backspace c f11", 2),
                ("2 b 3 backspace b delete 5 backspace f10", 2),
                // An explicit digit binding enters a group, even within a count.
                ("2 b 7 3 backspace f11", 2),
            ] {
                keys(ws, w, cx, "ctrl-w = q b i space")?;
                let before = ws.active_editor_area().w;
                keys(ws, w, cx, input)?;
                keys(ws, w, cx, "escape q")?;
                let live = ws.active_editor_area().w;
                keys(ws, w, cx, "shift-2 b")?;
                let replay = ws.active_editor_area().w;
                ensure!(
                    live == before + delta && replay == live + delta,
                    "{input}: expected {delta} columns each, widths {before} -> {live} -> {replay}"
                );
                let vim = ws.projects.active().editor.vim();
                ensure!(vim.doc.text == "abcd" && vim.mode == Mode::Normal && !vim.awaiting_key());
            }
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_window_count_click_back_restores_the_parent_with_or_without_recording() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| keys(ws, w, cx, "ctrl-w v"))??;
        for recording in [false, true] {
            let before = handle.update(app, |ws, w, cx| -> Result<_> {
                ws.replace_keymap(resize_map("insert")?, cx);
                if recording {
                    keys(ws, w, cx, "q b")?;
                }
                keys(ws, w, cx, "i space 2")?;
                Ok(ws.active_editor_area().w)
            })??;
            click_row(handle, app, "b", true).await?;
            handle.update(app, |ws, w, cx| keys(ws, w, cx, "delete"))??;
            native_test::wait_for_hint(handle, app).await?;
            let back = handle.update(app, |ws, _, _| back_position(ws))?;
            native_test::click(handle, app, back)?;
            click_row(handle, app, "F10", false).await?;
            handle.update(app, |ws, w, cx| -> Result<()> {
                keys(ws, w, cx, "escape")?;
                ensure!(ws.active_editor_area().w == before + 2);
                if recording {
                    keys(ws, w, cx, "q")?;
                    ws.replace_keymap(Keymap::new(defaults()), cx);
                    keys(ws, w, cx, "shift-2 b")?;
                    ensure!(ws.active_editor_area().w == before + 4);
                }
                let vim = ws.projects.active().editor.vim();
                ensure!(vim.doc.text == "abcd" && vim.mode == Mode::Normal && !vim.awaiting_key());
                Ok(())
            })??;
        }
        Ok(())
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_window_count_back_multiplies_the_leading_count_unless_preset() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            keys(ws, w, cx, "ctrl-w v")?;
            ws.replace_keymap(resize_map("normal")?, cx);
            for (input, delta) in [
                ("q b 2 space 3 b 4 backspace f10 x q", 6),
                ("q b 2 space 3 b delete backspace f9 x q", 4),
            ] {
                keys(ws, w, cx, "ctrl-w =")?;
                for stroke in [input, "shift-2 b"] {
                    let before = ws.active_editor_area().w;
                    keys(ws, w, cx, stroke)?;
                    let editor = &ws.projects.active().editor;
                    ensure!(
                        ws.active_editor_area().w == before + delta
                            && editor.vim().doc.text == "bcd"
                            && editor.register().text == "a"
                            && !editor.vim().awaiting_key(),
                        "{input} during {stroke}: width {before} -> {}, text {:?}",
                        ws.active_editor_area().w,
                        editor.vim().doc.text
                    );
                    keys(ws, w, cx, "u 0")?;
                    ensure!(ws.projects.active().editor.vim().doc.text == "abcd");
                }
            }
            Ok(())
        })?
    })
}
