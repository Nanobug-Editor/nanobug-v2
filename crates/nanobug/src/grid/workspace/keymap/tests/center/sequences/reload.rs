use super::*;

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_sequences_hot_reload_preserves_valid_definitions_until_the_file_is_repaired() -> Result<()>
{
    let temp = tempfile::tempdir()?;
    let data = temp.path().join("profile/data");
    fs::create_dir_all(data.join("keymaps"))?;
    fs::write(
        data.join("keymaps/user.toml"),
        "[[bindings]]\nkeys = 'F8'\ncommand = 'user.lock'\n",
    )?;
    let file = data.join("commands/user.toml");
    run_config_test(temp.path(), async move |handle, app| {
        fs::create_dir_all(file.parent().unwrap())?;
        let source =
            "[[commands]]\nid = 'user.lock'\nname = 'Lock'\nsteps = [{ command = 'buffer.pin' }]\n";
        fs::write(&file, source)?;
        for case in 0..3 {
            if case == 1 {
                fs::write(&file, source.replace("buffer.pin", "user.lock"))?;
            } else if case == 2 {
                fs::write(
                    &file,
                    source
                        .replace("buffer.pin", "buffer.unpin")
                        .replace("Lock", "Unlock"),
                )?;
            }
            let mut ready = false;
            for _ in 0..100 {
                app.background_executor()
                    .timer(Duration::from_millis(30))
                    .await;
                ready = handle.update(app, |ws, _, _| {
                    if case == 1 {
                        let notice = last_notice(ws);
                        return notice.contains("user.toml:4:");
                    }
                    ws.command_registry()
                        .definition("user.lock")
                        .is_some_and(|d| d.name == if case == 0 { "Lock" } else { "Unlock" })
                })?;
                if ready {
                    break;
                }
            }
            ensure!(ready, "no reload or safe diagnostic for edit {case}");
            handle.update(app, |ws, window, cx| -> Result<()> {
                key(ws, "f8", false, window, cx)?;
                ensure!(ws.projects.active().editor.buffer().pinned() == (case != 2));
                if case == 0 {
                    ws.execute_command(
                        "buffer.unpin",
                        json!({}),
                        Call::user(Source::Direct),
                        window,
                        cx,
                    )
                    .into_ready()
                    .unwrap()?;
                }
                Ok(())
            })??;
        }
        Ok(())
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_sequences_watcher_never_publishes_half_of_a_grouped_commit() -> Result<()> {
    use crate::grid::keymap::Location;
    let temp = tempfile::tempdir()?;
    let data = temp.path().join("profile/data");
    fs::create_dir_all(data.join("commands"))?;
    fs::create_dir_all(data.join("keymaps"))?;
    let command = data.join("commands/user.toml");
    let keys = data.join("keymaps/user.toml");
    fs::write(&command, GRAPH)?;
    fs::write(&keys, DIRECT)?;
    run_config_test(temp.path(), async move |handle, app| {
        // Another window has already replaced the first of two files.
        let guard = nanobug::app_data::lock_data_file(&data.join("keymaps/configuration.toml"))?;
        fs::write(&command, GRAPH.replace("user.old", "user.after"))?;
        app.background_executor()
            .timer(Duration::from_millis(325))
            .await;
        handle.update(app, |ws, _, _| -> Result<()> {
            ensure!(
                ws.command_registry().definition("user.old").is_some(),
                "reader accepted staged definition"
            );
            Ok(())
        })??;
        fs::write(&keys, DIRECT.replace("user.old", "user.after"))?;
        drop(guard);
        for _ in 0..120 {
            app.background_executor()
                .timer(Duration::from_millis(10))
                .await;
            if handle.update(app, |ws, w, cx| -> Result<bool> {
                let published = ws.command_registry().definition("user.after").is_some();
                let rebound = ws.keymap_bindings(Location::Global)?[0].command.as_deref()
                    == Some("user.after");
                ensure!(
                    published == rebound,
                    "watcher published command and shortcut separately"
                );
                if published {
                    input(ws, "f8", w, cx)?;
                    ensure!(ws.projects.active().editor.buffer().pinned());
                }
                Ok(published)
            })?? {
                return Ok(());
            }
        }
        anyhow::bail!("watcher never published the new profile")
    })
}

#[cfg(windows)]
#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_sequences_group_rollback_restores_bytes_and_keeps_review_retryable() -> Result<()> {
    use std::os::windows::fs::OpenOptionsExt;
    let temp = tempfile::tempdir()?;
    let data = temp.path().join("profile/data");
    fs::create_dir_all(data.join("commands"))?;
    fs::create_dir_all(data.join("keymaps"))?;
    let file = data.join("commands/user.toml");
    let keys = data.join("keymaps/user.toml");
    fs::write(&file, GRAPH)?;
    fs::write(&keys, DIRECT)?;
    run_config_test(temp.path(), async move |handle, app| {
        // Allow reads but forbid the second rename. The first must be rolled back.
        let held = fs::OpenOptions::new()
            .read(true)
            .share_mode(1)
            .open(&keys)?;
        handle.update(app, |ws, w, cx| -> Result<()> {
            open(ws, json!({"command":"user.old"}), w, cx)?;
            input(ws, "tab c d w enter", w, cx)?;
            ensure!(
                last_notice(ws).contains("keymap_write_failed"),
                "{}",
                last_notice(ws)
            );
            ensure!(fs::read_to_string(&file)? == GRAPH && fs::read_to_string(&keys)? == DIRECT);
            ensure!(ws.command_registry().definition("user.old").is_some());
            Ok(())
        })??;
        drop(held);
        app.background_executor()
            .timer(Duration::from_millis(350))
            .await;
        handle.update(app, |ws, w, cx| -> Result<()> {
            ensure!(
                ws.command_registry().definition("user.old").is_some(),
                "rolled-back version leaked via watcher"
            );
            input(ws, "w enter", w, cx)?;
            ensure!(
                ws.command_registry().definition("user.old").is_none(),
                "retry lost review: {}",
                last_notice(ws)
            );
            ensure!(
                !fs::read_to_string(&file)?.contains("user.old")
                    && fs::read_to_string(&keys)?.contains("user.new")
            );
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_sequences_signature_edit_cannot_break_a_saved_preset_or_discard_the_draft() -> Result<()>
{
    let temp = tempfile::tempdir()?;
    let data = temp.path().join("profile/data");
    fs::create_dir_all(data.join("commands"))?;
    fs::create_dir_all(data.join("keymaps"))?;
    let file = data.join("commands/user.toml");
    let source = "[[commands]]\nid='user.old'\nname='Lock'\ninputs=[{name='lock',kind='bool',required=true}]\nsteps=[{command='buffer.pin'}]\n";
    fs::write(&file, source)?;
    fs::write(data.join("keymaps/user.toml"), DIRECT)?;
    run_config_test(temp.path(), async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            open(ws, json!({"command":"user.old"}), w, cx)?;
            input(ws, "tab c enter down enter", w, cx)?;
            ws.replace_text_in_range(None, "Draft", w, cx);
            input(ws, "enter down down d ctrl-s", w, cx)?;
            ensure!(
                fs::read_to_string(&file)? == source,
                "saved an incompatible change while F8 still passes lock"
            );
            ensure!(visible_palette(ws, cx).contains("Draft"));
            ensure!(
                ws.command_registry()
                    .definition("user.old")
                    .is_some_and(|d| d.name == "Lock")
            );
            input(ws, "escape escape escape f8", w, cx)?;
            ensure!(ws.projects.active().editor.buffer().pinned());
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_sequences_external_changes_do_not_overwrite_the_draft_or_other_projects() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let data = temp.path().join("profile/data");
    fs::create_dir_all(data.join("commands/projects"))?;
    let global = data.join("commands/user.toml");
    let dormant = data
        .join("commands/projects")
        .join(project_key(&temp.path().join("unopened")));
    fs::write(&global, GRAPH)?;
    let project = "[[commands]]\nid='user.dormant'\nname='Dormant'\nsteps=[{command='user.old',args={lock={value=true}}}]\n";
    fs::write(&dormant, project)?;
    run_config_test(temp.path(), async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            open(ws, json!({"command":"user.old"}), w, cx)?;
            input(ws, "tab c d w", w, cx)?;
            fs::write(&dormant, project.replace("Dormant", "Updated"))?;
            input(ws, "enter", w, cx)?;
            ensure!(
                fs::read_to_string(&global)? == GRAPH
                    && fs::read_to_string(&dormant)?.contains("Updated")
            );
            ensure!(last_notice(ws).contains("stale_keymap"));
            input(ws, "escape enter down enter", w, cx)?;
            ws.replace_text_in_range(None, "Draft", w, cx);
            input(ws, "enter", w, cx)?;
            fs::write(&global, "invalid = \n")?;
            input(ws, "ctrl-s", w, cx)?;
            ensure!(
                fs::read_to_string(&global)? == "invalid = \n"
                    && visible_palette(ws, cx).contains("Draft")
            );
            ensure!(ws.command_registry().definition("user.old").is_some());
            Ok(())
        })??;
        let replacement = GRAPH.replace("Identical caption", "New version");
        fs::write(&global, &replacement)?;
        for _ in 0..100 {
            app.background_executor()
                .timer(Duration::from_millis(30))
                .await;
            if handle.update(app, |ws, _, _| {
                ws.command_registry()
                    .definition("user.old")
                    .is_some_and(|d| d.name == "New version")
            })? {
                break;
            }
        }
        handle.update(app, |ws, w, cx| -> Result<()> {
            let stale = ws.execute_command(
                "keymap.control",
                json!({"action":"save"}),
                Call::user(Source::Keyboard),
                w,
                cx,
            );
            ensure!(
                stale.into_ready().unwrap()
                    == Err(nanobug::commands::Failure::unavailable("stale_keymap")),
                "the sequence control did not report the stale draft"
            );
            input(ws, "ctrl-s", w, cx)?;
            ensure!(
                ws.command_registry()
                    .definition("user.old")
                    .is_some_and(|d| d.name == "New version"),
                "repaired file did not reload or watcher lost the new version: {} · {}",
                last_notice(ws),
                visible_palette(ws, cx)
            );
            ensure!(
                last_notice(ws).contains("stale_keymap"),
                "after hot reload: {} · {}",
                last_notice(ws),
                visible_palette(ws, cx)
            );
            ensure!(
                fs::read_to_string(&global)? == replacement
                    && visible_palette(ws, cx).contains("Draft")
            );
            input(ws, "escape", w, cx)?;
            ensure!(
                visible_palette(ws, cx).contains("New version"),
                "{}",
                visible_palette(ws, cx)
            );
            Ok(())
        })?
    })
}
