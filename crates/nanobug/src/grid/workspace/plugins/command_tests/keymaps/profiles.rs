use super::*;
use nanobug::vim::Mode;

mod retry;

fn review_archive(
    profile: &Path,
    version: &str,
    include_profile: bool,
) -> Result<std::path::PathBuf> {
    let [commands, mappings, profiles] = native_test::examples::plugin_keymaps();
    let manifest = format!(
        "name='Review'\nid='bridge'\nversion='{version}'\n{commands}\n[engines]\nnanobug='*'\n[[modules]]\nid='git'\nwasm='main.wasm'\n"
    );
    let mappings = if include_profile {
        mappings + &profiles
    } else {
        mappings
    };
    archive_guest(profile, "Review", &manifest, Some(&mappings))
}

fn install_review(profile: &Path) -> Result<String> {
    let archive = review_archive(profile, "1.0.0", true)?;
    let store = InstallStore::new(profile.to_owned());
    let package = store.prepare(&archive)?;
    Ok(store
        .install(package, &Default::default())?
        .release
        .manifest
        .identity()
        .namespace())
}

#[test]
#[ignore = "requires Windows GPUI, matching runtime and NANOBUG_COMMAND_BRIDGE_WASM"]
fn native_review_profile_survives_launcher_and_pending_project_without_stale_commands() -> Result<()>
{
    use crate::grid::{keymap::Location, workspace::layout::Focus};
    let (folder, options) = fixture()?;
    let profile = folder.path().join("plugins");
    let second = folder.path().join("second");
    fs::create_dir(&second)?;
    let ns = install_review(&profile)?;
    let open = command_id(&ns, "open");
    let review = format!("plugin.{ns}.review");
    native_test::run_async(
        folder.path().join("project"),
        options,
        |ws| ws.projects.active_mut().focus_pane(Focus::Editor),
        async move |handle, app| {
            native_test::prepare_project_layout(handle, app).await?;
            start_session(handle, app).await?;
            wait(handle, app, |ws| ws.keymap_profiles().any(|p| p == review)).await?;
            run(
                handle,
                app,
                "keymap.select_profile",
                json!({"profile":review}),
            )
            .await??;
            for launcher in [false, true] {
                handle.update(app, |ws, w, cx| -> Result<()> {
                    ensure!(ws.shortcut_context().profile.as_ref() == review);
                    if launcher {
                        ws.open_start_tab(w, cx);
                        ensure!(ws.projects.start().is_some());
                    } else {
                        ws.open_project(&second, w, cx);
                        ws.projects.active_mut().focus_pane(Focus::Editor);
                        ws.sync(w, cx);
                    }
                    ensure!(ws.command_registry().definition(&open).is_none());
                    ensure!(!ws.keymap_profiles().any(|p| p == review));
                    ensure!(ws.shortcut_context().profile.as_ref() == "builtin");
                    let sent = ws.plugins.request_id;
                    key(ws, "f12", w, cx)?;
                    ensure!(ws.plugins.request_id == sent);
                    let global: toml::Value =
                        toml::from_str(&fs::read_to_string(profile.join("data/settings.toml"))?)?;
                    ensure!(
                        ws.keymap_preferences(Location::Global).0 == Some(review.as_str())
                            && global["keymap"]["profile"].as_str() == Some(&review),
                        "temporary command loss reset the global selection (launcher={launcher})"
                    );
                    ensure!(ws.select_tab(0, w, cx));
                    ws.sync(w, cx);
                    Ok(())
                })??;
                wait(handle, app, |ws| {
                    ws.command_registry().definition(&open).is_some()
                })
                .await?;
                handle.update(app, |ws, _, _| -> Result<()> {
                    ensure!(ws.shortcut_context().profile.as_ref() == review);
                    ensure!(
                        ws.command_hints()
                            .keys(&open, &json!({}))
                            .contains(&"F12".into())
                    );
                    Ok(())
                })??;
            }
            handle.update(app, |ws, w, cx| -> Result<()> {
                key(ws, "f10", w, cx)?;
                ensure!(ws.projects.active().editor.buffer().pinned());
                let sent = ws.plugins.request_id;
                key(ws, "f12", w, cx)?;
                ensure!(ws.plugins.request_id == sent + 1);
                Ok(())
            })?
        },
    )
}

