use super::*;

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_sequences_project_shadow_is_local_and_global_cannot_depend_on_it() -> Result<()> {
    use sha2::{Digest, Sha256};
    let temp = tempfile::tempdir()?;
    let project = nanobug::filesystem::normalized_path(&temp.path().join("project"));
    let second = temp.path().join("second");
    fs::create_dir(&second)?;
    let hash = Sha256::digest(project.as_os_str().as_encoded_bytes());
    let folder = temp.path().join("profile/data/commands");
    fs::create_dir_all(folder.join("projects"))?;
    let global = folder.join("user.toml");
    let local = folder.join(format!("projects/{hash:x}.toml"));
    fs::write(
        &global,
        r#"
[[commands]]
id = 'user.action'
name = 'Default'
steps = [{command='buffer.unpin'}]
[[commands]]
id = 'user.shared'
name = 'Shared'
steps = [{command='buffer.pin'}]
"#,
    )?;
    fs::write(
        &local,
        r#"
[[commands]]
id = 'user.local'
name = 'Local'
steps = [{command='user.shared'}]
[[commands]]
id = 'user.action'
name = 'Override'
steps = [{command='user.local'}]
"#,
    )?;
    run_config_test(temp.path(), async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            ws.execute_command("user.action", json!({}), Call::user(Source::Menu), w, cx)
                .into_ready()
                .unwrap()?;
            ensure!(
                ws.projects.active().editor.buffer().pinned(),
                "project override did not run"
            );
            ws.open_project(&second, w, cx);
            ensure!(ws.command_registry().definition("user.local").is_none());
            ensure!(
                ws.command_registry()
                    .definition("user.action")
                    .unwrap()
                    .name
                    == "Default"
            );
            ensure!(ws.select_tab(0, w, cx));
            ensure!(
                ws.command_registry()
                    .definition("user.action")
                    .unwrap()
                    .name
                    == "Override"
            );
            Ok(())
        })??;
        let inaccessible = format!(
            "{}\n[[commands]]\nid='user.bad'\nname='Bad'\nsteps=[{{command='user.local'}}]\n",
            fs::read_to_string(&global)?
        );
        fs::write(&global, inaccessible)?;
        for _ in 0..100 {
            app.background_executor()
                .timer(Duration::from_millis(30))
                .await;
            if handle.update(app, |ws, _, _| last_notice(ws).contains("user.toml:"))? {
                break;
            }
        }
        handle.update(app, |ws, w, cx| -> Result<()> {
            ensure!(last_notice(ws).contains("user.toml:"));
            ensure!(ws.command_registry().definition("user.bad").is_none());
            ensure!(
                ws.command_registry()
                    .definition("user.action")
                    .unwrap()
                    .name
                    == "Override"
            );
            fs::write(&local, "broken = ")?;
            ensure!(ws.select_tab(1, w, cx));
            ensure!(
                ws.command_registry().definition("user.local").is_none(),
                "old project leaked into new one"
            );
            ensure!(ws.select_tab(0, w, cx));
            ensure!(
                ws.command_registry()
                    .definition("user.action")
                    .unwrap()
                    .name
                    == "Override",
                "lost last working project version"
            );
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_sequences_project_promotion_and_execution_do_not_cross_scope_boundaries() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let data = temp.path().join("profile/data");
    fs::create_dir_all(data.join("commands/projects"))?;
    let local = data
        .join("commands/projects")
        .join(project_key(&temp.path().join("project")));
    let global = data.join("commands/user.toml");
    let source = r#"
[[commands]]
id="user.child"
name="Project command"
steps=[{command="user.only_here"}]
[[commands]]
id="user.only_here"
name="Local"
steps=[{command="buffer.pin"}]
[[commands]]
id="user.shadow"
name="Override"
steps=[{command="buffer.pin"}]
"#;
    let base = "[[commands]]\nid='user.shadow'\nname='Shared'\nsteps=[{command='buffer.unpin'}]\n";
    fs::write(&local, source)?;
    fs::write(&global, base)?;
    run_config_test(temp.path(), async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            open(ws, json!({"command":"user.child"}), w, cx)?;
            input(ws, "tab c j up up h", w, cx)?;
            ensure!(fs::read_to_string(&global)? == base && fs::read_to_string(&local)? == source);
            ensure!(
                last_notice(ws).contains("unknown_command"),
                "{}",
                last_notice(ws)
            );
            input(ws, "g e", w, cx)?;
            ensure!(
                ws.modal_open() && !ws.projects.active().editor.buffer().pinned(),
                "global Run dispatched a project override"
            );
            input(ws, "escape escape", w, cx)?;
            ws.open_start_tab(w, cx);
            ensure!(ws.command_registry().definition("user.only_here").is_none());
            ensure!(
                ws.command_registry()
                    .definition("user.shadow")
                    .is_some_and(|d| d.name == "Shared")
            );
            open(ws, json!({"command":"user.shadow"}), w, cx)?;
            input(ws, "tab c j z", w, cx)?;
            ensure!(
                !ws.accepts_native_text(),
                "project command draft opened with no active project"
            );
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_sequences_global_editor_uses_global_contract_and_project_switch_guards_unsaved_drafts()
-> Result<()> {
    let temp = tempfile::tempdir()?;
    let data = temp.path().join("profile/data");
    fs::create_dir_all(data.join("commands/projects"))?;
    let other = temp.path().join("other");
    fs::create_dir(&other)?;
    let local = data
        .join("commands/projects")
        .join(project_key(&temp.path().join("project")));
    let next = data.join("commands/projects").join(project_key(&other));
    let source = "[[commands]]\nid='user.same'\nname='Local version'\ninputs=[{name='folder',kind='string',required=false}]\nsteps=[{command='buffer.pin'}]\n";
    fs::write(&local, source)?;
    fs::write(
        data.join("commands/user.toml"),
        source
            .replace("folder", "caption")
            .replace("Local version", "Global version"),
    )?;
    run_config_test(temp.path(), async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            open(ws, json!({"command":"user.same"}), w, cx)?;
            input(ws, "tab c j enter down enter", w, cx)?;
            ws.replace_text_in_range(None, "Unsaved", w, cx);
            input(ws, "enter", w, cx)?;
            ensure!(
                visible_palette(ws, cx).contains("Unsaved"),
                "draft not opened: {} · {}",
                last_notice(ws),
                visible_palette(ws, cx)
            );
            ws.open_project(&other, w, cx);
            input(ws, "ctrl-s", w, cx)?;
            ensure!(
                !next.exists() && fs::read_to_string(&local)? == source,
                "cross-project draft escaped"
            );
            ensure!(
                visible_palette(ws, cx).contains("Unsaved"),
                "draft lost: {}",
                visible_palette(ws, cx)
            );
            input(ws, "escape escape escape", w, cx)?;
            ensure!(ws.select_tab(0, w, cx));
            open(ws, json!({"command":"user.same"}), w, cx)?;
            input(ws, "tab c n", w, cx)?;
            ws.replace_text_in_range(None, "caller", w, cx);
            input(ws, "enter a", w, cx)?;
            ws.replace_text_in_range(None, "user.same", w, cx);
            let picker = visible_palette(ws, cx);
            input(ws, "enter", w, cx)?;
            let editor = visible_palette(ws, cx);
            ensure!(
                picker.contains("Global version")
                    && editor.contains("caption")
                    && !editor.contains("folder"),
                "wrong command schema: {picker} · {editor}"
            );
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_sequences_missing_global_dependencies_never_resolve_to_project_only_commands()
-> Result<()> {
    use nanobug::i18n::text;

    let temp = tempfile::tempdir()?;
    let data = temp.path().join("profile/data/commands");
    let keys = temp.path().join("profile/data/keymaps/user.toml");
    fs::create_dir_all(keys.parent().unwrap())?;
    let binding = "[[bindings]]\nkeys='F8'\ncommand='user.old'\n";
    fs::write(&keys, binding)?;
    fs::create_dir_all(data.join("projects"))?;
    let local = data
        .join("projects")
        .join(project_key(&temp.path().join("project")));
    fs::write(
        data.join("user.toml"),
        "missing=['user.old']\n[[commands]]\nid='user.parent'\nname='Unresolved'\nsteps=[{command='user.old'}]\n",
    )?;
    fs::write(
        &local,
        "[[commands]]\nid='user.old'\nname='Local only'\nsteps=[{command='buffer.pin'}]\n",
    )?;
    run_config_test(temp.path(), async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            ensure!(ws.command_registry().definition("user.old").is_some());
            ensure!(
                ws.command_registry().definition("user.parent").is_none(),
                "a project-only command reactivated a global caller"
            );
            input(ws, "f8", w, cx)?;
            ensure!(ws.projects.active().editor.buffer().pinned());
            open(ws, json!({"command":"user.old"}), w, cx)?;
            input(ws, "tab c j d", w, cx)?;
            let review = visible_palette(ws, cx);
            let keep = text("composites.keep")
                .split("(&")
                .next()
                .unwrap()
                .trim_end();
            ensure!(
                review.contains("F8")
                    && review.contains(text("composites.inherited"))
                    && review.contains(keep)
                    && !review.contains("user.parent"),
                "the key becomes unresolved but the global caller was never active: {review}"
            );
            input(ws, "y escape escape", w, cx)?;
            ensure!(fs::read_to_string(&keys)? == binding);
            ensure!(ws.command_registry().definition("user.old").is_none());
            ensure!(ws.command_registry().definition("user.parent").is_none());
            Ok(())
        })?
    })
}
