//! Real SDK registrations and manifest defaults share one project key table.
use super::*;
use crate::grid::workspace::layout::Focus;
use nanobug::plugins::package::Identity;

const DYNAMIC: &str = r#"
[[commands]]
id = "register"
title = "Register"
module = "main"
api = { access = "user", parameters = [{ name = "key", kind = "string" }], result = "json" }
[[commands]]
id = "remove"
title = "Remove"
module = "main"
api = { access = "user", result = "json" }
"#;

async fn registration(
    handle: WindowHandle<Workspace>,
    app: &mut AsyncApp,
    namespace: &str,
    key: Option<&str>,
) -> Result<()> {
    let (action, args) = match key {
        Some(key) => ("register", json!({"key":key})),
        None => ("remove", json!({})),
    };
    let id = command_id(namespace, action);
    wait(handle, app, |ws| {
        ws.command_registry().definition(&id).is_some()
    })
    .await?;
    let result = run(handle, app, &id, args).await??;
    ensure!(result["status"] == "success", "{action}: {result}");
    let dynamic = command_id(namespace, "runtime");
    wait(handle, app, |ws| {
        ws.command_registry().definition(&dynamic).is_some() == key.is_some()
    })
    .await
}

fn check_key(ws: &Workspace, id: &str, expected: Option<&str>) -> Result<()> {
    let actual = ws.command_hints().primary(id);
    ensure!(
        actual.as_deref() == expected,
        "{id}: expected {expected:?}, got {actual:?}"
    );
    Ok(())
}

fn manifest_key(profile: &Path, key: &str) -> Result<(std::path::PathBuf, String)> {
    let zip = archive(
        profile,
        "Manifest",
        "1.0.0",
        "",
        &format!("[[commands]]\nid='echo'\ntitle='Echo'\nmodule='main'\nkey='{key}'"),
    )?;
    let namespace = Identity::new("Manifest".into(), "bridge".into())?.namespace();
    Ok((zip, command_id(&namespace, "echo")))
}

#[test]
#[ignore = "requires Windows GPUI, matching runtime and NANOBUG_COMMAND_BRIDGE_WASM"]
fn native_plugin_dynamic_key_survives_a_later_manifest_default_and_releases_on_remove() -> Result<()>
{
    let (folder, options) = fixture()?;
    let profile = folder.path().join("plugins");
    let owner = install(
        &profile,
        "Earlier",
        "experiments.commands='commands-1'",
        DYNAMIC,
    )?;
    let dynamic = command_id(&owner, "runtime");
    let (zip, other) = manifest_key(&profile, "F10")?;
    native_test::run_async(
        folder.path().join("project"),
        options,
        |ws| ws.projects.active_mut().focus_pane(Focus::Editor),
        async move |handle, app| {
            native_test::prepare_project_layout(handle, app).await?;
            start_session(handle, app).await?;
            registration(handle, app, &owner, Some("F10")).await?;
            handle
                .update(app, |ws, _, _| check_key(ws, &dynamic, Some("F10")))?
                .context("runtime F10 before the later installation")?;
            install_zip(handle, app, &zip).await?;
            wait(handle, app, |ws| {
                ws.command_registry().definition(&other).is_some()
            })
            .await?;
            handle.update(app, |ws, _, _| -> Result<()> {
                check_key(ws, &other, None).context("the later manifest took the existing F10")?;
                check_key(ws, &dynamic, Some("F10"))
            })??;
            handle.update(app, |ws, w, cx| -> Result<()> {
                ws.open_start_tab(w, cx);
                ensure!(ws.projects.start().is_some());
                ensure!(ws.command_registry().definition(&dynamic).is_none());
                ensure!(ws.select_tab(0, w, cx));
                ws.sync(w, cx);
                check_key(ws, &dynamic, Some("F10"))
            })??;
            for (edit, winner) in [
                (
                    json!({"binding":{"keys":"F10","command":other}}),
                    Some(&other),
                ),
                (
                    json!({"index":0,"binding":{"keys":"F10","unbind":true}}),
                    None,
                ),
                (json!({"index":0}), Some(&dynamic)),
            ] {
                run(handle, app, "keymap.edit", edit).await??;
                handle.update(app, |ws, w, cx| -> Result<()> {
                    for id in [&dynamic, &other] {
                        check_key(ws, id, (winner == Some(id)).then_some("F10"))?;
                    }
                    let before = ws.plugins.request_id;
                    key(ws, "f10", w, cx)?;
                    ensure!(ws.plugins.request_id == before + u64::from(winner.is_some()));
                    Ok(())
                })??;
            }
            registration(handle, app, &owner, None).await?;
            handle.update(app, |ws, _, _| check_key(ws, &other, Some("F10")))??;
            registration(handle, app, &owner, Some("F10")).await?;
            handle.update(app, |ws, _, _| -> Result<()> {
                check_key(ws, &dynamic, None)?;
                check_key(ws, &other, Some("F10"))
            })?
        },
    )
}