#[test]
#[ignore = "requires Windows GPUI, matching runtime and NANOBUG_COMMAND_BRIDGE_WASM"]
fn native_review_profile_retires_on_disable_uninstall_or_removed_declaration() -> Result<()> {
    use crate::grid::{keymap::Location, workspace::layout::Focus};
    use std::os::windows::fs::OpenOptionsExt;
    enum Removal {
        Disable,
        Uninstall,
        Upgrade,
    }
    let (folder, options) = fixture()?;
    let profile = folder.path().join("plugins");
    let ns = install_review(&profile)?;
    let open = command_id(&ns, "open");
    let review = format!("plugin.{ns}.review");
    native_test::run_async(
        folder.path().join("project"),
        options,
        |ws| ws.projects.active_mut().focus_pane(Focus::Editor),
        async move |handle, app| {
            native_test::prepare_project_layout(handle, app).await?;
            start_session(handle, app).await?;
            let available = |ws: &Workspace| ws.keymap_profiles().any(|p| p == review);
            wait(handle, app, available).await?;
            let send = |app: &mut AsyncApp, action| {
                handle.update(app, |ws, _, _| {
                    ws.plugins.session.as_ref().unwrap().send(action)
                })
            };
            for reason in [Removal::Disable, Removal::Uninstall, Removal::Upgrade] {
                let projects = profile.join("data/keymaps/projects");
                let closed = projects.join(format!("{}.toml", "a".repeat(64)));
                let other = projects.join(format!("{}.toml", "b".repeat(64)));
                let late = projects.join(format!("{}.toml", "c".repeat(64)));
                let pending = "profile='plugin.other.review'\n";
                fs::write(&closed, format!("profile='{review}'\nvim=false\n"))?;
                fs::write(&other, pending)?;
                fs::write(&late, "profile='builtin'\n")?;
                let exclusive = fs::OpenOptions::new()
                    .read(true)
                    .share_mode(0)
                    .open(&closed)?;
                let blocked = fs::OpenOptions::new()
                    .read(true)
                    .share_mode(0)
                    .open(&late)?;
                run(
                    handle,
                    app,
                    "keymap.select_profile",
                    json!({"profile":review}),
                )
                .await??;
                handle.update(app, |ws, w, cx| -> Result<()> {
                    ensure!(ws.shortcut_context().profile.as_ref() == review);
                    ws.open_start_tab(w, cx);
                    ensure!(!available(ws));
                    ensure!(ws.keymap_preferences(Location::Global).0 == Some(review.as_str()));
                    Ok(())
                })??;
                match reason {
                    Removal::Disable => send(app, Action::SetEnabled(ns.clone(), false))??,
                    Removal::Uninstall => send(app, Action::Uninstall(ns.clone()))??,
                    Removal::Upgrade => {
                        let archive = review_archive(&profile, "2.0.0", false)?;
                        install_zip(handle, app, &archive).await?;
                    }
                }
                wait(handle, app, |ws| {
                    let installed = &ws.plugins.view.installed;
                    match reason {
                        Removal::Disable => installed.iter().any(|r| !r.enabled),
                        Removal::Uninstall => installed.is_empty(),
                        Removal::Upgrade => installed
                            .iter()
                            .any(|r| r.release.manifest.version.major == 2),
                    }
                })
                .await?;
                handle.update(app, |ws, w, cx| -> Result<()> {
                    ensure!(ws.keymap_preferences(Location::Global).0 == Some("builtin"));
                    drop(exclusive);
                    ws.refresh_keymap(w, cx);
                    ensure!(
                        fs::read_to_string(&closed)? == "profile=\"builtin\"\nvim=false\n",
                        "unopened project kept the withdrawn plugin profile"
                    );
                    ensure!(fs::read_to_string(&other)? == pending);
                    let global: toml::Value =
                        toml::from_str(&fs::read_to_string(profile.join("data/settings.toml"))?)?;
                    ensure!(global["keymap"]["profile"].as_str() == Some("builtin"));
                    ensure!(ws.select_tab(0, w, cx));
                    ws.sync(w, cx);
                    Ok(())
                })??;
                match reason {
                    Removal::Disable => send(app, Action::SetEnabled(ns.clone(), true))??,
                    Removal::Uninstall | Removal::Upgrade => {
                        let version = if matches!(reason, Removal::Upgrade) {
                            "3.0.0"
                        } else {
                            "1.0.0"
                        };
                        install_zip(handle, app, &review_archive(&profile, version, true)?).await?;
                    }
                }
                wait(handle, app, available).await?;
                handle.update(app, |ws, w, cx| -> Result<()> {
                    // A withdrawal observed while this file was unreadable cannot
                    // invalidate an explicit choice made after the provider came back.
                    drop(blocked);
                    let selected = format!("profile='{review}' # new choice\n");
                    fs::write(&late, &selected)?;
                    ws.refresh_keymap(w, cx);
                    ensure!(
                        fs::read_to_string(&late)? == selected,
                        "lost fresh plugin choice"
                    );
                    ensure!(ws.shortcut_context().profile.as_ref() == "builtin");
                    ensure!(ws.command_hints().keys(&open, &json!({})) == ["Space g g"]);
                    Ok(())
                })??;
            }
            Ok(())
        },
    )
}

