use super::*;

const CHILD: &str = "[[commands]]\nid='user.a'\nname='Pin'\nsteps=[{command='buffer.pin'}]\n";
const PARENT: &str = "[[commands]]\nid='user.b'\nname='Caller'\nsteps=[{command='buffer.pin'}, {command='user.a'}]\n";
const F8: &str = "[[bindings]]\nkeys='F8'\ncommand='user.b'\n";

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_transfer_copy_cannot_repair_an_unknown_step_in_an_inactive_project() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let file = exported(
        temp.path(),
        CHILD,
        "[[bindings]]\nkeys='F8'\ncommand='user.a'\n",
    )?;
    let data = temp.path().join("profile/data");
    fs::create_dir_all(data.join("commands/projects"))?;
    let other = data
        .join("commands/projects")
        .join(sequences::project_key(&temp.path().join("other")));
    let caller = PARENT.replace("user.a", "user.a_copy");
    fs::write(&other, &caller)?;
    run_config_test(temp.path(), async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            preview(ws, &file, w, cx)?;
            input(ws, "m down down enter", w, cx)?;
            let shown = visible_palette(ws, cx);
            input(ws, "ctrl-s", w, cx)?;
            ensure!(
                !data.join("commands/user.toml").exists()
                    && !data.join("keymaps/user.toml").exists(),
                "copy silently enabled an unrelated project: {shown}"
            );
            ensure!(shown.contains("user.a_copy2") && fs::read_to_string(other)? == caller);
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_transfer_copy_cannot_fill_an_unmarked_step_in_an_older_file() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let caller = PARENT.replace("user.a", "user.a_copy");
    let file = exported(
        temp.path(),
        &format!("missing=['user.a_copy']\n{CHILD}{caller}"),
        &format!("{F8}[[bindings]]\nkeys='F10'\ncommand='user.a'\n"),
    )?;
    // Older version 1 exports omitted the marker for this unresolved caller.
    let mut old: serde_json::Value = serde_json::from_slice(&fs::read(&file)?)?;
    old["global"].as_object_mut().unwrap().remove("missing");
    fs::write(&file, serde_json::to_vec(&old)?)?;
    let data = temp.path().join("profile/data");
    run_config_test(temp.path(), async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            preview(ws, &file, w, cx)?;
            input(ws, "m down down enter", w, cx)?;
            let shown = visible_palette(ws, cx);
            input(ws, "ctrl-s", w, cx)?;
            ensure!(
                !data.join("commands/user.toml").exists()
                    && !data.join("keymaps/user.toml").exists()
                    && ws.command_registry().definition("user.a_copy").is_none(),
                "copy silently repaired the unrelated step: {shown}"
            );
            ensure!(
                shown.contains("user.a_copy2")
                    && shown.contains(nanobug::i18n::text("transfer.unknown")),
                "{shown}"
            );
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_transfer_new_ids_leave_dangling_shortcuts_dormant_until_explicit_repair() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let file = exported(
        temp.path(),
        CHILD,
        "[[bindings]]\nkeys='F8'\ncommand='user.a'\n[[bindings]]\nkeys='F10'\ncommand='user.a_copy2'\n",
    )?;
    let old = CHILD.replace("user.a", "user.a_copy");
    let repair = exported(
        &temp.path().join("repair"),
        &old,
        "[[bindings]]\nkeys='F11'\ncommand='user.a_copy'\n",
    )?;
    let data = temp.path().join("profile/data");
    fs::create_dir_all(data.join("commands"))?;
    fs::create_dir_all(data.join("keymaps"))?;
    fs::write(data.join("commands/user.toml"), old)?;
    fs::write(
        data.join("keymaps/user.toml"),
        "[[bindings]]\nkeys='F9'\ncommand='user.a_copy'\n",
    )?;
    run_config_test(temp.path(), async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            open(ws, json!({"command":"user.a_copy"}), w, cx)?;
            input(ws, "tab c d y escape escape f9", w, cx)?;
            ensure!(ws.command_registry().definition("user.a_copy").is_none());
            ensure!(!ws.projects.active().editor.buffer().pinned());
            preview(ws, &file, w, cx)?;
            input(ws, "m down down enter", w, cx)?;
            let shown = visible_palette(ws, cx);
            input(ws, "ctrl-s escape f9", w, cx)?;
            ensure!(
                !ws.projects.active().editor.buffer().pinned(),
                "revived local F9: {shown}"
            );
            input(ws, "f10", w, cx)?;
            ensure!(
                !ws.projects.active().editor.buffer().pinned(),
                "revived imported F10: {shown}"
            );
            input(ws, "f8", w, cx)?;
            ensure!(ws.projects.active().editor.buffer().pinned());
            ensure!(shown.matches("user.a_copy3").count() == 2, "{shown}");
            Ok(())
        })?
    })?;
    run_config_test(temp.path(), async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            input(ws, "f9 f10", w, cx)?;
            ensure!(!ws.projects.active().editor.buffer().pinned());
            preview(ws, &repair, w, cx)?;
            input(ws, "ctrl-s escape f9", w, cx)?;
            ensure!(ws.projects.active().editor.buffer().pinned());
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_transfer_global_copies_and_manual_ids_cannot_target_project_overrides() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let file = exported(
        temp.path(),
        CHILD,
        "[[bindings]]\nkeys='F8'\ncommand='user.a'\n",
    )?;
    let data = temp.path().join("profile/data");
    fs::create_dir_all(data.join("commands/projects"))?;
    fs::create_dir_all(data.join("keymaps/projects"))?;
    let owner = sequences::project_key(&temp.path().join("project"));
    let local = data.join("commands/projects").join(&owner);
    let inactive = data
        .join("commands/projects")
        .join(sequences::project_key(&temp.path().join("other")));
    let retained = "missing=['user.vacant']\n[[commands]]\nid='user.old'\nname='Old'\nsteps=[{command='user.vacant'}]\n";
    fs::write(&inactive, retained)?;
    let global =
        "# global\n[[commands]]\nid='user.a'\nname='Local'\nsteps=[{command='buffer.unpin'}]\n";
    let project = "# project\n[[commands]]\nid='user.a_copy'\nname='Project'\nsteps=[{command='buffer.unpin'}]\n";
    fs::write(data.join("commands/user.toml"), global)?;
    fs::write(&local, project)?;
    fs::write(
        data.join("keymaps/projects").join(&owner),
        "[[bindings]]\nkeys='F9'\ncommand='user.a_copy'\n",
    )?;
    run_config_test(temp.path(), async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            preview(ws, &file, w, cx)?;
            input(ws, "m down down enter", w, cx)?;
            let shown = visible_palette(ws, cx);
            input(ws, "ctrl-s escape f8", w, cx)?;
            ensure!(
                ws.projects.active().editor.buffer().pinned(),
                "project shadowed F8: {shown}"
            );
            ensure!(shown.matches("user.a_copy2").count() == 2, "{shown}");
            input(ws, "f8", w, cx)?;
            ensure!(ws.projects.active().editor.buffer().pinned());
            input(ws, "f9", w, cx)?;
            ensure!(
                !ws.projects.active().editor.buffer().pinned(),
                "local F9 was replaced"
            );
            open(ws, json!({}), w, cx)?;
            input(ws, "tab 4 ctrl-s escape", w, cx)?;
            preview(ws, &file, w, cx)?;
            input(ws, "enter down down down enter", w, cx)?;
            ensure!(ws.accepts_native_text());
            for used in ["user.a_copy", "user.a", "user.old", "user.vacant"] {
                ws.replace_text_in_range(None, used, w, cx);
                input(ws, "enter", w, cx)?;
                ensure!(
                    ws.accepts_native_text() && latest_warning(ws, "transfer.occupied"),
                    "{used}"
                );
                input(ws, "ctrl-a", w, cx)?;
            }
            ws.replace_text_in_range(None, "user.chosen", w, cx);
            input(ws, "enter ctrl-s escape f8", w, cx)?;
            ensure!(ws.projects.active().editor.buffer().pinned());
            ensure!(fs::read_to_string(data.join("commands/user.toml"))?.starts_with(global));
            ensure!(fs::read_to_string(data.join("keymaps/user.toml"))?.contains("user.chosen"));
            input(ws, "f9", w, cx)?;
            ensure!(!ws.projects.active().editor.buffer().pinned());
            open(ws, json!({}), w, cx)?;
            input(ws, "tab 4 ctrl-s escape", w, cx)?;
            preview(ws, &file, w, cx)?;
            input(ws, "m down enter ctrl-s escape f8", w, cx)?;
            ensure!(ws.projects.active().editor.buffer().pinned());
            ensure!(!fs::read_to_string(data.join("commands/user.toml"))?.contains("buffer.unpin"));
            ensure!(fs::read_to_string(local)? == project);
            ensure!(fs::read_to_string(inactive)? == retained);
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_transfer_rejects_unrelated_or_contradictory_missing_markers() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let file = exported(temp.path(), &format!("missing=['user.a']\n{PARENT}"), F8)?;
    let bundle: serde_json::Value = serde_json::from_slice(&fs::read(&file)?)?;
    let mut unused = bundle.clone();
    unused["global"]["missing"] = json!(["user.a", "user.unrelated"]);
    let mut host = bundle.clone();
    host["global"]["missing"] = json!(["user.a", "buffer.pin"]);
    let declared = json!({
        "version": 1,
        "global": {"commands": [{"id":"user.a","name":"Available","steps":[{"command":"buffer.pin"}]}]},
        "project": bundle["global"]
    });
    let data = temp.path().join("profile/data");
    run_config_test(temp.path(), async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            for invalid in [unused, host, declared] {
                fs::write(&file, serde_json::to_vec(&invalid)?)?;
                open(ws, json!({}), w, cx)?;
                input(ws, "tab 2", w, cx)?;
                ws.replace_text_in_range(None, file.to_str().unwrap(), w, cx);
                input(ws, "ctrl-s", w, cx)?;
                ensure!(
                    latest_warning(ws, "transfer.invalid")
                        && visible_palette(ws, cx)
                            .contains(nanobug::i18n::text("transfer.import_title")),
                    "accepted contradictory dependency markers: {invalid}"
                );
                input(ws, "escape escape", w, cx)?;
            }
            ensure!(
                !data.join("commands/user.toml").exists()
                    && !data.join("keymaps/user.toml").exists()
            );
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_transfer_only_the_selected_project_keeps_its_missing_global_step() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let source = temp.path().join("source");
    let data = source.join("profile/data");
    fs::create_dir_all(data.join("commands/projects"))?;
    fs::create_dir_all(data.join("keymaps/projects"))?;
    let project = sequences::project_key(&source.join("project"));
    fs::write(
        data.join("commands/user.toml"),
        "missing=['user.a','user.not_selected']\n",
    )?;
    fs::write(data.join("commands/projects").join(&project), PARENT)?;
    fs::write(data.join("keymaps/projects").join(&project), F8)?;
    let file = temp.path().join("project.json");
    let output = file.clone();
    let bindings = temp.path().join("bindings.json");
    run_config_test(&source, async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            open(ws, json!({}), w, cx)?;
            input(ws, "tab 1", w, cx)?;
            ws.replace_text_in_range(None, bindings.to_str().unwrap(), w, cx);
            input(ws, "down enter down enter ctrl-s", w, cx)?;
            let raw = fs::read_to_string(bindings)?;
            ensure!(raw.contains("user.b") && !raw.contains("user.a") && !raw.contains("missing"));
            input(ws, "1", w, cx)?;
            ws.replace_text_in_range(None, output.to_str().unwrap(), w, cx);
            input(ws, "down down enter ctrl-s", w, cx)
        })?
    })?;
    let data = temp.path().join("profile/data");
    fs::create_dir_all(data.join("keymaps"))?;
    let global = "# global\n[[bindings]]\nkeys='F8'\ncommand='buffer.pin'\n";
    fs::write(data.join("keymaps/user.toml"), global)?;
    let owner = sequences::project_key(&temp.path().join("project"));
    run_config_test(temp.path(), async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            preview(ws, &file, w, cx)?;
            let shown = visible_palette(ws, cx);
            input(ws, "ctrl-s", w, cx)?;
            let local = data.join("commands/projects").join(owner);
            ensure!(
                local.exists(),
                "unresolved project step rejected: {}",
                last_notice(ws)
            );
            ensure!(
                shown.contains("user.a")
                    && shown.contains(nanobug::i18n::text("composites.unresolved")),
                "{shown}"
            );
            ensure!(!data.join("commands/user.toml").exists());
            ensure!(fs::read_to_string(data.join("keymaps/user.toml"))? == global);
            ensure!(!fs::read_to_string(file)?.contains("user.not_selected"));
            let saved: toml::Value = toml::from_str(&fs::read_to_string(local)?)?;
            ensure!(saved["missing"][0].as_str() == Some("user.a"));
            input(ws, "escape f8", w, cx)?;
            ensure!(
                !ws.projects.active().editor.buffer().pinned(),
                "unresolved project key fell through"
            );
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_transfer_a_retained_reference_uses_the_existing_local_definition_and_its_risk()
-> Result<()> {
    let temp = tempfile::tempdir()?;
    let file = exported(temp.path(), &format!("missing=['user.a']\n{PARENT}"), F8)?;
    let commands = temp.path().join("profile/data/commands/user.toml");
    fs::create_dir_all(commands.parent().unwrap())?;
    let local = "# local\n[[commands]]\nid='user.a'\nname='Force'\nsteps=[{command='file.save',args={force={value=true}}}]\n";
    fs::write(&commands, local)?;
    run_config_test(temp.path(), async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            preview(ws, &file, w, cx)?;
            let shown = visible_palette(ws, cx);
            ensure!(
                shown.matches(nanobug::i18n::text("transfer.high")).count() == 2,
                "{shown}"
            );
            input(ws, "ctrl-s escape f8", w, cx)?;
            ensure!(ws.command_prompt.is_none() && !ws.projects.active().editor.buffer().pinned());
            let raw = fs::read_to_string(commands)?;
            let saved: toml::Value = toml::from_str(&raw)?;
            ensure!(
                saved.get("missing").is_none(),
                "existing command marked missing: {raw}"
            );
            ensure!(raw.starts_with(local));
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_transfer_retains_only_referenced_missing_commands_and_allows_repair_after_restart()
-> Result<()> {
    let temp = tempfile::tempdir()?;
    let source = temp.path().join("source");
    let data = source.join("profile/data");
    fs::create_dir_all(data.join("commands"))?;
    fs::create_dir_all(data.join("keymaps"))?;
    fs::write(
        data.join("commands/user.toml"),
        format!(
            "missing=['user.unrelated']\n{CHILD}{PARENT}[[commands]]\nid='user.other'\nname='Other'\nsteps=[{{command='user.unrelated'}}]\n"
        ),
    )?;
    fs::write(data.join("keymaps/user.toml"), F8)?;
    let file = temp.path().join("retained.json");
    let target = file.clone();
    run_config_test(&source, async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            ensure!(ws.command_registry().definition("user.b").is_some());
            open(ws, json!({"command":"user.a"}), w, cx)?;
            input(ws, "tab c d y escape escape f8", w, cx)?;
            ensure!(ws.command_registry().definition("user.b").is_none());
            ensure!(!ws.projects.active().editor.buffer().pinned());
            open(ws, json!({}), w, cx)?;
            input(ws, "tab 1", w, cx)?;
            ws.replace_text_in_range(None, target.to_str().unwrap(), w, cx);
            input(ws, "ctrl-s", w, cx)?;
            Ok(())
        })?
    })?;
    let original = fs::read_to_string(&file)?;
    ensure!(!original.contains("user.unrelated") && !original.contains("user.other"));
    let commands = temp.path().join("profile/data/commands/user.toml");
    let first_export = original.clone();
    let repeat = temp.path().join("again.json");
    run_config_test(temp.path(), async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            preview(ws, &file, w, cx)?;
            ensure!(visible_palette(ws, cx).contains(nanobug::i18n::text("transfer.unknown")));
            input(ws, "ctrl-s", w, cx)?;
            ensure!(
                commands.exists(),
                "retained caller failed to import: {} · {first_export}",
                last_notice(ws)
            );
            input(ws, "escape f8", w, cx)?;
            ensure!(!ws.projects.active().editor.buffer().pinned());
            let saved: toml::Value = toml::from_str(&fs::read_to_string(commands)?)?;
            ensure!(
                saved["missing"].as_array().unwrap().len() == 1
                    && saved["missing"][0].as_str() == Some("user.a")
            );
            Ok(())
        })?
    })?;
    run_config_test(temp.path(), async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            input(ws, "f8", w, cx)?;
            ensure!(!ws.projects.active().editor.buffer().pinned());
            open(ws, json!({}), w, cx)?;
            input(ws, "tab 1", w, cx)?;
            ws.replace_text_in_range(None, repeat.to_str().unwrap(), w, cx);
            input(ws, "ctrl-s 3 enter", w, cx)?;
            ensure!(fs::read_to_string(repeat)? == original);
            ensure!(visible_palette(ws, cx).contains("user.a"));
            input(ws, "enter", w, cx)?;
            ws.replace_text_in_range(None, "buffer.pin", w, cx);
            input(ws, "ctrl-s escape escape f8", w, cx)?;
            ensure!(ws.projects.active().editor.buffer().pinned());
            Ok(())
        })?
    })
}
