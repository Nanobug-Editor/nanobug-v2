//! Counts consumed by a selected binding must not reach the next edit.
use super::*;

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_unrelated_history_calls_cannot_take_a_pending_shortcut_count() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            let catalog = toml::from_str(
                r#"
                [[commands]]
                id = "user.undo_once"
                name = "Undo once"
                steps = [{ command = "edit.undo" }]
            "#,
            )?;
            ws.replace_composites(&catalog)?;
            keys(ws, w, cx, "x x")?;
            for (id, source) in [
                ("edit.undo", Source::Menu),
                ("edit.undo", Source::Palette),
                ("edit.undo", Source::Pointer),
                ("user.undo_once", Source::Pointer),
                ("user.undo_once", Source::Keyboard),
            ] {
                keys(ws, w, cx, "2")?;
                ws.execute_command(id, json!({}), Call::user(source), w, cx)
                    .into_ready()
                    .unwrap()?;
                let vim = ws.projects.active().editor.vim();
                ensure!(
                    vim.doc.text == "bcd" && vim.has_command_count(),
                    "{source:?} {id} left {:?}, pending count {}",
                    vim.doc.text,
                    vim.has_command_count()
                );
                keys(ws, w, cx, "escape ctrl-r")?;
                ensure!(ws.projects.active().editor.vim().doc.text == "cd");
            }
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_macro_retains_a_count_owned_by_a_named_register_across_a_selection() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            ws.replace_keymap(pin_map(false, false)?, cx);
            keys(ws, w, cx, "q b shift-' a 2 space")
        })??;
        click_row(handle, app, "b", true).await?;
        handle.update(app, |ws, w, cx| -> Result<()> {
            for input in ["f12 x q", "u u 0 shift-' a y l 0 shift-2 b"] {
                keys(ws, w, cx, input)?;
                let editor = &ws.projects.active().editor;
                ensure!(
                    editor.buffer().pinned()
                        && editor.vim().doc.text == "cd"
                        && !editor.vim().awaiting_key(),
                    "{input} left {:?}",
                    editor.vim().doc.text
                );
                keys(ws, w, cx, "shift-' a shift-p")?;
                ensure!(ws.projects.active().editor.vim().doc.text == "abcd");
                set_pin(ws, w, cx, false)?;
                ws.replace_keymap(Keymap::new(defaults()), cx);
            }
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_macro_clears_only_the_grammar_discarded_by_an_omitted_or_rejected_choice() -> Result<()> {
    run_key_test(async move |handle, app| {
        for (id, start, finish) in [
            ("palette.open", "q b l 2 f7", "escape x q"),
            ("buffer.pin", "q b l d 2 f7", "x q"),
        ] {
            handle.update(app, |ws, w, cx| -> Result<()> {
                let mut bindings = defaults();
                let mut action = Binding::new(Layer::User, "F7 F8", id)?.focus("editor");
                action.timeout = Some(Duration::from_secs(4));
                bindings.push(action);
                ws.replace_keymap(Keymap::new(bindings), cx);
                keys(ws, w, cx, start)
            })??;
            click_row(handle, app, "F8", false).await?;
            handle.update(app, |ws, w, cx| -> Result<()> {
                ensure!(ws.palette.is_some() == (id == "palette.open"));
                for input in [finish, "u 0 shift-2 b"] {
                    keys(ws, w, cx, input)?;
                    let editor = &ws.projects.active().editor;
                    ensure!(
                        editor.vim().doc.text == "acd"
                            && editor.register().text == "b"
                            && !editor.vim().awaiting_key()
                            && !editor.buffer().pinned()
                            && ws.palette.is_none(),
                        "{id}, {input}: {:?}, register {:?}",
                        editor.vim().doc.text,
                        editor.register().text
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
fn native_typed_binding_passes_its_count_to_the_rebound_action() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            ws.replace_keymap(pin_map(false, false)?, cx);
            keys(ws, w, cx, "q b 2 space b f12 x q")?;
            let editor = &ws.projects.active().editor;
            ensure!(editor.buffer().pinned() && editor.vim().doc.text == "bcd");
            keys(ws, w, cx, "u 0")?;
            set_pin(ws, w, cx, false)?;
            ws.replace_keymap(Keymap::new(leader_bindings()?), cx);
            keys(ws, w, cx, "shift-2 b")?;
            let editor = &ws.projects.active().editor;
            ensure!(
                !editor.buffer().pinned()
                    && editor.vim().doc.text == "abd"
                    && editor.vim().doc.cursor == 2
                    && editor.register().text == "c"
                    && !editor.vim().awaiting_key()
            );
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_clicked_history_binding_takes_its_count_once_live_and_in_a_macro() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| keys(ws, w, cx, "x x"))??;
        for (id, reset, expected) in [
            ("edit.undo", "q 2 ctrl-r", "abcd"),
            ("edit.redo", "q 2 u", "cd"),
        ] {
            handle.update(app, |ws, w, cx| -> Result<()> {
                let mut bindings = defaults();
                let mut action = Binding::new(Layer::User, "F7 F8", id)?.focus("editor");
                action.timeout = Some(Duration::from_secs(4));
                bindings.push(action);
                ws.replace_keymap(Keymap::new(bindings), cx);
                keys(ws, w, cx, "q b 2 f7")
            })??;
            click_row(handle, app, "F8", false).await?;
            handle.update(app, |ws, w, cx| -> Result<()> {
                for stage in ["selection", "unbound"] {
                    if stage == "unbound" {
                        keys(ws, w, cx, reset)?;
                        ws.replace_keymap(Keymap::new(defaults()), cx);
                        keys(ws, w, cx, "shift-2 b")?;
                    }
                    let vim = ws.projects.active().editor.vim();
                    ensure!(
                        vim.doc.text == expected && !vim.awaiting_key(),
                        "{stage} {id} left {:?}, pending {}",
                        vim.doc.text,
                        vim.awaiting_key()
                    );
                }
                Ok(())
            })??;
        }
        Ok(())
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_selected_resize_applies_the_count_only_to_the_window() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| keys(ws, w, cx, "ctrl-w v"))??;
        for preset in [false, true] {
            let before = handle.update(app, |ws, w, cx| -> Result<_> {
                ensure!(ws.projects.active().split_count() == 2);
                let mut bindings = defaults();
                let mut args = json!({"axis":"columns","change":"grow"});
                if preset {
                    args["count"] = 4.into();
                }
                let mut resize = Binding::new(Layer::User, "F7 F8", "workspace.resize")?
                    .focus("editor")
                    .args(args);
                resize.timeout = Some(Duration::from_secs(4));
                bindings.push(resize);
                ws.replace_keymap(Keymap::new(bindings), cx);
                keys(ws, w, cx, "q b 2 f7 3")?;
                Ok(ws.active_editor_area().w)
            })??;
            click_row(handle, app, "F8", false).await?;
            handle.update(app, |ws, w, cx| -> Result<()> {
                let delta = if preset { 4 } else { 6 };
                for (stage, input, width) in [
                    ("selection", "x q", before+delta),
                    ("unbound", "shift-2 b", before+2*delta),
                ] {
                    keys(ws, w, cx, input)?;
                    let editor = &ws.projects.active().editor;
                    ensure!(
                        ws.active_editor_area().w == width && editor.vim().doc.text == "bcd"
                            && editor.register().text == "a" && !editor.vim().awaiting_key(),
                        "{stage} preset={preset}, width {} expected {width}, text {:?}, register {:?}",
                        ws.active_editor_area().w, editor.vim().doc.text, editor.register().text
                    );
                    keys(ws, w, cx, "u 0")?;
                    ensure!(ws.projects.active().editor.vim().doc.text == "abcd");
                    ws.replace_keymap(Keymap::new(defaults()), cx);
                }
                Ok(())
            })??;
        }
        Ok(())
    })
}

fn pin_map(preset: bool, timeout: bool) -> Result<Keymap> {
    let mut bindings = defaults();
    bindings.retain(|b| b.keys.strokes()[0].as_str() != "<Leader>");
    let mut add = |keys: &str| -> Result<()> {
        let mut binding = Binding::new(Layer::User, keys, "buffer.pin")?.focus("editor");
        if preset {
            binding = binding.args(json!({"pinned":false}));
        }
        binding.timeout = Some(Duration::from_secs(4));
        bindings.push(binding);
        Ok(())
    };
    add("<Leader> b F12")?;
    add("<Leader> F12")?;
    if timeout {
        add("<Leader> b")?;
    }
    Ok(Keymap::new(bindings))
}

fn set_pin(
    ws: &mut Workspace,
    w: &mut Window,
    cx: &mut Context<Workspace>,
    pinned: bool,
) -> Result<()> {
    ws.execute_command(
        "buffer.pin",
        json!({"pinned":pinned}),
        Call::user(Source::Menu),
        w,
        cx,
    )
    .into_ready()
    .unwrap()?;
    ensure!(ws.projects.active().editor.buffer().pinned() == pinned);
    Ok(())
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_macro_drops_the_count_consumed_by_a_selected_binding_before_the_next_edit() -> Result<()>
{
    run_key_test(async move |handle, app| {
        for (label, group, preset, timeout) in [
            ("b", true, false, false),
            ("F12", false, false, false),
            ("b", true, true, false),
            ("F12", false, true, false),
            ("b", true, true, true),
        ] {
            handle.update(app, |ws, w, cx| -> Result<()> {
                set_pin(ws, w, cx, preset)?;
                ws.replace_keymap(pin_map(preset, timeout)?, cx);
                keys(ws, w, cx, "q b 2 space")
            })??;
            click_row(handle, app, label, group).await?;
            handle.update(app, |ws, w, cx| -> Result<()> {
                if timeout {
                    ws.expire_registered_prefix(Instant::now() + Duration::from_secs(8), w, cx);
                } else if group {
                    keys(ws, w, cx, "f12")?;
                }
                for (stage, input) in [("selection", "x q"), ("replay", "shift-2 b"), ("unbound", "shift-2 b")] {
                    if stage == "unbound" {
                        ws.replace_keymap(Keymap::new(defaults()), cx);
                    }
                    keys(ws, w, cx, input)?;
                    let editor = &ws.projects.active().editor;
                    let vim = editor.vim();
                    ensure!(
                        vim.doc.text == "bcd" && vim.doc.cursor == 0 && editor.register().text == "a"
                            && !vim.awaiting_key() && editor.buffer().pinned() != preset,
                        "group={group} preset={preset} timeout={timeout} {stage}: {:?} at {}, register {:?}, pinned {}",
                        vim.doc.text, vim.doc.cursor, editor.register().text, editor.buffer().pinned()
                    );
                    keys(ws, w, cx, "u 0")?;
                    ensure!(ws.projects.active().editor.vim().doc.text == "abcd");
                    set_pin(ws, w, cx, preset)?;
                }
                Ok(())
            })??;
        }
        Ok(())
    })
}