#[test]
#[ignore = "requires Windows GPUI, matching runtime and NANOBUG_COMMAND_BRIDGE_WASM"]
fn native_guide_plugin_keymaps_install_as_a_leader_group_and_opt_in_profile() -> Result<()> {
    let (folder, options) = fixture()?;
    let ns = install_review(&folder.path().join("plugins"))?;
    let open = command_id(&ns, "open");
    let review = format!("plugin.{ns}.review");
    native_test::run_async(
        folder.path().join("project"),
        options,
        |ws| {
            ws.projects
                .active_mut()
                .focus_pane(crate::grid::workspace::layout::Focus::Editor)
        },
        async move |handle, app| {
            native_test::prepare_project_layout(handle, app).await?;
            start_session(handle, app).await?;
            wait(handle, app, |ws| {
                ws.command_registry().definition(&open).is_some()
            })
            .await?;
            handle.update(app, |ws, w, cx| -> Result<()> {
                ensure!(ws.keymap_profiles().any(|p| p == review));
                ensure!(ws.command_hints().keys(&open, &json!({})) == ["Space g g"]);
                let sent = ws.plugins.request_id;
                key(ws, "space", w, cx)?;
                let root = ws.registered_hint().context("Leader")?;
                ensure!(root.rows.iter().any(|r| r.label == "g" && r.name == "Git"));
                key(ws, "g", w, cx)?;
                let hint = ws.registered_hint().context("Group")?;
                let expected = match nanobug::i18n::locale() {
                    nanobug::i18n::Locale::English => "Open Git panel",
                    nanobug::i18n::Locale::SimplifiedChinese => "打开 Git 面板",
                };
                ensure!(
                    hint.rows
                        .iter()
                        .any(|r| r.label == "g" && r.name == expected)
                );
                key(ws, "g", w, cx)?;
                ensure!(ws.plugins.request_id == sent + 1);
                Ok(())
            })??;
            wait(handle, app, |ws| {
                ws.plugins
                    .view
                    .runtime_status
                    .get(&ns)
                    .is_some_and(|s| s.pending == 0)
            })
            .await?;
            run(
                handle,
                app,
                "keymap.select_profile",
                json!({"profile":review}),
            )
            .await??;
            handle.update(app, |ws, w, cx| -> Result<()> {
                ensure!(
                    ws.command_hints()
                        .keys(&open, &json!({}))
                        .contains(&"F12".into())
                );
                key(ws, "f10", w, cx)?;
                ensure!(ws.projects.active().editor.buffer().pinned());
                let sent = ws.plugins.request_id;
                key(ws, "f12", w, cx)?;
                ensure!(ws.plugins.request_id == sent + 1);
                Ok(())
            })?
        },
    )
}

