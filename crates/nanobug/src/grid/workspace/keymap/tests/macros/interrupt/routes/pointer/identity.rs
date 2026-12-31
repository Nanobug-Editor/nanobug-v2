//! A release can only activate the continuation that received the press.
use super::*;
use gpui::AppContext;

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_count_edit_cannot_redirect_a_held_click_to_another_motion() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            keys(ws, w, cx, "c c")?;
            ws.replace_text_in_range(None, "one two three", w, cx);
            keys(ws, w, cx, "escape 0")?;
            let mut bindings =
                vec![Binding::new(Layer::User, "d", "vim.operator.delete")?.focus("editor")];
            for (key, id) in [
                ("3", "vim.motion.right"),
                ("l", "vim.motion.right"),
                ("F7", "vim.motion.word_forward"),
            ] {
                let mut binding = Binding::new(Layer::User, key, id)?
                    .focus("editor")
                    .when(r#"vim.position == "operator""#)?;
                binding.primary = key == "3";
                bindings.push(binding);
            }
            ws.replace_keymap(Keymap::new(bindings), cx);
            keys(ws, w, cx, "d")
        })??;
        let position = row_position(handle, app, "3", false).await?;
        native_test::press(handle, app, position)?;
        handle.update(app, |ws, w, cx| keys(ws, w, cx, "2"))??;
        let replacement = row_position(handle, app, "F7", false).await?;
        ensure!(position == replacement, "{position:?} -> {replacement:?}");
        native_test::release(handle, app, position)?;
        handle.update(app, |ws, _, _| -> Result<()> {
            let editor = &ws.projects.active().editor;
            ensure!(
                editor.vim().doc.text == "one two three" && ws.sequence_hint_area().is_some(),
                "release at {position:?} after 3 became F7 left {:?}, register {:?}",
                editor.vim().doc.text,
                editor.register().text
            );
            Ok(())
        })??;
        click_row(handle, app, "F7", false).await?;
        handle.update(app, |ws, _, _| -> Result<()> {
            let editor = &ws.projects.active().editor;
            ensure!(editor.vim().doc.text == "three" && editor.register().text == "one two ");
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_motion_press_does_not_inherit_an_edited_count() -> Result<()> {
    check_changed_motion("d 2 1", "delete")
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_motion_press_cannot_change_from_yank_to_delete() -> Result<()> {
    check_changed_motion("y 2", "escape d 2")
}

fn check_changed_motion(start: &'static str, change: &'static str) -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            ws.replace_keymap(
                Keymap::new(vec![
                    Binding::new(Layer::User, "d", "vim.operator.delete")?.focus("editor"),
                    Binding::new(Layer::User, "y", "vim.operator.yank")?.focus("editor"),
                    Binding::new(Layer::User, "Escape", "sequence.cancel")?.modal("sequence"),
                    Binding::new(Layer::User, "F7", "vim.motion.right")?
                        .focus("editor")
                        .when(r#"vim.position == "operator""#)?,
                ]),
                cx,
            );
            keys(ws, w, cx, start)
        })??;
        let position = row_position(handle, app, "F7", false).await?;
        native_test::press(handle, app, position)?;
        handle.update(app, |ws, w, cx| keys(ws, w, cx, change))??;
        ensure!(position == row_position(handle, app, "F7", false).await?);
        native_test::release(handle, app, position)?;
        handle.update(app, |ws, _, _| -> Result<()> {
            let vim = ws.projects.active().editor.vim();
            ensure!(
                vim.doc.text == "abcd" && ws.sequence_hint_area().is_some(),
                "release after {start} then {change} left {:?}",
                vim.doc.text
            );
            Ok(())
        })??;
        // Repainting the same target must keep a fresh press alive.
        native_test::press(handle, app, position)?;
        for _ in 0..3 {
            app.update_window(handle.into(), |_, w, cx| w.draw(cx).clear(cx))?;
        }
        native_test::release(handle, app, position)?;
        handle.update(app, |ws, _, _| -> Result<()> {
            let editor = &ws.projects.active().editor;
            ensure!(editor.vim().doc.text == "cd" && editor.register().text == "ab");
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_timed_motion_press_cannot_follow_a_newly_reserved_alias() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            let mut bindings = vec![
                Binding::new(Layer::User, "d", "vim.operator.delete")?.focus("editor"),
                Binding::new(Layer::User, "d F9", "buffer.pin")?.focus("editor"),
            ];
            for (key, id) in [
                ("Ctrl+c", "vim.motion.word_forward"),
                ("w", "vim.motion.word_forward"),
                ("F7", "vim.motion.right"),
            ] {
                let mut binding = Binding::new(Layer::User, key, id)?
                    .focus("editor")
                    .when(r#"vim.position == "operator""#)?;
                binding.primary = key == "Ctrl+c";
                bindings.push(binding);
            }
            for binding in &mut bindings {
                binding.timeout = Some(Duration::from_secs(4));
            }
            ws.replace_keymap(Keymap::new(bindings), cx);
            keys(ws, w, cx, "d")
        })??;
        let position = row_position(handle, app, "Ctrl+C", false).await?;
        native_test::press(handle, app, position)?;
        let job = handle.update(app, |ws, w, cx| {
            let job = background_job(ws);
            ws.sync(w, cx);
            job
        })?;
        ensure!(position == row_position(handle, app, "F7", false).await?);
        native_test::release(handle, app, position)?;
        handle.update(app, |ws, w, cx| -> Result<()> {
            ensure!(ws.projects.active().editor.vim().doc.text == "abcd");
            keys(ws, w, cx, "f7")?;
            let editor = &ws.projects.active().editor;
            ensure!(
                editor.vim().doc.text == "bcd"
                    && editor.register().text == "a"
                    && !editor.buffer().pinned()
                    && !job.is_cancelled()
            );
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_shortcut_press_cannot_select_the_same_slot_on_the_next_page() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            let mut bindings = vec![
                Binding::new(Layer::User, "PageDown", "sequence.page_down")?.modal("sequence"),
            ];
            for n in 0..100 {
                let mut binding = Binding::new(
                    Layer::User,
                    &format!("F8 {} {}", n / 10, n % 10),
                    "buffer.pin",
                )?
                .focus("editor");
                binding.timeout = Some(Duration::from_secs(4));
                bindings.push(binding);
            }
            ws.replace_keymap(Keymap::new(bindings), cx);
            keys(ws, w, cx, "f8")
        })??;
        let position = row_position(handle, app, "0 0", false).await?;
        native_test::press(handle, app, position)?;
        let next = handle.update(app, |ws, w, cx| -> Result<_> {
            keys(ws, w, cx, "pagedown")?;
            let row = ws.popup_panel.read(cx).row_labels(1);
            ensure!(!row.is_empty() && row[0] != "0 0", "{row:?}");
            Ok(row[0].clone())
        })??;
        ensure!(position == row_position(handle, app, &next, false).await?);
        native_test::release(handle, app, position)?;
        ensure!(!handle.update(app, |ws, _, _| {
            ws.projects.active().editor.buffer().pinned()
        })?);
        click_row(handle, app, &next, false).await?;
        ensure!(handle.update(app, |ws, _, _| {
            ws.projects.active().editor.buffer().pinned()
        })?);
        Ok(())
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_spelling_press_does_not_correct_another_occurrence() -> Result<()> {
    check_spelling_target(false)
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_history_spelling_press_stays_with_the_original_word_in_the_draft() -> Result<()> {
    check_spelling_target(true)
}

fn check_spelling_target(history: bool) -> Result<()> {
    fn editor(ws: &Workspace, history: bool) -> &nanobug::vim::Vim {
        if history {
            ws.command_window.as_ref().unwrap().editor.vim()
        } else {
            ws.projects.active().editor.vim()
        }
    }
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            keys(ws, w, cx, if history { "q shift-; i" } else { "c c" })?;
            ws.replace_text_in_range(None, "teh teh", w, cx);
            keys(ws, w, cx, "escape 0 z =")
        })??;
        let position = row_position(handle, app, "1", false).await?;
        native_test::press(handle, app, position)?;
        let (original, corrected) = handle.update(app, |ws, w, cx| -> Result<_> {
            keys(ws, w, cx, "escape w z =")?;
            let vim = editor(ws, history);
            ensure!(vim.doc.text.ends_with("teh teh") && vim.doc.cursor + 3 == vim.doc.text.len());
            ensure!(history || vim.doc.text == "teh teh");
            let suggestion = &vim.spelling_suggestions().unwrap()[0];
            let corrected = format!("{}{suggestion}", &vim.doc.text[..vim.doc.cursor]);
            Ok((vim.doc.text.to_string(), corrected))
        })??;
        ensure!(position == row_position(handle, app, "1", false).await?);
        native_test::release(handle, app, position)?;
        handle.update(app, |ws, _, _| -> Result<()> {
            let vim = editor(ws, history);
            ensure!(
                vim.doc.text == original && ws.sequence_hint_area().is_some(),
                "old release applied to the second word: {:?}",
                vim.doc.text
            );
            Ok(())
        })??;
        click_row(handle, app, "1", false).await?;
        handle.update(app, |ws, w, cx| -> Result<()> {
            ensure!(editor(ws, history).doc.text == corrected);
            keys(ws, w, cx, "u")?;
            ensure!(editor(ws, history).doc.text == original);
            if history {
                ensure!(ws.projects.active().editor.vim().doc.text == "abcd");
            }
            Ok(())
        })?
    })
}
