//! Compare live edits and replay across rejected and cancelled prefixes.
use super::*;

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_waiting_macro_does_not_join_a_rejected_counted_operator_to_the_next_motion() -> Result<()>
{
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            keys(ws, w, cx, "c c")?;
            ws.replace_text_in_range(None, "one two three", w, cx);
            keys(ws, w, cx, "escape 0")?;
            let (job, pending) =
                play_until_pending(ws, w, cx, "q a l x q u 0 q b", operator_bindings()?)?;
            let editor = &ws.projects.active().editor;
            let previous = editor.register().text.clone();
            let history = editor.vim().doc.history_position();
            keys(ws, w, cx, "d 2")?;
            ensure!(job.status() == Status::Cancelled && pending.is_cancelled());
            pending.finish(Ok(()));
            keys(ws, w, cx, "x w q")?;
            let check = |ws: &Workspace, stage: &str| -> Result<()> {
                let editor = &ws.projects.active().editor;
                let vim = editor.vim();
                ensure!(
                    vim.doc.text == "one two three"
                        && vim.doc.cursor == 4
                        && !vim.awaiting_key()
                        && editor.register().text == previous
                        && vim.doc.history_position() == history,
                    "{stage}: text {:?}, cursor {}, register {:?}, history {:?} (was {history:?})",
                    vim.doc.text,
                    vim.doc.cursor,
                    editor.register().text,
                    vim.doc.history_position()
                );
                Ok(())
            };
            check(ws, "recording")?;
            check_recorded_keys(ws, &["d", "2", "<cancel>", "w"])?;
            keys(ws, w, cx, "0 shift-2 b")?;
            check(ws, "playback")
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_macro_rejects_a_bound_non_motion_without_losing_the_next_edit() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            let mut bindings = defaults();
            bindings.extend(operator_bindings()?);
            bindings.extend([
                Binding::new(Layer::User, "F11 F12", "vim.delete_char")?,
                Binding::new(Layer::User, "F5", "vim.join")?,
                Binding::new(Layer::User, "F5 F7", "vim.motion.word_forward")?,
            ]);
            ws.replace_keymap(Keymap::new(bindings), cx);
            for suffix in ["f6", "f11 f12", "f5"] {
                keys(ws, w, cx, "q b l d 2")?;
                keys(ws, w, cx, suffix)?;
                ws.expire_registered_prefix(Instant::now() + Duration::from_secs(30), w, cx);
                ensure!(
                    !ws.projects.active().editor.vim().awaiting_key(),
                    "{suffix}"
                );
                keys(ws, w, cx, "x q")?;
                ensure!(
                    ws.projects.active().editor.vim().doc.text == "acd",
                    "{suffix}"
                );
                let frame = check_recorded_keys(ws, &["l", "d", "2", "<cancel>", "x"]);
                keys(ws, w, cx, "u 0 shift-2 b")?;
                let editor = &ws.projects.active().editor;
                ensure!(
                    editor.vim().doc.text == "acd" && editor.register().text == "b",
                    "replaying {suffix}: {:?} and {frame:?}",
                    editor.vim().doc.text
                );
                frame?;
                keys(ws, w, cx, "u 0")?;
                ensure!(ws.projects.active().editor.vim().doc.text == "abcd");
            }
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_macro_honors_the_grammar_left_by_sequence_cancel() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            let mut bindings = defaults();
            bindings.extend([
                Binding::new(Layer::User, "F8 F9", "execution.cancel")?,
                Binding::new(Layer::User, "F11 F12", "vim.motion.word_forward")?,
                Binding::new(Layer::User, "d F5", "buffer.pin")?,
                Binding::unbind(Layer::User, "d F7")?,
                Binding::unbind(Layer::User, "F10")?,
            ]);
            ws.replace_keymap(Keymap::new(bindings), cx);
            let other = background_job(ws);
            let reset = &["l", "d", "2", "<cancel>", "x"][..];
            for (sequence, expected, frame) in [
                ("2 f8 escape", "ad", &["l", "2", "x"][..]),
                ("d 2 f8 escape", "acd", reset),
                ("2 f11 escape", "ad", &["l", "2", "x"][..]),
                ("d 2 f11 escape", "acd", reset),
                ("f11 x", "acd", &["l", "x"][..]),
                ("d 2 f11 x", "acd", reset),
                ("d f7", "acd", &["l", "x"][..]),
                ("2 f10", "acd", &["l", "2", "<cancel>", "x"][..]),
                ("d 2 f10", "acd", reset),
            ] {
                keys(ws, w, cx, "q b l")?;
                keys(ws, w, cx, sequence)?;
                keys(ws, w, cx, "x q")?;
                let editor = &ws.projects.active().editor;
                ensure!(
                    editor.vim().doc.text == expected,
                    "live {sequence} left {:?}",
                    editor.vim().doc.text
                );
                let recorded = check_recorded_keys(ws, frame);
                keys(ws, w, cx, "u 0 shift-2 b")?;
                let editor = &ws.projects.active().editor;
                ensure!(
                    editor.vim().doc.text == expected,
                    "replaying {sequence} left {:?}, {recorded:?}",
                    editor.vim().doc.text
                );
                recorded?;
                ensure!(!other.is_cancelled());
                keys(ws, w, cx, "u 0")?;
                ensure!(ws.projects.active().editor.vim().doc.text == "abcd");
            }
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_macro_cancelling_a_palette_preserves_the_next_edit_without_the_old_count() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            for sequence in ["2", "shift-' c 2"] {
                keys(ws, w, cx, "q b l")?;
                keys(ws, w, cx, sequence)?;
                keys(ws, w, cx, "ctrl-shift-p")?;
                ensure!(ws.palette.is_some());
                keys(ws, w, cx, "escape x q")?;
                ensure!(
                    ws.palette.is_none() && ws.projects.active().editor.vim().doc.text == "acd"
                );
                keys(ws, w, cx, "u 0 shift-2 b")?;
                let editor = &ws.projects.active().editor;
                ensure!(
                    editor.vim().doc.text == "acd" && editor.register().text == "b",
                    "replaying {sequence} left {:?}",
                    editor.vim().doc.text
                );
                keys(ws, w, cx, "u 0")?;
                ensure!(ws.projects.active().editor.vim().doc.text == "abcd");
            }
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_macro_keeps_the_new_key_after_a_keymap_change_clears_grammar() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            let map = |id| -> Result<Keymap> {
                let mut bindings = defaults();
                bindings.push(Binding::new(Layer::User, "F3", id)?.focus("editor"));
                Ok(Keymap::new(bindings))
            };
            for prefix in ["2", "shift-' c 2", "d 2"] {
                keys(ws, w, cx, "q b l")?;
                keys(ws, w, cx, prefix)?;
                ensure!(ws.projects.active().editor.vim().awaiting_key());
                ws.replace_keymap(map("vim.motion.right")?, cx);
                ensure!(!ws.projects.active().editor.vim().awaiting_key());
                keys(ws, w, cx, "f3 x q")?;
                ensure!(ws.projects.active().editor.vim().doc.text == "abd");
                keys(ws, w, cx, "u 0 shift-2 b")?;
                let editor = &ws.projects.active().editor;
                ensure!(
                    editor.vim().doc.text == "abd" && editor.register().text == "c",
                    "{prefix} survived a keymap change: {:?}",
                    editor.vim().doc.text
                );
                ws.replace_keymap(map("vim.delete_char")?, cx);
                keys(ws, w, cx, "u 0 shift-2 b")?;
                ensure!(ws.projects.active().editor.vim().doc.text == "ad");
                keys(ws, w, cx, "u 0")?;
                ensure!(ws.projects.active().editor.vim().doc.text == "abcd");
            }
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_macro_records_only_the_accepted_part_of_an_ambiguous_motion() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            let mut bindings = defaults();
            for (chord, command) in [
                ("F4", "vim.motion.right"),
                ("F4 F5", "vim.motion.word_forward"),
                ("F6 F5", "vim.motion.right"),
            ] {
                bindings.push(
                    Binding::new(Layer::User, chord, command)?
                        .focus("editor")
                        .when(r#"vim.position == "operator""#)?,
                );
            }
            bindings.push(Binding::new(Layer::User, "d F6 F10", "buffer.pin")?);
            ws.replace_keymap(Keymap::new(bindings), cx);
            for (gesture, frame) in [
                ("d f4", &["l", "d", "F4", "<timeout>"][..]),
                ("d f6 f5", &["l", "d", "F6", "F5"][..]),
                ("d f6 x x", &["l", "d", "<cancel>", "x"][..]),
                (
                    "d 2 0 delete delete f4",
                    &["l", "d", "2", "0", "Delete", "Delete", "F4", "<timeout>"][..],
                ),
            ] {
                keys(ws, w, cx, "q b l")?;
                keys(ws, w, cx, gesture)?;
                ws.expire_registered_prefix(Instant::now() + Duration::from_secs(30), w, cx);
                keys(ws, w, cx, "q")?;
                let check = |ws: &Workspace| -> Result<()> {
                    let editor = &ws.projects.active().editor;
                    ensure!(
                        editor.vim().doc.text == "acd"
                            && editor.register().text == "b"
                            && !editor.buffer().pinned()
                            && !editor.vim().awaiting_key(),
                        "{gesture} left {:?}",
                        editor.vim().doc.text
                    );
                    Ok(())
                };
                check(ws)?;
                check_recorded_keys(ws, frame)?;
                keys(ws, w, cx, "u 0 shift-2 b")?;
                check(ws)?;
                keys(ws, w, cx, "u 0")?;
                ensure!(ws.projects.active().editor.vim().doc.text == "abcd");
            }
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_macro_cancelled_leader_group_preserves_the_preceding_action() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, _, cx| -> Result<()> {
            let mut bindings = defaults();
            bindings.retain(|b| b.keys.strokes()[0].as_str() != "<Leader>");
            let mut binding = Binding::new(Layer::User, "<Leader> b F12", "buffer.pin")?;
            binding.timeout = Some(Duration::from_secs(4));
            bindings.push(binding);
            ws.replace_keymap(Keymap::new(bindings), cx);
            Ok(())
        })??;
        for via_mouse in [true, false] {
            handle.update(app, |ws, w, cx| keys(ws, w, cx, "q b l space"))??;
            if via_mouse {
                native_test::wait_for_hint(handle, app).await?;
                let position = handle.update(app, |ws, _, cx| -> Result<_> {
                    let area = ws.sequence_hint_area().unwrap();
                    let row = ws.popup_panel.read(cx).row_labels(1);
                    ensure!(row.first().is_some_and(|name| name == "b"), "{row:?}");
                    Ok(ws.metrics.at(area.x as f32 + 3.5, area.y as f32 + 1.5))
                })??;
                native_test::click(handle, app, position)?;
            } else {
                handle.update(app, |ws, w, cx| keys(ws, w, cx, "b backspace"))??;
            }
            handle.update(app, |ws, w, cx| -> Result<()> {
                let hint = ws.registered_hint().unwrap();
                ensure!(hint.rows.len() == 1 && hint.rows[0].is_group() != via_mouse);
                keys(ws, w, cx, "escape x q")?;
                ensure!(ws.projects.active().editor.vim().doc.text == "acd");
                let recorded = check_recorded_keys(ws, &["l", "x"]);
                keys(ws, w, cx, "u 0 shift-2 b")?;
                let editor = &ws.projects.active().editor;
                ensure!(
                    editor.vim().doc.text == "acd",
                    "mouse={via_mouse}, left {:?}, {recorded:?}",
                    editor.vim().doc.text
                );
                recorded?;
                keys(ws, w, cx, "u 0")
            })??;
        }
        Ok(())
    })
}