#[test]
#[ignore = "requires Windows GPUI, matching runtime and NANOBUG_COMMAND_BRIDGE_WASM"]
fn native_center_migrated_plugin_override_keeps_empty_and_restores_defaults() -> Result<()> {
    use crate::grid::keymap::Location;
    use gpui::EntityInputHandler;
    let (folder, options) = fixture()?;
    let profile = folder.path().join("plugins");
    let ns = package(&profile, "Override")?;
    let id = command_id(&ns, "choose");
    let config = profile.join("config");
    fs::create_dir_all(&config)?;
    let original = serde_json::to_vec(&json!({
        "applied":{"shortcuts":{&ns:{"choose":"F11"}}},
        "draft":{"shortcuts":{&ns:{"choose":"F9"}}}
    }))?;
    let legacy = config.join("global.json");
    fs::write(&legacy, &original)?;
    native_test::run_async_visible(
        folder.path().join("project"),
        options,
        |_| {},
        async move |handle, app| {
            native_test::prepare_project_layout(handle, app).await?;
            wait(handle, app, |ws| {
                ws.command_registry().definition(&id).is_some()
            })
            .await?;
            handle.update(app, |ws, w, cx| -> Result<()> {
                let open = |ws: &mut Workspace,
                            w: &mut gpui::Window,
                            cx: &mut gpui::Context<Workspace>|
                 -> Result<()> {
                    ws.execute_command(
                        "keymap.open",
                        json!({"command":id}),
                        Call::user(Source::Menu),
                        w,
                        cx,
                    )
                    .into_ready()
                    .unwrap()?;
                    ensure!(
                        ws.palette
                            .as_ref()
                            .and_then(|p| p.selected())
                            .is_some_and(|r| r.id == id)
                    );
                    Ok(())
                };
                let before = ws.plugins.request_id;
                ensure!(ws.command_hints().keys(&id, &json!({})) == ["F11"]);
                open(ws, w, cx)?;
                for name in ["tab", "u", "escape"] {
                    key(ws, name, w, cx)?;
                }
                ensure!(
                    ws.command_hints().primary(&id).is_none(),
                    "package shortcut reactivated"
                );
                let disabled = &ws.keymap_bindings(Location::Global)?[0];
                ensure!(
                    disabled.replace_default
                        && disabled.unbind
                        && disabled.keys.is_empty()
                        && disabled.command.as_deref() == Some(id.as_str())
                );
                open(ws, w, cx)?;
                for name in ["enter", "enter"] {
                    key(ws, name, w, cx)?;
                }
                ws.replace_text_in_range(None, "F9", w, cx);
                for name in ["ctrl-s", "escape"] {
                    key(ws, name, w, cx)?;
                }
                ensure!(
                    ws.command_hints().keys(&id, &json!({})) == ["F9"],
                    "replacement not saved"
                );
                open(ws, w, cx)?;
                for name in ["tab", "j", "enter", "enter"] {
                    key(ws, name, w, cx)?;
                }
                ws.replace_text_in_range(None, "F8", w, cx);
                for name in ["ctrl-s", "escape"] {
                    key(ws, name, w, cx)?;
                }
                let project = ws.keymap_bindings(Location::Project)?;
                ensure!(
                    project.len() == 2
                        && project[0].unbind
                        && project.iter().all(|e| !e.replace_default),
                    "project copied a global-only override"
                );
                ensure!(
                    ws.command_hints().keys(&id, &json!({})) == ["F8"],
                    "project failed to mask F9"
                );
                open(ws, w, cx)?;
                for name in ["tab", "j", "s", "y", "escape"] {
                    key(ws, name, w, cx)?;
                }
                ensure!(ws.command_hints().keys(&id, &json!({})) == ["F9"]);
                open(ws, w, cx)?;
                for name in ["tab", "d", "escape"] {
                    key(ws, name, w, cx)?;
                }
                ensure!(
                    ws.command_hints().keys(&id, &json!({})) == ["Space g g"],
                    "default not restored"
                );
                ensure!(ws.plugins.request_id == before, "editing dispatched plugin");
                ensure!(
                    fs::read(legacy)? == original,
                    "migration changed original draft"
                );
                open(ws, w, cx)?;
                for name in ["tab", "m", "down", "down", "down", "enter"] {
                    key(ws, name, w, cx)?;
                }
                ensure!(
                    ws.palette.is_none() && ws.plugins.open && ws.plugins.manager.detail.is_some(),
                    "provider link did not navigate to the installed plugin"
                );
                Ok(())
            })?
        },
    )
}

