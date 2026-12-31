mod aborted;
mod context;
mod counts;
mod deadline;
mod pointer;

use super::super::super::background_job;
use super::*;

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_background_escape_cancels_a_prefix_without_reachable_rows() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            let mut bindings = defaults();
            bindings.push(Binding::new(Layer::User, "F8 Ctrl+c", "buffer.pin")?);
            ws.replace_keymap(Keymap::new(bindings), cx);
            let job = background_job(ws);
            keys(ws, w, cx, "f8 escape l")?;
            let editor = &ws.projects.active().editor;
            ensure!(!job.is_cancelled() && !editor.buffer().pinned());
            ensure!(
                editor.vim().doc.cursor == 1,
                "Escape left F8 pending and the next motion was lost"
            );
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_macro_keeps_the_edit_after_cancelling_a_hidden_shortcut() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            let mut bindings = defaults();
            bindings.push(Binding::new(Layer::User, "F8 Ctrl+c", "buffer.pin")?);
            ws.replace_keymap(Keymap::new(bindings.clone()), cx);
            let job = background_job(ws);
            keys(ws, w, cx, "q b l f8 escape x q")?;
            ensure!(ws.projects.active().editor.vim().doc.text == "acd");
            ensure!(!job.is_cancelled());
            ws.running_shells.clear();
            // The cancelled prefix must not combine with the next edit on replay.
            bindings.push(Binding::new(Layer::User, "F8 x", "buffer.pin")?);
            ws.replace_keymap(Keymap::new(bindings), cx);
            keys(ws, w, cx, "u 0 shift-2 b")?;
            let editor = &ws.projects.active().editor;
            ensure!(
                !editor.buffer().pinned() && editor.vim().doc.text == "acd",
                "replay joined the cancelled F8 to x, text is {:?}",
                editor.vim().doc.text
            );
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_background_hint_never_offers_a_command_on_a_reserved_stop_key() -> Result<()> {
    run_key_test(async move |handle, app| {
        let job = handle.update(app, |ws, w, cx| -> Result<_> {
            let mut bindings = defaults();
            for keys in ["F8 Ctrl+c", "F8 Ctrl+Break", "F8 Alt+s", "F8 F11 Alt+s"] {
                bindings.push(Binding::new(Layer::User, keys, "buffer.pin")?);
            }
            bindings.extend([
                Binding::new(Layer::User, "F8 F9", "execution.cancel")?,
                Binding::new(Layer::User, "F8 F10", "vim.motion.right")?,
            ]);
            ws.replace_keymap(Keymap::new(bindings), cx);
            for stop in ["ctrl-c", "ctrl-break", "alt-s"] {
                let job = background_job(ws);
                keys(ws, w, cx, "f8")?;
                key(ws, stop, false, w, cx)?;
                ensure!(job.is_cancelled() && !ws.projects.active().editor.buffer().pinned());
                ws.running_shells.clear();
            }
            let job = background_job(ws);
            keys(ws, w, cx, "f8")?;
            Ok(job)
        })??;
        let hints = async |app: &mut gpui::AsyncApp| -> Result<_> {
            native_test::wait_for_hint(handle, app).await?;
            handle.update(app, |ws, _, cx| {
                let area = ws.sequence_hint_area().unwrap();
                let panel = ws.popup_panel.read(cx);
                (1..area.h.saturating_sub(3))
                    .filter_map(|y| {
                        let row = panel.row_labels(y);
                        let position = ws
                            .metrics
                            .at(area.x as f32 + 3.5, (area.y + y) as f32 + 0.5);
                        Some((row.first()?.clone(), position))
                    })
                    .collect::<std::collections::BTreeMap<_, _>>()
            })
        };
        let rows = hints(app).await?;
        if let Some(position) = rows.get("Ctrl+C") {
            native_test::click(handle, app, *position)?;
            ensure!(
                !handle.update(app, |ws, _, _| ws
                    .projects
                    .active()
                    .editor
                    .buffer()
                    .pinned())?,
                "clicking Ctrl+C pinned a tab while the physical key stopped the job"
            );
        }
        for key in ["Ctrl+C", "Ctrl+Break", "Alt+S", "F11 Alt+S"] {
            ensure!(!rows.contains_key(key), "unreachable {key} in {rows:?}");
        }
        ensure!(
            rows.contains_key("F9") && rows.contains_key("F10"),
            "{rows:?}"
        );
        native_test::click(handle, app, rows["F10"])?;
        handle.update(app, |ws, w, cx| -> Result<()> {
            ensure!(ws.projects.active().editor.vim().doc.cursor == 1 && !job.is_cancelled());
            ws.running_shells.clear();
            keys(ws, w, cx, "f8")
        })??;
        let rows = hints(app).await?;
        for key in ["Ctrl+C", "Ctrl+Break", "Alt+S", "F11 Alt+S"] {
            ensure!(rows.contains_key(key), "missing idle {key} in {rows:?}");
        }
        native_test::click(handle, app, rows["Ctrl+C"])?;
        ensure!(handle.update(app, |ws, _, _| {
            ws.projects.active().editor.buffer().pinned()
        })?);
        Ok(())
    })
}

