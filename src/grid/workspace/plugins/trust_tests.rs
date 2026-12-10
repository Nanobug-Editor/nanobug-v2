//! Native keyboard and pointer coverage for the shared project trust confirmation.
use super::*;
use crate::grid::workspace::native_test;
use anyhow::{Context as _, Result, ensure};
use gpui::{
    AppContext, AsyncApp, Keystroke, Modifiers, MouseButton, MouseDownEvent, WindowHandle, point,
    px,
};
use nanobug::i18n::{self, Locale};
use std::time::Duration;

/// Pump native updates until `ready` observes the expected window state, with a bounded timeout.
async fn until(
    handle: WindowHandle<Workspace>,
    app: &mut AsyncApp,
    ready: impl Fn(&Workspace) -> bool,
) -> Result<()> {
    let start = std::time::Instant::now();
    loop {
        if handle.update(app, |workspace, _, _| ready(workspace))? {
            return Ok(());
        }
        ensure!(
            start.elapsed() < Duration::from_secs(8),
            "trust UI did not settle"
        );
        app.background_executor()
            .timer(Duration::from_millis(15))
            .await;
    }
}

/// Send `key` through the same workspace entry used by real native key events.
fn press(
    workspace: &mut Workspace,
    key: &'static str,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) {
    workspace.key_down(
        &KeyDownEvent {
            keystroke: Keystroke::parse(key).unwrap(),
            is_held: false,
            prefer_character_input: false,
        },
        window,
        cx,
    );
}

/// Capture the actual renderer for manual review when an artifact directory was requested.
fn capture(handle: WindowHandle<Workspace>, app: &mut AsyncApp, name: &str) -> Result<()> {
    if let Some(directory) = std::env::var_os("NANOBUG_TRUST_SCREENSHOTS") {
        let directory = std::path::PathBuf::from(directory);
        std::fs::create_dir_all(&directory)?;
        let image = app.update_window(handle.into(), |_, window, cx| {
            window.draw(cx).clear(cx);
            window.render_to_image()
        })??;
        image.save(directory.join(format!("{name}.png")))?;
    }
    Ok(())
}

#[test]
#[ignore = "requires Windows DirectWrite and DirectX"]
fn native_project_trust_keyboard_mouse_and_saved_refusal() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let project = temp.path().join("development/project");
    std::fs::create_dir_all(&project)?;
    let options = Options::take(
        &mut vec![
            "--no-plugins".into(),
            "--plugin-profile".into(),
            temp.path().join("profile").into_os_string(),
        ],
        temp.path(),
    )?;
    native_test::run_async_visible(
        project,
        options,
        |_| {},
        async move |handle, app| {
            let _temp = temp;
            until(handle, app, |workspace| {
                workspace
                    .plugins
                    .view
                    .project_trust
                    .contains_key(&workspace.projects.active().plugin_scope)
            })
            .await?;
            handle.update(app, |workspace, _, _| -> Result<()> {
                workspace
                    .plugins
                    .session
                    .as_ref()
                    .unwrap()
                    .send(Action::RequestProjectTrust(
                        workspace.projects.active().plugin_scope,
                    ))?;
                Ok(())
            })??;
            until(handle, app, |workspace| {
                workspace.project_trust_area().is_some()
            })
            .await?;
            handle.update(app, |workspace, window, cx| {
                assert!(!workspace.accepts_native_text());
                press(workspace, "escape", window, cx);
            })?;
            until(handle, app, |workspace| {
                workspace.project_trust_area().is_none()
                    && workspace
                        .plugins
                        .view
                        .project_execution
                        .get(&workspace.projects.active().plugin_scope)
                        == Some(&false)
            })
            .await?;
            handle.update(app, |workspace, _, _| {
                workspace.plugins.send(Action::RequestProjectTrust(
                    workspace.projects.active().plugin_scope,
                ))
            })?;
            app.background_executor()
                .timer(Duration::from_millis(120))
                .await;
            assert!(handle.update(app, |workspace, _, _| {
                workspace.project_trust_area().is_none()
            })?);

            for locale in [Locale::English, Locale::SimplifiedChinese] {
                i18n::set_locale(locale);
                handle.update(app, |workspace, window, cx| {
                    workspace.open_plugin_manager(window, cx);
                    press(workspace, "t", window, cx);
                })?;
                until(handle, app, |workspace| {
                    workspace.project_trust_area().is_some()
                })
                .await?;
                capture(
                    handle,
                    app,
                    if locale == Locale::English {
                        "trust-en"
                    } else {
                        "trust-zh"
                    },
                )?;
                handle.update(app, |workspace, window, cx| -> Result<()> {
                    let area = workspace.project_trust_area().unwrap();
                    let bounds = area.pixels(workspace.metrics);
                    workspace.mouse_down(
                        &MouseDownEvent {
                            button: MouseButton::Left,
                            position: point(
                                bounds.left() + px(workspace.metrics.cw * 3.5),
                                bounds.top() + px(workspace.metrics.lh * 7.5),
                            ),
                            modifiers: Modifiers::default(),
                            click_count: 1,
                            first_mouse: false,
                        },
                        window,
                        cx,
                    );
                    Ok(())
                })??;
                until(handle, app, |workspace| {
                    workspace.project_trust_area().is_none()
                        && workspace
                            .plugins
                            .view
                            .project_execution
                            .get(&workspace.projects.active().plugin_scope)
                            == Some(&true)
                })
                .await?;
                handle.update(app, |workspace, window, cx| {
                    press(workspace, "t", window, cx);
                    press(workspace, "r", window, cx);
                })?;
                until(handle, app, |workspace| {
                    workspace.project_trust_area().is_none()
                        && workspace
                            .plugins
                            .view
                            .project_execution
                            .get(&workspace.projects.active().plugin_scope)
                            == Some(&false)
                })
                .await?;
            }
            Ok(())
        },
    )
}

