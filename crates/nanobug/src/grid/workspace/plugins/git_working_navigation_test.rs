//! Reproduce working-file diff entry and return through native input and the real installed guest.

use super::*;

/// Keep the actual file count, nested directory structure and added-file preview of the reported flow.
#[test]
#[ignore = "requires Windows GPUI, matching runtime and NANOBUG_GIT_PLUGIN_ZIP"]
fn native_git_working_files_reenter_after_escape() -> Result<()> {
    working_files(Scenario::Reenter)
}

/// Measure the first sidebar entry without priming a snapshot through Git history.
#[test]
#[ignore = "requires Windows GPUI, matching runtime and NANOBUG_GIT_PLUGIN_ZIP"]
fn native_git_first_commit_activity_preview() -> Result<()> {
    working_files(Scenario::FirstPreview)
}

#[test]
#[ignore = "requires Windows GPUI, matching runtime and NANOBUG_GIT_PLUGIN_ZIP"]
fn native_git_file_colors_without_opening_the_panel() -> Result<()> {
    working_files(Scenario::FileColors)
}

enum Scenario {
    Reenter,
    FirstPreview,
    FileColors,
}

fn working_files(scenario: Scenario) -> Result<()> {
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
    if matches!(scenario, Scenario::FileColors) {
        fs::write(project.join("deleted.txt"), "remove\n")?;
    }
    fixture_git(&project, &["add", "."])?;
    fixture_git(&project, &["commit", "-m", "base"])?;
    if matches!(scenario, Scenario::FileColors) {
        fs::write(project.join("base.txt"), "edited\n")?;
        fs::remove_file(project.join("deleted.txt"))?;
    }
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
            if matches!(scenario, Scenario::FileColors) {
                use nanobug_plugin_sdk::panel::FileStatus::*;
                let added = ".codex/work/before-0/src/grid/windows/module-000.rs";
                until(
                    app,
                    window,
                    "initial file colors without a Git command",
                    |ws| {
                        let active = ws.projects.active();
                        let status = |path: &str| {
                            ws.plugins
                                .view
                                .file_status(active.plugin_scope, &active.root.join(path))
                        };
                        Ok(status("base.txt") == Some(Modified)
                            && status("deleted.txt") == Some(Deleted)
                            && status(added) == Some(Added))
                    },
                )
                .await?;
                fs::write(project.join("base.txt"), "base\n")?;
                fixture_git(&project, &["add", added])?;
                until(
                    app,
                    window,
                    "reverted and staged files after a disk change",
                    |ws| {
                        let active = ws.projects.active();
                        let status = |path: &str| {
                            ws.plugins
                                .view
                                .file_status(active.plugin_scope, &active.root.join(path))
                        };
                        Ok(status("base.txt").is_none()
                            && status(added) == Some(Added)
                            && status("deleted.txt") == Some(Deleted))
                    },
                )
                .await?;
                return Ok(());
            }
            if matches!(scenario, Scenario::FirstPreview) {
                until(app, window, "project execution", |ws| {
                    Ok(ws
                        .plugins
                        .view
                        .project_execution
                        .get(&ws.projects.active().plugin_scope)
                        == Some(&true))
                })
                .await?;
                let started = std::time::Instant::now();
                step(app, window, |ws, native, cx| {
                    ws.click_activity_for_test(COMMIT_ACTIVITY, native, cx)
                })?;
                observe_publication(app, window, "first pending file", |ws| {
                    ws.plugins.surface.native().is_some_and(|panel| {
                        panel.focus() == "work-files" && panel.list_navigation("work-files")
                            .is_some_and(|row| row.0.as_deref() == Some("unstaged:.codex/work/before-0/src/grid/windows/module-000.rs"))
                    })
                }).await?;
                let listed = started.elapsed();
                observe_publication(app, window, "first automatic working comparison", |ws| {
                    ws.plugins.surface.native().is_some_and(|panel| {
                        panel.focus() == "work-files" && !panel.scrolling()
                            && panel.pane_text("new").is_some_and(|text| text.contains("file_0_line_249"))
                            && panel.pane_text("old") == Some("")
                            && panel.frame().panes.iter().any(|pane| pane.id == "work-files"
                                && matches!(&pane.content, Content::List { rows, .. } if rows.iter().any(|row|
                                    row.file_status == Some(nanobug_plugin_sdk::panel::FileStatus::Added)
                                    && row.file.as_ref().is_some_and(|file| file.decoration.is_empty()))))
                            && panel.frame().panes.iter().any(|pane| pane.id == "new"
                                && matches!(&pane.content, Content::Text { document } if document.binding.is_some()))
                    })
                }).await?;
                eprintln!(
                    "commit sidebar 252 files: list {listed:?}, preview {:?}",
                    started.elapsed()
                );
                return Ok(());
            }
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
                            // Bound local text lives in the host editor, not in the guest frame.
                            && panel.editor().is_some_and(|editor| {
                                editor.vim().doc.text.contains(&format!("file_{index}_line_0"))
                            })
                    })
                })
                .await?;
                if index == 0 && !mouse {
                    eprintln!(
                        "native 252-file initial working preview: {:?}",
                        started.elapsed()
                    );
                    // This fixture has one 250-line addition. Its first-row arrow must
                    // revert the whole block in the shared buffer, with one undo.
                    until(app, window, "editable preview settled", |workspace| {
                        Ok(workspace.plugins.surface.native().is_some_and(|panel| {
                            !panel.scrolling()
                                && panel.editor().is_some_and(|e| !e.vim().is_read_only())
                        }))
                    })
                    .await?;
                    observe_native_hit_frame(app, window).await?;
                    step(app, window, |workspace, native, cx| {
                        let panel = workspace.plugins.surface.native().context("Git pane")?;
                        let area = panel.pane_area("new").context("local preview")?;
                        let before = panel.pane_text("new").context("working text")?.to_owned();
                        let position = workspace
                            .metrics
                            .at((area.x + area.w) as f32 + 0.5, area.y as f32 + 1.5);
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
                        let panel = workspace.plugins.surface.native().context("Git pane")?;
                        ensure!(
                            panel.pane_text("new") == Some(""),
                            "first-row arrow did not revert the addition"
                        );
                        native_key(workspace, "u", native, cx)?;
                        let panel = workspace.plugins.surface.native().context("Git pane")?;
                        ensure!(
                            panel.pane_text("new") == Some(before.as_str()),
                            "one undo must restore all lines"
                        );
                        Ok(())
                    })?;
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
            // Directory s/S applies to hidden descendants and repaints without a movement key.
            step(app, window, |workspace, native, cx| {
                native_key(workspace, "h", native, cx)
            })?;
            let directory = "file-dir:unstaged:.codex/work/before-0/src/grid/windows";
            observe_publication(app, window, "collapsed directory cursor", |workspace| {
                workspace.plugins.surface.native().is_some_and(|panel| {
                    panel
                        .list_navigation("work-files")
                        .is_some_and(|navigation| navigation.0.as_deref() == Some(directory))
                })
            })
            .await?;
            for (token, checked) in [("s", true), ("S", false), ("s", true)] {
                step(app, window, |workspace, native, cx| {
                    native_key(workspace, token, native, cx)
                })?;
                observe_publication(app, window, "recursive directory checks without further input", |workspace| workspace.plugins.surface.native()
                    .is_some_and(|panel| panel.list_navigation("work-files").is_some_and(|navigation| navigation.0.as_deref() == Some(directory))
                        && panel.frame().panes.iter().any(|pane| pane.id == "work-files" && matches!(&pane.content, Content::List { rows, .. } if
                            rows.iter().enumerate().filter(|(_, row)| row.id.starts_with("unstaged:.codex/work/before-0/"))
                                .all(|(index, row)| panel.frame().row(&pane.id, index, row).checkbox == Some(if checked {
                                    nanobug_plugin_sdk::panel::CheckState::Checked
                                } else { nanobug_plugin_sdk::panel::CheckState::Unchecked })))))).await?;
            }
            // Clicking the leading group checkbox selects/clears all 252 files without opening it.
            step(app, window, |workspace, native, cx| {
                native_key(workspace, "home", native, cx)
            })?;
            until(
                app,
                window,
                "group checkbox scrolled into its displayed hit position",
                |workspace| {
                    Ok(workspace
                        .plugins
                        .surface
                        .native()
                        .and_then(|panel| panel.list_navigation("work-files"))
                        .is_some_and(|(selected, position, target)| {
                            selected.as_deref() == Some("group:unstaged")
                                && position.abs() < 0.01
                                && target == 0
                        }))
                },
            )
            .await?;
            for checked in [true, false] {
                observe_native_hit_frame(app, window).await?;
                step(app, window, |workspace, native, cx| {
                    let area = workspace
                        .plugins
                        .surface
                        .native()
                        .context("Git pane")?
                        .pane_area("work-files")
                        .context("working files")?;
                    workspace.mouse_down(
                        &MouseDownEvent {
                            button: MouseButton::Left,
                            position: workspace
                                .metrics
                                .at(area.x as f32 + 2.5, area.y as f32 + 1.5),
                            click_count: 1,
                            ..Default::default()
                        },
                        native,
                        cx,
                    );
                    Ok(())
                })?;
                until(app, window, if checked { "mouse checks all files" } else { "mouse clears all files" }, |workspace| Ok(workspace.plugins.surface.native()
                    .is_some_and(|panel| panel.frame().panes.iter().any(|pane| pane.id == "work-files" && matches!(&pane.content, Content::List { rows, .. } if
                        rows.iter().enumerate().filter(|(_, row)| row.id.starts_with("unstaged:"))
                            .all(|(index, row)| panel.frame().row(&pane.id, index, row).checkbox == Some(if checked {
                                nanobug_plugin_sdk::panel::CheckState::Checked
                            } else { nanobug_plugin_sdk::panel::CheckState::Unchecked }))))))).await?;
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
