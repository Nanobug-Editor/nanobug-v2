use super::super::macros::keys;
use super::*;
use crate::grid::workspace::keymap::defaults;

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_escape_cancels_the_operator_when_all_motion_keys_are_reserved() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            let normal = r#"vim.position == "command""#;
            let bindings = [
                Binding::new(Layer::User, "d", "vim.operator.delete")?.when(normal)?,
                Binding::new(Layer::User, "l", "vim.motion.right")?.when(normal)?,
                Binding::new(Layer::User, "F8 Ctrl+c", "vim.motion.right")?
                    .when(r#"vim.position == "operator""#)?,
                Binding::new(Layer::User, "Escape", "sequence.cancel")?.modal("sequence"),
            ];
            ws.replace_keymap(Keymap::new(bindings), cx);
            let job = background_job(ws);
            keys(ws, w, cx, "d f8")?;
            ensure!(ws.projects.active().editor.vim().awaiting_key());
            keys(ws, w, cx, "escape")?;
            ensure!(
                !ws.projects.active().editor.vim().awaiting_key(),
                "the hidden motion was cancelled but the delete operator remained active"
            );
            keys(ws, w, cx, "l")?;
            let vim = ws.projects.active().editor.vim();
            ensure!(!job.is_cancelled() && vim.doc.text == "abcd" && vim.doc.cursor == 1);
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_hidden_prefix_honors_rebound_cancel_without_enabling_other_controls() -> Result<()> {
    use std::time::Duration;
    run_key_test(async move |handle, app| {
        let available = |ws: &Workspace, id: &str| {
            ws.command_registry()
                .review(id, &json!({}), &Call::user(Source::Keyboard), ws)
                .is_ok()
        };
        let job = handle.update(app, |ws, w, cx| -> Result<_> {
            let mut bindings = defaults();
            let mut pin = Binding::new(Layer::User, "F8 Ctrl+c", "buffer.pin")?;
            pin.timeout = Some(Duration::from_secs(5));
            bindings.extend([
                pin,
                Binding::new(Layer::User, "F8 Ctrl+c", "buffer.unpin")?,
                Binding::unbind(Layer::User, "Escape")?.modal("sequence"),
                Binding::new(Layer::User, "F9 F9", "sequence.cancel")?.modal("sequence"),
            ]);
            ws.replace_keymap(Keymap::new(bindings), cx);
            let job = background_job(ws);
            ensure!(!available(ws, "sequence.cancel"));
            keys(ws, w, cx, "f8")?;
            Ok(job)
        })??;
        app.background_executor()
            .timer(Duration::from_millis(220))
            .await;
        handle.update(app, |ws, w, cx| -> Result<()> {
            ensure!(ws.sequence_hint_area().is_none());
            ensure!(available(ws, "sequence.cancel"));
            for id in ["sequence.back", "sequence.page_up", "sequence.page_down"] {
                ensure!(!available(ws, id), "{id} became available without rows");
            }
            keys(ws, w, cx, "escape f9")?;
            ensure!(
                available(ws, "sequence.cancel"),
                "masked Escape dismissed F8"
            );
            keys(ws, w, cx, "f9 l")?;
            ensure!(!available(ws, "sequence.cancel"));
            ensure!(ws.projects.active().editor.vim().doc.cursor == 1);
            ws.execute_command(
                "keymap.diagnose",
                json!({}),
                Call::user(Source::Menu),
                w,
                cx,
            )
            .into_ready()
            .unwrap()?;
            keys(ws, w, cx, "f8 ctrl-c")?;
            let report = visible_palette(ws, cx);
            for text in [
                "F8 Ctrl+C",
                "buffer.pin",
                "buffer.unpin",
                nanobug::i18n::text("diagnosis.conflict"),
            ] {
                ensure!(report.contains(text), "missing {text} in {report}");
            }
            ensure!(!job.is_cancelled() && !ws.projects.active().editor.buffer().pinned());
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_sequence_footer_offers_the_live_cancel_and_paging_keys() -> Result<()> {
    use std::time::Duration;
    run_key_test(async move |handle, app| {
        let job = handle.update(app, |ws, w, cx| -> Result<_> {
            let mut bindings = defaults();
            for n in 0..40 {
                let mut pin = Binding::new(
                    Layer::User,
                    &format!("F8 {} {}", n / 10, n % 10),
                    "buffer.pin",
                )?;
                pin.timeout = Some(Duration::from_secs(5));
                bindings.push(pin);
            }
            for (id, old, reserved, fallback) in [
                ("sequence.cancel", "Escape", "Ctrl+c", "F7"),
                ("sequence.page_down", "PageDown", "Alt+s", "F9"),
            ] {
                let mut first = Binding::new(Layer::User, reserved, id)?.modal("sequence");
                first.primary = true;
                bindings.extend([
                    Binding::unbind(Layer::User, old)?.modal("sequence"),
                    first,
                    Binding::new(Layer::User, fallback, id)?.modal("sequence"),
                ]);
            }
            ws.replace_keymap(Keymap::new(bindings), cx);
            let job = background_job(ws);
            keys(ws, w, cx, "f8")?;
            Ok(job)
        })??;
        native_test::wait_for_hint(handle, app).await?;
        handle.update(app, |ws, w, cx| -> Result<()> {
            let area = ws.sequence_hint_area().unwrap();
            let panel = ws.popup_panel.read(cx);
            let cancel = panel.row_labels(area.h - 2).concat();
            let page = panel.row_labels(area.h - 3).concat();
            ensure!(
                cancel.contains("F7") && !cancel.contains("Ctrl+C"),
                "{cancel}"
            );
            ensure!(page.contains("F9 1/") && !page.contains("Alt+S"), "{page}");
            keys(ws, w, cx, "escape f9")?;
            let page = ws.popup_panel.read(cx).row_labels(area.h - 3).concat();
            ensure!(page.contains("F9 2/"), "{page}");
            keys(ws, w, cx, "f7 l")?;
            ensure!(ws.sequence_hint_area().is_none() && !job.is_cancelled());
            ensure!(ws.projects.active().editor.vim().doc.cursor == 1);
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_palette_keeps_an_executable_preset_when_its_shortcut_is_reserved() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            let mut bindings = defaults();
            bindings.push(
                Binding::new(Layer::User, "F8 Ctrl+Break", "edit.replace_selection")?
                    .args(json!({"text":"Z"})),
            );
            ws.replace_keymap(Keymap::new(bindings), cx);
            for busy in [false, true] {
                let job = busy.then(|| background_job(ws));
                keys(ws, w, cx, "ctrl-shift-p")?;
                ws.replace_text_in_range(None, "edit.replace_selection", w, cx);
                for _ in 0..2 {
                    let row = ws.palette.as_ref().unwrap().selected().unwrap();
                    if row.args["text"] == "Z" {
                        ensure!(row.id == "edit.replace_selection" && row.disabled.is_none());
                        ensure!(row.keys.is_empty() == busy, "{:?}", row.keys);
                        keys(ws, w, cx, "enter")?;
                        break;
                    }
                    keys(ws, w, cx, "down")?;
                }
                ensure!(
                    ws.palette_area().is_none()
                        && ws.projects.active().editor.vim().doc.text == "Zabcd",
                    "the preset disappeared, busy={busy}"
                );
                ensure!(job.is_none_or(|job| !job.is_cancelled()));
                keys(ws, w, cx, "u 0")?;
            }
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_palette_and_tab_menu_only_show_reachable_pin_shortcuts() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            let mut bindings = defaults();
            let mut pin = Binding::new(Layer::User, "F8 Ctrl+c", "buffer.pin")?;
            pin.primary = true;
            bindings.push(pin);
            for fallback in [false, true] {
                if fallback {
                    bindings.push(Binding::new(Layer::User, "F7", "buffer.pin")?);
                }
                ws.replace_keymap(Keymap::new(bindings.clone()), cx);
                for busy in [false, true, false] {
                    let job = busy.then(|| background_job(ws));
                    let expected = if busy {
                        fallback.then_some("F7")
                    } else {
                        Some("F8 Ctrl+C")
                    };
                    ensure!(ws.open_active_tab_menu(w, cx));
                    for _ in 0..24 {
                        let row = ws.vim_menu.as_ref().unwrap().menu.selected().unwrap();
                        if row.id == "tab_menu.pin" {
                            ensure!(
                                row.shortcut.as_deref() == expected,
                                "pin menu showed {:?}, expected {expected:?}",
                                row.shortcut
                            );
                            key(ws, "escape", false, w, cx)?;
                            break;
                        }
                        key(ws, "down", false, w, cx)?;
                    }
                    ensure!(ws.vim_menu.is_none(), "pin menu entry missing");
                    key(ws, "ctrl-shift-p", false, w, cx)?;
                    ws.replace_text_in_range(None, "buffer.pin", w, cx);
                    let row = ws.palette.as_ref().unwrap().selected().unwrap();
                    ensure!(row.id == "buffer.pin" && row.disabled.is_none());
                    ensure!(
                        row.keys.first().map(String::as_str) == expected,
                        "{:?}",
                        row.keys
                    );
                    ensure!(row.keys.iter().any(|k| k == "F8 Ctrl+C") != busy);
                    ensure!(row.keys.iter().any(|k| k == "F7") == fallback);
                    key(ws, "escape", false, w, cx)?;
                    ensure!(job.is_none_or(|job| !job.is_cancelled()));
                    ensure!(!ws.projects.active().editor.buffer().pinned());
                    ws.running_shells.clear();
                }
            }
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_palette_skips_reserved_vim_aliases_in_commands_and_operator_details() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            let mut bindings = defaults();
            for (layer, name) in [(Layer::User, "F7"), (Layer::Session, "Ctrl+c")] {
                let mut word = Binding::new(layer, name, "vim.motion.word_forward")?
                    .focus("editor")
                    .mode("normal");
                word.primary = true;
                bindings.push(word);
            }
            let mut group = Binding::new(Layer::User, "Alt+s", "vim.prefix.back")?
                .focus("editor")
                .when(r#"vim.position == "command""#)?;
            let mut tail = Binding::new(Layer::User, "F8 Ctrl+Break", "vim.bracket.first_buffer")?
                .focus("editor")
                .when(r#"vim.position == "[""#)?;
            group.primary = true;
            tail.primary = true;
            bindings.extend([group, tail]);
            ws.replace_keymap(Keymap::new(bindings), cx);
            for busy in [false, true, false] {
                let job = busy.then(|| background_job(ws));
                let expected = if busy { "F7" } else { "Ctrl+C" };
                keys(ws, w, cx, "ctrl-shift-p")?;
                ws.replace_text_in_range(None, "vim.motion.word_forward", w, cx);
                let row = ws.palette.as_ref().unwrap().selected().unwrap();
                ensure!(row.id == "vim.motion.word_forward");
                ensure!(
                    row.keys.first().map(String::as_str) == Some(expected)
                        && row.keys.iter().any(|k| k == "Ctrl+C") != busy,
                    "expected {expected} first, got {:?}",
                    row.keys
                );
                keys(ws, w, cx, "escape ctrl-shift-p")?;
                ws.replace_text_in_range(None, "vim.operator.delete", w, cx);
                keys(ws, w, cx, "tab")?;
                let detail = visible_palette(ws, cx);
                ensure!(detail.contains(&format!("d {expected}")), "{detail}");
                keys(ws, w, cx, "down tab")?;
                let aliases = visible_palette(ws, cx);
                ensure!(
                    aliases.contains("d F7") && aliases.contains("d Ctrl+C") != busy,
                    "{aliases}"
                );
                keys(ws, w, cx, "escape escape escape")?;
                keys(ws, w, cx, "ctrl-shift-p")?;
                ws.replace_text_in_range(None, "vim.bracket.first_buffer", w, cx);
                let row = ws.palette.as_ref().unwrap().selected().unwrap();
                ensure!(row.id == "vim.bracket.first_buffer");
                if busy {
                    ensure!(row.keys == ["[ B"], "{:?}", row.keys);
                } else {
                    ensure!(row.keys[0] == "Alt+S F8 Ctrl+Break", "{:?}", row.keys);
                }
                keys(ws, w, cx, "escape")?;
                ensure!(job.is_none_or(|job| !job.is_cancelled()));
                ws.running_shells.clear();
            }
            Ok(())
        })?
    })
}
