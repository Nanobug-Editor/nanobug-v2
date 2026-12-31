//! Retry a confirmed withdrawal when a previously inaccessible project becomes active.
use super::*;
use crate::grid::{keymap::Location, workspace::layout::Focus};
use std::os::windows::fs::OpenOptionsExt;

fn select_before_restart(root: &Path, options: Options, review: String) -> Result<()> {
    native_test::run_async(
        root.to_owned(),
        options,
        |_| {},
        async move |handle, app| {
            native_test::prepare_project_layout(handle, app).await?;
            start_session(handle, app).await?;
            wait(handle, app, |ws| ws.keymap_profiles().any(|p| p == review)).await?;
            run(
                handle,
                app,
                "keymap.select_profile",
                json!({"scope":"project","profile":review}),
            )
            .await??;
            Ok(())
        },
    )
}

enum Recovery {
    BeforeOpen,
    WhileOpen,
    Directory,
}

#[test]
#[ignore = "requires Windows GPUI, matching runtime and NANOBUG_COMMAND_BRIDGE_WASM"]
fn native_review_profile_retries_withdrawal_when_the_project_opens() -> Result<()> {
    let (folder, options) = fixture()?;
    let profile = folder.path().join("plugins");
    let second = folder.path().join("second");
    fs::create_dir(&second)?;
    let ns = install_review(&profile)?;
    let review = format!("plugin.{ns}.review");
    let open = command_id(&ns, "open");
    select_before_restart(&second, options.clone(), review.clone())?;
    let projects = profile.join("data/keymaps/projects");
    let saved = fs::read_dir(&projects)?
        .collect::<std::io::Result<Vec<_>>>()?
        .into_iter()
        .map(|entry| entry.path())
        .find(|path| path.extension().is_some_and(|ext| ext == "toml"))
        .context("missing second project's preferences")?;
    ensure!(fs::read_to_string(&saved)?.contains(&review));
    let original = format!("profile='{review}' # chosen earlier\nvim=true\n");
    native_test::run_async(
        folder.path().join("project"),
        options,
        |_| {},
        async move |handle, app| {
            native_test::prepare_project_layout(handle, app).await?;
            start_session(handle, app).await?;
            let available = |ws: &Workspace| ws.keymap_profiles().any(|p| p == review);
            for recovery in [
                Recovery::BeforeOpen,
                Recovery::WhileOpen,
                Recovery::Directory,
            ] {
                if !matches!(recovery, Recovery::BeforeOpen) {
                    // The second project is now cached as builtin. An external edit
                    // changes its saved choice while the first project is active.
                    ensure!(handle.update(app, |ws, w, cx| ws.select_tab(0, w, cx))?);
                }
                wait(handle, app, available).await?;
                fs::write(&saved, &original)?;
                let backup = projects.with_file_name("saved-projects");
                let mut lock = match recovery {
                    Recovery::Directory => {
                        fs::rename(&projects, &backup)?;
                        fs::write(&projects, "not a directory")?;
                        None
                    }
                    _ => Some(
                        fs::OpenOptions::new()
                            .read(true)
                            .share_mode(0)
                            .open(&saved)?,
                    ),
                };
                handle.update(app, |ws, _, _| {
                    ws.plugins
                        .session
                        .as_ref()
                        .unwrap()
                        .send(Action::Uninstall(ns.clone()))
                })??;
                wait(handle, app, |ws| ws.plugins.view.installed.is_empty()).await?;
                handle.update(app, |ws, w, cx| -> Result<()> {
                    ensure!(!available(ws));
                    if matches!(recovery, Recovery::Directory) {
                        fs::remove_file(&projects)?;
                        fs::rename(&backup, &projects)?;
                    }
                    if matches!(recovery, Recovery::BeforeOpen) {
                        drop(lock.take());
                    }
                    let expected = "profile=\"builtin\" # chosen earlier\nvim=true\n";
                    ensure!(ws.try_open_project(&second, w, cx));
                    if let Some(guard) = lock {
                        ws.refresh_keymap(w, cx);
                        drop(guard);
                    } else {
                        ensure!(
                            fs::read_to_string(&saved)? == expected,
                            "opening skipped the check"
                        );
                    }
                    ensure!(ws.keymap_preferences(Location::Project).0 == Some("builtin"));
                    ws.refresh_keymap(w, cx);
                    ensure!(
                        ws.keymap_preferences(Location::Project).0 == Some("builtin")
                            && fs::read_to_string(&saved)? == expected,
                        "opening the project lost its pending plugin withdrawal"
                    );
                    Ok(())
                })??;
                install_zip(handle, app, &review_archive(&profile, "1.0.0", true)?).await?;
                wait(handle, app, available).await?;
                handle.update(app, |ws, w, cx| {
                    if ws.plugins.trust_dialog.is_some() {
                        ws.cancel_project_trust(Source::Keyboard, w, cx);
                    }
                })?;
                wait(handle, app, |ws| ws.plugins.trust_dialog.is_none()).await?;
                handle.update(app, |ws, w, cx| -> Result<()> {
                    ws.projects.active_mut().focus_pane(Focus::Editor);
                    ws.sync(w, cx);
                    ensure!(ws.shortcut_context().profile.as_ref() == "builtin");
                    ensure!(ws.command_hints().keys(&open, &json!({})) == ["Space g g"]);
                    let sent = ws.plugins.request_id;
                    key(ws, "f12", w, cx)?;
                    ensure!(ws.plugins.request_id == sent);
                    Ok(())
                })??;
            }
            run(
                handle,
                app,
                "keymap.select_profile",
                json!({"scope":"project","profile":review}),
            )
            .await??;
            handle.update(app, |ws, w, cx| -> Result<()> {
                ws.refresh_keymap(w, cx);
                ensure!(ws.shortcut_context().profile.as_ref() == review);
                ensure!(
                    ws.command_hints()
                        .keys(&open, &json!({}))
                        .contains(&"F12".into())
                );
                let sent = ws.plugins.request_id;
                key(ws, "f12", w, cx)?;
                ensure!(ws.plugins.request_id == sent + 1);
                Ok(())
            })?
        },
    )
}
