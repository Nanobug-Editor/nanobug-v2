//! Exercise a real package replacement and restart of the worker, including old activity metadata.
use super::*;
use std::{os::windows::process::CommandExt, path::PathBuf, process::Command};

#[test]
#[ignore = "requires Windows GPUI, Git, runtime, NANOBUG_GIT_OLD_ZIP (0.1.49) and NANOBUG_GIT_PLUGIN_ZIP (0.1.63)"]
fn native_git_package_keymap_upgrades_disables_uninstalls_and_restores() -> Result<()> {
    let (folder, options) = fixture()?;
    let project = folder.path().join("project");
    let init = Command::new("git")
        .args(["init", "-b", "main"])
        .current_dir(&project)
        .creation_flags(0x08000000)
        .output()?;
    ensure!(init.status.success());
    let old = PathBuf::from(std::env::var_os("NANOBUG_GIT_OLD_ZIP").context("old Git ZIP")?);
    let new = PathBuf::from(std::env::var_os("NANOBUG_GIT_PLUGIN_ZIP").context("new Git ZIP")?);
    let store = InstallStore::new(folder.path().join("plugins"));
    let zip = store.prepare(&old)?;
    let grants = zip.release.manifest.permissions.clone();
    let installed = store.install(zip, &grants)?;
    let ns = installed.release.manifest.identity().namespace();
    let id = command_id(&ns, "open");
    let activity = format!("{ns}/open");
    let activity_args = json!({"id":activity});
    native_test::run_async_visible(
        project,
        options,
        |_| {},
        async move |handle, app| {
            native_test::prepare_project_layout(handle, app).await?;
            let alive = |ws: &Workspace| ws.command_registry().definition(&id).is_some();
            wait(handle, app, alive).await?;
            handle.update(app, |ws, w, cx| -> Result<()> {
                ensure!(ws.command_hints().keys(&id, &json!({})) == ["Space g g"]);
                ensure!(
                    ws.command_hints()
                        .keys("activity.activate", &activity_args)
                        .is_empty()
                );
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
            let digest = install_zip(handle, app, &new).await?;
            ensure!(digest != installed.release.digest);
            let upgraded = |ws: &Workspace| {
                alive(ws)
                    && ws
                        .plugins
                        .view
                        .installed
                        .iter()
                        .any(|record| record.release.digest == digest && record.enabled)
                    && ws.activity_key_for_test(&activity).is_some()
            };
            let check = |ws: &Workspace, enabled: bool| -> Result<()> {
                let context = ws.shortcut_context();
                let map = ws.keymap.resolver.map();
                ensure!(map.resolve(&"Space g g".parse()?, &context).is_some() == enabled);
                ensure!(map.resolve(&"Alt+g".parse()?, &context).is_some() == enabled);
                ensure!(
                    map.resolve(&"F11".parse()?, &context)
                        .and_then(|key| key.command.as_ref())
                        == Some(&id)
                );
                let keys = ws.command_hints().keys("activity.activate", &activity_args);
                if enabled {
                    ensure!(keys == ["Alt+G"], "{keys:?}");
                    ensure!(ws.activity_key_for_test(&activity).unwrap().1 == "G");
                    ensure!(
                        ws.command_hints()
                            .keys(&id, &json!({}))
                            .contains(&"Space g g".into())
                    );
                } else {
                    ensure!(keys.is_empty());
                    ensure!(ws.activity_key_for_test(&activity).is_none());
                }
                Ok(())
            };
            wait(handle, app, upgraded).await?;
            handle.update(app, |ws, _, _| check(ws, true))??;
            for action in [
                Action::SetEnabled(ns.clone(), false),
                Action::Uninstall(ns.clone()),
            ] {
                let uninstall = matches!(action, Action::Uninstall(_));
                handle.update(app, |ws, _, _| {
                    ws.plugins.session.as_ref().unwrap().send(action)
                })??;
                wait(handle, app, |ws| {
                    !alive(ws) && ws.plugins.view.installed.is_empty() == uninstall
                })
                .await?;
                handle.update(app, |ws, w, cx| -> Result<()> {
                    check(ws, false)?;
                    let before = ws.plugins.request_id;
                    key(ws, "f11", w, cx)?;
                    ensure!(before == ws.plugins.request_id && ws.notifications.latest().is_some());
                    ws.execute_command(
                        "keymap.open",
                        json!({"command":id}),
                        Call::user(Source::Menu),
                        w,
                        cx,
                    )
                    .into_ready()
                    .unwrap()?;
                    let row = ws
                        .palette
                        .as_ref()
                        .and_then(|page| page.selected())
                        .context("missing repair link")?;
                    ensure!(
                        row.id == id && row.keys == ["F11"] && row.disabled.is_some(),
                        "repair link lost exact binding"
                    );
                    key(ws, "enter", w, cx)?;
                    ensure!(
                        ws.palette.is_none() && ws.plugins.open && ws.plugins.request_id == before
                    );
                    ensure!(ws.plugins.manager.detail.is_some() == !uninstall);
                    key(ws, "escape", w, cx)?;
                    if ws.plugins.open {
                        key(ws, "escape", w, cx)?;
                    }
                    ensure!(!ws.plugins.open);
                    Ok(())
                })??;
                if uninstall {
                    ensure!(install_zip(handle, app, &new).await? == digest);
                } else {
                    handle.update(app, |ws, _, _| {
                        ws.plugins
                            .session
                            .as_ref()
                            .unwrap()
                            .send(Action::SetEnabled(ns.clone(), true))
                    })??;
                }
                wait(handle, app, upgraded).await?;
                handle.update(app, |ws, _, _| check(ws, true))??;
            }
            handle.update(app, |ws, w, cx| -> Result<()> {
                ws.execute_command(
                    "keymap.edit",
                    json!({"index":0}),
                    Call::user(Source::Menu),
                    w,
                    cx,
                )
                .into_ready()
                .unwrap()?;
                ensure!(ws.command_hints().keys(&id, &json!({})) == ["Space g g"]);
                Ok(())
            })??;
            Ok(())
        },
    )
}
