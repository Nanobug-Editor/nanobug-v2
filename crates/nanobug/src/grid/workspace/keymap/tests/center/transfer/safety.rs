use super::super::super::palette::capture;
use super::*;

#[test]
#[ignore = "uses native isolated profiles and two project roots"]
fn native_transfer_scoped_preview_and_recovery_keep_project_ownership_and_global_risk() -> Result<()>
{
    let temp = tempfile::tempdir()?;
    let source = temp.path().join("source");
    let source_project = source.join("project");
    let source_data = source.join("profile/data");
    fs::create_dir_all(source_data.join("keymaps/projects"))?;
    fs::create_dir_all(source_data.join("commands/projects"))?;
    fs::create_dir_all(&source_project)?;
    let source_key = sequences::project_key(&source_project);
    fs::write(
        source_data.join("commands/user.toml"),
        "[[commands]]\nid='user.action'\nname='Force'\nsteps=[{command='file.save',args={force={value=true}}}]\n",
    )?;
    fs::write(
        source_data.join("keymaps/user.toml"),
        "[[bindings]]\nkeys='F8'\ncommand='user.action'\n",
    )?;
    fs::write(
        source_data.join("commands/projects").join(&source_key),
        "[[commands]]\nid='user.action'\nname='Local'\nsteps=[{command='buffer.pin'}]\n",
    )?;
    fs::write(
        source_data.join("keymaps/projects").join(&source_key),
        "[[bindings]]\nkeys='F9'\ncommand='buffer.unpin'\n",
    )?;
    let path = temp.path().join("with-project.json");
    let export = path.clone();
    run_config_test(&source, async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            open(ws, json!({}), w, cx)?;
            input(ws, "tab 1", w, cx)?;
            ws.replace_text_in_range(None, export.to_str().unwrap(), w, cx);
            input(ws, "down down enter", w, cx)
        })??;
        capture(handle, app, "transfer-export").await?;
        handle.update(app, |ws, w, cx| input(ws, "ctrl-s", w, cx))?
    })?;
    ensure!(!fs::read_to_string(&path)?.contains(&source_key));

    let data = temp.path().join("profile/data");
    let other = temp.path().join("other");
    fs::create_dir_all(&other)?;
    fs::create_dir_all(data.join("keymaps/projects"))?;
    let other_key = sequences::project_key(&other);
    let other_file = data.join("keymaps/projects").join(&other_key);
    let original = "# other project\r\n[[bindings]]\r\nkeys='F11'\r\ncommand='buffer.pin'\r\n";
    fs::write(&other_file, original)?;
    let key = sequences::project_key(&temp.path().join("project"));
    let paths = [
        data.join("commands/user.toml"),
        data.join("keymaps/user.toml"),
        data.join("commands/projects").join(&key),
        data.join("keymaps/projects").join(&key),
    ];
    run_config_test(temp.path(), async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            preview(ws, &path, w, cx)?;
            let shown = visible_palette(ws, cx);
            ensure!(
                shown.matches(nanobug::i18n::text("transfer.high")).count() == 2,
                "the local override must not hide the global command and binding risk: {shown}"
            );
            ws.open_project(&other, w, cx);
            input(ws, "ctrl-s", w, cx)?;
            ensure!(
                latest_warning(ws, "key_center.changed") && paths.iter().all(|file| !file.exists())
            );
            ensure!(fs::read_to_string(&other_file)? == original);
            input(ws, "escape escape", w, cx)?;
            ensure!(ws.select_tab(0, w, cx));
            preview(ws, &path, w, cx)?;
            input(ws, "ctrl-s escape f8", w, cx)?;
            ensure!(
                ws.projects.active().editor.buffer().pinned()
                    && paths.iter().all(|file| file.is_file()),
                "{}",
                last_notice(ws)
            );
            input(ws, "f9", w, cx)?;
            ensure!(!ws.projects.active().editor.buffer().pinned());
            ensure!(ws.select_tab(1, w, cx));
            ws.projects.active_mut().focus_pane(Focus::Editor);
            input(ws, "f8", w, cx)?;
            ensure!(ws.command_prompt.is_none());
            open(ws, json!({}), w, cx)?;
            input(ws, "tab 4", w, cx)?;
            ensure!(
                latest_warning(ws, "key_center.changed") && paths.iter().all(|file| file.is_file())
            );
            input(ws, "3 enter y enter y escape escape", w, cx)?;
            ensure!(!ws.modal_open(), "{}", last_notice(ws));
            ensure!(ws.select_tab(0, w, cx));
            open(ws, json!({}), w, cx)?;
            input(ws, "tab 4 ctrl-s escape", w, cx)?;
            ensure!(
                paths.iter().all(|file| !file.exists()),
                "{}",
                last_notice(ws)
            );
            ensure!(ws.command_registry().definition("user.action").is_none());
            ensure!(fs::read_to_string(&other_file)? == original);
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_transfer_dynamic_risk_displays_the_result_reference_instead_of_a_default() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let file = exported(
        temp.path(),
        r#"
[[commands]]
id="user.save"
name="From previous result"
steps=[
    {command="buffer.pin", name="pin"},
    {command="file.save",args={force={from="steps.pin"}}}
]
"#,
        "[[bindings]]\nkeys='F8'\ncommand='user.save'\n",
    )?;
    run_config_test(temp.path(), async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            preview(ws, &file, w, cx)?;
            input(ws, "ctrl-s 3 enter", w, cx)?;
            let shown = visible_palette(ws, cx);
            ensure!(
                shown.contains("file.save")
                    && shown.contains("force")
                    && shown.contains("steps.pin")
                    && !shown.contains("forcefalse"),
                "unresolved operation used a misleading default: {shown}"
            );
            ensure!(!ws.projects.active().editor.buffer().pinned() && ws.command_prompt.is_none());
            Ok(())
        })??;
        capture(handle, app, "transfer-dynamic").await
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_transfer_interrupt_prefix_cannot_approve_an_import() -> Result<()> {
    use std::time::{Duration, Instant};
    let temp = tempfile::tempdir()?;
    let file = exported(
        temp.path(),
        "",
        "[[bindings]]\nkeys='F10'\ncommand='file.save'\nargs={force=true}\n",
    )?;
    let keys = temp.path().join("profile/data/keymaps/user.toml");
    run_config_test(temp.path(), async move |handle, app| {
        let (job, row, deadline) = handle.update(app, |ws, w, cx| -> Result<_> {
            let job = background_job(ws);
            super::super::super::fields::session_keys(
                ws,
                json!([
                    {"keys":"F8","modal":"keymap","command":"keymap.control","args":{"action":"confirm"},"timeout_ms":600},
                    {"keys":"F8 F9","modal":"keymap","command":"execution.cancel"}
                ]),
                w,
                cx,
            )?;
            preview(ws, &file, w, cx)?;
            input(ws, "ctrl-s 3 f8", w, cx)?;
            ensure!(visible_palette(ws, cx).contains("F10"));
            let area = ws.palette_area().unwrap();
            let row = ws.metrics.at((area.x + 5) as f32, area.y as f32 + 4.5);
            Ok((job, row, Instant::now() + Duration::from_millis(600)))
        })??;
        let pending = fs::read(&keys)?;
        native_test::click(handle, app, row)?;
        ensure!(
            Instant::now() < deadline
                && handle.update(app, |ws, _, cx| visible_palette(ws, cx).contains("force"))?
        );
        app.background_executor()
            .timer(deadline.saturating_duration_since(Instant::now()) + Duration::from_millis(50))
            .await;
        handle.update(app, |ws, w, cx| -> Result<()> {
            ensure!(
                fs::read(&keys)? == pending,
                "the list shortcut approved an imported binding"
            );
            ensure!(visible_palette(ws, cx).contains("force") && !job.is_cancelled());
            input(ws, "y", w, cx)?;
            ensure!(fs::read(&keys)? != pending);
            ensure!(visible_palette(ws, cx).contains(nanobug::i18n::text("transfer.clean")));
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_transfer_prefix_cannot_approve_a_new_import_review() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let file = exported(
        temp.path(),
        "",
        "[[bindings]]\nkeys='F10'\ncommand='file.save'\nargs={force=true}\n",
    )?;
    let keys = temp.path().join("profile/data/keymaps/user.toml");
    run_config_test(temp.path(), async move |handle, app| {
        let row = handle.update(app, |ws, w, cx| -> Result<_> {
            super::super::super::fields::session_keys(
                ws,
                json!([
                    {"keys":"F8 F9","modal":"keymap","command":"keymap.control","args":{"action":"confirm"}}
                ]),
                w,
                cx,
            )?;
            preview(ws, &file, w, cx)?;
            input(ws, "ctrl-s 3 f8", w, cx)?;
            ensure!(visible_palette(ws, cx).contains("F10") && ws.registered_hint().is_some());
            let area = ws.palette_area().unwrap();
            Ok(ws.metrics.at((area.x + 5) as f32, area.y as f32 + 4.5))
        })??;
        let pending = fs::read(&keys)?;
        native_test::click(handle, app, row)?;
        handle.update(app, |ws, w, cx| -> Result<()> {
            ensure!(visible_palette(ws, cx).contains("force"));
            input(ws, "f9", w, cx)?;
            ensure!(
                fs::read(&keys)? == pending && visible_palette(ws, cx).contains("force"),
                "the list shortcut approved an imported binding"
            );
            input(ws, "f8 f9", w, cx)?;
            ensure!(fs::read(&keys)? != pending);
            ensure!(visible_palette(ws, cx).contains(nanobug::i18n::text("transfer.clean")));
            ensure!(!w.is_window_active() && ws.command_prompt.is_none());
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_transfer_imported_confirmation_key_cannot_consent_to_another_item() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let file = exported(
        temp.path(),
        "",
        r#"
[[bindings]]
keys = "F8"
command = "file.save"
args = {force = true}
[[bindings]]
keys = "Escape"
modal = "keymap"
command = "keymap.control"
args = {action = "confirm"}
"#,
    )?;
    let keys = temp.path().join("profile/data/keymaps/user.toml");
    run_config_test(temp.path(), async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            preview(ws, &file, w, cx)?;
            input(ws, "ctrl-s 3 enter", w, cx)?;
            ensure!(visible_palette(ws, cx).contains("force"));
            let pending = fs::read_to_string(&keys)?;
            input(ws, "escape", w, cx)?;
            ensure!(
                fs::read_to_string(&keys)? == pending,
                "an imported remap turned cancellation into consent"
            );
            ensure!(visible_palette(ws, cx).contains("force"));
            input(ws, "y", w, cx)?;
            let shown = visible_palette(ws, cx);
            ensure!(
                shown.contains("Escape") && shown.contains("keymap.control"),
                "confirmation itself must be reviewed: {shown}"
            );
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_transfer_high_risk_bindings_wait_for_each_user_review_and_still_confirm_on_run()
-> Result<()> {
    let temp = tempfile::tempdir()?;
    let file = exported(
        temp.path(),
        "",
        r#"
[[bindings]]
keys='F8'
command='file.save'
args={force=true}
[[bindings]]
keys='F9'
command='file.save_and_close'
args={force=true}
[[bindings]]
keys='F10'
command='files.trash'
[[bindings]]
keys='F11'
command='picker.external'
[[bindings]]
keys='F12'
command='history.restore_all'
"#,
    )?;
    for n in 0..3 {
        let doc = temp.path().join("project/README.md");
        let keys = temp.path().join("profile/data/keymaps/user.toml");
        let file = file.clone();
        if n == 1 {
            fs::write(&keys, fs::read_to_string(&keys)?.replace("F8", "F7"))?
        }
        if n == 2 {
            let before = fs::read_to_string(&keys)?;
            ensure!(before.contains("force = true"));
            fs::write(
                &keys,
                before.replacen("force = true", "force = true\npath = 'other.md'", 1),
            )?;
        }
        run_config_test(temp.path(), async move |handle, app| {
            if n == 0 {
                handle.update(app, |ws, w, cx| -> Result<()> {
                    preview(ws, &file, w, cx)?;
                    let shown = visible_palette(ws, cx);
                    ensure!(
                        shown.matches(nanobug::i18n::text("transfer.high")).count() >= 5,
                        "dangerous import not identified: {shown}"
                    );
                    input(ws, "ctrl-s escape x f8", w, cx)?;
                    ensure!(
                        ws.command_prompt.is_none() && fs::read_to_string(&doc)? == "abcd",
                        "import bypassed disabled state"
                    );
                    open(ws, json!({}), w, cx)?;
                    input(ws, "tab 3", w, cx)?;
                    let shown = visible_palette(ws, cx);
                    ensure!(
                        shown.contains("F8")
                            && shown.contains("picker.external")
                            && shown.contains("files.trash")
                            && shown.contains("history.restore_all"),
                        "{shown}"
                    );
                    Ok(())
                })??;
                capture(handle, app, "transfer-pending").await?;
                handle.update(app, |ws, w, cx| -> Result<()> {
                    input(ws, "enter", w, cx)?;
                    ensure!(
                        visible_palette(ws, cx).contains("force"),
                        "reason not displayed"
                    );
                    let call = Call::user(Source::Keyboard).macro_playback();
                    let result = ws
                        .execute_command("keymap.control", json!({"action":"confirm"}), call, w, cx)
                        .into_ready()
                        .unwrap();
                    ensure!(result.is_err(), "macro approved risk");
                    Ok(())
                })??;
                capture(handle, app, "transfer-risk").await?;
                handle.update(app, |ws, w, cx| -> Result<()> {
                    input(ws, "y escape escape f9", w, cx)?;
                    ensure!(
                        !ws.modal_open() && ws.command_prompt.is_none(),
                        "one decision approved another binding"
                    );
                    Ok(())
                })??;
            }
            handle.update(app, |ws, w, cx| -> Result<()> {
                input(ws, if n == 0 { "f8" } else { "x f7" }, w, cx)?;
                ensure!(
                    ws.command_prompt.is_some() == (n < 2),
                    "incorrect review after rebind / option change at {n}: {}",
                    last_notice(ws)
                );
                ensure!(fs::read_to_string(&doc)? == "abcd");
                ensure!(!doc.with_file_name("other.md").exists());
                if n < 2 {
                    input(ws, "escape", w, cx)?;
                }
                Ok(())
            })?
        })?;
    }
    Ok(())
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_transfer_nested_imports_recheck_effective_project_operations_before_any_step()
-> Result<()> {
    let temp = tempfile::tempdir()?;
    let graph = r#"
[[commands]]
id="user.write"
name="Save"
steps=[{command="file.save",args={force={value=true}}}]
[[commands]]
id="user.parent"
name="Run"
steps=[{command="buffer.pin",args={pinned={value=true}}},{command="user.write"}]
"#;
    let file = exported(
        temp.path(),
        graph,
        "[[bindings]]\nkeys='F8'\ncommand='user.parent'\n",
    )?;
    let commands = temp.path().join("profile/data/commands");
    let owner = sequences::project_key(&temp.path().join("project"));
    for n in 0..4 {
        let file = file.clone();
        if n == 1 {
            let path = commands.join("user.toml");
            fs::write(
                &path,
                fs::read_to_string(&path)?.replace("Save", "Changed caption"),
            )?;
        }
        if n == 2 {
            fs::create_dir_all(commands.join("projects"))?;
            fs::write(
                commands.join("projects").join(&owner),
                r#"
[[commands]]
id="user.write"
name="Save"
steps=[{command="file.save",args={force={value=true},path={value="different.md"}}}]
"#,
            )?;
        }
        if n == 3 {
            fs::write(commands.join("projects").join(&owner), "")?;
        }
        run_config_test(temp.path(), async move |handle, app| {
            handle.update(app, |ws, w, cx| -> Result<()> {
                if n == 0 {
                    preview(ws, &file, w, cx)?;
                    let shown = visible_palette(ws, cx);
                    ensure!(
                        shown.matches(nanobug::i18n::text("transfer.high")).count() == 3,
                        "expected command and binding reviews: {shown}"
                    );
                    input(ws, "ctrl-s escape", w, cx)?;
                    ensure!(
                        !ws.modal_open(),
                        "nested import failed: {}",
                        last_notice(ws)
                    );
                }
                if n == 0 || n == 2 {
                    let result = ws
                        .execute_command(
                            "user.parent",
                            json!({}),
                            Call::user(Source::Keyboard),
                            w,
                            cx,
                        )
                        .into_ready();
                    ensure!(
                        matches!(result, Some(Err(_))) && ws.command_prompt.is_none(),
                        "blocked command accepted"
                    );
                    input(ws, "f8", w, cx)?;
                    ensure!(
                        !ws.projects.active().editor.buffer().pinned()
                            && ws.command_prompt.is_none(),
                        "blocked import ran a step"
                    );
                    ensure!(
                        !ws.modal_open(),
                        "unexpected modal before review {n}: {}",
                        last_notice(ws)
                    );
                    open(ws, json!({}), w, cx)?;
                    input(ws, "tab 3 down enter", w, cx)?;
                    let shown = visible_palette(ws, cx);
                    ensure!(
                        shown.contains("file.save") && shown.contains("force"),
                        "no actual nested operation: {shown}"
                    );
                    if n == 2 {
                        ensure!(
                            shown.contains("different.md"),
                            "effective parameters not shown: {shown}"
                        );
                        return Ok(());
                    }
                    input(ws, "y enter y enter y escape escape", w, cx)?;
                }
                input(ws, "f8", w, cx)?;
                ensure!(
                    ws.command_prompt.is_some(),
                    "approved command not enabled in run {n}: {}",
                    last_notice(ws)
                );
                input(ws, "escape", w, cx)?;
                Ok(())
            })?
        })?;
    }
    Ok(())
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_transfer_scrubs_private_result_fallbacks_through_nested_commands() -> Result<()> {
    const OLD: &str = "private-nested-fallback";
    let temp = tempfile::tempdir()?;
    let file = exported(
        temp.path(),
        r#"
[[commands]]
id="user.child"
name="Child"
inputs=[{name="token",kind={sensitive={inner="string",permission="account.read"}},required=true}]
steps=[{command="buffer.pin"}]
output={token={from="input.token"}, flag={value=true}}
[[commands]]
id="user.parent"
name="Parent"
inputs=[{name="token",kind={sensitive={inner="string",permission="account.read"}},required=true}]
steps=[{command="user.child",name="child",args={token={from="input.token"}}}]
output={alias={from="steps.child.token"}, flag={from="steps.child.flag",fallback={value=false}}}
"#,
        "[[bindings]]\nkeys='F8'\ncommand='user.parent'\n",
    )?;
    let mut bundle: serde_json::Value = serde_json::from_slice(&fs::read(&file)?)?;
    let parent = bundle["global"]["commands"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|c| c["id"] == "user.parent")
        .unwrap();
    parent["output"]["alias"]["fallback"] = json!({"value":OLD});
    fs::write(&file, serde_json::to_vec(&bundle)?)?;
    let dest = temp.path().join("profile/data/commands/user.toml");
    run_config_test(temp.path(), async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            preview(ws, &file, w, cx)?;
            input(ws, "ctrl-s", w, cx)?;
            ensure!(
                dest.is_file(),
                "nested protected fallback blocked import: {}",
                last_notice(ws)
            );
            let text = fs::read_to_string(&dest)?;
            ensure!(!text.contains(OLD));
            let saved: toml::Value = toml::from_str(&text)?;
            let parent = saved["commands"]
                .as_array()
                .unwrap()
                .iter()
                .find(|c| c["id"].as_str() == Some("user.parent"))
                .unwrap();
            let output = &parent["output"];
            ensure!(output["alias"]["from"].as_str() == Some("steps.child.token"));
            ensure!(output["alias"].get("fallback").is_none());
            ensure!(output["flag"]["fallback"]["value"].as_bool() == Some(false));
            ensure!(!ws.projects.active().editor.buffer().pinned());
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_transfer_sensitive_input_is_relinked_on_device_and_never_serialized() -> Result<()> {
    const OLD: &str = "old-token-for-discard";
    const NEW: &str = "仅本次输入";
    let temp = tempfile::tempdir()?;
    let file = exported(
        temp.path(),
        r#"
[[commands]]
id="user.auth"
name="Local prompt"
inputs=[{name="token",kind={sensitive={inner="string",permission="account.read"}},required=true}]
steps=[{command="buffer.pin",args={pinned={value=true}}}]
"#,
        "[[bindings]]\nkeys='F8'\ncommand='user.auth'\n",
    )?;
    let mut bundle: serde_json::Value = serde_json::from_slice(&fs::read(&file)?)?;
    bundle["global"]["commands"][0]["inputs"][0]["default"] = json!(OLD);
    bundle["global"]["commands"][0]["output"] = json!({
        "token":{"from":"input.token","fallback":{"value":OLD}}
    });
    bundle["global"]["bindings"][0]["args"] = json!({"token":OLD});
    fs::write(&file, serde_json::to_vec(&bundle)?)?;
    let destination = temp.path().join("portable.json");
    let data = temp.path().join("profile/data");
    run_config_test(temp.path(), async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            preview(ws, &file, w, cx)?;
            let shown = visible_palette(ws, cx);
            ensure!(
                shown.contains("user.auth") && !shown.contains(OLD),
                "unable to discard foreign credential"
            );
            input(ws, "enter", w, cx)?;
            ensure!(
                !visible_palette(ws, cx).contains(OLD),
                "private fallback shown in comparison"
            );
            input(ws, "escape ctrl-s escape f8", w, cx)?;
            ensure!(!ws.modal_open() && !ws.projects.active().editor.buffer().pinned());
            open(ws, json!({}), w, cx)?;
            input(ws, "tab 3 enter", w, cx)?;
            let shown = visible_palette(ws, cx);
            ensure!(shown.contains("token") && !shown.contains(OLD));
            Ok(())
        })??;
        capture(handle, app, "transfer-link").await?;
        handle.update(app, |ws, w, cx| -> Result<()> {
            input(ws, "y enter y escape escape f8", w, cx)?;
            ensure!(ws.command_prompt.is_some() && ws.accepts_native_text());
            ws.replace_text_in_range(None, NEW, w, cx);
            let labels = (0..ws.command_prompt_area().unwrap().h)
                .flat_map(|row| ws.popup_panel.read(cx).row_labels(row))
                .collect::<String>();
            ensure!(!labels.contains(NEW) && labels.contains("•••"));
            ensure!(
                labels.matches("user.auth").count() == 1 && labels.contains("Local prompt"),
                "a protected prompt should show its real ID and distinct display name"
            );
            Ok(())
        })??;
        capture(handle, app, "transfer-masked").await?;
        handle.update(app, |ws, w, cx| -> Result<()> {
            input(ws, "enter", w, cx)?;
            ensure!(ws.projects.active().editor.buffer().pinned());
            open(ws, json!({}), w, cx)?;
            input(ws, "tab 1", w, cx)?;
            ws.replace_text_in_range(None, destination.to_str().unwrap(), w, cx);
            input(ws, "ctrl-s", w, cx)?;
            for path in [
                &destination,
                &data.join("keymaps/user.toml"),
                &data.join("commands/user.toml"),
            ] {
                let raw = fs::read_to_string(path)?;
                ensure!(!raw.contains(NEW) && !raw.contains(OLD));
            }
            let portable = fs::read_to_string(destination)?;
            ensure!(portable.contains("input.token") && !portable.contains("import_review"));
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_transfer_missing_plugin_stays_dormant_until_manually_repaired_after_restart() -> Result<()>
{
    let temp = tempfile::tempdir()?;
    let unknown = format!("{}.missing", "a".repeat(64));
    let file = exported(
        temp.path(),
        &format!(
            r#"
[[commands]]
id="user.repair"
name="Missing step"
steps=[{{command="buffer.pin",args={{pinned={{value=true}}}}}},{{command="{unknown}"}}]
"#
        ),
        &format!(
            "[[bindings]]\nkeys='F8'\ncommand='{unknown}'\n[[bindings]]\nkeys='F9'\ncommand='user.repair'\n"
        ),
    )?;
    const OLD: &str = "do-not-copy-this-token";
    let mut bundle: serde_json::Value = serde_json::from_slice(&fs::read(&file)?)?;
    bundle["global"]["bindings"][0]["args"] = json!({"opaque":OLD});
    bundle["global"]["commands"][0]["steps"][1]["args"] = json!({"opaque":{"value":OLD}});
    fs::write(&file, serde_json::to_vec(&bundle)?)?;
    for n in 0..3 {
        let file = file.clone();
        let unknown = unknown.clone();
        let data = temp.path().join("profile/data");
        run_config_test(temp.path(), async move |handle, app| {
            handle.update(app, |ws, w, cx| -> Result<()> {
                if n == 0 {
                    preview(ws, &file, w, cx)?;
                    ensure!(
                        visible_palette(ws, cx).contains(nanobug::i18n::text("transfer.unknown"))
                    );
                    input(ws, "ctrl-s escape", w, cx)?;
                }
                ensure!(ws.command_registry().definition(&unknown).is_none());
                if n < 2 {
                    input(ws, "f9 f8", w, cx)?;
                    ensure!(
                        ws.command_prompt.is_none()
                            && !ws.projects.active().editor.buffer().pinned(),
                        "partial operation ran"
                    );
                    for path in [
                        data.join("keymaps/user.toml"),
                        data.join("commands/user.toml"),
                    ] {
                        let raw = fs::read_to_string(path)?;
                        ensure!(raw.contains(&unknown) && !raw.contains(OLD));
                    }
                }
                if n == 1 {
                    open(ws, json!({}), w, cx)?;
                    input(ws, "tab 3 enter", w, cx)?;
                    let shown = visible_palette(ws, cx);
                    ensure!(
                        shown.contains(".missing") && !shown.contains(OLD),
                        "missing step not identified"
                    );
                }
                Ok(())
            })??;
            if n == 1 {
                capture(handle, app, "transfer-missing").await?;
                handle.update(app, |ws, w, cx| -> Result<()> {
                    input(ws, "enter", w, cx)?;
                    ensure!(ws.accepts_native_text(), "no repair field");
                    ws.replace_text_in_range(None, "buffer.pin", w, cx);
                    Ok(())
                })??;
                capture(handle, app, "transfer-repair").await?;
                handle.update(app, |ws, w, cx| -> Result<()> {
                    input(ws, "ctrl-s enter enter", w, cx)?;
                    ensure!(
                        ws.accepts_native_text(),
                        "no repair for direct binding: {}",
                        visible_palette(ws, cx)
                    );
                    ws.replace_text_in_range(None, "buffer.unpin", w, cx);
                    input(ws, "ctrl-s escape escape", w, cx)?;
                    ensure!(!ws.modal_open() && !ws.projects.active().editor.buffer().pinned());
                    Ok(())
                })??;
            }
            if n > 0 {
                handle.update(app, |ws, w, cx| -> Result<()> {
                    input(ws, "f9", w, cx)?;
                    ensure!(
                        ws.projects.active().editor.buffer().pinned(),
                        "replacement unavailable"
                    );
                    input(ws, "f8", w, cx)?;
                    ensure!(!ws.projects.active().editor.buffer().pinned());
                    Ok(())
                })??;
            }
            Ok(())
        })?;
    }
    Ok(())
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_transfer_reassesses_conflict_decisions_and_refuses_stale_files_or_forged_approvals()
-> Result<()> {
    let temp = tempfile::tempdir()?;
    let file = exported(
        temp.path(),
        r#"
[[commands]]
id="user.operation"
name="Operation"
steps=[{command="file.save",args={force={value=true}}}]
"#,
        "[[bindings]]\nkeys='F8'\ncommand='user.operation'\n",
    )?;
    let data = temp.path().join("profile/data");
    fs::create_dir_all(data.join("commands"))?;
    let path = data.join("commands/user.toml");
    let local =
        "[[commands]]\nid='user.operation'\nname='Operation'\nsteps=[{command='buffer.pin'}]\n";
    fs::write(&path, local)?;
    run_config_test(temp.path(), async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            preview(ws, &file, w, cx)?;
            let count = |ws: &Workspace, cx: &Context<Workspace>| {
                visible_palette(ws, cx)
                    .matches(nanobug::i18n::text("transfer.high"))
                    .count()
            };
            ensure!(
                count(ws, cx) == 1,
                "preview must flag the incoming operation but keep the local binding target"
            );
            input(ws, "enter down enter", w, cx)?;
            ensure!(
                count(ws, cx) == 2,
                "replacing the target must flag both command and binding"
            );
            input(ws, "enter enter", w, cx)?;
            ensure!(count(ws, cx) == 1);
            input(ws, "m down down enter", w, cx)?;
            ensure!(count(ws, cx) == 2);
            let edited = format!("# a concurrent edit\n{local}");
            fs::write(&path, &edited)?;
            input(ws, "ctrl-s", w, cx)?;
            ensure!(
                ws.modal_open() && latest_warning(ws, "key_center.changed"),
                "draft open={} message={}",
                ws.modal_open(),
                last_notice(ws)
            );
            ensure!(
                fs::read_to_string(&path)? == edited && !data.join("keymaps/user.toml").exists()
            );
            ensure!(!data.join("backups/shortcut-import/last.toml").exists());
            input(ws, "escape escape", w, cx)?;
            let mut bundle: serde_json::Value = serde_json::from_slice(&fs::read(&file)?)?;
            bundle["global"]["bindings"][0]["import_review"] = json!("already_approved");
            fs::write(&file, serde_json::to_vec(&bundle)?)?;
            open(ws, json!({}), w, cx)?;
            input(ws, "tab 2", w, cx)?;
            ws.replace_text_in_range(None, file.to_str().unwrap(), w, cx);
            input(ws, "ctrl-s", w, cx)?;
            ensure!(
                latest_warning(ws, "transfer.invalid"),
                "{}",
                last_notice(ws)
            );
            ensure!(!data.join("keymaps/user.toml").exists());
            Ok(())
        })?
    })
}