#[test]
#[ignore = "requires Windows GPUI, matching runtime and NANOBUG_COMMAND_BRIDGE_WASM"]
fn native_plugin_leader_defaults_follow_registration_order_across_nested_paths() -> Result<()> {
    let (folder, options) = fixture()?;
    let profile = folder.path().join("plugins");
    let guest = |name| install(&profile, name, "experiments.commands='commands-1'", DYNAMIC);
    let first = guest("Earlier")?;
    let second = guest("Later")?;
    let leaf = command_id(&first, "runtime");
    let parent = command_id(&second, "runtime");
    let (zip, manifest) = manifest_key(&profile, "<leader>g")?;
    native_test::run_async(
        folder.path().join("project"),
        options,
        |ws| ws.projects.active_mut().focus_pane(Focus::Editor),
        async move |handle, app| {
            native_test::prepare_project_layout(handle, app).await?;
            start_session(handle, app).await?;
            registration(handle, app, &first, Some("<leader>gg")).await?;
            registration(handle, app, &second, Some("<leader>g")).await?;
            for (leaf_wins, replace) in [
                (true, Some((&first, "<leader>gg"))),
                (false, Some((&second, "<leader>g"))),
                (true, None),
            ] {
                handle.update(app, |ws, w, cx| -> Result<()> {
                    check_key(ws, &leaf, leaf_wins.then_some("Space g g"))?;
                    check_key(ws, &parent, (!leaf_wins).then_some("Space g"))?;
                    let before = ws.plugins.request_id;
                    key(ws, "space", w, cx)?;
                    key(ws, "g", w, cx)?;
                    if leaf_wins {
                        ensure!(ws.plugins.request_id == before);
                        key(ws, "g", w, cx)?;
                    }
                    ensure!(ws.plugins.request_id == before + 1);
                    Ok(())
                })??;
                if let Some((owner, key)) = replace {
                    registration(handle, app, owner, None).await?;
                    registration(handle, app, owner, Some(key)).await?;
                }
            }
            registration(handle, app, &second, None).await?;
            install_zip(handle, app, &zip).await?;
            wait(handle, app, |ws| {
                ws.command_registry().definition(&manifest).is_some()
            })
            .await?;
            handle.update(app, |ws, _, _| -> Result<()> {
                check_key(ws, &leaf, Some("Space g g"))?;
                check_key(ws, &manifest, None)
            })??;
            registration(handle, app, &first, None).await?;
            registration(handle, app, &first, Some("<leader>gg")).await?;
            handle.update(app, |ws, _, _| -> Result<()> {
                check_key(ws, &leaf, None)?;
                check_key(ws, &manifest, Some("Space g"))
            })?
        },
    )
}

#[test]
#[ignore = "requires Windows GPUI, matching runtime and NANOBUG_COMMAND_BRIDGE_WASM"]
fn native_plugin_dynamic_defaults_are_instance_local_but_user_keys_survive_restart() -> Result<()> {
    let (folder, options) = fixture()?;
    let profile = folder.path().join("plugins");
    let second = folder.path().join("second");
    fs::create_dir(&second)?;
    let ns = install(
        &profile,
        "Publisher",
        "experiments.commands='commands-1'\n[settings.publish]\ntitle='publish'\ndefault=true",
        "",
    )?;
    let (zip, later) = manifest_key(&profile, "F12")?;
    for restart in [false, true] {
        let dynamic = command_id(&ns, "runtime");
        let other = later.clone();
        let zip = zip.clone();
        let second = second.clone();
        native_test::run_async(
            folder.path().join("project"),
            options.clone(),
            |ws| ws.projects.active_mut().focus_pane(Focus::Editor),
            async move |handle, app| {
                native_test::prepare_project_layout(handle, app).await?;
                start_session(handle, app).await?;
                wait(handle, app, |ws| {
                    ws.command_registry().definition(&dynamic).is_some()
                })
                .await?;
                if !restart {
                    install_zip(handle, app, &zip).await?;
                }
                let ready = |ws: &Workspace| {
                    ws.command_registry().definition(&dynamic).is_some()
                        && ws.command_registry().definition(&other).is_some()
                };
                wait(handle, app, ready).await?;
                handle.update(app, |ws, _, _| -> Result<()> {
                    check_key(ws, &other, None)?;
                    check_key(ws, &dynamic, Some("F12"))
                })??;
                if restart {
                    run(handle, app, "keymap.edit", json!({"index":0})).await??;
                    return handle.update(app, |ws, _, _| -> Result<()> {
                        check_key(ws, &dynamic, None)?;
                        check_key(ws, &other, Some("F12"))
                            .context("restart after removing the explicit override")
                    })?;
                }
                handle.update(app, |ws, w, cx| -> Result<()> {
                    ws.open_project(&second, w, cx);
                    ws.projects.active_mut().focus_pane(Focus::Editor);
                    ws.sync(w, cx);
                    ensure!(ws.command_registry().definition(&dynamic).is_none());
                    let sent = ws.plugins.request_id;
                    key(ws, "f12", w, cx)?;
                    ensure!(ws.plugins.request_id == sent);
                    Ok(())
                })??;
                wait(handle, app, |ws| {
                    ready(ws) && ws.shortcut_modal() == Some("trust")
                })
                .await?;
                handle.update(app, |ws, w, cx| -> Result<()> {
                    check_key(ws, &other, None)?;
                    check_key(ws, &dynamic, None)?;
                    key(ws, "escape", w, cx)
                })??;
                wait(handle, app, |ws| ws.shortcut_modal().is_none()).await?;
                handle.update(app, |ws, w, cx| -> Result<()> {
                    check_key(ws, &other, Some("F12"))
                        .context("already installed in new project")?;
                    check_key(ws, &dynamic, None)?;
                    ensure!(ws.select_tab(0, w, cx));
                    ws.sync(w, cx);
                    check_key(ws, &dynamic, Some("F12"))
                })??;
                run(
                    handle,
                    app,
                    "keymap.edit",
                    json!({"binding":{"keys":"F12","command":dynamic}}),
                )
                .await??;
                Ok(())
            },
        )?;
    }
    Ok(())
}