fn operator_bindings() -> Result<Vec<Binding>> {
    let mut word = Binding::new(Layer::User, "F7", "vim.motion.word_forward")?
        .focus("editor")
        .when(r#"vim.position == "operator""#)?;
    word.primary = true;
    let mut reserved = Binding::new(Layer::Session, "Ctrl+c", "vim.motion.word_forward")?
        .focus("editor")
        .when(r#"vim.position == "operator""#)?;
    reserved.primary = true;
    let mut stop = Binding::new(Layer::User, "d F9", "execution.cancel")?.focus("editor");
    stop.timeout = Some(Duration::from_secs(4));
    let mut pin = Binding::new(Layer::User, "d F10", "buffer.pin")?.focus("editor");
    pin.timeout = stop.timeout;
    Ok(vec![
        word,
        reserved,
        stop,
        pin,
        Binding::new(Layer::User, "F6", "vim.join")?.focus("editor"),
    ])
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_background_operator_hint_uses_the_available_alias_for_clicks() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, _, cx| -> Result<()> {
            let mut bindings = defaults();
            bindings.extend(operator_bindings()?);
            ws.replace_keymap(Keymap::new(bindings), cx);
            Ok(())
        })??;
        for (busy, expected) in [(false, "Ctrl+C"), (true, "F7"), (false, "Ctrl+C")] {
            let job = handle.update(app, |ws, w, cx| -> Result<_> {
                let job = busy.then(|| background_job(ws));
                keys(ws, w, cx, "d")?;
                Ok(job)
            })??;
            native_test::wait_for_hint(handle, app).await?;
            let position = handle.update(app, |ws, w, cx| -> Result<_> {
                let title = ws
                    .command_title("vim.motion.word_forward")
                    .unwrap()
                    .to_owned();
                for _ in 0..6 {
                    let area = ws.sequence_hint_area().unwrap();
                    for y in 1..area.h.saturating_sub(3) {
                        let row = ws.popup_panel.read(cx).row_labels(y);
                        if row.last() == Some(&title) {
                            ensure!(row[0] == expected, "expected {expected}, got {row:?}");
                            return Ok(ws
                                .metrics
                                .at(area.x as f32 + 3.5, (area.y + y) as f32 + 0.5));
                        }
                    }
                    keys(ws, w, cx, "pagedown")?;
                }
                anyhow::bail!("missing reachable word motion {expected}")
            })??;
            native_test::click(handle, app, position)?;
            handle.update(app, |ws, w, cx| -> Result<()> {
                ensure!(ws.projects.active().editor.vim().doc.text.is_empty());
                ensure!(job.is_none_or(|job| !job.is_cancelled()));
                ws.running_shells.clear();
                keys(ws, w, cx, "u 0")?;
                ensure!(ws.projects.active().editor.vim().doc.text == "abcd");
                Ok(())
            })??;
        }
        Ok(())
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_background_hint_hides_leader_groups_with_no_reachable_descendants() -> Result<()> {
    run_key_test(async move |handle, app| {
        let job = handle.update(app, |ws, w, cx| -> Result<_> {
            let mut bindings = defaults();
            bindings.extend([
                Binding::unbind(Layer::User, "<Leader> p a")?,
                Binding::unbind(Layer::User, "<Leader> p r")?,
                Binding::new(Layer::User, "<Leader> p Ctrl+c", "buffer.pin")?,
                Binding::new(Layer::User, "<Leader> b F7", "execution.cancel")?,
            ]);
            ws.replace_keymap(Keymap::new(bindings), cx);
            let job = background_job(ws);
            keys(ws, w, cx, "space")?;
            Ok(job)
        })??;
        for busy in [true, false] {
            native_test::wait_for_hint(handle, app).await?;
            handle.update(app, |ws, w, cx| -> Result<()> {
                let area = ws.sequence_hint_area().unwrap();
                let panel = ws.popup_panel.read(cx);
                let labels = (1..area.h.saturating_sub(3))
                    .filter_map(|y| panel.row_labels(y).into_iter().next())
                    .collect::<Vec<_>>();
                ensure!(
                    labels.iter().any(|label| label == "p") != busy,
                    "{labels:?}"
                );
                ensure!(labels.iter().any(|label| label == "b"), "{labels:?}");
                if busy {
                    keys(ws, w, cx, "b f7")?;
                    ensure!(job.is_cancelled() && !ws.projects.active().editor.buffer().pinned());
                    ws.running_shells.clear();
                    keys(ws, w, cx, "space")?;
                } else {
                    keys(ws, w, cx, "p ctrl-c")?;
                    ensure!(ws.projects.active().editor.buffer().pinned());
                }
                Ok(())
            })??;
        }
        Ok(())
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_waiting_macro_shows_and_accepts_the_same_live_operator_alias() -> Result<()> {
    run_key_test(async move |handle, app| {
        let (job, pending) = handle.update(app, |ws, w, cx| -> Result<_> {
            let waiting = waiting_macro(ws, w, cx, operator_bindings()?)?;
            keys(ws, w, cx, "d")?;
            ensure!(ws.sequence_hint_area().is_none());
            Ok(waiting)
        })??;
        let rows = native_test::response_hint_rows(handle, app).await?;
        let position = handle.update(app, |ws, _, _| -> Result<_> {
            let title = ws.command_title("vim.motion.word_forward").unwrap();
            ensure!(
                !rows.concat().contains("Ctrl+C"),
                "reserved alias in {rows:?}"
            );
            let row = rows
                .iter()
                .position(|r| r.contains("F7") && r.contains(title));
            ensure!(row.is_some(), "missing operator alias {title}: {rows:?}");
            ensure!(rows.concat().contains("F9") && rows.concat().contains("F10"));
            ensure!(
                !rows.concat().contains("F6"),
                "normal-only action in {rows:?}"
            );
            let area = ws.sequence_hint_area().unwrap();
            Ok(ws
                .metrics
                .at(area.x as f32 + 3.5, (area.y + row.unwrap()) as f32 + 0.5))
        })??;
        native_test::click(handle, app, position)?;
        handle.update(app, |ws, w, cx| -> Result<()> {
            ensure!(job.status() == Status::Running && !pending.is_cancelled());
            ensure!(ws.projects.active().editor.vim().doc.text == "abcd");
            keys(ws, w, cx, "f7")?;
            ensure!(job.status() == Status::Cancelled && pending.is_cancelled());
            pending.finish(Ok(()));
            let editor = &ws.projects.active().editor;
            ensure!(editor.vim().doc.text.is_empty() && editor.register().text == "abcd");
            ensure!(ws.sequence_hint_area().is_none() && !editor.buffer().pinned());
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_waiting_macro_yields_to_a_physical_operator_motion() -> Result<()> {
    check_motion("w", "two three", "one ")
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_waiting_macro_yields_to_a_counted_motion_after_the_shared_operator() -> Result<()> {
    check_motion("2 w", "three", "one two ")
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_waiting_macro_yields_to_an_inner_text_object() -> Result<()> {
    check_motion("i w", " two three", "one")
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_waiting_macro_rejects_invalid_or_masked_motion_without_leaking_the_suffix() -> Result<()>
{
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            let mut bindings = operator_bindings()?;
            bindings.push(Binding::unbind(Layer::User, "d w")?.focus("editor"));
            let other = background_job(ws);
            let (job, pending) = play_until_pending(ws, w, cx, "q a l x q u 0 q b l h", bindings)?;
            for sequence in ["d x", "d y", "d f6", "d w", "d escape"] {
                keys(ws, w, cx, sequence)?;
                ensure!(
                    job.status() == Status::Running && !pending.is_cancelled(),
                    "{sequence}"
                );
                let vim = ws.projects.active().editor.vim();
                ensure!(vim.doc.text == "abcd" && vim.doc.cursor == 0 && !vim.awaiting_key());
                ensure!(!other.is_cancelled() && ws.sequence_hint_area().is_none());
            }
            keys(ws, w, cx, "d f9")?;
            ensure!(job.status() == Status::Cancelled && pending.is_cancelled());
            pending.finish(Ok(()));
            ensure!(!other.is_cancelled() && ws.projects.active().editor.vim().doc.text == "abcd");
            keys(ws, w, cx, "q")?;
            check_recorded_keys(ws, &["l", "h"])?;
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_waiting_macro_keeps_the_manual_override_of_an_operator_alias() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            let mut bindings = operator_bindings()?;
            bindings.push(Binding::new(Layer::User, "d F7", "buffer.pin")?.focus("editor"));
            let (job, pending) = play_until_pending(ws, w, cx, "q a l x q u 0 q b", bindings)?;
            keys(ws, w, cx, "d f7")?;
            ensure!(job.status() == Status::Cancelled && pending.is_cancelled());
            pending.finish(Ok(()));
            let editor = &ws.projects.active().editor;
            ensure!(editor.buffer().pinned() && editor.vim().doc.text == "abcd");
            ensure!(!editor.vim().awaiting_key());
            keys(ws, w, cx, "q")?;
            check_recorded_keys(ws, &["d", "F7"])?;
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_waiting_macro_records_a_successful_operator_and_alias_only_once() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            let (job, pending) =
                play_until_pending(ws, w, cx, "q a l x q u 0 q b", operator_bindings()?)?;
            keys(ws, w, cx, "d x d f7 q")?;
            ensure!(job.status() == Status::Cancelled && pending.is_cancelled());
            pending.finish(Ok(()));
            ensure!(ws.projects.active().editor.vim().doc.text.is_empty());
            keys(ws, w, cx, "u 0")?;
            let mut bindings = defaults();
            bindings.push(
                Binding::new(Layer::User, "F7", "vim.motion.right")?
                    .focus("editor")
                    .when(r#"vim.position == "operator""#)?,
            );
            ws.replace_keymap(Keymap::new(bindings), cx);
            keys(ws, w, cx, "shift-2 b")?;
            let editor = &ws.projects.active().editor;
            ensure!(editor.vim().doc.text == "bcd" && editor.register().text == "a");
            Ok(())
        })?
    })
}

fn check_motion(
    suffix: &'static str,
    remaining: &'static str,
    deleted: &'static str,
) -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            keys(ws, w, cx, "c c")?;
            ws.replace_text_in_range(None, "one two three", w, cx);
            keys(ws, w, cx, "escape 0")?;
            let (job, pending) =
                play_until_pending(ws, w, cx, "q a l x q u 0 q b", operator_bindings()?)?;
            keys(ws, w, cx, "d")?;
            ensure!(job.status() == Status::Running && !pending.is_cancelled());
            ensure!(ws.projects.active().editor.vim().doc.text == "one two three");
            keys(ws, w, cx, suffix)?;
            let editor = &ws.projects.active().editor;
            ensure!(
                editor.vim().doc.text == remaining,
                "d {suffix} left {:?}",
                editor.vim().doc.text
            );
            ensure!(editor.register().text == deleted);
            ensure!(job.status() == Status::Cancelled && pending.is_cancelled());
            pending.finish(Ok(()));
            keys(ws, w, cx, "q")?;
            let expected: Vec<_> = std::iter::once("d")
                .chain(suffix.split_whitespace())
                .collect();
            check_recorded_keys(ws, &expected)?;
            keys(ws, w, cx, "u 0")?;
            ensure!(ws.projects.active().editor.vim().doc.text == "one two three");
            keys(ws, w, cx, "shift-2 b")?;
            let editor = &ws.projects.active().editor;
            ensure!(editor.vim().doc.text == remaining && editor.register().text == deleted);
            keys(ws, w, cx, "u")?;
            ensure!(ws.projects.active().editor.vim().doc.text == "one two three");
            Ok(())
        })?
    })
}
