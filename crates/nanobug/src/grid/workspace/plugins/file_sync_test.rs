//! Real worker and native presentation: stopped input must still adopt external Git changes.

use super::native_editing_tests::{options, step, until};
use anyhow::{Context as _, Result, ensure};
use nanobug::plugins::{
    package::InstallStore,
    session::{Action, ConfigScope, SettingPatch, SettingsWrite, State},
};
use nanobug_plugin_sdk::PluginEvent;
use serde_json::json;
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    process::Command,
    time::{Duration, Instant},
};

fn git(root: &Path, args: &[&str]) -> Result<String> {
    use std::os::windows::process::CommandExt;
    let output = Command::new("git")
        .creation_flags(0x08000000)
        .current_dir(root)
        .args(args)
        .output()?;
    ensure!(
        output.status.success(),
        "Git {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    Ok(String::from_utf8_lossy(&output.stdout).trim().into())
}

#[test]
#[ignore = "requires Windows GPUI, matching runtime and NANOBUG_GIT_PLUGIN_ZIP"]
fn native_file_sync_real_git_updates_without_input() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path().join("repo");
    let profile = temp.path().join("profile");
    fs::create_dir(&root)?;
    git(&root, &["init", "-b", "main"])?;
    git(&root, &["config", "user.name", "Fixture"])?;
    git(&root, &["config", "user.email", "fixture@example.invalid"])?;
    fs::write(root.join("base.txt"), "base\n")?;
    git(&root, &["add", "."])?;
    git(&root, &["commit", "-m", "base"])?;
    let head = git(&root, &["rev-parse", "HEAD"])?;
    let archive = std::env::var_os("NANOBUG_GIT_PLUGIN_ZIP")
        .map(PathBuf::from)
        .context("NANOBUG_GIT_PLUGIN_ZIP")?;
    let store = InstallStore::new(profile.clone());
    let prepared = store.prepare(&archive)?;
    let grants = prepared.release.manifest.permissions.clone();
    let installed = store.install(prepared, &grants)?;
    let namespace = installed.release.manifest.identity().namespace();
    let digest = installed.release.digest;
    let executable = std::env::split_paths(&std::env::var_os("PATH").context("PATH")?)
        .map(|path| path.join("git.exe"))
        .find(|path| path.is_file())
        .context("git.exe")?;
    crate::grid::workspace::native_test::run_async_visible(
        root.clone(),
        options(&root, &profile)?,
        |_| {},
        async move |window, app| {
            until(app, window, "Git instance", |workspace| {
                Ok(workspace
                    .plugins
                    .view
                    .modules
                    .values()
                    .any(|state| *state == State::Ready))
            })
            .await?;
            until(app, window, "initial Git publication", |workspace| {
                Ok(workspace
                    .plugins
                    .view
                    .surfaces
                    .iter()
                    .any(|(key, surface)| {
                        key.namespace == namespace && surface.frame.panel.is_some()
                    }))
            })
            .await?;
            let (reply, applied) = async_channel::bounded(1);
            let (key, baseline) = step(app, window, |workspace, _, _| {
                let key = workspace
                    .plugins
                    .view
                    .modules
                    .keys()
                    .find(|key| key.namespace == namespace)
                    .context("Git key")?
                    .clone();
                let session = workspace.plugins.session.as_ref().context("session")?;
                session.send(Action::SetProjectExecution(key.instance.project, true))?;
                session.send(Action::WriteSettings(
                    SettingsWrite::Manifest {
                        namespace: namespace.clone(),
                        digest,
                        scope: ConfigScope::AllProjects,
                        owner_was_absent: true,
                        fields: vec![SettingPatch {
                            id: "git-path".into(),
                            before: BTreeMap::new(),
                            after: BTreeMap::from([("git-path".into(), json!(executable))]),
                            restore_snapshot: false,
                        }],
                    },
                    reply,
                ))?;
                let baseline = workspace
                    .plugins
                    .view
                    .surfaces
                    .get(&key)
                    .map_or(0, |surface| surface.revision);
                let completed = workspace.plugins.view.runtime_status[&namespace].completed;
                Ok((key, (baseline, completed)))
            })?;
            applied.recv().await?.map_err(anyhow::Error::msg)?;
            until(app, window, "Git settings adopted", |workspace| {
                Ok(workspace
                    .plugins
                    .view
                    .surfaces
                    .get(&key)
                    .is_some_and(|surface| {
                        // Modern unchanged declarations may acknowledge settings without a new frame.
                        (if surface.publication.is_some() {
                            workspace
                                .plugins
                                .view
                                .runtime_status
                                .get(&namespace)
                                .is_some_and(|status| {
                                    status.completed > baseline.1 && status.pending == 0
                                })
                        } else {
                            surface.revision > baseline.0
                        }) && surface
                            .frame
                            .panel
                            .as_ref()
                            .is_some_and(|panel| panel.closed)
                    }))
            })
            .await?;
            step(app, window, |workspace, native, cx| {
                for key in ["space", "g", "g"] {
                    workspace.key_down(
                        &gpui::KeyDownEvent {
                            keystroke: gpui::Keystroke::parse(key)?,
                            is_held: false,
                            prefer_character_input: false,
                        },
                        native,
                        cx,
                    );
                }
                Ok(())
            })?;
            until(app, window, "file subscription", |workspace| {
                Ok(workspace.plugins.view.file_subscriptions.contains_key(&key))
            })
            .await?;
            step(app, window, |workspace, _, _| {
                workspace
                    .plugins
                    .session
                    .as_ref()
                    .unwrap()
                    .send(Action::Invoke {
                        key: key.clone(),
                        event: PluginEvent::Ui {
                            action: "section".into(),
                            argument: json!({"section":"commit"}),
                        },
                        reply: None,
                        timeout: Duration::from_secs(10),
                    })?;
                Ok(())
            })?;
            until(app, window, "working files", |workspace| {
                Ok(workspace.plugins.surface.native().is_some_and(|panel| {
                    panel
                        .frame()
                        .panes
                        .iter()
                        .any(|pane| pane.id == "work-files")
                }))
            })
            .await?;
            // No key, sync, draw, view update or refresh request below: only external writes and reads.
            fs::write(root.join("unopened-sync.rs"), "pub fn external() {}\n")?;
            git(&root, &["checkout", "-b", "external-reference"])?;
            let deadline = Instant::now() + Duration::from_secs(10);
            loop {
                let observed = app.update(|cx| {
                    window.update(cx, |workspace, _, _| {
                        let panel = workspace.plugins.surface.native();
                        let wire = panel
                            .map(|panel| serde_json::to_string(panel.frame()).unwrap())
                            .unwrap_or_default();
                        let ready = wire.contains("unopened-sync.rs")
                            && wire.contains("external-reference");
                        (ready, wire)
                    })
                })?;
                if observed.0 {
                    break;
                }
                ensure!(
                    Instant::now() < deadline,
                    "actual native Git panel did not update: {}",
                    observed.1
                );
                app.background_executor()
                    .timer(Duration::from_millis(20))
                    .await;
            }
            ensure!(
                git(&root, &["rev-parse", "HEAD"])? == head,
                "notification performed a Git write"
            );
            ensure!(git(&root, &["status", "--porcelain"])?.contains("?? unopened-sync.rs"));
            ensure!(!root.join(".git/index.lock").exists());
            Ok(())
        },
    )
}
