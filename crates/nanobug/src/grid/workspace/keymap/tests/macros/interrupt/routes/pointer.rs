//! Replay what the user selected from the painted sequence hint.
mod boundary;
mod consumption;
mod counts;
mod identity;
mod navigation;
mod paging;
mod printable;
mod window_count;
use super::*;

use native_test::{click_hint_row as click_row, hint_row_position as row_position};

fn back_position(ws: &Workspace) -> gpui::Point<gpui::Pixels> {
    let area = ws.sequence_hint_area().unwrap();
    ws.metrics.at(
        (area.x + area.w / 2 + 4) as f32 + 0.5,
        (area.y + area.h - 2) as f32 + 0.5,
    )
}

fn leader_bindings() -> Result<Vec<Binding>> {
    let mut bindings = defaults();
    bindings.retain(|b| b.keys.strokes()[0].as_str() != "<Leader>");
    for (keys, id) in [
        ("<Leader> b F12", "vim.motion.right"),
        ("<Leader> F12", "vim.delete_char"),
    ] {
        let mut binding = Binding::new(Layer::User, keys, id)?.focus("editor");
        binding.timeout = Some(Duration::from_secs(4));
        bindings.push(binding);
    }
    Ok(bindings)
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_macro_keeps_an_insert_prefix_for_clicking_a_group_then_pressing_a_key() -> Result<()> {
    check_insert_choice(true)
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_macro_keeps_an_insert_prefix_for_clicking_a_leaf() -> Result<()> {
    check_insert_choice(false)
}

fn insert_map() -> Result<Keymap> {
    let mut bindings = defaults();
    bindings.retain(|b| b.keys.strokes()[0].as_str() != "<Leader>");
    for sequence in [
        "<Leader> b F12",
        "<Leader> Right",
        "<Leader> b j F12",
        "<Leader> j",
    ] {
        let mut binding = Binding::new(Layer::User, sequence, "buffer.pin")?
            .mode("insert")
            .args(json!({"pinned": true}));
        binding.timeout = Some(Duration::from_secs(4));
        bindings.push(binding);
    }
    Ok(Keymap::new(bindings))
}

fn check_insert_choice(group: bool) -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            ws.replace_keymap(insert_map()?, cx);
            keys(ws, w, cx, "q b i space")?;
            ensure!(ws.projects.active().editor.vim().doc.text == "abcd");
            Ok(())
        })??;
        click_row(handle, app, if group { "b" } else { "Right" }, group).await?;
        handle.update(app, |ws, w, cx| -> Result<()> {
            let editor = &ws.projects.active().editor;
            ensure!(
                editor.vim().doc.text == "abcd" && ws.sequence_hint_area().is_some() == group,
                "after click: {:?}, hint {}, pinned {}",
                editor.vim().doc.text,
                ws.sequence_hint_area().is_some(),
                editor.buffer().pinned()
            );
            if group {
                keys(ws, w, cx, "f12")?;
            }
            keys(ws, w, cx, "escape q")?;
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
            ensure!(!ws.projects.active().editor.buffer().pinned());
            ws.replace_keymap(Keymap::new(defaults()), cx);
            for _ in 0..2 {
                keys(ws, w, cx, "shift-2 b")?;
                let editor = &ws.projects.active().editor;
                ensure!(
                    editor.buffer().pinned()
                        && editor.vim().doc.text == "abcd"
                        && editor.vim().mode == Mode::Normal
                );
            }
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_macro_replays_a_clicked_group_that_yields_to_a_counted_motion() -> Result<()> {
    check_group_operator(false)
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_macro_replays_a_clicked_group_that_completes_a_counted_motion_at_timeout() -> Result<()> {
    check_group_operator(true)
}

fn check_group_operator(timeout: bool) -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            let mut bindings = leader_bindings()?;
            let mut operator =
                Binding::new(Layer::User, "<Leader> b", "vim.operator.delete")?.focus("editor");
            operator.timeout = Some(Duration::from_secs(4));
            let branch = if timeout {
                "<Leader> b 2 F7 F8 F9"
            } else {
                "<Leader> b 2 F7 F9"
            };
            let mut long = Binding::new(Layer::User, branch, "buffer.pin")?.focus("editor");
            long.timeout = operator.timeout;
            let motion = Binding::new(Layer::User, "F7 F8", "vim.motion.right")?
                .focus("editor")
                .when(r#"vim.position == "operator""#)?;
            bindings.extend([operator, long, motion]);
            ws.replace_keymap(Keymap::new(bindings), cx);
            keys(ws, w, cx, "q b space")
        })??;
        click_row(handle, app, "b", true).await?;
        handle.update(app, |ws, w, cx| -> Result<()> {
            keys(ws, w, cx, "2 f7 f8")?;
            if timeout {
                ensure!(ws.projects.active().editor.vim().doc.text == "abcd");
                ws.expire_registered_prefix(Instant::now() + Duration::from_secs(8), w, cx);
            }
            for (stage, input) in [("selection", "q"), ("replay", "u 0 shift-2 b")] {
                keys(ws, w, cx, input)?;
                let editor = &ws.projects.active().editor;
                ensure!(
                    editor.vim().doc.text == "cd"
                        && editor.register().text == "ab"
                        && !editor.buffer().pinned(),
                    "{stage} left {:?} and register {:?}",
                    editor.vim().doc.text,
                    editor.register().text
                );
            }
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_macro_expires_only_the_short_action_of_the_clicked_group() -> Result<()> {
    run_key_test(async move |handle, app| {
        for (short, input) in [
            (false, "q b l space"),
            (false, "q b l 2 space"),
            (true, "q b l space"),
        ] {
            handle.update(app, |ws, w, cx| -> Result<()> {
                let mut bindings = leader_bindings()?;
                let mut parent =
                    Binding::new(Layer::User, "<Leader>", "vim.delete_char")?.focus("editor");
                parent.timeout = Some(Duration::from_secs(4));
                bindings.push(parent);
                if short {
                    let mut action = Binding::new(Layer::User, "<Leader> b", "vim.motion.right")?
                        .focus("editor");
                    action.timeout = Some(Duration::from_secs(4));
                    bindings.push(action);
                }
                ws.replace_keymap(Keymap::new(bindings), cx);
                keys(ws, w, cx, input)
            })??;
            click_row(handle, app, "b", true).await?;
            handle.update(app, |ws, w, cx| -> Result<()> {
                ensure!(ws.sequence_hint_area().is_some());
                ws.expire_registered_prefix(Instant::now() + Duration::from_secs(8), w, cx);
                let expected = if short { "abd" } else { "acd" };
                for (stage, input) in [("selection", "x q"), ("replay", "u 0 shift-2 b")] {
                    keys(ws, w, cx, input)?;
                    let vim = ws.projects.active().editor.vim();
                    ensure!(
                        vim.doc.text == expected && !vim.awaiting_key(),
                        "short={short} {stage} left {:?} at {}",
                        vim.doc.text,
                        vim.doc.cursor
                    );
                }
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
fn native_macro_keeps_the_edit_after_clicking_cancel() -> Result<()> {
    check_footer(false)
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_macro_keeps_the_parent_binding_after_clicking_back() -> Result<()> {
    check_footer(true)
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_back_from_a_clicked_group_restores_rebindable_parent_keys() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            ws.replace_keymap(Keymap::new(leader_bindings()?), cx);
            keys(ws, w, cx, "q b space")
        })??;
        click_row(handle, app, "b", true).await?;
        handle.update(app, |ws, w, cx| -> Result<()> {
            keys(ws, w, cx, "backspace f12 q")?;
            ensure!(ws.projects.active().editor.vim().doc.text == "bcd");
            check_recorded_keys(ws, &["Space", "F12"])?;
            let mut bindings = defaults();
            bindings.retain(|b| b.keys.strokes()[0].as_str() != "<Leader>");
            bindings.push(
                Binding::new(Layer::User, "<Leader> F12", "vim.motion.right")?.focus("editor"),
            );
            ws.replace_keymap(Keymap::new(bindings), cx);
            keys(ws, w, cx, "u 0 shift-2 b")?;
            let vim = ws.projects.active().editor.vim();
            ensure!(vim.doc.text == "abcd" && vim.doc.cursor == 1 && !vim.awaiting_key());
            Ok(())
        })?
    })
}

fn check_footer(back: bool) -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            let mut bindings = leader_bindings()?;
            let mut binding = Binding::new(Layer::User, "F8 F9", "buffer.pin")?;
            binding.timeout = Some(Duration::from_secs(4));
            bindings.push(binding);
            ws.replace_keymap(Keymap::new(bindings), cx);
            keys(ws, w, cx, if back { "q b l space b" } else { "q b l f8" })
        })??;
        native_test::wait_for_hint(handle, app).await?;
        let position = handle.update(app, |ws, _, _| {
            let area = ws.sequence_hint_area().unwrap();
            // Cancel is centered for F8. Leader's second footer button is Back.
            let x = area.x + area.w / 2 + if back { 4 } else { 0 };
            ws.metrics
                .at(x as f32 + 0.5, (area.y + area.h - 2) as f32 + 0.5)
        })?;
        native_test::click(handle, app, position)?;
        handle.update(app, |ws, w, cx| -> Result<()> {
            keys(ws, w, cx, if back { "f12 q" } else { "x q" })?;
            ensure!(ws.projects.active().editor.vim().doc.text == "acd");
            keys(ws, w, cx, "u 0 shift-2 b")?;
            let editor = &ws.projects.active().editor;
            ensure!(
                editor.vim().doc.text == "acd" && !editor.buffer().pinned(),
                "replay left {:?}, cursor {}",
                editor.vim().doc.text,
                editor.vim().doc.cursor
            );
            check_recorded_keys(
                ws,
                if back {
                    &["l", "Space", "F12"]
                } else {
                    &["l", "x"]
                },
            )
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_macro_replays_the_command_completed_by_keyboard_in_a_clicked_group() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            ws.replace_keymap(Keymap::new(leader_bindings()?), cx);
            keys(ws, w, cx, "q b space")
        })??;
        click_row(handle, app, "b", true).await?;
        handle.update(app, |ws, w, cx| -> Result<()> {
            for (stage, input) in [("selection", "f12 q"), ("replay", "0 shift-2 b")] {
                keys(ws, w, cx, input)?;
                let vim = ws.projects.active().editor.vim();
                ensure!(
                    vim.doc.text == "abcd" && vim.doc.cursor == 1 && !vim.awaiting_key(),
                    "{stage} left {:?}, cursor {}",
                    vim.doc.text,
                    vim.doc.cursor
                );
            }
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_macro_replays_the_count_of_a_clicked_short_operator_motion() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            keys(ws, w, cx, "c c")?;
            ws.replace_text_in_range(None, "one two three", w, cx);
            keys(ws, w, cx, "escape 0")?;
            let motion = Binding::new(Layer::User, "F7 F8", "vim.motion.word_forward")?
                .focus("editor")
                .when(r#"vim.position == "operator""#)?;
            let mut long =
                Binding::new(Layer::User, "d 2 F7 F8 F9", "execution.cancel")?.focus("editor");
            long.timeout = Some(Duration::from_secs(4));
            let mut bindings = defaults();
            bindings.extend([motion, long]);
            ws.replace_keymap(Keymap::new(bindings), cx);
            keys(ws, w, cx, "q b d 2 f7 f8")
        })??;
        let delay = nanobug::i18n::format("shortcut_feedback.timeout", &[("ms", &4000)]);
        click_row(handle, app, &delay, false).await?;
        handle.update(app, |ws, w, cx| -> Result<()> {
            keys(ws, w, cx, "q")?;
            let check = |ws: &Workspace, stage: &str| -> Result<()> {
                let editor = &ws.projects.active().editor;
                ensure!(
                    editor.vim().doc.text == "three" && editor.register().text == "one two ",
                    "{stage} left {:?}, register {:?}",
                    editor.vim().doc.text,
                    editor.register().text
                );
                Ok(())
            };
            check(ws, "selection")?;
            keys(ws, w, cx, "u 0 shift-2 b")?;
            check(ws, "replay")
        })?
    })
}
