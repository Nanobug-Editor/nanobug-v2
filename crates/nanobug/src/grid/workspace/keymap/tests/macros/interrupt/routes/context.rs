use super::*;

fn scoped_motion(
    fallback: Option<&str>,
    higher: &str,
    condition: &str,
    timeout: Option<Duration>,
) -> Result<Vec<Binding>> {
    let mut bindings = vec![
        Binding::new(Layer::Session, "F7", higher)?
            .focus("editor")
            .when(condition)?,
    ];
    if let Some(id) = fallback {
        bindings.push(
            Binding::new(Layer::User, "F7", id)?
                .focus("editor")
                .when(r#"vim.position == "operator""#)?,
        );
    }
    for binding in &mut bindings {
        binding.primary = true;
    }
    if timeout.is_some() {
        let mut stop = Binding::new(Layer::User, "d F7 F9", "execution.cancel")?.focus("editor");
        stop.timeout = timeout;
        bindings.push(stop);
    }
    Ok(bindings)
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_operator_deadline_uses_the_same_motion_as_an_immediate_suffix() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            keys(ws, w, cx, "c c")?;
            ws.replace_text_in_range(None, "one two three", w, cx);
            keys(ws, w, cx, "escape 0")?;
            for long in [false, true] {
                let mut bindings = defaults();
                bindings.extend(scoped_motion(
                    Some("vim.motion.right"),
                    "vim.motion.word_forward",
                    r#"vim.position == "operator" && host.window_keys"#,
                    long.then_some(Duration::from_secs(4)),
                )?);
                ws.replace_keymap(Keymap::new(bindings), cx);
                keys(ws, w, cx, "d f7")?;
                if long {
                    ensure!(ws.projects.active().editor.vim().doc.text == "one two three");
                    ws.expire_registered_prefix(Instant::now() + Duration::from_secs(10), w, cx);
                }
                let editor = &ws.projects.active().editor;
                ensure!(
                    editor.vim().doc.text == "ne two three" && editor.register().text == "o",
                    "long={long}, d F7 left {:?}, removed {:?}",
                    editor.vim().doc.text,
                    editor.register().text
                );
                keys(ws, w, cx, "u 0")?;
            }
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_operator_details_follow_the_motion_in_the_editor() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            keys(ws, w, cx, "c c")?;
            ws.replace_text_in_range(None, "one two three", w, cx);
            keys(ws, w, cx, "escape 0")?;
            for fact in [
                "host.window_keys",
                "host.window_controls",
                "host.window_editor",
                "host.terminal_panel",
            ] {
                let mut bindings = defaults();
                bindings.extend(scoped_motion(
                    Some("vim.motion.word_forward"),
                    "vim.motion.line_end",
                    fact,
                    Some(Duration::from_secs(4)),
                )?);
                ws.replace_keymap(Keymap::new(bindings), cx);
                keys(ws, w, cx, "d f7")?;
                ws.expire_registered_prefix(Instant::now() + Duration::from_secs(10), w, cx);
                let editor = &ws.projects.active().editor;
                ensure!(
                    editor.vim().doc.text == "two three" && editor.register().text == "one ",
                    "{fact}"
                );
                keys(ws, w, cx, "u 0 ctrl-shift-p")?;
                ws.replace_text_in_range(None, "vim.operator.delete", w, cx);
                keys(ws, w, cx, "tab down")?;
                let row = ws.palette.as_ref().unwrap().selected().unwrap();
                ensure!(
                    row.keys.first().is_some_and(|k| k == "d F7")
                        && row.id == "vim.motion.word_forward",
                    "{fact}: {:?} advertises {}",
                    row.keys,
                    row.id
                );
                keys(ws, w, cx, "escape escape")?;
            }
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_operator_click_uses_the_operator_scope_and_unavailable_motion_does_nothing() -> Result<()>
{
    run_key_test(async move |handle, app| {
        let job = handle.update(app, |ws, w, cx| -> Result<_> {
            keys(ws, w, cx, "c c")?;
            ws.replace_text_in_range(None, "one two three", w, cx);
            keys(ws, w, cx, "escape 0")?;
            let job = background_job(ws);
            // The operator never publishes host.window_keys. Its negation also stays unknown.
            for condition in ["host.window_keys", "!host.window_keys"] {
                let mut bindings = defaults();
                bindings.extend(scoped_motion(
                    None,
                    "vim.motion.line_end",
                    condition,
                    Some(Duration::from_secs(4)),
                )?);
                ws.replace_keymap(Keymap::new(bindings), cx);
                keys(ws, w, cx, "d f7")?;
                ws.expire_registered_prefix(Instant::now() + Duration::from_secs(10), w, cx);
                let vim = ws.projects.active().editor.vim();
                ensure!(
                    vim.doc.text == "one two three" && !vim.awaiting_key(),
                    "{condition}"
                );
            }
            let mut bindings = defaults();
            bindings.extend(scoped_motion(
                Some("vim.motion.right"),
                "vim.motion.line_end",
                "host.window_controls",
                Some(Duration::from_secs(4)),
            )?);
            ws.replace_keymap(Keymap::new(bindings), cx);
            keys(ws, w, cx, "d f7")?;
            Ok(job)
        })??;
        native_test::wait_for_hint(handle, app).await?;
        let position = handle.update(app, |ws, _, cx| -> Result<_> {
            let area = ws.sequence_hint_area().unwrap();
            let title = ws.command_title("vim.motion.right").unwrap();
            let panel = ws.popup_panel.read(cx);
            let row = (1..area.h).find(|&y| panel.row_labels(y).last().is_some_and(|s| s == title));
            ensure!(row.is_some(), "missing the character motion");
            Ok(ws
                .metrics
                .at(area.x as f32 + 3.5, (area.y + row.unwrap()) as f32 + 0.5))
        })??;
        native_test::click(handle, app, position)?;
        handle.update(app, |ws, _, _| -> Result<()> {
            let editor = &ws.projects.active().editor;
            ensure!(editor.vim().doc.text == "ne two three" && editor.register().text == "o");
            ensure!(!job.is_cancelled());
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_operator_takes_over_a_waiting_macro_with_the_advertised_scope() -> Result<()> {
    run_key_test(async move |handle, app| {
        let (job, pending) = handle.update(app, |ws, w, cx| -> Result<_> {
            keys(ws, w, cx, "c c")?;
            ws.replace_text_in_range(None, "one two three", w, cx);
            keys(ws, w, cx, "escape 0 shift-' b y l")?;
            let bindings = scoped_motion(
                Some("vim.motion.word_forward"),
                "vim.motion.line_end",
                "host.terminal_panel",
                Some(Duration::from_secs(1)),
            )?;
            let waiting = play_until_pending(ws, w, cx, "q a shift-' b l x q u 0", bindings)?;
            keys(ws, w, cx, "d f7")?;
            Ok(waiting)
        })??;
        let rows = native_test::response_hint_rows(handle, app).await?;
        handle.update(app, |ws, _, _| -> Result<()> {
            let title = ws.command_title("vim.motion.word_forward").unwrap();
            ensure!(rows.iter().any(|row| row.contains(title)), "{rows:?}");
            ensure!(ws.projects.active().editor.vim().doc.text == "one two three");
            Ok(())
        })??;
        let deadline = Instant::now() + Duration::from_secs(3);
        while job.status() == Status::Running {
            ensure!(
                Instant::now() < deadline,
                "the short action did not take over"
            );
            app.background_executor()
                .timer(Duration::from_millis(10))
                .await;
        }
        ensure!(job.status() == Status::Cancelled && pending.is_cancelled());
        pending.finish(Ok(()));
        handle.update(app, |ws, w, cx| -> Result<()> {
            let editor = &ws.projects.active().editor;
            ensure!(editor.vim().doc.text == "two three" && editor.register().text == "one ");
            keys(ws, w, cx, "shift-' b p")?;
            ensure!(ws.projects.active().editor.vim().doc.text == "towo three");
            Ok(())
        })?
    })
}
