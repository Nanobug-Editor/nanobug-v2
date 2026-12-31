use super::*;

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_center_warns_when_a_prompt_binding_contains_an_interrupt() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let path = temp.path().join("profile/data/keymaps/user.toml");
    fs::create_dir_all(path.parent().unwrap())?;
    let original = "[[bindings]]\nkeys='F9'\ncommand='prompt.confirm'\nmodal='command_prompt'\n";
    fs::write(&path, original)?;
    run_config_test(temp.path(), async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            open(ws, json!({"command":"prompt.confirm","keys":"F9"}), w, cx)?;
            input(ws, "enter r f8 ctrl-c", w, cx)?;
            click(ws, 3, 2, w, cx)?;
            let warning = last_notice(ws);
            ensure!(
                warning.contains("F8 Ctrl+C")
                    && (warning.contains("中止") || warning.contains("interrupt")),
                "the prompt interrupt conflict was not explained"
            );
            ensure!(fs::read_to_string(&path)? == original);
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_explicit_keymap_edit_requires_the_write_grant_and_honors_pre_cancelled_calls()
-> Result<()> {
    use nanobug::commands::{Origin, Status};
    let temp = tempfile::tempdir()?;
    let file = temp.path().join("profile/data/keymaps/user.toml");
    run_config_test(temp.path(), async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            let args = json!({"binding":{"keys":"F8","command":"buffer.pin"}});
            let cancelled = Call::user(Source::Menu);
            cancelled.cancellation().cancel();
            for (call, status) in [
                (
                    Call::restricted(Origin::User(Source::Palette), ["keymap.edit"]),
                    Status::Denied,
                ),
                (cancelled, Status::Cancelled),
            ] {
                let task = ws.execute_command("keymap.edit", args.clone(), call, w, cx);
                ensure!(task.status() == status && !file.exists());
                ensure!(ws.command_hints().primary("buffer.pin").as_deref() != Some("F8"));
            }
            let allowed = Call::restricted(Origin::User(Source::Palette), ["keymap.write"]);
            ws.execute_command("keymap.edit", args, allowed, w, cx)
                .into_ready()
                .unwrap()?;
            ensure!(fs::read_to_string(&file)?.contains("buffer.pin"));
            input(ws, "f8", w, cx)?;
            ensure!(ws.projects.active().editor.buffer().pinned());
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_center_conflict_preserves_the_occupant_until_explicit_replacement() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let path = temp.path().join("profile/data/keymaps/user.toml");
    fs::create_dir_all(path.parent().unwrap())?;
    let initial = "[[bindings]]\nkeys='f8'\ncommand='workspace.toggle_fullscreen'\n[[bindings]]\nkeys='F9'\ncommand='buffer.pin'\n";
    fs::write(&path, initial)?;
    run_config_test(temp.path(), async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            open(ws, json!({"command":"buffer.pin"}), w, cx)?;
            input(ws, "enter r f8", w, cx)?;
            click(ws, 3, 2, w, cx)?;
            input(ws, "ctrl-s", w, cx)?;
            ensure!(
                fs::read_to_string(&path)? == initial,
                "conflict silently changed the file"
            );
            ensure!(
                super::super::palette::visible_palette(ws, cx)
                    .contains("workspace.toggle_fullscreen"),
                "conflicting command not explained"
            );
            ensure!(
                ws.fullscreen_editor().is_none() && !ws.projects.active().editor.buffer().pinned()
            );
            Ok(())
        })??;
        super::super::palette::capture(handle, app, "center-conflict").await?;
        handle.update(app, |ws, w, cx| -> Result<()> {
            let replace = ws.execute_command(
                "keymap.control",
                json!({"action":"replace"}),
                Call::user(Source::Direct),
                w,
                cx,
            );
            ensure!(replace.status() == nanobug::commands::Status::Denied);
            ensure!(fs::read_to_string(&path)? == initial);
            input(ws, "escape", w, cx)?;
            ensure!(
                fs::read_to_string(&path)? == initial,
                "cancel did not preserve original binding"
            );
            input(ws, "ctrl-s w escape f8", w, cx)?;
            ensure!(
                ws.fullscreen_editor().is_none() && ws.projects.active().editor.buffer().pinned(),
                "new key never won"
            );
            let stored = fs::read_to_string(&path)?;
            ensure!(!stored.contains("F9") && !stored.contains("workspace.toggle_fullscreen"));
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_center_warns_on_reserved_and_essential_keys_without_executing_them() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let path = temp.path().join("profile/data/keymaps/user.toml");
    run_config_test(temp.path(), async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            open(ws, json!({"command":"buffer.pin"}), w, cx)?;
            input(ws, "enter enter", w, cx)?;
            ws.replace_text_in_range(None, "Ctrl+Alt+Delete", w, cx);
            input(ws, "enter", w, cx)?;
            let toast = last_notice(ws);
            ensure!(
                toast.contains("Ctrl+Alt+Delete"),
                "reserved system key risk not shown"
            );
            ensure!(!path.exists(), "draft wrote a key before Save");
            input(ws, "r ctrl-s", w, cx)?;
            click(ws, 3, 2, w, cx)?;
            ensure!(
                last_notice(ws).contains("Ctrl+S"),
                "essential key warning missing after recording"
            );
            ensure!(!path.exists(), "recorded Ctrl+S dispatched a command");
            input(ws, "ctrl-s escape", w, cx)?;
            ensure!(
                !ws.projects.active().editor.buffer().pinned()
                    && fs::read_to_string(&path)?.contains("Ctrl+s")
            );
            input(ws, "ctrl-s", w, cx)?;
            ensure!(
                ws.projects.active().editor.buffer().pinned(),
                "warned key was forcibly blocked"
            );
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_center_external_reload_keeps_draft_on_parse_failure_and_refuses_stale_writes()
-> Result<()> {
    let temp = tempfile::tempdir()?;
    let file = temp.path().join("profile/data/keymaps/user.toml");
    fs::create_dir_all(file.parent().unwrap())?;
    let version = |key: &str| format!("[[bindings]]\nkeys='{key}'\ncommand='buffer.pin'\n");
    fs::write(&file, version("F8"))?;
    run_config_test(temp.path(), async move |handle, app| {
        handle.update(app, |ws, w, cx| {
            open(ws, json!({"command":"buffer.pin"}), w, cx)
        })??;
        let wait = |app: &gpui::AsyncApp| {
            app.background_executor()
                .timer(std::time::Duration::from_millis(35))
        };
        fs::write(&file, version("F9"))?;
        for _ in 0..100 {
            wait(app).await;
            if handle.update(app, |ws, _, cx| {
                super::super::palette::visible_palette(ws, cx).contains("F9")
            })? {
                break;
            }
        }
        handle.update(app, |ws, w, cx| -> Result<()> {
            ensure!(
                super::super::palette::visible_palette(ws, cx).contains("F9"),
                "the open center ignored a text edit"
            );
            input(ws, "enter r f10", w, cx)?;
            click(ws, 3, 2, w, cx)?;
            Ok(())
        })??;
        let broken = "[[bindings]]\nkeys = bare_value\n";
        fs::write(&file, broken)?;
        for _ in 0..100 {
            wait(app).await;
            if handle.update(app, |ws, _, _| last_notice(ws).contains("user.toml"))? {
                break;
            }
        }
        handle.update(app, |ws, w, cx| -> Result<()> {
            ensure!(
                last_notice(ws).contains("user.toml") && !last_notice(ws).contains("bare_value")
            );
            input(ws, "ctrl-s", w, cx)?;
            ensure!(
                fs::read_to_string(&file)? == broken
                    && super::super::palette::visible_palette(ws, cx).contains("F10"),
                "bad TOML was overwritten or draft lost"
            );
            ensure!(
                last_notice(ws).contains("user.toml"),
                "save failure does not identify the damaged file"
            );
            Ok(())
        })??;
        fs::write(&file, version("F11"))?;
        for _ in 0..100 {
            wait(app).await;
            if handle.update(app, |ws, _, _| {
                ws.keymap_bindings(crate::grid::keymap::Location::Global)
                    .is_ok_and(|rows| rows.first().is_some_and(|row| row.keys == "F11"))
            })? {
                break;
            }
        }
        handle.update(app, |ws, w, cx| -> Result<()> {
            let stale = ws.execute_command(
                "keymap.control",
                json!({"action":"save"}),
                Call::user(Source::Menu),
                w,
                cx,
            );
            ensure!(
                stale.into_ready().unwrap()
                    == Err(nanobug::commands::Failure::unavailable("stale_keymap")),
                "the binding control did not report the stale draft"
            );
            input(ws, "ctrl-s", w, cx)?;
            ensure!(last_notice(ws).contains("user.toml"));
            ensure!(
                fs::read_to_string(&file)? == version("F11")
                    && super::super::palette::visible_palette(ws, cx).contains("F10"),
                "external repair was overwritten or draft lost"
            );
            input(ws, "escape", w, cx)?;
            ensure!(super::super::palette::visible_palette(ws, cx).contains("F11"));
            input(ws, "escape f11", w, cx)?;
            ensure!(ws.projects.active().editor.buffer().pinned());
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_center_draft_cannot_bind_a_replaced_command_with_the_same_id() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            let commands = |name: &str, step: &str| {
                format!(
                    "[[commands]]\nid='user.change'\nname='{name}'\nsteps=[{{command='{step}'}}]\n"
                )
            };
            ws.replace_composites(&toml::from_str(&commands("Pin tab", "buffer.pin"))?)?;
            open(ws, json!({"command":"user.change"}), w, cx)?;
            input(ws, "enter r f11", w, cx)?;
            click(ws, 3, 2, w, cx)?;
            ws.replace_composites(&toml::from_str(&commands(
                "Changed action",
                "workspace.toggle_fullscreen",
            ))?)?;
            ws.refresh_palette_commands(cx);
            input(ws, "ctrl-s", w, cx)?;
            ensure!(
                ws.keymap_bindings(crate::grid::keymap::Location::Global)?
                    .is_empty(),
                "draft silently bound a replacement command"
            );
            ensure!(super::super::palette::visible_palette(ws, cx).contains("F11"));
            input(ws, "escape", w, cx)?;
            ensure!(
                super::super::palette::visible_palette(ws, cx).contains("Changed action"),
                "background list ignored changed command catalog"
            );
            input(ws, "escape f11", w, cx)?;
            ensure!(ws.fullscreen_editor().is_none());
            Ok(())
        })?
    })
}
