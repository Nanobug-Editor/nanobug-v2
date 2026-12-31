use super::*;

fn counted_stop() -> Result<Binding> {
    let mut stop = Binding::new(Layer::User, "d 2 F9", "execution.cancel")?.focus("editor");
    stop.timeout = Some(Duration::from_secs(4));
    Ok(stop)
}

fn operator_alias(key: &str, id: &str) -> Result<Binding> {
    let mut binding = Binding::new(Layer::User, key, id)?
        .focus("editor")
        .when(r#"vim.position == "operator""#)?;
    binding.primary = true;
    Ok(binding)
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_count_edits_release_aliases_at_zero_and_preserve_a_started_alias() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            let original = "one two three four five six seven eight nine ten";
            keys(ws, w, cx, "c c")?;
            ws.replace_text_in_range(None, original, w, cx);
            keys(ws, w, cx, "escape 0")?;
            let mut bindings = defaults();
            bindings.extend([
                counted_stop()?,
                operator_alias("3", "vim.motion.word_forward")?,
                operator_alias("0", "vim.motion.right")?,
                operator_alias("Delete", "vim.motion.right")?,
                operator_alias("F7 3", "vim.motion.word_forward")?,
                Binding::new(Layer::User, "d 2 F7 F9", "execution.cancel")?.focus("editor"),
                Binding::new(Layer::User, "d 2 Delete F9", "execution.cancel")?.focus("editor"),
            ]);
            ws.replace_keymap(Keymap::new(bindings), cx);
            for (gesture, removed) in [
                ("d 2 0 delete w", "one two "),
                ("d 2 3 delete w", "one two "),
                ("d 2 delete 3", "one "),
                ("d 2 delete delete", "o"),
                ("d 2 delete 0", "o"),
                ("d 2 f7 3", "one two "),
                (
                    "d 2 9 9 9 9 delete delete delete w",
                    "one two three four five six seven eight nine ",
                ),
            ] {
                keys(ws, w, cx, gesture)?;
                let editor = &ws.projects.active().editor;
                ensure!(
                    editor.vim().doc.text == original[removed.len()..]
                        && editor.register().text == removed,
                    "{gesture} removed {:?} leaving {:?}",
                    editor.register().text,
                    editor.vim().doc.text
                );
                keys(ws, w, cx, "u 0")?;
                ensure!(ws.projects.active().editor.vim().doc.text == original);
            }
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_waiting_macro_only_displays_usable_counted_suffixes() -> Result<()> {
    run_key_test(async move |handle, app| {
        let (job, pending) = handle.update(app, |ws, w, cx| -> Result<_> {
            keys(ws, w, cx, "c c")?;
            ws.replace_text_in_range(None, "one two three", w, cx);
            keys(ws, w, cx, "escape 0")?;
            let waiting = waiting_macro(
                ws,
                w,
                cx,
                [
                    counted_stop()?,
                    operator_alias("3", "vim.motion.word_forward")?,
                    operator_alias("!", "vim.motion.word_forward")?,
                    operator_alias("Delete", "vim.motion.right")?,
                    operator_alias("0", "vim.motion.line_start")?,
                    operator_alias("4 F7", "vim.motion.line_end")?,
                ],
            )?;
            keys(ws, w, cx, "d 2")?;
            Ok(waiting)
        })??;
        let rows = native_test::response_hint_rows(handle, app).await?;
        handle.update(app, |ws, w, cx| -> Result<()> {
            let area = ws.sequence_hint_area().unwrap();
            let labels = (1..area.h.saturating_sub(1))
                .flat_map(|y| ws.response_hint_panel.read(cx).row_labels(y))
                .collect::<Vec<_>>();
            ensure!(labels.iter().any(|label| label == "F9"), "{rows:?}");
            ensure!(
                labels.iter().any(|label| label == "!"),
                "missing usable fallback in {rows:?}"
            );
            ensure!(
                !labels
                    .iter()
                    .any(|label| matches!(label.as_str(), "3" | "0" | "Delete" | "4 F7")),
                "{rows:?}"
            );
            for held in ["2", "delete", "f9"] {
                key(ws, held, true, w, cx)?;
                ensure!(job.status() == Status::Running && !pending.is_cancelled());
            }
            keys(ws, w, cx, "0")?;
            ensure!(job.status() == Status::Cancelled && pending.is_cancelled());
            pending.finish(Ok(()));
            ensure!(ws.projects.active().editor.vim().doc.text == "one two three");
            keys(ws, w, cx, "delete w")?;
            let editor = &ws.projects.active().editor;
            ensure!(editor.vim().doc.text == "three" && editor.register().text == "one two ");
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_manual_sequence_and_mask_still_win_over_count_edits() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            let mut bindings = defaults();
            bindings.extend([
                counted_stop()?,
                operator_alias("3", "vim.motion.word_forward")?,
                Binding::new(Layer::Session, "d 2 3", "buffer.pin")?.focus("editor"),
                Binding::unbind(Layer::Session, "d 2 Delete")?.focus("editor"),
            ]);
            ws.replace_keymap(Keymap::new(bindings), cx);
            let job = background_job(ws);
            keys(ws, w, cx, "d 2 delete l")?;
            let editor = &ws.projects.active().editor;
            ensure!(
                editor.vim().doc.cursor == 1
                    && editor.vim().doc.text == "abcd"
                    && !editor.buffer().pinned()
            );
            keys(ws, w, cx, "0 d 2 3")?;
            ensure!(ws.projects.active().editor.buffer().pinned() && !job.is_cancelled());
            keys(ws, w, cx, "d 2 f9")?;
            ensure!(job.is_cancelled() && ws.projects.active().editor.vim().doc.text == "abcd");
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_counted_motion_has_the_same_effect_by_click_and_key() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            keys(ws, w, cx, "c c")?;
            ws.replace_text_in_range(None, "one two three", w, cx);
            keys(ws, w, cx, "escape 0")
        })??;
        for deferred in [true, false] {
            handle.update(app, |ws, w, cx| -> Result<()> {
                let mut bindings = defaults();
                bindings.push(operator_alias("3", "vim.motion.word_forward")?);
                if deferred {
                    bindings.push(counted_stop()?);
                }
                ws.replace_keymap(Keymap::new(bindings), cx);
                keys(ws, w, cx, "d 2 3")?;
                ensure!(ws.projects.active().editor.vim().doc.text == "one two three");
                keys(ws, w, cx, "delete w")?;
                ensure!(ws.projects.active().editor.vim().doc.text == "three");
                keys(ws, w, cx, "u 0 d 2")
            })??;
            native_test::wait_for_hint(handle, app).await?;
            let (label, position) = handle.update(app, |ws, w, cx| -> Result<_> {
                let title = ws
                    .command_title("vim.motion.word_forward")
                    .unwrap()
                    .to_owned();
                for _ in 0..6 {
                    let area = ws.sequence_hint_area().unwrap();
                    for y in 1..area.h.saturating_sub(3) {
                        let row = ws.popup_panel.read(cx).row_labels(y);
                        if row.last() == Some(&title) {
                            return Ok((
                                row[0].clone(),
                                ws.metrics
                                    .at(area.x as f32 + 3.5, (area.y + y) as f32 + 0.5),
                            ));
                        }
                    }
                    keys(ws, w, cx, "pagedown")?;
                }
                anyhow::bail!("missing the word motion")
            })??;
            native_test::click(handle, app, position)?;
            handle.update(app, |ws, w, cx| -> Result<()> {
                let editor = &ws.projects.active().editor;
                ensure!(editor.vim().doc.text == "three" && editor.register().text == "one two ",
                    "clicked {label} and got {:?}", editor.vim().doc.text);
                ensure!(label == "w", "deferred={deferred}: clicking {label} removed two words but typing it extends the count");
                keys(ws, w, cx, "u 0 d 3")?;
                ensure!(ws.projects.active().editor.vim().doc.text == "two three");
                keys(ws, w, cx, "u 0")
            })??;
        }
        Ok(())
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_delete_edits_the_count_on_takeover_just_as_in_the_foreground() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            keys(ws, w, cx, "c c")?;
            ws.replace_text_in_range(None, "one two three", w, cx);
            keys(ws, w, cx, "escape 0")?;
            let mut bindings = defaults();
            bindings.push(counted_stop()?);
            ws.replace_keymap(Keymap::new(bindings), cx);
            for route in ["idle", "background", "waiting"] {
                let background = (route == "background").then(|| background_job(ws));
                let waiting = if route == "waiting" {
                    Some(waiting_macro(ws, w, cx, [counted_stop()?])?)
                } else {
                    None
                };
                keys(ws, w, cx, "d 2")?;
                if let Some((job, pending)) = &waiting {
                    ensure!(job.status() == Status::Running && !pending.is_cancelled());
                }
                keys(ws, w, cx, "delete w")?;
                let editor = &ws.projects.active().editor;
                ensure!(
                    editor.vim().doc.text == "two three" && editor.register().text == "one ",
                    "{route}: d 2 Delete w left {:?} at {}",
                    editor.vim().doc.text,
                    editor.vim().doc.cursor
                );
                if let Some((job, pending)) = waiting {
                    ensure!(job.status() == Status::Cancelled && pending.is_cancelled());
                    pending.finish(Ok(()));
                }
                ensure!(background.is_none_or(|job| !job.is_cancelled()));
                ws.running_shells.clear();
                keys(ws, w, cx, ".")?;
                ensure!(
                    ws.projects.active().editor.vim().doc.text == "three",
                    "{route}: dot repeated the discarded count"
                );
                keys(ws, w, cx, "u u 0")?;
                ensure!(ws.projects.active().editor.vim().doc.text == "one two three");
            }
            Ok(())
        })?
    })
}