fn package(profile: &Path, name: &str) -> Result<String> {
    let keys = r#"
version=1
[[groups]]
keys="<leader>g"
title="Fixture group"
[[bindings]]
keys="<leader>gg"
command="choose"
title="Choose command"
[[profiles]]
name="alternate"
[[profiles.bindings]]
keys="F10"
command="buffer.pin"
[[profiles]]
name="private"
[[profiles.bindings]]
keys="F9"
command="plugins.update_credential"
"#;
    let archive = archive_with_keymaps(
        profile,
        name,
        "1.0.0",
        "keymaps='keymaps.toml'",
        "[[commands]]\nid='choose'\ntitle='Legacy title'\nmodule='main'\nkey='F12'\ncontexts=['editor_normal']\nactivity_icon='branch'",
        Some(keys),
    )?;
    let store = InstallStore::new(profile.to_owned());
    let package = store.prepare(&archive)?;
    Ok(store
        .install(package, &Default::default())?
        .release
        .manifest
        .identity()
        .namespace())
}

#[test]
#[ignore = "requires Windows GPUI, matching runtime and NANOBUG_COMMAND_BRIDGE_WASM"]
fn native_replacing_plugin_key_keeps_its_condition_and_moves_the_leader_hint() -> Result<()> {
    let (folder, options) = fixture()?;
    let namespace = package(&folder.path().join("plugins"), "Conditional")?;
    let id = command_id(&namespace, "choose");
    native_test::run_async_visible(
        folder.path().join("project"),
        options,
        |_| {},
        async move |handle, app| {
            native_test::prepare_project_layout(handle, app).await?;
            wait(handle, app, |ws| {
                ws.command_registry().definition(&id).is_some()
            })
            .await?;
            handle.update(app, |ws, w, cx| -> Result<()> {
                for (index, condition) in [(None, "false"), (Some(0), "true")] {
                    let mut edit = json!({"binding": {
                        "keys": "<Leader> g x", "when": condition,
                        "replace_default": true, "command": id,
                    }});
                    if let Some(index) = index {
                        edit["index"] = json!(index);
                    }
                    ws.execute_command("keymap.edit", edit, Call::user(Source::Menu), w, cx)
                        .into_ready()
                        .unwrap()?;
                    let keys = ws.command_hints().keys(&id, &json!({}));
                    if condition == "false" {
                        ensure!(keys.is_empty(), "overwrote user condition: {keys:?}");
                    } else {
                        ensure!(keys == ["Space g x"]);
                    }
                }
                ws.projects.active_mut().editor.buffer_mut().vim.mode = Mode::Visual;
                ensure!(
                    ws.command_hints().primary(&id).is_none(),
                    "user condition bypassed the declared command context"
                );
                ws.projects.active_mut().editor.buffer_mut().vim.mode = Mode::Normal;
                key(ws, "space", w, cx)?;
                key(ws, "g", w, cx)?;
                let group = ws.registered_hint().context("missing group")?;
                ensure!(
                    !group.rows.iter().any(|row| row.label == "g"),
                    "old path survived"
                );
                let leaf = group
                    .rows
                    .iter()
                    .find(|row| row.label == "x")
                    .context("replacement path")?;
                let count = ws.plugins.request_id;
                ws.activate_registered_hint(group.deadline, leaf, w, cx);
                ensure!(ws.plugins.request_id == count + 1);
                Ok(())
            })?
        },
    )
}

