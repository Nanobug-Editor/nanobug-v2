//! Reproduce working-file diff entry and return through native input and the real installed guest.

use super::*;

/// Keep the actual file count, nested directory structure and added-file preview of the reported flow.
#[test]
#[ignore = "requires Windows GPUI, matching runtime and NANOBUG_GIT_PLUGIN_ZIP"]
fn native_git_working_files_reenter_after_escape() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let project = temp.path().join("project");
    let profile = temp.path().join("profile");
    fs::create_dir(&project)?;
    for args in [
        vec!["init", "-b", "main"],
        vec!["config", "user.name", "Native Test"],
        vec!["config", "user.email", "native@example.invalid"],
    ] {
        fixture_git(&project, &args)?;
    }
    fs::write(project.join("base.txt"), "base\n")?;
    fixture_git(&project, &["add", "."])?;
    fixture_git(&project, &["commit", "-m", "base"])?;
    for index in 0..252 {
        let directory = project.join(format!(
            ".codex/work/before-{}/src/grid/windows",
            index % 12
        ));
        fs::create_dir_all(&directory)?;
        let text = (0..250)
            .map(|line| format!("pub fn file_{index}_line_{line}() {{ let value = {line}; }}\n"))
            .collect::<String>();
        fs::write(directory.join(format!("module-{index:03}.rs")), text)?;
    }
    let store = InstallStore::new(profile.clone());
    let archive = PathBuf::from(std::env::var_os("NANOBUG_GIT_PLUGIN_ZIP").context("Git ZIP")?);
    let prepared = store.prepare(&archive)?;
    let grants = prepared.release.manifest.permissions.clone();
    let installed = store.install(prepared, &grants)?;
    let namespace = installed.release.manifest.identity().namespace();
    let digest = installed.release.digest.clone();
    let executable = std::env::split_paths(&std::env::var_os("PATH").context("PATH")?)
        .map(|directory| directory.join("git.exe"))
        .find(|path| path.is_file())
        .context("Git executable")?;
    run_native(
        project.clone(),
        options(&project, &profile)?,
        |_| {},
        async move |window, app| {
            until(app, window, "Git module ready", |workspace| {
                Ok(workspace
                    .plugins
                    .view
                    .modules
                    .values()
                    .any(|state| *state == State::Ready))
            })
            .await?;
            until(app, window, "initial Git frame", |workspace| {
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
            let completed = step(app, window, |workspace, _, _| {
                let session = workspace.plugins.session.as_ref().context("Session")?;
                session.send(Action::SetProjectExecution(
                    workspace.projects.active().plugin_scope,
                    true,
                ))?;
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
                Ok(workspace.plugins.view.runtime_status[&namespace].completed)
            })?;
            applied.recv().await?.map_err(anyhow::Error::msg)?;
            until(app, window, "settings idle", |workspace| {
                Ok(workspace
                    .plugins
                    .view
                    .runtime_status
                    .get(&namespace)
                    .is_some_and(|status| status.pending == 0 && status.completed > completed))
            })
            .await?;
            step(app, window, |workspace, native, cx| {
                for token in ["space", "g", "g"] {
                    native_key(workspace, token, native, cx)?;
                }
                Ok(())
            })?;
            observe_publication(app, window, "Git open", |workspace| workspace.plugins.surface.native()
            .is_some_and(|panel| !panel.frame().closed && panel.frame().panes.iter().any(|pane| pane.id == "local"
                && matches!(&pane.content, Content::List { rows, .. } if rows.iter().any(|row| row.id == "refs/heads/main"))))).await?;
            let started = std::time::Instant::now();
            step(app, window, |workspace, native, cx| {
                native_key(workspace, "4", native, cx)
            })?;
            observe_publication(app, window, "working list before preview completes", |workspace| workspace.plugins.surface.native()
            .is_some_and(|panel| panel.focus() == "work-files" && panel.frame().panes.iter().any(|pane|
                pane.id == "work-files" && matches!(&pane.content, Content::List { selected, .. }
                    if selected.as_deref() == Some("unstaged:.codex/work/before-0/src/grid/windows/module-000.rs"))))).await?;
            observe_native_hit_frame(app, window).await?;
            for (index, mouse) in [(0, false), (12, false), (0, true), (12, true)] {
                if !mouse {
                    step(app, window, |workspace, native, cx| {
                        if index == 12 {
                            native_key(workspace, "j", native, cx)?;
                        }
                        native_key(workspace, "enter", native, cx)
                    })?;
                }
                for click_count in [1, 2].into_iter().filter(|_| mouse) {
                    observe_native_hit_frame(app, window).await?;
                    step(app, window, |workspace, native, cx| {
                        let pane = workspace.plugins.surface.native().context("Git pane")?;
                        let area = pane.pane_area("work-files").context("working files")?;
                        let position = workspace.metrics.at(
                            (area.x + area.w - 4) as f32,
                            area.y as f32 + if index == 0 { 8.5 } else { 9.5 },
                        );
                        workspace.mouse_down(
                            &MouseDownEvent {
                                button: MouseButton::Left,
                                position,
                                click_count,
                                ..Default::default()
                            },
                            native,
                            cx,
                        );
                        Ok(())
                    })?;
                }
                observe_publication(app, window, "working diff entered", |workspace| {
                    workspace.plugins.surface.native().is_some_and(|panel| {
                        panel.focus() == "new"
                            && panel.frame().panes.iter().any(|pane| {
                                pane.id == "new"
                                    && matches!(&pane.content, Content::Text { document }
                        if document.text.contains(&format!("file_{index}_line_0")))
                            })
                    })
                })
                .await?;
                if index == 0 && !mouse {
                    eprintln!(
                        "native 252-file initial working preview: {:?}",
                        started.elapsed()
                    );
                }
                if mouse && index == 0 {
                    observe_native_hit_frame(app, window).await?;
                    step(app, window, |workspace, native, cx| {
                        let area = workspace
                            .plugins
                            .surface
                            .native()
                            .context("Git pane")?
                            .pane_area("work-files")
                            .context("working files")?;
                        let position = workspace
                            .metrics
                            .at((area.x + area.w - 4) as f32, area.y as f32 + 9.5);
                        workspace.mouse_down(
                            &MouseDownEvent {
                                button: MouseButton::Left,
                                position,
                                click_count: 1,
                                ..Default::default()
                            },
                            native,
                            cx,
                        );
                        Ok(())
                    })?;
                } else {
                    step(app, window, |workspace, native, cx| {
                        native_key(workspace, "escape", native, cx)
                    })?;
                }
                observe_publication(app, window, "return to pending files", |workspace| {
                    workspace
                        .plugins
                        .surface
                        .native()
                        .is_some_and(|panel| panel.focus() == "work-files")
                })
                .await?;
            }
            step(app, window, |workspace, _, _| {
                ensure!(
                    workspace.plugins.view.runtime_status[&namespace].errors == 0,
                    "Git runtime failed"
                );
                Ok(())
            })?;
            Ok(())
        },
    )
}
