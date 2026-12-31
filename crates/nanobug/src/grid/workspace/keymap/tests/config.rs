//! Real local profiles, native updates, key dispatch and atomic edits.
use super::*;

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_vim_word_rebind_reloads_at_a_pending_operator_and_keeps_literal_w() -> Result<()> {
    const SOURCE: &str = "one two three four five six seven eight";
    const WORD: &str = "vim.motion.word_forward";
    const DELETE: &str = "vim.operator.delete";
    const USER: &str = r#"
[[bindings]]
keys = "w"
unbind = true
when = 'focus == "editor" && mode == "normal" && (vim.position == "command" || vim.position == "operator")'
[[bindings]]
keys = "F8"
command = "vim.motion.word_forward"
primary = true
when = 'focus == "editor" && mode == "normal" && (vim.position == "command" || vim.position == "operator")'
"#;
    const OVERRIDE: &str = r#"
[[bindings]]
keys = "d F8"
command = "vim.motion.left"
when = 'focus == "editor" && mode == "normal"'
"#;
    let temp = tempfile::tempdir()?;
    let directory = temp.path().join("profile/data/keymaps");
    fs::create_dir_all(&directory)?;
    let file = directory.join("user.toml");
    fs::write(&file, USER)?;
    for restart in [false, true] {
        let file = file.clone();
        run_config_test(temp.path(), async move |handle, app| {
            let input = |ws: &mut Workspace,
                         w: &mut Window,
                         cx: &mut Context<Workspace>,
                         s: &'static str|
             -> Result<()> {
                for k in s.split_ascii_whitespace() {
                    key(ws, k, false, w, cx)?;
                }
                Ok(())
            };
            handle.update(app, |ws, w, cx| -> Result<()> {
                input(ws, w, cx, "0 c c")?;
                ws.deliver_typed_text(SOURCE, w, cx);
                input(ws, w, cx, "escape 0")?;
                ensure!(ws.projects.active().editor.vim().doc.text == SOURCE);
                let help = ws.vim_word_examples();
                ensure!(
                    help.iter().any(|(keys, _)| keys == "d F8")
                        && !help.iter().any(|(keys, _)| keys == "d w"),
                    "{help:?}"
                );
                ensure!(
                    ws.vim_combinations(DELETE, false)
                        .contains(&("d F8".into(), WORD))
                );
                let context = ws.shortcut_context();
                let matched = ws.keymap.resolver.map().explain(&"F8".parse()?, &context);
                ensure!(
                    matched
                        .iter()
                        .any(|row| row.origin == Some("keymaps/user.toml#2"))
                );
                input(ws, w, cx, "w")?;
                ensure!(ws.projects.active().editor.vim().doc.cursor == 0);
                input(ws, w, cx, "f w")?;
                ensure!(ws.shortcut_context().text);
                ws.deliver_typed_text("w", w, cx);
                ensure!(ws.projects.active().editor.vim().doc.cursor == 5);
                input(ws, w, cx, "0 r w")?;
                ensure!(ws.shortcut_context().text);
                ws.deliver_typed_text("w", w, cx);
                ensure!(
                    ws.projects
                        .active()
                        .editor
                        .vim()
                        .doc
                        .text
                        .starts_with("wne ")
                );
                input(ws, w, cx, "u 0 shift-' w y f8 shift-' w p")?;
                ensure!(
                    ws.projects
                        .active()
                        .editor
                        .vim()
                        .doc
                        .text
                        .starts_with("oone ne "),
                    "{:?}",
                    ws.projects.active().editor.vim().doc.text
                );
                input(ws, w, cx, "u 0 c i w")?;
                ensure!(
                    ws.projects
                        .active()
                        .editor
                        .vim()
                        .doc
                        .text
                        .starts_with(" two")
                );
                input(ws, w, cx, "escape u 0 2 d 3 f8")?;
                ensure!(ws.projects.active().editor.vim().doc.text == "seven eight");
                input(ws, w, cx, "u 0 d")?;
                ensure!(ws.projects.active().editor.vim().command_position() == "operator");
                Ok(())
            })??;
            if !restart {
                fs::write(&file, format!("{USER}{OVERRIDE}"))?;
                for _ in 0..100 {
                    app.background_executor()
                        .timer(std::time::Duration::from_millis(30))
                        .await;
                    if handle.update(app, |ws, _, _| {
                        !ws.vim_combinations(DELETE, false)
                            .contains(&("d F8".into(), WORD))
                    })? {
                        break;
                    }
                }
            }
            handle.update(app, |ws, w, cx| -> Result<()> {
                if !restart {
                    ensure!(
                        ws.projects.active().editor.vim().command_position() == "command",
                        "old operator remained after reload"
                    );
                    input(ws, w, cx, "f8 d f8")?;
                    let vim = ws.projects.active().editor.vim();
                    ensure!(vim.doc.text == SOURCE && vim.doc.cursor == 3);
                    fs::write(&file, USER)?;
                    ws.refresh_keymap(w, cx);
                    input(ws, w, cx, "0 d")?;
                }
                input(ws, w, cx, "f8")?;
                ensure!(
                    ws.projects.active().editor.vim().doc.text
                        == "two three four five six seven eight"
                );
                Ok(())
            })??;
            Ok(())
        })?;
    }
    Ok(())
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_keymap_reads_user_toml_before_first_key() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path().join("profile/data/keymaps");
    fs::create_dir_all(&root)?;
    fs::write(
        root.join("user.toml"),
        native_test::examples::shortcuts().fullscreen,
    )?;
    run_config_test(temp.path(), async move |handle, app| {
        handle.update(app, |ws, window, cx| -> Result<()> {
            key(ws, "f8", false, window, cx)?;
            ensure!(
                ws.fullscreen_editor().is_some(),
                "startup lost the F8 binding"
            );
            key(ws, "alt-f", false, window, cx)?;
            ensure!(ws.fullscreen_editor().is_some(), "startup lost the mask");
            let context = ws.shortcut_context();
            let origin = ws.keymap.resolver.map().explain(&"F8".parse()?, &context);
            ensure!(
                origin
                    .iter()
                    .any(|row| row.origin == Some("keymaps/user.toml#1")),
                "file and binding index missing from diagnostics"
            );
            Ok(())
        })??;
        Ok(())
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_keymap_switches_projects_and_restores_independent_choices() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let data = temp.path().join("profile/data");
    let profiles = data.join("keymaps/profiles");
    fs::create_dir_all(&profiles)?;
    fs::create_dir(temp.path().join("second"))?;
    fs::write(
        data.join("settings.toml"),
        "# untouched\n[ui]\nzoom = 125\n[keymap]\nprofile = 'travel'\nvim = false\n",
    )?;
    fs::write(
        profiles.join("travel.toml"),
        "[[bindings]]\nkeys = 'F8'\ncommand = 'buffer.pin'\n",
    )?;
    fs::write(
        data.join("keymaps/user.toml"),
        r#"
[[bindings]]
keys = "F9"
command = "buffer.pin"

[[bindings]]
keys = "F9"
command = "buffer.pin"
args = { pinned = false }
profile = "travel"
when = "!vim.enabled"
"#,
    )?;
    for restarted in [false, true] {
        let second = temp.path().join("second");
        run_config_test(temp.path(), async move |handle, app| {
            handle.update(app, |ws, window, cx| -> Result<()> {
                if !restarted {
                    key(ws, "f8", false, window, cx)?;
                    ensure!(
                        ws.projects.active().editor.buffer().pinned(),
                        "global profile did not load"
                    );
                    key(ws, "f9", false, window, cx)?;
                    ensure!(
                        !ws.projects.active().editor.buffer().pinned(),
                        "profile-specific override or vim failed"
                    );
                    ws.execute_command(
                        "keymap.select_profile",
                        json!({"scope":"project","profile":"builtin"}),
                        Call::user(Source::Menu),
                        window,
                        cx,
                    )
                    .into_ready()
                    .unwrap()?;
                    ensure!(!ws.shortcut_context().vim, "changing profile changed Vim");
                    ws.execute_command(
                        "keymap.set_vim",
                        json!({"scope":"project","enabled":true}),
                        Call::user(Source::Menu),
                        window,
                        cx,
                    )
                    .into_ready()
                    .unwrap()?;
                }
                ensure!(ws.shortcut_context().vim);
                key(ws, "f9", false, window, cx)?;
                ensure!(
                    ws.projects.active().editor.buffer().pinned(),
                    "generic binding failed"
                );
                ws.open_project(&second, window, cx);
                ws.projects.active_mut().focus_pane(Focus::Editor);
                ensure!(!ws.shortcut_context().vim);
                key(ws, "f8", false, window, cx)?;
                ensure!(
                    ws.projects.active().editor.buffer().pinned(),
                    "second project lost global default"
                );
                ensure!(ws.select_tab(0, window, cx));
                ensure!(ws.shortcut_context().vim && &*ws.shortcut_context().profile == "builtin");
                Ok(())
            })??;
            Ok(())
        })?;
    }
    ensure!(fs::read_dir(temp.path().join("project"))?.count() == 1);
    ensure!(fs::read_dir(temp.path().join("second"))?.count() == 0);
    ensure!(
        fs::read_to_string(data.join("settings.toml"))?
            .starts_with("# untouched\n[ui]\nzoom = 125")
    );
    Ok(())
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_keymap_retirement_includes_unopened_projects_after_restart() -> Result<()> {
    check_profile_retirement(Withdrawal::Online)
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_keymap_startup_retires_unopened_projects_before_profile_restoration() -> Result<()> {
    check_profile_retirement(Withdrawal::AtStartup)
}

mod retry;

enum Withdrawal {
    Online,
    AtStartup,
    LockedAtStartup,
    LockedDuringSwitch,
}

fn check_profile_retirement(timing: Withdrawal) -> Result<()> {
    use crate::grid::keymap::Location;
    use std::os::windows::fs::OpenOptionsExt;
    use std::time::Duration;

    const TRAVEL: &str = "[[bindings]]\nkeys='F8'\ncommand='buffer.pin'\n";
    let before_start = !matches!(timing, Withdrawal::Online);
    for disable in [false, true] {
        let temp = tempfile::tempdir()?;
        let other = temp.path().join("other");
        fs::create_dir(&other)?;
        let data = temp.path().join("profile/data");
        let profiles = data.join("keymaps/profiles");
        fs::create_dir_all(&profiles)?;
        let travel = profiles.join("travel.toml");
        fs::write(&travel, TRAVEL)?;
        fs::write(profiles.join("desk.toml"), "enabled = true\n")?;
        fs::write(data.join("settings.toml"), "[keymap]\nprofile = 'desk'\n")?;
        let root = other.clone();
        run_config_test(temp.path(), async move |handle, app| {
            handle.update(app, |ws, window, cx| -> Result<()> {
                ws.open_project(&root, window, cx);
                ws.projects.active_mut().focus_pane(Focus::Editor);
                for (id, args) in [
                    (
                        "keymap.select_profile",
                        json!({"scope":"project","profile":"travel"}),
                    ),
                    ("keymap.set_vim", json!({"scope":"project","enabled":false})),
                    (
                        "keymap.edit",
                        json!({"scope":"project","bindings":[
                            {"keys":"F9","command":"buffer.pin"},
                            {"keys":"F10","command":"buffer.unpin","profile":"travel"}
                        ]}),
                    ),
                ] {
                    ws.execute_command(id, args, Call::user(Source::Menu), window, cx)
                        .into_ready()
                        .unwrap()?;
                }
                ensure!(ws.shortcut_context().profile.as_ref() == "travel");
                key(ws, "f8", false, window, cx)?;
                ensure!(ws.projects.active().editor.buffer().pinned());
                Ok(())
            })?
        })?;
        let projects = data.join("keymaps/projects");
        let saved = fs::read_dir(&projects)?
            .collect::<std::io::Result<Vec<_>>>()?
            .into_iter()
            .map(|entry| entry.path())
            .find(|path| path.extension().is_some_and(|ext| ext == "toml"))
            .ok_or_else(|| anyhow::anyhow!("missing project preferences"))?;
        if disable {
            // The project we're about to leave closed shadows a global command.
            // Its valid preset would be rejected against the startup project's schema.
            let commands = data.join("commands");
            fs::create_dir_all(commands.join("projects"))?;
            let action = "[[commands]]\nid='user.same'\nname='Pin'\ninputs=[{name='lock',kind='bool',required=true}]\nsteps=[{command='buffer.pin'}]\n";
            fs::write(commands.join("user.toml"), action.replace("lock", "other"))?;
            fs::write(
                commands.join("projects").join(saved.file_name().unwrap()),
                action,
            )?;
            let mut contents = fs::read_to_string(&saved)?;
            contents.push_str("\n# project preset\n[[bindings]]\nkeys='F11'\ncommand='user.same'\nargs={lock=true}\n");
            fs::write(&saved, contents)?;
        }
        let original = fs::read_to_string(&saved)?;
        ensure!(original.contains("travel"));
        let unaffected = projects.join(format!("{}.toml", "a".repeat(64)));
        let keep = "# keep the other selection\nprofile='desk'\nvim=false\n";
        fs::write(&unaffected, keep)?;
        let another = projects.join(format!("{}.toml", "b".repeat(64)));
        fs::write(&another, "profile='travel' # also closed\nvim=true\n")?;
        let withdraw = move |path: &std::path::Path| {
            if disable {
                fs::write(path, format!("enabled = false\n{TRAVEL}"))
            } else {
                fs::remove_file(path)
            }
        };
        if before_start {
            withdraw(&travel)?;
        }
        let switch_while_locked = matches!(timing, Withdrawal::LockedDuringSwitch);
        let mut exclusive = (matches!(timing, Withdrawal::LockedAtStartup) || switch_while_locked)
            .then(|| fs::OpenOptions::new().read(true).share_mode(0).open(&saved))
            .transpose()?;
        let reopen = other.clone();
        run_config_test(temp.path(), async move |handle, app| {
            ensure!(handle.update(app, |ws, _, _| {
                ws.shortcut_context().profile.as_ref() == "desk"
                    && ws.keymap_profiles().any(|p| p == "travel") != before_start
            })?);
            for available in [false, true] {
                if available {
                    if let Some(guard) = exclusive.take() {
                        ensure!(
                            fs::read_to_string(&another)?
                                == "profile=\"builtin\" # also closed\nvim=true\n"
                        );
                        handle.update(app, |ws, w, cx| -> Result<()> {
                            if switch_while_locked {
                                ensure!(ws.try_open_project(&other, w, cx));
                            }
                            ws.refresh_keymap(w, cx);
                            if switch_while_locked {
                                ensure!(ws.select_tab(0, w, cx));
                            }
                            Ok(())
                        })??;
                        drop(guard);
                        handle.update(app, |ws, w, cx| ws.refresh_keymap(w, cx))?;
                    }
                    ensure!(
                        fs::read_to_string(&saved)? == original.replacen("travel", "builtin", 1),
                        "closed project retained travel (before_start={before_start}, disable={disable})"
                    );
                    ensure!(
                        fs::read_to_string(&another)?
                            == "profile=\"builtin\" # also closed\nvim=true\n"
                    );
                    fs::write(&travel, TRAVEL)?;
                } else if before_start {
                    continue;
                } else {
                    withdraw(&travel)?;
                }
                let mut observed = false;
                for _ in 0..100 {
                    app.background_executor()
                        .timer(Duration::from_millis(30))
                        .await;
                    observed = handle.update(app, |ws, _, _| {
                        ws.keymap_profiles().any(|p| p == "travel") == available
                    })?;
                    if observed {
                        break;
                    }
                }
                ensure!(observed, "profile change was not delivered");
            }
            handle.update(app, |ws, window, cx| -> Result<()> {
                ensure!(
                    ws.shortcut_context().profile.as_ref() == "desk" && ws.shortcut_context().vim
                );
                ws.open_project(&other, window, cx);
                ws.projects.active_mut().focus_pane(Focus::Editor);
                ensure!(
                    ws.keymap_preferences(Location::Project).0 == Some("builtin")
                        && ws.shortcut_context().profile.as_ref() == "builtin",
                    "restoring travel silently reactivated an unopened project (disable={disable})"
                );
                ensure!(!ws.shortcut_context().vim);
                key(ws, "f8", false, window, cx)?;
                ensure!(!ws.projects.active().editor.buffer().pinned());
                key(ws, "f9", false, window, cx)?;
                ensure!(ws.projects.active().editor.buffer().pinned());
                key(ws, "f10", false, window, cx)?;
                ensure!(ws.projects.active().editor.buffer().pinned());
                ensure!(fs::read_to_string(&saved)? == original.replacen("travel", "builtin", 1));
                ensure!(fs::read_to_string(&unaffected)? == keep);
                ws.execute_command(
                    "keymap.select_profile",
                    json!({"scope":"project","profile":"travel"}),
                    Call::user(Source::Menu),
                    window,
                    cx,
                )
                .into_ready()
                .unwrap()?;
                key(ws, "f10", false, window, cx)?;
                ensure!(!ws.projects.active().editor.buffer().pinned());
                if disable {
                    key(ws, "f11", false, window, cx)?;
                    ensure!(ws.projects.active().editor.buffer().pinned());
                }
                Ok(())
            })?
        })?;
        if before_start {
            // Removal and restoration while closed were never observed by the host.
            // The user's explicit choice must survive this restart.
            fs::remove_file(profiles.join("travel.toml"))?;
            fs::write(profiles.join("travel.toml"), TRAVEL)?;
            run_config_test(temp.path(), async move |handle, app| {
                handle.update(app, |ws, window, cx| -> Result<()> {
                    ws.open_project(&reopen, window, cx);
                    ws.projects.active_mut().focus_pane(Focus::Editor);
                    ensure!(ws.shortcut_context().profile.as_ref() == "travel");
                    ensure!(!ws.shortcut_context().vim);
                    key(ws, "f8", false, window, cx)?;
                    ensure!(ws.projects.active().editor.buffer().pinned());
                    Ok(())
                })?
            })?;
        }
    }
    Ok(())
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_keymap_startup_waits_for_reliable_profile_evidence() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let keymaps = temp.path().join("profile/data/keymaps");
    let projects = keymaps.join("projects");
    let profiles = keymaps.join("profiles");
    fs::create_dir_all(&projects)?;
    // An unreadable directory is not an empty directory.
    fs::write(&profiles, "not a directory")?;
    let project = move |id: char| projects.join(format!("{}.toml", id.to_string().repeat(64)));
    let choices = [
        ('a', "absent"),
        ('b', "broken"),
        ('c', "plugin.example.review"),
        ('d', "withdrawn"),
        ('e', "disabled"),
        ('f', "available"),
    ];
    for (id, profile) in choices {
        fs::write(project(id), format!("profile='{profile}'\n"))?;
    }
    run_config_test(temp.path(), async move |handle, app| {
        handle.update(app, |ws, window, cx| -> Result<()> {
            let check = |retired: &[&str]| -> Result<()> {
                for (id, name) in choices {
                    let expected = if retired.contains(&name) {
                        "builtin"
                    } else {
                        name
                    };
                    let current: toml::Value = toml::from_str(&fs::read_to_string(project(id))?)?;
                    ensure!(
                        current["profile"].as_str() == Some(expected),
                        "{name} expected {expected}, got {current}"
                    );
                }
                Ok(())
            };
            check(&[])?;
            fs::remove_file(&profiles)?;
            fs::create_dir(&profiles)?;
            for name in ["broken", "withdrawn", "disabled"] {
                fs::write(profiles.join(format!("{name}.toml")), "enabled = [")?;
            }
            fs::write(profiles.join("available.toml"), "enabled = true")?;
            ws.refresh_keymap(window, cx);
            check(&["absent"])?;
            fs::write(profiles.join("broken.toml"), "enabled = true")?;
            fs::remove_file(profiles.join("withdrawn.toml"))?;
            fs::write(profiles.join("disabled.toml"), "enabled = false")?;
            ws.refresh_keymap(window, cx);
            check(&["absent", "withdrawn", "disabled"])
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_keymap_hot_reload_keeps_last_good_bindings_and_recovers() -> Result<()> {
    let temp = tempfile::tempdir()?;
    check_keymap_hot_reload(temp.path())
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_keymap_hot_reload_recovers_in_a_long_profile_directory() -> Result<()> {
    let temp = tempfile::tempdir()?;
    check_keymap_hot_reload(&long_profile_root(&temp))
}

fn check_keymap_hot_reload(root: &std::path::Path) -> Result<()> {
    use std::time::Duration;
    let directory = root.join("profile/data/keymaps");
    fs::create_dir_all(&directory)?;
    let file = directory.join("user.toml");
    fs::write(
        &file,
        "[[bindings]]\nkeys = 'F8 F9'\ncommand = 'buffer.pin'\n",
    )?;
    run_config_test(root, async move |handle, app| {
        handle.update(app, |ws, window, cx| key(ws, "f8", false, window, cx))??;
        fs::write(
            &file,
            "[[bindings]]\nkeys = 'F10'\ncommand = 'buffer.pin'\n",
        )?;
        let wait =
            |app: &gpui::AsyncApp| app.background_executor().timer(Duration::from_millis(30));
        for _ in 0..100 {
            wait(app).await;
            if handle.update(app, |ws, _, _| {
                ws.keymap
                    .resolver
                    .map()
                    .primary("buffer.pin", &ws.shortcut_context())
                    .is_some_and(|keys| keys.to_string() == "F10")
            })? {
                break;
            }
        }
        handle.update(app, |ws, window, cx| -> Result<()> {
            key(ws, "f9", false, window, cx)?;
            ensure!(
                !ws.projects.active().editor.buffer().pinned(),
                "stale prefix survived reload"
            );
            key(ws, "f10", false, window, cx)?;
            ensure!(
                ws.projects.active().editor.buffer().pinned(),
                "external edit not loaded"
            );
            ws.execute_command(
                "buffer.unpin",
                json!({}),
                Call::user(Source::Direct),
                window,
                cx,
            )
            .into_ready()
            .unwrap()?;
            Ok(())
        })??;
        let broken = "[[bindings]]\nkeys = 'F10'\ncommand = 'buffer.pin'\nargs = { token = private_value }\n";
        fs::write(&file, broken)?;
        let mut reported = false;
        for _ in 0..100 {
            wait(app).await;
            reported = handle.update(app, |ws, _, _| {
                ws.notifications.latest().is_some_and(|toast| {
                    let (_, lines) = toast.layout(
                        crate::grid::render::Rect {
                            x: 0,
                            y: 0,
                            w: 120,
                            h: 40,
                        },
                        100,
                        &ws.spacing,
                    );
                    let text = lines.join("");
                    text.contains("user.toml")
                        && text.contains("4:")
                        && !text.contains("private_value")
                })
            })?;
            if reported {
                break;
            }
        }
        ensure!(
            reported,
            "missing safe diagnostic with path, row and column"
        );
        ensure!(
            fs::read_to_string(&file)? == broken,
            "damaged file overwritten"
        );
        handle.update(app, |ws, window, cx| -> Result<()> {
            key(ws, "f10", false, window, cx)?;
            ensure!(
                ws.projects.active().editor.buffer().pinned(),
                "lost last good snapshot"
            );
            ws.execute_command(
                "buffer.unpin",
                json!({}),
                Call::user(Source::Direct),
                window,
                cx,
            )
            .into_ready()
            .unwrap()?;
            Ok(())
        })??;
        // Simulate an external editor publishing a sibling by atomic rename.
        let replacement = directory.join("incoming.tmp");
        fs::write(
            &replacement,
            b"[[bindings]]\nkeys = 'F11'\ncommand = 'buffer.pin'\n",
        )?;
        fs::rename(replacement, &file)?;
        for _ in 0..100 {
            wait(app).await;
            if handle.update(app, |ws, _, _| {
                ws.keymap
                    .resolver
                    .map()
                    .primary("buffer.pin", &ws.shortcut_context())
                    .is_some_and(|keys| keys.to_string() == "F11")
            })? {
                break;
            }
        }
        handle.update(app, |ws, window, cx| -> Result<()> {
            key(ws, "f11", false, window, cx)?;
            ensure!(
                ws.projects.active().editor.buffer().pinned(),
                "atomic replacement not observed"
            );
            Ok(())
        })??;
        Ok(())
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_keymap_update_disable_restore_and_manual_reset() -> Result<()> {
    use std::time::Duration;
    let temp = tempfile::tempdir()?;
    let data = temp.path().join("profile/data");
    let profile = data.join("keymaps/profiles/travel.toml");
    fs::create_dir_all(profile.parent().unwrap())?;
    let base = "# preserved\n[ui]\nzoom = 125\n[keymap]\nvim = true\n";
    fs::write(data.join("settings.toml"), base)?;
    let keys = "[[bindings]]\nkeys = 'F8'\ncommand = 'buffer.pin'\n";
    fs::write(&profile, keys)?;
    run_config_test(temp.path(), async move |handle, app| {
        let select = |app: &mut gpui::AsyncApp| {
            handle.update(app, |ws, window, cx| {
                ws.execute_command(
                    "keymap.select_profile",
                    json!({"profile":"travel"}),
                    Call::user(Source::Menu),
                    window,
                    cx,
                )
                .into_ready()
                .unwrap()
            })
        };
        let settle =
            |app: &gpui::AsyncApp| app.background_executor().timer(Duration::from_millis(450));
        select(app)??;
        fs::write(&profile, format!("{keys}when = 'focus &&'\n"))?;
        settle(app).await;
        handle.update(app, |ws, window, cx| -> Result<()> {
            key(ws, "f8", false, window, cx)?;
            ensure!(
                ws.projects.active().editor.buffer().pinned(),
                "broken update dropped prior profile"
            );
            Ok(())
        })??;
        fs::write(&profile, format!("enabled = false\n{keys}"))?;
        settle(app).await;
        ensure!(
            handle.update(app, |ws, _, _| &*ws.shortcut_context().profile == "builtin")?,
            "disable did not fall back"
        );
        ensure!(select(app)?.is_err(), "disabled profile was selectable");
        fs::write(&profile, keys)?;
        settle(app).await;
        ensure!(
            handle.update(app, |ws, _, _| &*ws.shortcut_context().profile == "builtin")?,
            "restored profile stole the keyboard"
        );
        select(app)??;
        handle.update(app, |ws, window, cx| -> Result<()> {
            ws.execute_command(
                "keymap.reset_profile",
                json!({}),
                Call::user(Source::Menu),
                window,
                cx,
            )
            .into_ready()
            .unwrap()?;
            ensure!(&*ws.shortcut_context().profile == "builtin" && ws.shortcut_context().vim);
            Ok(())
        })??;
        select(app)??;
        fs::remove_file(&profile)?;
        settle(app).await;
        ensure!(handle.update(app, |ws, _, _| &*ws.shortcut_context().profile == "builtin")?);
        ensure!(fs::read_to_string(data.join("settings.toml"))?.starts_with(base));
        fs::write(&profile, keys)?;
        Ok(())
    })?;
    run_config_test(temp.path(), async move |handle, app| {
        ensure!(
            handle.update(app, |ws, _, _| &*ws.shortcut_context().profile == "builtin")?,
            "removed profile returned after restart"
        );
        Ok(())
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_keymap_edits_share_toml_preserve_placeholders_and_isolate_session() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let file = temp.path().join("profile/data/keymaps/user.toml");
    fs::create_dir_all(file.parent().unwrap())?;
    fs::write(
        &file,
        "# keep\n[[bindings]]\nkeys='F12'\ncommand='missing.run'\nargs={ count=2 }\n",
    )?;
    let verify = file.clone();
    run_config_test(temp.path(), async move |handle, app| {
        handle.update(app, |ws, window, cx| -> Result<()> {
            let edit = |ws:&mut Workspace, args| ws.execute_command("keymap.edit", args, Call::user(Source::Menu), window, cx).into_ready().unwrap();
            let mut edit = edit;
            edit(ws, json!({"binding":{"keys":"F8","command":"buffer.pin","primary":true}}))?;
            edit(ws, json!({"scope":"project","binding":{"keys":"F8","unbind":true}}))?;
            edit(ws, json!({"scope":"session","binding":{"keys":"F8","command":"workspace.toggle_fullscreen"}}))?;
            let saved = fs::read_to_string(&verify)?;
            ensure!(saved.contains("# keep") && saved.contains("missing.run") && saved.contains("count"));
            ensure!(!saved.contains("toggle_fullscreen"));
            key(ws, "f8", false, window, cx)?;
            ensure!(ws.fullscreen_editor().is_some());
            key(ws, "f8", false, window, cx)?;
            Ok(())
        })??;
        Ok(())
    })?;
    run_config_test(temp.path(), async move |handle, app| {
        handle.update(app, |ws, window, cx| -> Result<()> {
            key(ws, "f8", false, window, cx)?;
            ensure!(
                ws.fullscreen_editor().is_none() && !ws.projects.active().editor.buffer().pinned()
            );
            ws.execute_command(
                "keymap.edit",
                json!({"scope":"project","index":0}),
                Call::user(Source::Menu),
                window,
                cx,
            )
            .into_ready()
            .unwrap()?;
            key(ws, "f8", false, window, cx)?;
            ensure!(
                ws.projects.active().editor.buffer().pinned(),
                "deleting the mask failed to restore global key"
            );
            let original = fs::read_to_string(&file)?;
            fs::write(
                &file,
                format!("{original}\n[[bindings]]\nkeys = 'F9'\ncommand = 'buffer.unpin'\n"),
            )?;
            let stale = ws.execute_command(
                "keymap.edit",
                json!({"index":0}),
                Call::user(Source::Menu),
                window,
                cx,
            );
            ensure!(
                stale.into_ready().unwrap().is_err(),
                "overwrote a concurrent writer"
            );
            ensure!(fs::read_to_string(&file)?.contains("F9"));
            Ok(())
        })??;
        Ok(())
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_keymap_rejects_sensitive_literals_and_does_not_replace_damaged_files() -> Result<()> {
    use nanobug::commands::{Definition, Execution, Parameter, Risk, TargetKind, Type};
    use std::{sync::Arc, time::Duration};
    let temp = tempfile::tempdir()?;
    let file = temp.path().join("profile/data/keymaps/user.toml");
    fs::create_dir_all(file.parent().unwrap())?;
    let valid = "[[bindings]]\nkeys = 'F8'\ncommand = 'buffer.pin'\n";
    fs::write(&file, valid)?;
    run_config_test(temp.path(), async move |handle, app| {
        handle.update(app, |ws, window, cx| -> Result<()> {
            Arc::make_mut(&mut ws.command_registry).register_named::<serde_json::Value, bool>(
                "account.check",
                Definition::new("account.check",TargetKind::Document)
                    .parameter(Parameter::new("password", Type::String).sensitive("account.read"))
                    .risk(Risk::Medium).returns(Type::Bool),
                |_, _, _| Ok(()),
                |ws, _, request, _| Execution::ready(request.guarded_inputs().unwrap()
                    .expose(&request.call, ws).map(|input| input["password"] == "temporary")),
            )?;
            for id in ["account.check","missing.check"] {
                let rejected = ws.execute_command("keymap.edit", json!({"binding":{"keys":"F9","command":id,"args":{"password":"temporary"}}}), Call::user(Source::Menu), window, cx).into_ready().unwrap();
                ensure!(rejected.is_err(), "unverified literal could be written");
                ensure!(fs::read_to_string(&file)? == valid);
            }
            Ok(())
        })??;
        let damaged = "[[bindings]]\nkeys = 'F8'\ncommand = 'account.check'\nargs = { password = 'temporary' }\n";
        fs::write(&file, damaged)?;
        app.background_executor()
            .timer(Duration::from_millis(500))
            .await;
        handle.update(app, |ws, window, cx| -> Result<()> {
            key(ws, "f8", false, window, cx)?;
            ensure!(
                ws.projects.active().editor.buffer().pinned(),
                "sensitive override replaced last valid key"
            );
            let rejected = ws
                .execute_command(
                    "keymap.edit",
                    json!({"binding":{"keys":"F10","command":"buffer.pin"}}),
                    Call::user(Source::Menu),
                    window,
                    cx,
                )
                .into_ready()
                .unwrap();
            ensure!(rejected.is_err() && fs::read_to_string(&file)? == damaged);
            Ok(())
        })??;
        Ok(())
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_keymap_idle_and_failed_atomic_writes_leave_real_files_alone() -> Result<()> {
    use std::{os::windows::fs::OpenOptionsExt, time::Duration};
    use windows_sys::Win32::Storage::FileSystem::FILE_SHARE_READ;
    let temp = tempfile::tempdir()?;
    let data = temp.path().join("profile/data");
    let file = data.join("keymaps/user.toml");
    fs::create_dir_all(file.parent().unwrap())?;
    let original = "[[bindings]]\nkeys = 'F8'\ncommand = 'buffer.pin'\n";
    fs::write(&file, original)?;
    let closed = data
        .join("keymaps/projects")
        .join(format!("{}.toml", "c".repeat(64)));
    fs::create_dir_all(closed.parent().unwrap())?;
    fs::write(&closed, "profile='builtin'\n")?;
    run_config_test(temp.path(), async move |handle, app| {
        let _closed = fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(closed)?;
        handle.update(app, |ws, window, cx| -> Result<()> {
            ws.refresh_keymap(window, cx);
            ensure!(
                ws.notifications.latest().is_none(),
                "unchanged profiles reopened an unrelated project file"
            );
            Ok(())
        })??;
        // Any periodic read during this interval would hit a Windows sharing violation.
        let exclusive = fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(&file)?;
        fs::write(data.join("unrelated.tmp"), "change outside keymaps")?;
        for _ in 0..24 {
            app.background_executor()
                .timer(Duration::from_millis(100))
                .await;
            let notice = handle.update(app, |ws, _, _| {
                ws.notifications.latest().map(|toast| {
                    toast
                        .layout(
                            crate::grid::render::Rect {
                                x: 0,
                                y: 0,
                                w: 120,
                                h: 40,
                            },
                            100,
                            &ws.spacing,
                        )
                        .1
                        .join("")
                })
            })?;
            ensure!(notice.is_none(), "unexpected read while idle: {notice:?}");
        }
        handle.update(app, |ws, window, cx| -> Result<()> {
            key(ws, "f8", false, window, cx)?;
            ensure!(ws.projects.active().editor.buffer().pinned());
            ws.execute_command(
                "keymap.set_vim",
                json!({"enabled":false}),
                Call::user(Source::Menu),
                window,
                cx,
            )
            .into_ready()
            .unwrap()?;
            ensure!(
                !ws.shortcut_context().vim && ws.notifications.latest().is_none(),
                "preference write accessed unrelated keys"
            );
            ws.execute_command(
                "keymap.set_vim",
                json!({}),
                Call::user(Source::Menu),
                window,
                cx,
            )
            .into_ready()
            .unwrap()?;
            ensure!(ws.shortcut_context().vim);
            Ok(())
        })??;
        drop(exclusive);
        let locked = fs::OpenOptions::new()
            .read(true)
            .share_mode(FILE_SHARE_READ)
            .open(&file)?;
        handle.update(app, |ws, window, cx| -> Result<()> {
            let rejected = ws.execute_command(
                "keymap.edit",
                json!({"index":0,"binding":{"keys":"F9","command":"buffer.unpin"}}),
                Call::user(Source::Menu),
                window,
                cx,
            );
            ensure!(
                rejected.into_ready().unwrap().is_err(),
                "locked file was replaced"
            );
            ensure!(fs::read_to_string(&file)? == original);
            key(ws, "f9", false, window, cx)?;
            ensure!(
                ws.projects.active().editor.buffer().pinned(),
                "failed write changed runtime bindings"
            );
            drop(locked);
            ws.execute_command(
                "keymap.edit",
                json!({"index":0,"binding":{"keys":"F9","command":"buffer.unpin"}}),
                Call::user(Source::Menu),
                window,
                cx,
            )
            .into_ready()
            .unwrap()?;
            key(ws, "f9", false, window, cx)?;
            ensure!(!ws.projects.active().editor.buffer().pinned());
            let settings = data.join("settings.toml");
            let damaged = "# keep\n[keymap]\nprofile = 123\n";
            fs::write(&settings, damaged)?;
            let write = ws.execute_command(
                "keymap.set_vim",
                json!({"enabled":false}),
                Call::user(Source::Menu),
                window,
                cx,
            );
            ensure!(
                write.into_ready().unwrap().is_err() && fs::read_to_string(&settings)? == damaged,
                "invalid preference was overwritten"
            );
            ensure!(ws.shortcut_context().vim);
            Ok(())
        })??;
        Ok(())
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_keymap_contribution_stays_opt_in_across_provider_updates() -> Result<()> {
    use nanobug::commands::{Definition, NoArgs, Owner, Risk, TargetKind, Visibility};
    use nanobug::plugins::keymaps::Contribution;
    use std::sync::Arc;
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, window, cx| -> Result<()> {
            Arc::make_mut(&mut ws.command_registry).register_named::<NoArgs, bool>(
                "travel.pin",
                Definition::new("Travel pin", TargetKind::Document)
                    .owner(Owner::Plugin("travel".into()))
                    .visibility(Visibility::Public)
                    .returns(nanobug::commands::Type::Bool)
                    .risk(Risk::Low),
                |_, _, _| Ok(()),
                |ws, ui, invocation, _| {
                    let target = &invocation.target;
                    let editor = &mut ws.projects.active_mut().editor;
                    editor.set_tab_pinned(target.buffer.unwrap(), true);
                    ws.sync(ui.window, ui.cx);
                    nanobug::commands::Execution::success(true)
                },
            )?;
            let select = |ws: &mut Workspace, window: &mut Window, cx: &mut Context<Workspace>| {
                ws.execute_command(
                    "keymap.select_profile",
                    json!({"profile":"plugin.travel.portable"}),
                    Call::user(Source::Menu),
                    window,
                    cx,
                )
                .into_ready()
                .unwrap()
            };
            let package = || -> Result<Contribution> {
                Ok(Contribution {
                    defaults: vec![Binding::new(Layer::Host, "F10", "travel.pin")?],
                    profiles: [(
                        "portable".to_owned(),
                        vec![Binding::new(Layer::Plugin, "F8", "travel.pin")?],
                    )]
                    .into(),
                })
            };
            ws.keymap
                .contributions
                .publish("travel", package()?, &ws.command_registry)?;
            ws.publish_keymap(window, cx);
            key(ws, "f8", false, window, cx)?;
            ensure!(!ws.projects.active().editor.buffer().pinned());
            select(ws, window, cx)?;
            let mut broken = package()?;
            broken.defaults = vec![Binding::new(Layer::User, "Alt+f", "buffer.pin")?];
            ensure!(
                ws.keymap
                    .contributions
                    .publish("travel", broken, &ws.command_registry)
                    .is_err()
            );
            ws.publish_keymap(window, cx);
            key(ws, "f8", false, window, cx)?;
            ensure!(ws.projects.active().editor.buffer().pinned());
            ws.execute_command(
                "buffer.unpin",
                json!({}),
                Call::user(Source::Direct),
                window,
                cx,
            )
            .into_ready()
            .unwrap()?;
            ws.keymap.contributions.remove("travel");
            ws.publish_keymap(window, cx);
            key(ws, "f10", false, window, cx)?;
            ensure!(!ws.projects.active().editor.buffer().pinned());
            ws.keymap
                .contributions
                .publish("travel", package()?, &ws.command_registry)?;
            ws.publish_keymap(window, cx);
            key(ws, "f8", false, window, cx)?;
            ensure!(
                !ws.projects.active().editor.buffer().pinned()
                    && &*ws.shortcut_context().profile == "builtin"
            );
            key(ws, "f10", false, window, cx)?;
            ensure!(
                ws.projects.active().editor.buffer().pinned(),
                "default key was not restored"
            );
            Ok(())
        })??;
        Ok(())
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_keymap_bulk_replacement_is_validated_before_publication() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let file = temp.path().join("profile/data/keymaps/user.toml");
    fs::create_dir_all(file.parent().unwrap())?;
    let original = "[[bindings]]\nkeys = 'F8'\ncommand = 'buffer.pin'\n";
    fs::write(&file, original)?;
    run_config_test(temp.path(), async move |handle, app| {
        handle.update(app, |ws, window, cx| -> Result<()> {
            let replacement = json!({"bindings":[
                {"keys":"F9","command":"buffer.pin"},
                {"keys":"F10","command":"buffer.pin","args":{"pinned":false}},
                {"keys":"F8","unbind":true}
            ]});
            let mut invalid = replacement.clone();
            invalid["bindings"][2]["keys"] = json!("F25");
            let error =
                ws.execute_command("keymap.edit", invalid, Call::user(Source::Menu), window, cx);
            ensure!(error.into_ready().unwrap().is_err() && fs::read_to_string(&file)? == original);
            key(ws, "f9", false, window, cx)?;
            ensure!(!ws.projects.active().editor.buffer().pinned());
            ws.execute_command(
                "keymap.edit",
                replacement,
                Call::user(Source::Menu),
                window,
                cx,
            )
            .into_ready()
            .unwrap()?;
            key(ws, "f8", false, window, cx)?;
            ensure!(!ws.projects.active().editor.buffer().pinned());
            key(ws, "f9", false, window, cx)?;
            ensure!(ws.projects.active().editor.buffer().pinned());
            key(ws, "f10", false, window, cx)?;
            ensure!(!ws.projects.active().editor.buffer().pinned());
            let saved: toml::Value = toml::from_str(&fs::read_to_string(&file)?)?;
            ensure!(saved["bindings"].as_array().unwrap().len() == 3);
            Ok(())
        })??;
        Ok(())
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_keymap_missing_profile_on_startup_requires_reselection() -> Result<()> {
    use std::time::Duration;
    let temp = tempfile::tempdir()?;
    let data = temp.path().join("profile/data");
    let profile = data.join("keymaps/profiles/travel.toml");
    fs::create_dir_all(profile.parent().unwrap())?;
    let settings = data.join("settings.toml");
    fs::write(
        &settings,
        "[keymap]\nprofile = 'travel' # keep\nvim = false\n",
    )?;
    run_config_test(temp.path(), async move |handle, app| {
        ensure!(handle.update(app, |ws, _, _| &*ws.shortcut_context().profile == "builtin")?);
        fs::write(
            &profile,
            "[[bindings]]\nkeys = 'F9'\ncommand = 'buffer.pin'\n",
        )?;
        for _ in 0..100 {
            app.background_executor()
                .timer(Duration::from_millis(30))
                .await;
            if handle.update(app, |ws, _, _| ws.keymap_profiles().any(|p| p == "travel"))? {
                break;
            }
        }
        handle.update(app, |ws, window, cx| -> Result<()> {
            ensure!(ws.keymap_profiles().any(|p| p == "travel"));
            key(ws, "f9", false, window, cx)?;
            ensure!(
                !ws.projects.active().editor.buffer().pinned(),
                "recreated profile silently reactivated"
            );
            ensure!(
                !ws.shortcut_context().vim && fs::read_to_string(&settings)?.contains("# keep")
            );
            ws.execute_command(
                "keymap.select_profile",
                json!({"profile":"travel"}),
                Call::user(Source::Menu),
                window,
                cx,
            )
            .into_ready()
            .unwrap()?;
            key(ws, "f9", false, window, cx)?;
            ensure!(ws.projects.active().editor.buffer().pinned());
            Ok(())
        })??;
        Ok(())
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_keymap_rechecks_placeholder_arguments_after_registration() -> Result<()> {
    use super::super::config::{Entry, Location};
    use nanobug::commands::{Definition, Execution, Parameter, Risk, TargetKind, Type};
    use std::sync::Arc;
    let temp = tempfile::tempdir()?;
    let file = temp.path().join("profile/data/keymaps/user.toml");
    fs::create_dir_all(file.parent().unwrap())?;
    fs::write(
        &file,
        "[[bindings]]\nkeys='F9'\ncommand='account.pin'\nargs={password='temporary'}\n",
    )?;
    run_config_test(temp.path(), async move |handle, app| {
        handle.update(app, |ws, window, cx| -> Result<()> {
            key(ws, "f9", false, window, cx)?;
            ensure!(!ws.projects.active().editor.buffer().pinned());
            let before = fs::read_to_string(&file)?;
            let mut draft = ws.keymap_bindings(Location::Global)?.to_vec();
            draft.push(Entry {
                keys: "F10".into(),
                command: Some("buffer.pin".into()),
                ..Entry::default()
            });
            let plan = ws.prepare_keymap_bindings(Location::Global, draft)?;
            Arc::make_mut(&mut ws.command_registry).register_named::<serde_json::Value, bool>(
                "account.pin",
                Definition::new("account.pin", TargetKind::Document)
                    .parameter(Parameter::new("password", Type::String).sensitive("account.read"))
                    .risk(Risk::Medium)
                    .returns(Type::Bool),
                |_, _, _| Ok(()),
                |ws, ui, invocation, _| {
                    ws.projects
                        .active_mut()
                        .editor
                        .set_tab_pinned(invocation.target.buffer.unwrap(), true);
                    ws.sync(ui.window, ui.cx);
                    Execution::success(true)
                },
            )?;
            key(ws, "f9", false, window, cx)?;
            ensure!(
                !ws.projects.active().editor.buffer().pinned(),
                "newly sensitive literal dispatched"
            );
            ensure!(
                ws.commit_keymap(plan, window, cx).is_err() && fs::read_to_string(&file)? == before,
                "stale draft rewrote a newly sensitive argument"
            );
            ws.execute_command(
                "keymap.edit",
                json!({"index":0,"binding":{"keys":"F9","command":"buffer.pin"}}),
                Call::user(Source::Menu),
                window,
                cx,
            )
            .into_ready()
            .unwrap()?;
            ensure!(!fs::read_to_string(&file)?.contains("temporary"));
            key(ws, "f9", false, window, cx)?;
            ensure!(ws.projects.active().editor.buffer().pinned());
            Ok(())
        })??;
        Ok(())
    })
}