/// A native Git command resumes once after the first grant, without requiring the shortcut again.
#[test]
#[ignore = "requires Windows native renderer, matching runtime, and NANOBUG_GIT_PLUGIN_ZIP"]
fn native_project_trust_resumes_git_after_first_grant() -> Result<()> {
    use nanobug::plugins::{
        package::InstallStore,
        session::{ConfigScope, SettingPatch, SettingsWrite, State},
    };
    use std::os::windows::process::CommandExt;
    use std::process::Command;
    let temp = tempfile::tempdir()?;
    let project = temp.path().join("project");
    std::fs::create_dir(&project)?;
    std::fs::write(project.join("file.txt"), "base\n")?;
    for args in [
        vec!["init", "-b", "main"],
        vec!["config", "user.name", "Trust Test"],
        vec!["config", "user.email", "trust@example.test"],
        vec!["add", "file.txt"],
        vec!["commit", "-m", "initial"],
    ] {
        ensure!(
            Command::new("git")
                .args(args)
                .current_dir(&project)
                .creation_flags(0x08000000)
                .output()?
                .status
                .success()
        );
    }
    std::fs::write(project.join("file.txt"), "changed\n")?;
    let profile = temp.path().join("profile");
    let archive = std::env::var_os("NANOBUG_GIT_PLUGIN_ZIP")
        .ok_or_else(|| anyhow::anyhow!("Set NANOBUG_GIT_PLUGIN_ZIP"))?;
    let store = InstallStore::new(profile.clone());
    let prepared = store.prepare(std::path::Path::new(&archive))?;
    let grants = prepared.release.manifest.permissions.clone();
    let installed = store.install(prepared, &grants)?;
    let namespace = installed.release.manifest.identity().namespace();
    let digest = installed.release.digest.clone();
    let executable = std::env::split_paths(&std::env::var_os("PATH").context("PATH")?)
        .map(|directory| directory.join("git.exe"))
        .find(|path| path.is_file())
        .context("Git executable")?;
    let options = Options::take(
        &mut vec!["--plugin-profile".into(), profile.into_os_string()],
        temp.path(),
    )?;
    native_test::run_async_visible(
        project,
        options,
        |_| {},
        async move |handle, app| {
            let _temp = temp;
            until(handle, app, |workspace| {
                workspace
                    .plugins
                    .view
                    .modules
                    .values()
                    .any(|state| *state == State::Ready)
            })
            .await
            .context("Git module ready")?;
            let (reply, applied) = async_channel::bounded(1);
            handle.update(app, |workspace, _, _| {
                workspace
                    .plugins
                    .session
                    .as_ref()
                    .unwrap()
                    .send(Action::WriteSettings(
                        SettingsWrite::Manifest {
                            namespace: namespace.clone(),
                            digest,
                            scope: ConfigScope::AllProjects,
                            owner_was_absent: true,
                            fields: vec![SettingPatch {
                                id: "git-path".into(),
                                before: BTreeMap::new(),
                                after: BTreeMap::from([(
                                    "git-path".into(),
                                    serde_json::json!(executable),
                                )]),
                                restore_snapshot: false,
                            }],
                        },
                        reply,
                    ))
            })??;
            applied.recv().await?.map_err(anyhow::Error::msg)?;
            until(handle, app, |workspace| {
                workspace
                    .plugins
                    .view
                    .runtime_status
                    .get(&namespace)
                    .is_some_and(|status| status.pending == 0)
            })
            .await?;
            handle.update(app, |workspace, window, cx| {
                for key in ["space", "g", "g"] {
                    press(workspace, key, window, cx);
                }
            })?;
            until(handle, app, |workspace| {
                workspace.project_trust_area().is_some()
            })
            .await
            .context("first Git command requests trust")?;
            handle.update(app, |workspace, window, cx| {
                press(workspace, "t", window, cx)
            })?;
            let result = until(handle, app, |workspace| workspace.project_trust_area().is_none() && workspace.plugins.surface.native().is_some_and(|panel| {
            panel.frame().panes.iter().any(|pane| matches!(&pane.content, nanobug_plugin_sdk::panel::Content::List { rows, .. } if rows.iter().any(|row| row.id.contains("file.txt"))))
        })).await.context("Git command resumes after the grant");
            if result.is_err() {
                handle.update(app, |workspace, _, _| {
                eprintln!("execution={:?}; dialog={}; deferred={}; message={}; manager={:?}; notice={:?}",
                    workspace.plugins.view.project_execution, workspace.plugins.trust_dialog.is_some(), workspace.plugins.trust_command.is_some(),
                    workspace.plugins.view.message, workspace.plugins.manager.feedback, workspace.plugins.surface.native().and_then(|panel| panel.frame().notice.as_ref()));
            })?;
                capture(handle, app, "git-resume")?;
            }
            result?;
            Ok(())
        },
    )
}