#[test]
#[ignore = "requires Windows GPUI, matching runtime and NANOBUG_COMMAND_BRIDGE_WASM"]
fn native_shortcut_matches_help_and_yields_to_text_input() -> Result<()> {
    let (folder, options) = fixture()?;
    let profile = folder.path().join("plugins");
    let ns = package(&profile, "Keys Fixture")?;
    let id = command_id(&ns, "choose");
    let config = profile.join("config");
    fs::create_dir_all(&config)?;
    fs::write(
        config.join("global.json"),
        serde_json::to_vec(&json!({
            "applied":{"shortcuts":{&ns:{"choose":"F11"}}},
            "draft":{"shortcuts":{&ns:{"choose":"F9"}}}
        }))?,
    )?;
    let second = folder.path().join("second");
    fs::create_dir(&second)?;
    native_test::run_async_visible(
        folder.path().join("project"),
        options,
        |_| {},
        async move |handle, app| {
            native_test::prepare_project_layout(handle, app).await?;
            for project in [None, Some(second)] {
                if let Some(second) = project {
                    handle.update(app, |ws, w, cx| -> Result<()> {
                        let (index, _) = ws.projects.add(second, None);
                        ensure!(ws.select_tab(index, w, cx));
                        Ok(())
                    })??;
                }
                wait(handle, app, |ws| {
                    ws.command_registry().definition(&id).is_some()
                })
                .await?;
                handle.update(app, |ws, w, cx| {
                    if ws.plugins.trust_dialog.is_some() {
                        ws.cancel_project_trust(Source::Keyboard, w, cx);
                    }
                })?;
                wait(handle, app, |ws| ws.plugins.trust_dialog.is_none()).await?;
                handle.update(app, |ws, w, cx| -> Result<()> {
                    ws.projects
                        .active_mut()
                        .focus_pane(crate::grid::workspace::layout::Focus::Editor);
                    ws.sync(w, cx);
                    let context = ws.shortcut_context();
                    ensure!(
                        ws.command_hints().keys(&id, &json!({})) == ["F11"],
                        "project {:?} owner {}/{}/{:?} failed migration: {:?}",
                        context.project,
                        context.focus,
                        context.mode,
                        context.modal,
                        ws.keymap
                            .resolver
                            .map()
                            .explain(&"F11".parse()?, &context)
                            .into_iter()
                            .map(|entry| entry.reason)
                            .collect::<Vec<_>>()
                    );
                    let labels = ws.plugin_key_help();
                    ensure!(
                        labels.iter().any(|line| line.contains("F11")
                            && line.contains("Keys Fixture · Choose command")),
                        "{labels:?}"
                    );
                    let baseline = ws.plugins.request_id;
                    key(ws, "f12", w, cx)?;
                    ensure!(ws.plugins.request_id == baseline);
                    key(ws, "f11", w, cx)?;
                    ensure!(ws.plugins.request_id == baseline + 1);
                    for mode in [Mode::Insert, Mode::Visual] {
                        ws.projects.active_mut().editor.buffer_mut().vim.mode = mode;
                        ensure!(ws.accepts_native_text() == (mode == Mode::Insert));
                        ensure!(ws.command_hints().primary(&id).is_none());
                        key(ws, "f11", w, cx)?;
                        ensure!(ws.plugins.request_id == baseline + 1);
                    }
                    ws.projects.active_mut().editor.buffer_mut().vim.mode = Mode::Normal;
                    // Plain editing permits explicit command invocation, never a legacy
                    // EditorNormal binding or a help label advertising that binding.
                    for enabled in [false, true] {
                        ws.execute_command(
                            "keymap.set_vim",
                            json!({"scope":"project","enabled":enabled}),
                            Call::user(Source::Menu),
                            w,
                            cx,
                        ).into_ready().unwrap()?;
                        let keys = ws.command_hints().keys(&id, &json!({}));
                        let help = ws.plugin_key_help();
                        ensure!(keys.iter().any(|key| key == "F11") == enabled);
                        ensure!(help.iter().any(|row| row.contains("F11")
                            && row.contains("Keys Fixture · Choose command")) == enabled,
                            "Vim enabled={enabled}, {help:?}");
                        if !enabled {
                            key(ws, "f11", w, cx)?;
                            ensure!(ws.plugins.request_id == baseline + 1);
                        }
                    }
                    use crate::grid::windows::plugin_manager::{Detail, rows::Target};
                    ws.open_plugin_manager(w, cx);
                    ws.plugins.manager.focus_detail(ns.clone(), Detail::Settings);
                    ws.plugin_refresh(w, cx);
                    let (index, row) = ws.plugin_manager_view().into_action_rows().into_iter().enumerate()
                        .find(|(_, row)| matches!(&row.target, Target::ConfigureShortcut(command) if command == &id))
                        .context("missing manager shortcut link")?;
                    ensure!(row.label.contains("F11") && !row.label.contains("F9"), "{}", row.label);
                    ws.plugins.manager.selection = index;
                    ws.execute_command("plugins.activate", json!({}), Call::user(Source::Menu), w, cx)
                        .into_ready()
                        .context("expected synchronous manager activation")??;
                    let selected = ws.palette.as_ref().and_then(|palette| palette.selected())
                        .context("manager did not navigate")?;
                    ensure!(!ws.plugins.open && selected.id == id && selected.keys == ["F11"]);
                    key(ws, "escape", w, cx)?;
                    Ok(())
                })??;
            }
            Ok(())
        },
    )
}

