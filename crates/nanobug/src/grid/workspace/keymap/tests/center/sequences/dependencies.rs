use super::*;

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_sequences_project_removal_previews_inherited_calls_without_editing_them() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let data = temp.path().join("profile/data");
    fs::create_dir_all(data.join("commands/projects"))?;
    fs::create_dir_all(data.join("keymaps"))?;
    let project = data
        .join("commands/projects")
        .join(project_key(&temp.path().join("project")));
    let global = data.join("commands/user.toml");
    let keys = data.join("keymaps/user.toml");
    let commands = r#"
[[commands]]
id='user.a'
name='Default'
steps=[{command='buffer.unpin'}]
[[commands]]
id='user.b'
name='Parent'
steps=[{command='user.a'}]
"#;
    let bindings = "[[bindings]]\nkeys='F8'\ncommand='user.a'\n";
    let local = "[[commands]]\nid='user.a'\nname='Local'\nsteps=[{command='buffer.pin'}]\n";
    fs::write(&global, commands)?;
    fs::write(&keys, bindings)?;
    fs::write(&project, local)?;
    run_config_test(temp.path(), async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            let run =
                |ws: &mut Workspace, id: &str, w: &mut Window, cx: &mut Context<Workspace>| {
                    ws.execute_command(id, json!({}), Call::user(Source::Menu), w, cx)
                        .into_ready()
                        .unwrap()
                };
            input(ws, "f8", w, cx)?;
            ensure!(ws.projects.active().editor.buffer().pinned());
            run(ws, "buffer.unpin", w, cx)?;
            run(ws, "user.b", w, cx)?;
            ensure!(ws.projects.active().editor.buffer().pinned());
            open(ws, json!({"command":"user.a"}), w, cx)?;
            input(ws, "tab c j d", w, cx)?;
            let review = visible_palette(ws, cx);
            ensure!(
                review.contains("F8")
                    && review.contains("user.b")
                    && review.contains(nanobug::i18n::text("composites.inherited")),
                "inherited binding and caller missing from project review: {review}"
            );
            input(ws, "w u", w, cx)?;
            ensure!(
                visible_palette(ws, cx) == review,
                "inherited links were editable"
            );
            input(ws, "escape", w, cx)?;
            ensure!(fs::read_to_string(&project)? == local);
            input(ws, "d y escape escape f8", w, cx)?;
            ensure!(!ws.projects.active().editor.buffer().pinned());
            run(ws, "buffer.pin", w, cx)?;
            run(ws, "user.b", w, cx)?;
            ensure!(!ws.projects.active().editor.buffer().pinned());
            ensure!(
                fs::read_to_string(&global)? == commands && fs::read_to_string(&keys)? == bindings
            );
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_sequences_removal_previews_callers_restored_by_dropping_a_broken_override() -> Result<()>
{
    let temp = tempfile::tempdir()?;
    let commands = temp.path().join("profile/data/commands");
    fs::create_dir_all(commands.join("projects"))?;
    fs::write(commands.join("user.toml"), GRAPH)?;
    fs::write(
        commands
            .join("projects")
            .join(project_key(&temp.path().join("project"))),
        "missing=['user.gone']\n[[commands]]\nid='user.old'\nname='Broken'\nsteps=[{command='user.gone'}]\n",
    )?;
    run_config_test(temp.path(), async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            ensure!(ws.command_registry().definition("user.caller").is_none());
            open(ws, json!({}), w, cx)?;
            input(ws, "tab c j d", w, cx)?;
            let review = visible_palette(ws, cx);
            input(ws, "y escape escape", w, cx)?;
            ws.execute_command("user.caller", json!({}), Call::user(Source::Menu), w, cx)
                .into_ready()
                .unwrap()?;
            ensure!(ws.projects.active().editor.buffer().pinned());
            ensure!(
                review.contains("user.caller") && review.contains("user.cycle"),
                "global callers became available without being listed: {review}"
            );
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_sequences_project_edits_only_its_own_links_in_a_mixed_review() -> Result<()> {
    use nanobug::i18n::text;

    let temp = tempfile::tempdir()?;
    let data = temp.path().join("profile/data");
    for folder in ["commands/projects", "keymaps/projects", "keymaps/profiles"] {
        fs::create_dir_all(data.join(folder))?;
    }
    let other = temp.path().join("second");
    fs::create_dir(&other)?;
    let project = project_key(&temp.path().join("project"));
    let commands = r#"
missing=['user.missing']
[[commands]]
id='user.a'
name='Default'
steps=[{command='buffer.unpin'}]
[[commands]]
id='user.shadow'
name='Hidden parent'
steps=[{command='user.a'}]
[[commands]]
id='user.broken'
name='Missing dependency'
steps=[{command='user.a'},{command='user.missing'}]
"#;
    let local = r#"
[[commands]]
id='user.a'
name='Local'
steps=[{command='buffer.pin'}]
[[commands]]
id='user.shadow'
name='Project replacement'
steps=[{command='buffer.pin'}]
[[commands]]
id='user.parent'
name='Local parent'
steps=[{command='user.a'}]
"#;
    let binding = "[[bindings]]\nkeys='F8'\ncommand='user.a'\n";
    let files = [
        (data.join("commands/user.toml"), commands.to_owned()),
        (
            data.join("commands/projects").join(project_key(&other)),
            local.to_owned(),
        ),
        (data.join("keymaps/user.toml"), binding.to_owned()),
        (
            data.join("keymaps/profiles/demo.toml"),
            binding.replace("F8", "F10"),
        ),
        (
            data.join("keymaps/profiles/idle.toml"),
            binding.replace("F8", "F11"),
        ),
    ];
    for (path, text) in &files {
        fs::write(path, text)?;
    }
    let definition = data.join("commands/projects").join(&project);
    let keys = data.join("keymaps/projects").join(&project);
    for replace in [true, false] {
        fs::write(&definition, local)?;
        fs::write(
            &keys,
            format!("profile='demo'\n{}", binding.replace("F8", "F9")),
        )?;
        let other = other.clone();
        run_config_test(temp.path(), async move |handle, app| {
            handle.update(app, |ws, w, cx| -> Result<()> {
                ws.execute_command(
                    "keymap.edit",
                    json!({"scope":"session", "binding":{"keys":"F7","command":"user.a"}}),
                    Call::user(Source::Menu),
                    w,
                    cx,
                )
                .into_ready()
                .unwrap()?;
                ws.open_project(&other, w, cx);
                ws.projects.active_mut().focus_pane(Focus::Editor);
                input(ws, "f7", w, cx)?;
                ensure!(ws.projects.active().editor.buffer().pinned());
                ws.execute_command("buffer.unpin", json!({}), Call::user(Source::Menu), w, cx)
                    .into_ready()
                    .unwrap()?;
                ensure!(ws.select_tab(0, w, cx));
                input(ws, "f10", w, cx)?;
                ensure!(ws.projects.active().editor.buffer().pinned());
                open(ws, json!({"command":"user.a"}), w, cx)?;
                input(ws, "tab c j d", w, cx)?;
                let review = visible_palette(ws, cx);
                let session = format!(
                    "{} · {}",
                    text("composites.inherited"),
                    text("diagnosis.session")
                );
                ensure!(
                    ["F7", "F8", "F9", "F10", "demo", "user.parent"]
                        .iter()
                        .all(|id| review.contains(id))
                        && review.contains(&session)
                        && ["F11", "user.shadow", "user.broken"]
                            .iter()
                            .all(|id| !review.contains(id)),
                    "wrong inherited references for current project: {review}"
                );
                Ok(())
            })??;
            if replace {
                capture(handle, app, "inherited").await?;
            }
            handle.update(app, |ws, w, cx| -> Result<()> {
                input(ws, if replace { "w enter" } else { "u" }, w, cx)?;
                input(ws, "escape escape f10", w, cx)?;
                ensure!(!ws.projects.active().editor.buffer().pinned());
                input(ws, "f9", w, cx)?;
                ensure!(ws.projects.active().editor.buffer().pinned() == replace);
                input(ws, "f8", w, cx)?;
                ensure!(!ws.projects.active().editor.buffer().pinned());
                ws.execute_command("user.parent", json!({}), Call::user(Source::Menu), w, cx)
                    .into_ready()
                    .unwrap()?;
                ensure!(ws.projects.active().editor.buffer().pinned() == replace);
                input(ws, "f7", w, cx)?;
                ensure!(
                    !ws.projects.active().editor.buffer().pinned(),
                    "session F7 should return to the global user.a after replacement"
                );
                ensure!(ws.select_tab(1, w, cx));
                input(ws, "f7", w, cx)?;
                ensure!(
                    ws.projects.active().editor.buffer().pinned(),
                    "project removal rewrote session F7 in another project (replace={replace})"
                );
                ws.execute_command("buffer.unpin", json!({}), Call::user(Source::Menu), w, cx)
                    .into_ready()
                    .unwrap()?;
                input(ws, "f8", w, cx)?;
                ensure!(ws.projects.active().editor.buffer().pinned());
                Ok(())
            })?
        })?;
        for (path, original) in &files {
            ensure!(
                fs::read_to_string(path)? == *original,
                "changed {}",
                path.display()
            );
        }
    }
    Ok(())
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_sequences_delete_reviews_all_scopes_and_rewrites_only_compatible_references() -> Result<()>
{
    let temp = tempfile::tempdir()?;
    let data = temp.path().join("profile/data");
    for folder in ["commands/projects", "keymaps/projects", "keymaps/profiles"] {
        fs::create_dir_all(data.join(folder))?;
    }
    let second = temp.path().join("second");
    fs::create_dir(&second)?;
    let hash = project_key(&second);
    let shadow = project_key(&temp.path().join("unopened"));
    let global = data.join("commands/user.toml");
    let keys = data.join("keymaps/user.toml");
    let caller = "[[commands]]\nid='user.second'\nname='Project parent'\nsteps=[{command='user.old',args={lock={value=true}}}]\n";
    let hidden = format!(
        "{}{}",
        GRAPH.split("[[commands]]\nid='user.new'").next().unwrap(),
        caller
    );
    fs::write(&global, GRAPH)?;
    fs::write(&keys, DIRECT)?;
    fs::write(data.join("commands/projects").join(&hash), caller)?;
    fs::write(data.join("commands/projects").join(&shadow), &hidden)?;
    fs::write(
        data.join("keymaps/projects").join(&hash),
        DIRECT.replace("F8", "F9"),
    )?;
    fs::write(
        data.join("keymaps/projects").join(&shadow),
        DIRECT.replace("F8", "F10"),
    )?;
    fs::write(
        data.join("keymaps/profiles/demo.toml"),
        DIRECT.replace("F8", "F11"),
    )?;
    run_config_test(temp.path(), async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            open(ws, json!({"command":"user.old"}), w, cx)?;
            input(ws, "tab c d", w, cx)?;
            let rendered = visible_palette(ws, cx);
            for label in ["user.second", "user.caller", "F8", "F9", "F11"] {
                ensure!(
                    rendered.contains(label),
                    "missing dependency {label} in {rendered}"
                );
            }
            ensure!(!rendered.contains("F10"));
            Ok(())
        })??;
        capture(handle, app, "dependencies").await?;
        handle.update(app, |ws, w, cx| -> Result<()> {
            input(ws, "escape", w, cx)?;
            ensure!(fs::read_to_string(&keys)? == DIRECT && fs::read_to_string(&global)? == GRAPH);
            input(ws, "d w", w, cx)?;
            let rendered = visible_palette(ws, cx);
            ensure!(
                rendered.contains("user.new")
                    && !rendered.contains("user.wrong")
                    && !rendered.contains("user.cycle"),
                "incompatible replacement {rendered}"
            );
            input(ws, "enter", w, cx)?;
            ensure!(
                ws.command_registry().definition("user.old").is_none(),
                "{}",
                last_notice(ws)
            );
            ensure!(fs::read_to_string(data.join("commands/projects").join(&shadow))? == hidden);
            ensure!(
                fs::read_to_string(data.join("keymaps/projects").join(&shadow))?
                    == DIRECT.replace("F8", "F10")
            );
            for file in [
                keys,
                global,
                data.join("commands/projects").join(&hash),
                data.join("keymaps/projects").join(&hash),
                data.join("keymaps/profiles/demo.toml"),
            ] {
                let saved = fs::read_to_string(&file)?;
                ensure!(
                    !saved.contains("user.old") && saved.contains("user.new"),
                    "{} stale",
                    file.display()
                );
            }
            input(ws, "escape escape f8", w, cx)?;
            ensure!(ws.projects.active().editor.buffer().pinned());
            let actual = ws
                .execute_command("user.caller", json!({}), Call::user(Source::Menu), w, cx)
                .into_ready()
                .unwrap()?;
            ensure!(actual == json!({"pinned":true}));
            ws.open_project(&second, w, cx);
            ws.projects.active_mut().focus_pane(Focus::Editor);
            input(ws, "f9", w, cx)?;
            ensure!(ws.projects.active().editor.buffer().pinned());
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_sequences_removal_masks_or_retains_absent_ids_without_running_partial_parents()
-> Result<()> {
    for keep in [true, false] {
        let temp = tempfile::tempdir()?;
        let data = temp.path().join("profile/data");
        fs::create_dir_all(data.join("commands"))?;
        fs::create_dir_all(data.join("keymaps/profiles"))?;
        let original = GRAPH.replace(
            "steps=[{command='user.old',name='child'",
            "steps=[{command='buffer.pin'}, {command='user.old',name='child'",
        );
        fs::write(data.join("commands/user.toml"), &original)?;
        let keys = format!("{DIRECT}[[bindings]]\nkeys='F9'\ncommand='user.caller'\n");
        fs::write(data.join("keymaps/user.toml"), &keys)?;
        fs::write(data.join("settings.toml"), "[keymap]\nprofile='fallback'\n")?;
        fs::write(
            data.join("keymaps/profiles/fallback.toml"),
            "[[bindings]]\nkeys='F8'\ncommand='buffer.pin'\n",
        )?;
        for pass in 0..3 {
            let data = data.clone();
            let original = original.clone();
            let keys = keys.clone();
            run_config_test(temp.path(), async move |handle, app| {
                handle.update(app, |ws, w, cx| -> Result<()> {
                    if pass == 0 {
                        open(ws, json!({"command":"user.old"}), w, cx)?;
                        input(ws, "tab c d", w, cx)?;
                        input(ws, if keep { "y" } else { "u" }, w, cx)?;
                        ensure!(
                            ws.command_registry().definition("user.old").is_none(),
                            "delete did not commit: {} · {}",
                            last_notice(ws),
                            visible_palette(ws, cx)
                        );
                        input(ws, "escape escape", w, cx)?;
                    }
                    input(ws, "f8", w, cx)?;
                    if pass < 2 {
                        ensure!(
                            ws.command_registry().definition("user.caller").is_none(),
                            "dangling parent still active"
                        );
                        ensure!(
                            ws.command_registry().definition("user.new").is_some(),
                            "unrelated definition lost"
                        );
                        input(ws, "f9", w, cx)?;
                        ensure!(
                            !ws.projects.active().editor.buffer().pinned(),
                            "reserved key fell through or a partial parent ran"
                        );
                        let saved = fs::read_to_string(data.join("keymaps/user.toml"))?;
                        if keep {
                            ensure!(saved == keys);
                        } else {
                            ensure!(saved.contains("unbind = true") && !saved.contains("user.old"));
                        }
                        if pass == 1 {
                            let mut file = fs::read_to_string(data.join("commands/user.toml"))?;
                            file.push_str(
                                original
                                    .split("[[commands]]\nid='user.new'")
                                    .next()
                                    .unwrap(),
                            );
                            fs::write(data.join("commands/user.toml"), file)?;
                        }
                    } else {
                        ensure!(
                            ws.command_registry().definition("user.caller").is_some(),
                            "repaired dependency did not revive caller"
                        );
                        ensure!(
                            ws.projects.active().editor.buffer().pinned() == keep,
                            "explicit mask or recovered key was lost"
                        );
                    }
                    Ok(())
                })?
            })?;
        }
    }
    Ok(())
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_sequences_identifies_known_projects_without_exposing_parent_directories() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let data = temp.path().join("profile/data");
    fs::create_dir_all(data.join("commands"))?;
    fs::create_dir_all(data.join("keymaps/projects"))?;
    fs::write(data.join("commands/user.toml"), GRAPH)?;
    let open = temp.path().join("sensitive-path/Notes");
    let active = temp.path().join("project");
    let other = temp.path().join("other/Notes");
    let unknown = temp.path().join("unknown");
    for (root, key) in [
        (&active, "F2"),
        (&open, "F3"),
        (&other, "F4"),
        (&unknown, "F5"),
    ] {
        fs::create_dir_all(root)?;
        fs::write(
            data.join("keymaps/projects").join(project_key(root)),
            DIRECT.replace("F8", key),
        )?;
    }
    run_config_test(temp.path(), async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            ws.open_project(&open, w, cx);
            ws.open_project(&other, w, cx);
            ensure!(ws.select_tab(0, w, cx));
            super::open(ws, json!({"command":"user.old"}), w, cx)?;
            input(ws, "tab c d", w, cx)?;
            let rendered = visible_palette(ws, cx);
            ensure!(
                rendered.contains("Notes")
                    && rendered.contains("project")
                    && !rendered.contains("sensitive-path"),
                "{rendered}"
            );
            for root in [open, other, unknown] {
                ensure!(
                    rendered.contains(&project_key(&root)[..8]),
                    "ambiguous or unidentified source in {rendered}"
                );
            }
            Ok(())
        })??;
        capture(handle, app, "dependencies-known").await
    })
}
