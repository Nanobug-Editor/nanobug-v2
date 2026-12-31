//! The previous plugin journal is a real local file, including unapplied edits.
use super::*;
use crate::grid::workspace::keymap::config::Location;
use nanobug::plugins::package::Identity;

#[test]
#[ignore = "uses Windows native windows and real file sharing modes"]
fn native_plugin_shortcuts_bad_source_and_failed_write_keep_the_last_valid_keys() -> Result<()> {
    use std::os::windows::fs::OpenOptionsExt;
    use windows_sys::Win32::Storage::FileSystem::FILE_SHARE_READ;
    let temp = tempfile::tempdir()?;
    let config = temp.path().join("profile/config");
    let keys = temp.path().join("profile/data/keymaps");
    fs::create_dir_all(&config)?;
    fs::create_dir_all(&keys)?;
    let source = config.join("global.json");
    let backup = config.join("global.shortcuts-v1.json");
    let pending = config.join("global.shortcuts-v1.pending");
    let user = keys.join("user.toml");
    let original = "# keep\n[[bindings]]\nkeys='F11'\ncommand='buffer.pin'\n";
    fs::write(&source, "{broken")?;
    fs::write(&user, original)?;
    run_config_test(temp.path(), async move |handle, app| {
        handle.update(app, |ws, _, _| -> Result<()> {
            ensure!(ws.notifications.latest().is_some());
            ensure!(ws.keymap_bindings(Location::Global)?.len() == 1);
            Ok(())
        })?
    })?;
    ensure!(fs::read_to_string(&source)? == "{broken" && !backup.exists() && !pending.exists());
    ensure!(fs::read_to_string(&user)? == original);

    let ns = Identity::new("Example".into(), "keys".into())?.namespace();
    let local = format!("{ns}.mapped");
    let old = serde_json::to_vec(&json!({"applied":{"shortcuts":{&ns:{"mapped":"F12"}}}}))?;
    fs::write(&source, &old)?;
    let lock = fs::OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ)
        .open(&user)?;
    run_config_test(temp.path(), async move |handle, app| {
        handle.update(app, |ws, _, _| -> Result<()> {
            ensure!(ws.notifications.latest().is_some());
            ensure!(ws.keymap_bindings(Location::Global)?.len() == 1);
            let context = ws.shortcut_context();
            for (keys, id) in [("F11", "buffer.pin"), ("F12", local.as_str())] {
                ensure!(
                    ws.keymap
                        .resolver
                        .map()
                        .explain(&keys.parse()?, &context)
                        .iter()
                        .any(|row| row.command == Some(id)),
                    "lost {keys} after migration write failed"
                );
            }
            Ok(())
        })?
    })?;
    drop(lock);
    ensure!(fs::read_to_string(&user)? == original && fs::read(&source)? == old);
    ensure!(!backup.exists() && fs::read(&pending)? == old);
    run_config_test(temp.path(), async move |handle, app| {
        handle.update(app, |ws, _, _| -> Result<()> {
            ensure!(ws.keymap_bindings(Location::Global)?.len() == 2);
            Ok(())
        })?
    })?;
    ensure!(fs::read(&backup)? == old && fs::read(&source)? == old && !pending.exists());
    Ok(())
}

#[test]
#[ignore = "uses a Windows native window and an isolated plugin profile"]
fn native_plugin_shortcuts_migrate_once_and_keep_draft_and_user_edits() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let profile = temp.path().join("profile");
    let config = profile.join("config");
    let keys = profile.join("data/keymaps");
    fs::create_dir_all(&config)?;
    fs::create_dir_all(&keys)?;
    let ns = Identity::new("Example".into(), "keys".into())?.namespace();
    let old = serde_json::to_vec_pretty(&json!({
        "applied": {"shortcuts": {&ns: {"mapped":"leader g G", "off":"", "shortcut":"ctrl-alt-g"}}},
        "draft": {"shortcuts": {&ns: {"mapped":"F9", "inherited":"F10"}}}
    }))?;
    let source = config.join("global.json");
    let backup = config.join("global.shortcuts-v1.json");
    let user = keys.join("user.toml");
    fs::write(&source, &old)?;
    fs::write(
        &user,
        "# keep\n[[bindings]]\nkeys='F11'\ncommand='buffer.pin'\n",
    )?;
    let mapped = format!("{ns}.mapped");
    let off = format!("{ns}.off");
    let shortcut = format!("{ns}.shortcut");
    run_config_test(temp.path(), async move |handle, app| {
        handle.update(app, |ws, window, cx| -> Result<()> {
            let bindings = ws.keymap_bindings(Location::Global)?;
            ensure!(
                bindings.len() == 4,
                "Expected three applied bindings, excluding the draft"
            );
            let index = bindings
                .iter()
                .position(|entry| {
                    entry.command.as_ref() == Some(&mapped) && entry.keys == "<Leader> g G"
                })
                .ok_or_else(|| anyhow::anyhow!("missing mapped key"))?;
            ensure!(
                bindings
                    .iter()
                    .any(|entry| entry.command.as_ref() == Some(&off) && entry.unbind)
            );
            ensure!(bindings.iter().any(
                |entry| entry.command.as_ref() == Some(&shortcut) && entry.keys == "Ctrl+Alt+g"
            ));
            ws.execute_command(
                "keymap.edit",
                json!({"index":index}),
                Call::user(Source::Menu),
                window,
                cx,
            )
            .into_ready()
            .unwrap()?;
            Ok(())
        })?
    })?;
    ensure!(fs::read(&backup)? == old && fs::read(&source)? == old);
    let after = fs::read_to_string(&user)?;
    ensure!(
        after.starts_with("# keep") && !after.contains("inherited") && !after.contains("mapped")
    );
    run_config_test(temp.path(), async move |handle, app| {
        handle.update(app, |ws, _, _| -> Result<()> {
            ensure!(ws.keymap_bindings(Location::Global)?.len() == 3);
            Ok(())
        })?
    })?;
    ensure!(
        fs::read_to_string(user)? == after && fs::read(backup)? == old && fs::read(source)? == old
    );
    Ok(())
}