#[test]
#[ignore = "requires Windows GPUI, matching runtime and NANOBUG_COMMAND_BRIDGE_WASM"]
fn native_plugin_profile_requires_selection_and_rechecks_restored_bindings() -> Result<()> {
    let (folder, options) = fixture()?;
    let profile = folder.path().join("plugins");
    let ns = package(&profile, "Profile")?;
    let id = command_id(&ns, "choose");
    let alternate = format!("plugin.{ns}.alternate");
    let private = format!("plugin.{ns}.private");
    native_test::run_async_visible(
        folder.path().join("project"),
        options,
        |_| {},
        async move |handle, app| {
            native_test::prepare_project_layout(handle, app).await?;
            wait(handle, app, |ws| {
                ws.command_registry().definition(&id).is_some()
            })
            .await?;
            handle.update(app, |ws, w, cx| -> Result<()> {
                ensure!(ws.keymap_profiles().any(|p| p == alternate));
                ensure!(!ws.keymap_profiles().any(|p| p == private));
                ensure!(
                    !ws.command_hints()
                        .keys("buffer.pin", &json!({}))
                        .contains(&"F10".into())
                );
                ensure!(ws.command_hints().primary(&id).as_deref() == Some("Space g g"));
                key(ws, "space", w, cx)?;
                let root = ws.registered_hint().context("Leader hint")?;
                let group = root
                    .rows
                    .iter()
                    .find(|row| row.label == "g" && row.name == "Fixture group")
                    .context("missing localized group")?;
                ws.activate_registered_hint(root.deadline, group, w, cx);
                let hint = ws.registered_hint().context("group hint")?;
                ensure!(
                    hint.rows
                        .iter()
                        .any(|row| row.label == "g" && row.name == "Choose command")
                );
                key(ws, "backspace", w, cx)?;
                ensure!(ws.registered_hint().context("backspace lost group")?.prefix == "Space");
                key(ws, "escape", w, cx)?;
                ensure!(ws.registered_hint().is_none());
                ws.execute_command(
                    "keymap.select_profile",
                    json!({"scope":"global","profile":alternate}),
                    Call::user(Source::Menu),
                    w,
                    cx,
                )
                .into_ready()
                .unwrap()?;
                key(ws, "f10", w, cx)?;
                ensure!(ws.projects.active().editor.buffer().pinned());
                ws.execute_command(
                    "keymap.edit",
                    json!({"binding":{"keys":"F11","command":id}}),
                    Call::user(Source::Menu),
                    w,
                    cx,
                )
                .into_ready()
                .unwrap()?;
                Ok(())
            })??;
            for enabled in [false, true] {
                handle.update(app, |ws, _, _| {
                    ws.plugins
                        .session
                        .as_ref()
                        .unwrap()
                        .send(Action::SetEnabled(ns.clone(), enabled))
                })??;
                wait(handle, app, |ws| {
                    ws.command_registry().definition(&id).is_some() == enabled
                })
                .await?;
                handle.update(app, |ws, w, cx| -> Result<()> {
                    let context = ws.shortcut_context();
                    ensure!(context.profile.as_ref() == "builtin");
                    ensure!(
                        ws.keymap
                            .resolver
                            .map()
                            .resolve(&"Space g g".parse()?, &context)
                            .is_some()
                            == enabled
                    );
                    ensure!(
                        ws.keymap
                            .resolver
                            .map()
                            .resolve(&"F11".parse()?, &context)
                            .and_then(|binding| binding.command.as_ref())
                            == Some(&id)
                    );
                    let before = ws.plugins.request_id;
                    key(ws, "f11", w, cx)?;
                    ensure!(ws.plugins.request_id == before + u64::from(enabled));
                    if !enabled {
                        ensure!(ws.notifications.latest().is_some());
                    }
                    Ok(())
                })??;
            }
            Ok(())
        },
    )
}
