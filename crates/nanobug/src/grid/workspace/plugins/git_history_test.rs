//! Historical investigation through the installed ZIP and production native input path.
#[path = "git_diff_performance_test.rs"]
mod diff_performance;
#[path = "git_history_performance_test.rs"]
mod performance;

use super::*;

/// Reproduce a real project's cached navigation in an isolated profile without any repository writes.
#[test]
#[ignore = "requires Windows GPUI, Git ZIP, NANOBUG_GIT_FLOW_REPOSITORY and NANOBUG_GIT_FLOW_UI_STATE"]
fn native_git_cached_project_navigation_remains_operable() -> Result<()> {
    let mut fixture = Fixture::new()?;
    fixture.project = std::env::var_os("NANOBUG_GIT_FLOW_REPOSITORY")
        .map(PathBuf::from)
        .context("NANOBUG_GIT_FLOW_REPOSITORY")?;
    let state = std::env::var_os("NANOBUG_GIT_FLOW_UI_STATE")
        .map(PathBuf::from)
        .context("NANOBUG_GIT_FLOW_UI_STATE")?;
    fixture.ordinary = git(&fixture.project, &["rev-parse", "HEAD"])?;
    copy_cached_ui(&state, &fixture.profile.join("ui-state"))?;
    let before = git(&fixture.project, &["status", "--porcelain=v1"])?;
    run_native(
        fixture.project.clone(),
        options(&fixture.project, &fixture.profile)?,
        |_| {},
        async move |window, app| {
            fixture.open(app, window).await?;
            for section in ["remote", "local", "remote", "local"] {
                observe_native_hit_frame(app, window).await?;
                let position = step(app, window, |workspace, native, cx| {
                    let panel = workspace
                        .plugins
                        .surface
                        .native()
                        .context("cached Git panel")?;
                    let area = panel.pane_area(section).context("cached reference pane")?;
                    // Real remotes may have multiple nested folders before their first branch.
                    let (_, scroll, _) =
                        panel.list_navigation(section).context("reference scroll")?;
                    let row = panel
                        .frame()
                        .panes
                        .iter()
                        .find_map(|pane| {
                            let Content::List { rows, .. } = &pane.content else {
                                return None;
                            };
                            if pane.id != section {
                                return None;
                            }
                            rows.iter().enumerate().find_map(|(index, row)| {
                                let y = index as f32 - scroll;
                                (y >= 0.
                                    && y < area.h.saturating_sub(2) as f32
                                    && row.expanded.is_none()
                                    && !row.disabled
                                    && row.id.starts_with("refs/"))
                                .then_some(y)
                            })
                        })
                        .context("visible branch in cached reference tree")?;
                    let position = workspace
                        .metrics
                        .at(area.x as f32 + 5.5, area.y as f32 + row + 1.5);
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
                    Ok(position)
                })?;
                observe_native_hit_frame(app, window).await?;
                step(app, window, |workspace, native, cx| {
                    workspace.mouse_down(
                        &MouseDownEvent {
                            button: MouseButton::Left,
                            position,
                            click_count: 2,
                            ..Default::default()
                        },
                        native,
                        cx,
                    );
                    Ok(())
                })?;
                until(
                    app,
                    window,
                    "cached cross-pane double click enters history",
                    |workspace| {
                        Ok(workspace
                            .plugins
                            .surface
                            .native()
                            .is_some_and(|panel| panel.focus() == "history")
                            && workspace.plugins.view.repository_tools.is_empty()
                            && workspace
                                .plugins
                                .view
                                .runtime_status
                                .values()
                                .all(|status| status.pending == 0))
                    },
                )
                .await?;
            }
            step(app, window, |workspace, native, cx| {
                native_key(workspace, "home", native, cx)?;
                native_key(workspace, "enter", native, cx)
            })?;
            until(
                app,
                window,
                "cached history opens real detail",
                |workspace| {
                    Ok(workspace.plugins.surface.native().is_some_and(|panel| {
                        panel.focus() == "files"
                            && panel.pane_text("new").is_some_and(|text| !text.is_empty())
                    }))
                },
            )
            .await?;
            step(app, window, |workspace, native, cx| {
                native_key(workspace, "enter", native, cx)
            })?;
            until(app, window, "cached diff entered", |workspace| {
                Ok(workspace
                    .plugins
                    .surface
                    .native()
                    .is_some_and(|panel| panel.focus() == "new"))
            })
            .await?;
            for expected in ["files", "history"] {
                step(app, window, |workspace, native, cx| {
                    native_key(workspace, "escape", native, cx)
                })?;
                until(app, window, "cached return remains live", |workspace| {
                    Ok(workspace
                        .plugins
                        .surface
                        .native()
                        .is_some_and(|panel| panel.focus() == expected))
                })
                .await?;
            }
            step(app, window, |workspace, native, cx| {
                native_key(workspace, "q", native, cx)
            })?;
            until(app, window, "cached panel closes", |workspace| {
                Ok(workspace.plugins.surface.native().is_none())
            })
            .await?;
            step(app, window, |workspace, native, cx| {
                for key in ["space", "g", "g"] {
                    native_key(workspace, key, native, cx)?;
                }
                Ok(())
            })?;
            until(app, window, "cached panel reopens", |workspace| {
                Ok(workspace.plugins.surface.native().is_some())
            })
            .await?;
            ensure!(git(&fixture.project, &["rev-parse", "HEAD"])? == fixture.ordinary);
            ensure!(git(&fixture.project, &["status", "--porcelain=v1"])? == before);
            Ok(())
        },
    )
}

/// Copy only persisted JSON UI data from `source`; live locks, settings and credentials are excluded.
fn copy_cached_ui(source: &std::path::Path, target: &std::path::Path) -> Result<()> {
    fs::create_dir_all(target)?;
    for entry in fs::read_dir(source)? {
        let entry = entry?;
        let kind = entry.file_type()?;
        if kind.is_dir() {
            copy_cached_ui(&entry.path(), &target.join(entry.file_name()))?;
        } else if kind.is_file()
            && entry
                .path()
                .extension()
                .is_some_and(|extension| extension == "json")
        {
            fs::copy(entry.path(), target.join(entry.file_name()))?;
        }
    }
    Ok(())
}

/// Printable Windows keys must reach the native text handler instead of being consumed as commands.
#[test]
#[ignore = "requires Windows GPUI, matching runtime and NANOBUG_GIT_PLUGIN_ZIP"]
fn native_git_history_filter_accepts_platform_character_keys() -> Result<()> {
    use gpui::AppContext;
    let fixture = Fixture::new()?;
    run_native(
        fixture.project.clone(),
        options(&fixture.project, &fixture.profile)?,
        |_| {},
        async move |window, app| {
            fixture.open(app, window).await?;
            step(app, window, |workspace, native, cx| {
                native_key(workspace, "F", native, cx)
            })?;
            until(app, window, "filter form", |workspace| {
                Ok(workspace
                    .plugins
                    .surface
                    .native()
                    .is_some_and(|panel| panel.focus() == "query-message"))
            })
            .await?;
            step(app, window, |workspace, native, cx| {
                native_key(workspace, "ctrl-j", native, cx)?;
                native_key(workspace, "ctrl-j", native, cx)?;
                native_key(workspace, "i", native, cx)
            })?;
            until(app, window, "date insert focus", |workspace| {
                Ok(workspace
                    .plugins
                    .surface
                    .native()
                    .is_some_and(|panel| panel.focus() == "query-after" && panel.accepts_text()))
            })
            .await?;
            for character in "2026-11-29 00:00:00".chars() {
                let key = if character == ' ' {
                    "space".into()
                } else {
                    character.to_string()
                };
                app.update_window(window.into(), |_, native, cx| {
                    native.dispatch_keystroke(
                        gpui::Keystroke {
                            key,
                            key_char: Some(character.to_string()),
                            modifiers: Default::default(),
                        },
                        cx,
                    );
                })?;
            }
            until(
                app,
                window,
                "date characters visible without a movement key",
                |workspace| {
                    Ok(workspace.plugins.surface.native().is_some_and(|panel| {
                        panel
                            .editor()
                            .is_some_and(|editor| editor.vim().doc.text == "2026-11-29 00:00:00")
                    }))
                },
            )
            .await?;
            let layout_character = app.update_window(window.into(), |_, native, cx| {
                native
                    .dispatch_event(
                        gpui::PlatformInput::KeyDown(gpui::KeyDownEvent {
                            keystroke: gpui::Keystroke {
                                key: "q".into(),
                                key_char: Some("@".into()),
                                modifiers: gpui::Modifiers {
                                    control: true,
                                    alt: true,
                                    ..Default::default()
                                },
                            },
                            is_held: false,
                            prefer_character_input: true,
                        }),
                        cx,
                    )
                    .propagate
            })?;
            ensure!(
                layout_character,
                "AltGr layout characters must reach the platform text handler"
            );
            let unpredicted_character = app.update_window(window.into(), |_, native, cx| {
                native
                    .dispatch_event(
                        gpui::PlatformInput::KeyDown(gpui::KeyDownEvent {
                            keystroke: gpui::Keystroke {
                                key: "2".into(),
                                key_char: None,
                                modifiers: Default::default(),
                            },
                            is_held: false,
                            prefer_character_input: false,
                        }),
                        cx,
                    )
                    .propagate
            })?;
            ensure!(
                unpredicted_character,
                "A missing character prediction must not suppress Windows WM_CHAR"
            );
            app.update_window(window.into(), |_, native, cx| {
                native.dispatch_keystroke(gpui::Keystroke::parse("escape").unwrap(), cx);
                native.dispatch_keystroke(gpui::Keystroke::parse("r").unwrap(), cx);
            })?;
            until(app, window, "first normal command toggles regex", |workspace| Ok(workspace.plugins.surface.native().is_some_and(|panel|
            panel.frame().panes.iter().any(|pane| matches!(&pane.content, Content::Buttons { items } if items.iter().any(|item|
                item.action == "query-filter-regex" && item.label.contains('开'))))))).await?;
            ensure!(git(&fixture.project, &["status", "--porcelain"])?.is_empty());
            Ok(())
        },
    )
}

/// Persisted query/fold identity must survive both q reopening and a new host/plugin instance.
#[test]
#[ignore = "requires Windows GPUI, matching runtime and NANOBUG_GIT_PLUGIN_ZIP"]
fn native_git_history_restores_investigation_after_restart() -> Result<()> {
    let mut fixture = Fixture::new()?;
    for i in 0..18 {
        git(
            &fixture.project,
            &["commit", "--allow-empty", "-m", &format!("checkpoint {i}")],
        )?;
    }
    fixture.ordinary = git(&fixture.project, &["rev-parse", "HEAD"])?;
    let fixture = std::sync::Arc::new(fixture);
    let first = fixture.clone();
    run_native(
        fixture.project.clone(),
        options(&fixture.project, &fixture.profile)?,
        |_| {},
        async move |window, app| {
            first.open(app, window).await?;
            scope(app, window, "all").await?;
            until(app, window, "all refs before checkpoint", |workspace| {
                Ok(rows(workspace).is_some_and(|rows| rows.len() == 23))
            })
            .await?;
            message_filter(app, window, "checkpoint").await?;
            until(app, window, "filtered checkpoint query", |workspace| {
                Ok(rows(workspace).is_some_and(|rows| rows.len() == 18))
            })
            .await?;
            graph_option(app, window, "date").await?;
            until(app, window, "accepted checkpoint order", |workspace| {
                Ok(workspace
                    .plugins
                    .surface
                    .native()
                    .is_some_and(|panel| panel.frame().menu.is_none())
                    && workspace
                        .plugins
                        .view
                        .runtime_status
                        .values()
                        .all(|status| status.pending == 0))
            })
            .await?;
            graph_option(app, window, "long-edges").await?;
            until(app, window, "long edge choice accepted", |workspace| {
                Ok(workspace
                    .plugins
                    .surface
                    .native()
                    .is_some_and(|panel| panel.frame().menu.is_none()))
            })
            .await?;
            graph_option(app, window, "linear").await?;
            until(app, window, "checkpoint fold", |workspace| {
                Ok(rows(workspace)
                    .is_some_and(|rows| rows.iter().any(|row| row.id.starts_with("history-fold:"))))
            })
            .await?;
            step(app, window, |workspace, native, cx| {
                native_key(workspace, "q", native, cx)
            })?;
            until(app, window, "checkpoint panel closed", |workspace| {
                Ok(workspace.plugins.surface.native().is_none())
            })
            .await?;
            let (reply, flushed) = async_channel::bounded(1);
            step(app, window, |workspace, _, _| {
                workspace
                    .plugins
                    .session
                    .as_ref()
                    .unwrap()
                    .send(Action::FlushDrafts {
                        project: workspace.projects.active().plugin_scope,
                        reply,
                    })?;
                Ok(())
            })?;
            flushed.recv().await?.map_err(anyhow::Error::msg)?;
            Ok(())
        },
    )?;
    let second = fixture.clone();
    run_native(
        fixture.project.clone(),
        options(&fixture.project, &fixture.profile)?,
        |_| {},
        async move |window, app| {
            until(app, window, "restarted history module", |workspace| {
                Ok(workspace
                    .plugins
                    .view
                    .modules
                    .values()
                    .any(|state| *state == State::Ready))
            })
            .await?;
            step(app, window, |workspace, native, cx| {
                workspace
                    .plugins
                    .session
                    .as_ref()
                    .unwrap()
                    .send(Action::SetProjectExecution(
                        workspace.projects.active().plugin_scope,
                        true,
                    ))?;
                for key in ["space", "g", "g"] {
                    native_key(workspace, key, native, cx)?;
                }
                Ok(())
            })?;
            until(
                app,
                window,
                "restored filtered folded history",
                |workspace| {
                    Ok(rows(workspace).is_some_and(|rows| {
                        rows.iter().any(|row| row.id.starts_with("history-fold:"))
                            && rows.iter().any(|row| row.id == second.ordinary)
                    }))
                },
            )
            .await?;
            step(app, window, |workspace, native, cx| {
                native_key(workspace, "O", native, cx)
            })?;
            until(app, window, "restored graph preferences", |workspace| {
                Ok(workspace.plugins.surface.native().is_some_and(|panel| {
                    panel.frame().menu.as_ref().is_some_and(|menu| {
                        ["date", "long-edges", "linear"].iter().all(|choice| {
                            menu.items.iter().any(|item| {
                                item.argument["choice"] == *choice && item.label.starts_with('●')
                            })
                        })
                    })
                }))
            })
            .await?;
            ensure!(git(&second.project, &["status", "--porcelain"])?.is_empty());
            Ok(())
        },
    )
}

/// Linear summaries retain reference endpoints and expand to precisely the original OIDs.
#[test]
#[ignore = "requires Windows GPUI, matching runtime and NANOBUG_GIT_PLUGIN_ZIP"]
fn native_git_history_folds_linear_segments_by_identity() -> Result<()> {
    let mut fixture = Fixture::new()?;
    let mut tagged = String::new();
    for i in 0..32 {
        git(
            &fixture.project,
            &["commit", "--allow-empty", "-m", &format!("segment {i}")],
        )?;
        if i == 16 {
            git(&fixture.project, &["tag", "v-segment"])?;
            tagged = git(&fixture.project, &["rev-parse", "HEAD"])?;
        }
    }
    fixture.ordinary = git(&fixture.project, &["rev-parse", "HEAD"])?;
    run_native(
        fixture.project.clone(),
        options(&fixture.project, &fixture.profile)?,
        |_| {},
        async move |window, app| {
            fixture.open(app, window).await?;
            let original = step(app, window, |workspace, _, _| {
                Ok(rows(workspace).unwrap().clone())
            })?;
            graph_option(app, window, "linear").await?;
            until(app, window, "linear summary", |workspace| {
                Ok(rows(workspace).is_some_and(|rows| {
                    rows.len() < original.len()
                        && rows.iter().any(|row| row.id.starts_with("history-fold:"))
                }))
            })
            .await?;
            step(app, window, |workspace, _, _| {
                let rows = rows(workspace).unwrap();
                for oid in [&tagged, &fixture.merge, &fixture.root, &fixture.ordinary] {
                    ensure!(
                        rows.iter().any(|row| &row.id == oid),
                        "protected node disappeared"
                    );
                }
                Ok(())
            })?;
            let before = step(app, window, |workspace, native, cx| {
                let rows = rows(workspace).unwrap();
                let len = rows.len();
                let index = rows
                    .iter()
                    .position(|row| row.id.starts_with("history-fold:"))
                    .unwrap();
                native_key(workspace, "home", native, cx)?;
                for _ in 0..index {
                    native_key(workspace, "j", native, cx)?;
                }
                Ok(len)
            })?;
            until(app,window,"summary cursor",|workspace|Ok(workspace.plugins.surface.native().is_some_and(|panel|panel.frame().panes.iter().any(|pane|
            pane.id=="history"&&matches!(&pane.content,Content::List{selected,..} if selected.as_ref().is_some_and(|id|id.starts_with("history-fold:"))))))).await?;
            step(app, window, |workspace, native, cx| {
                native_key(workspace, "enter", native, cx)
            })?;
            until(app, window, "original segment expanded", |workspace| {
                Ok(rows(workspace).is_some_and(|rows| rows.len() > before))
            })
            .await?;
            graph_option(app, window, "linear").await?;
            until(
                app,
                window,
                "all exact original nodes restored",
                |workspace| {
                    Ok(rows(workspace).is_some_and(|rows| {
                        rows.iter()
                            .map(|row| &row.id)
                            .eq(original.iter().map(|row| &row.id))
                    }))
                },
            )
            .await?;
            ensure!(git(&fixture.project, &["rev-parse", "HEAD"])? == fixture.ordinary);
            ensure!(git(&fixture.project, &["status", "--porcelain"])?.is_empty());
            Ok(())
        },
    )
}

/// Display folding must shorten long edges without dropping or rewriting any commit.
#[test]
#[ignore = "requires Windows GPUI, matching runtime and NANOBUG_GIT_PLUGIN_ZIP"]
fn native_git_history_folds_long_edges_without_changing_commits() -> Result<()> {
    let mut fixture = Fixture::new()?;
    git(
        &fixture.project,
        &["checkout", "-b", "codex/long", &fixture.root],
    )?;
    git(
        &fixture.project,
        &["commit", "--allow-empty", "-m", "long side"],
    )?;
    let side = git(&fixture.project, &["rev-parse", "HEAD"])?;
    git(&fixture.project, &["checkout", "main"])?;
    for i in 0..24 {
        git(
            &fixture.project,
            &["commit", "--allow-empty", "-m", &format!("linear {i}")],
        )?;
    }
    git(
        &fixture.project,
        &["merge", "--no-ff", "codex/long", "-m", "long merge"],
    )?;
    fixture.ordinary = git(&fixture.project, &["rev-parse", "HEAD"])?;
    run_native(
        fixture.project.clone(),
        options(&fixture.project, &fixture.profile)?,
        |_| {},
        async move |window, app| {
            fixture.open(app, window).await?;
            let original = step(app, window, |workspace, _, _| {
                Ok(rows(workspace).unwrap().clone())
            })?;
            let edges = |rows: &nanobug_plugin_sdk::panel::Rows| {
                rows.iter()
                    .filter_map(|row| row.graph.as_ref())
                    .map(|graph| graph.incoming.len() + graph.outgoing.len())
                    .sum::<usize>()
            };
            graph_option(app, window, "long-edges").await?;
            until(app, window, "shortened long graph", |workspace| {
                Ok(rows(workspace).is_some_and(|rows| edges(rows) < edges(&original)))
            })
            .await?;
            step(app, window, |workspace, _, _| {
                ensure!(
                    rows(workspace)
                        .unwrap()
                        .iter()
                        .map(|row| &row.id)
                        .eq(original.iter().map(|row| &row.id))
                );
                Ok(())
            })?;
            select_history(app, window, &side).await?;
            graph_option(app, window, "long-targets").await?;
            flat_action(app, window, "history-graph-locate").await?;
            until(app,window,"long edge actual parent",|workspace|Ok(workspace.plugins.surface.native().is_some_and(|panel|
            panel.frame().panes.iter().any(|pane|pane.id=="history"&&matches!(&pane.content,Content::List{selected,..} if selected.as_deref()==Some(fixture.root.as_str())))))).await?;
            graph_option(app, window, "long-edges").await?;
            until(app, window, "full graph restored", |workspace| {
                Ok(rows(workspace).is_some_and(|rows| edges(rows) == edges(&original)))
            })
            .await?;
            ensure!(git(&fixture.project, &["rev-parse", "HEAD"])? == fixture.ordinary);
            ensure!(git(&fixture.project, &["status", "--porcelain"])?.is_empty());
            Ok(())
        },
    )
}

/// Blame opens the attributed file's actual commit and traces a replacement through its true parent.
#[test]
#[ignore = "requires Windows GPUI, matching runtime and NANOBUG_GIT_PLUGIN_ZIP"]
fn native_git_history_blame_traces_commit_and_previous_version() -> Result<()> {
    let mut fixture = Fixture::new()?;
    fs::write(fixture.project.join("first.txt"), "revised version\n")?;
    git(&fixture.project, &["commit", "-am", "tracked replacement"])?;
    fixture.ordinary = git(&fixture.project, &["rev-parse", "HEAD"])?;
    run_native(
        fixture.project.clone(),
        options(&fixture.project, &fixture.profile)?,
        |_| {},
        async move |window, app| {
            fixture.open(app, window).await?;
            step(app, window, |workspace, native, cx| {
                native_key(workspace, "q", native, cx)
            })?;
            until(app, window, "prepare blame trace source", |workspace| {
                Ok(workspace.plugins.surface.native().is_none())
            })
            .await?;
            let width = step(app, window, |workspace, native, cx| {
                workspace.open(fixture.project.join("first.txt"), native, cx);
                let width = workspace
                    .projects
                    .active()
                    .editor
                    .text_area(workspace.active_editor_area())
                    .w;
                for key in ["space", "g", "b"] {
                    native_key(workspace, key, native, cx)?;
                }
                Ok(width)
            })?;
            until(app, window, "attribution ready", |workspace| {
                Ok(workspace
                    .projects
                    .active()
                    .editor
                    .text_area(workspace.active_editor_area())
                    .w
                    + 12
                    < width)
            })
            .await?;
            step(app, window, |workspace, native, cx| {
                for key in ["space", "g", "a"] {
                    native_key(workspace, key, native, cx)?;
                }
                Ok(())
            })?;
            flat_action(app, window, "blame-open-commit").await?;
            until(app,window,"attributed commit diff",|workspace|Ok(workspace.plugins.surface.native().is_some_and(|panel|
            panel.frame().panes.iter().any(|pane|pane.id=="old"&&matches!(&pane.content,Content::Text{document} if panel.pane_text(&pane.id).unwrap_or("")=="first version\n"))&&
            panel.frame().panes.iter().any(|pane|pane.id=="new"&&matches!(&pane.content,Content::Text{document} if panel.pane_text(&pane.id).unwrap_or("")=="revised version\n"))))).await?;
            step(app, window, |workspace, native, cx| {
                native_key(workspace, "q", native, cx)
            })?;
            until(app, window, "return to attributed editor", |workspace| {
                Ok(workspace.plugins.surface.native().is_none())
            })
            .await?;
            step(app, window, |workspace, native, cx| {
                for key in ["space", "g", "a"] {
                    native_key(workspace, key, native, cx)?;
                }
                Ok(())
            })?;
            flat_action(app, window, "blame-previous").await?;
            until(app,window,"true previous source",|workspace|Ok(workspace.plugins.surface.native().is_some_and(|panel|
            panel.frame().panes.iter().any(|pane|pane.id=="blame-source"&&matches!(&pane.content,Content::Text{document} if document.read_only&&document.text=="first version\n"
                &&document.presentation.annotations.as_ref().is_some_and(|rows|rows[0].contains(&fixture.root[..8]))))))).await?;
            step(app, window, |workspace, native, cx| {
                native_key(workspace, "escape", native, cx)
            })?;
            until(
                app,
                window,
                "blame trace returns to original editor",
                |workspace| Ok(workspace.plugins.surface.native().is_none()),
            )
            .await?;
            ensure!(git(&fixture.project, &["rev-parse", "HEAD"])? == fixture.ordinary);
            ensure!(git(&fixture.project, &["status", "--porcelain"])?.is_empty());
            Ok(())
        },
    )
}

/// Installed Blame annotates the shared editor beside its original numbers and invalidates on edit.
#[test]
#[ignore = "requires Windows GPUI, matching runtime and NANOBUG_GIT_PLUGIN_ZIP"]
fn native_git_history_blame_annotates_exact_unsaved_document() -> Result<()> {
    let fixture = Fixture::new()?;
    run_native(
        fixture.project.clone(),
        options(&fixture.project, &fixture.profile)?,
        |_| {},
        async move |window, app| {
            fixture.open(app, window).await?;
            step(app, window, |workspace, native, cx| {
                native_key(workspace, "q", native, cx)
            })?;
            until(app, window, "prepare blame source", |workspace| {
                Ok(workspace.plugins.surface.native().is_none())
            })
            .await?;
            let width = step(app, window, |workspace, native, cx| {
                workspace.open(fixture.project.join("first.txt"), native, cx);
                native_key(workspace, "i", native, cx)?;
                workspace.replace_text_in_range(None, "new unsaved\n", native, cx);
                native_key(workspace, "escape", native, cx)?;
                let width = workspace
                    .projects
                    .active()
                    .editor
                    .text_area(workspace.active_editor_area())
                    .w;
                for key in ["space", "g", "b"] {
                    native_key(workspace, key, native, cx)?;
                }
                Ok(width)
            })?;
            until(
                app,
                window,
                "blame beside original line numbers",
                |workspace| {
                    Ok(workspace
                        .projects
                        .active()
                        .editor
                        .text_area(workspace.active_editor_area())
                        .w
                        + 12
                        < width)
                },
            )
            .await?;
            step(app, window, |workspace, _, cx| {
                ensure!(
                    workspace.plugins.surface.native().is_none(),
                    "Blame must preserve the original editor"
                );
                let panel = workspace.editor_panels.numbers.read(cx);
                ensure!(panel.row_text(0).contains("未提交"));
                ensure!(panel.row_text(1).contains(&fixture.root[..8]));
                ensure!(workspace.projects.active().editor.vim().doc.modified());
                Ok(())
            })?;
            step(app, window, |workspace, native, cx| {
                native_key(workspace, "i", native, cx)?;
                workspace.replace_text_in_range(None, "changed", native, cx);
                native_key(workspace, "escape", native, cx)
            })?;
            until(app, window, "stale blame removed after edit", |workspace| {
                Ok(workspace
                    .projects
                    .active()
                    .editor
                    .text_area(workspace.active_editor_area())
                    .w
                    == width)
            })
            .await?;
            ensure!(fs::read_to_string(fixture.project.join("first.txt"))? == "first version\n");
            ensure!(git(&fixture.project, &["status", "--porcelain"])?.is_empty());
            Ok(())
        },
    )
}

/// Leader captures a physical source line; unrelated file edits must not enter its history.
#[test]
#[ignore = "requires Windows GPUI, matching runtime and NANOBUG_GIT_PLUGIN_ZIP"]
fn native_git_history_tracks_selected_source_lines() -> Result<()> {
    run_line_history_case(false)
}

/// Unsaved prefix insertion changes physical row numbers without changing the tracked Git identity.
#[test]
#[ignore = "requires Windows GPUI, matching runtime and NANOBUG_GIT_PLUGIN_ZIP"]
fn native_git_history_maps_unsaved_source_lines() -> Result<()> {
    run_line_history_case(true)
}

fn run_line_history_case(dirty: bool) -> Result<()> {
    let fixture = Fixture::new()?;
    fs::write(
        fixture.project.join("line-source.txt"),
        "header\ntracked original\nseparator\nother original\n",
    )?;
    git(&fixture.project, &["add", "line-source.txt"])?;
    git(&fixture.project, &["commit", "-m", "line birth"])?;
    let birth = git(&fixture.project, &["rev-parse", "HEAD"])?;
    fs::write(
        fixture.project.join("line-source.txt"),
        "header\ntracked changed\nseparator\nother original\n",
    )?;
    git(&fixture.project, &["commit", "-am", "tracked edit"])?;
    let tracked = git(&fixture.project, &["rev-parse", "HEAD"])?;
    fs::write(
        fixture.project.join("line-source.txt"),
        "header\ntracked changed\nseparator\nother changed\n",
    )?;
    git(&fixture.project, &["commit", "-am", "unrelated edit"])?;
    let head = git(&fixture.project, &["rev-parse", "HEAD"])?;
    run_native(
        fixture.project.clone(),
        options(&fixture.project, &fixture.profile)?,
        |_| {},
        async move |window, app| {
            fixture.open(app, window).await?;
            step(app, window, |workspace, native, cx| {
                native_key(workspace, "q", native, cx)
            })?;
            until(app, window, "prepare line source", |workspace| {
                Ok(workspace.plugins.surface.native().is_none())
            })
            .await?;
            step(app, window, |workspace, native, cx| {
                workspace.open(fixture.project.join("line-source.txt"), native, cx);
                if dirty {
                    native_key(workspace, "i", native, cx)?;
                    workspace.replace_text_in_range(None, "unsaved prefix\n", native, cx);
                    native_key(workspace, "escape", native, cx)?;
                }
                for key in ["g", "g", "j"] {
                    native_key(workspace, key, native, cx)?;
                }
                if dirty {
                    native_key(workspace, "j", native, cx)?;
                }
                for key in ["space", "g", "l"] {
                    native_key(workspace, key, native, cx)?;
                }
                Ok(())
            })?;
            until(app, window, "line-specific history", |workspace| {
                Ok(rows(workspace).is_some_and(|rows| {
                    rows.len() == 2 && rows[0].id == tracked && rows[1].id == birth
                }))
            })
            .await?;
            step(app, window, |workspace, native, cx| {
                native_key(workspace, "enter", native, cx)
            })?;
            until(app,window,"line history diff",|workspace|Ok(workspace.plugins.surface.native().is_some_and(|panel|
            panel.frame().panes.iter().any(|pane|pane.id=="new"&&matches!(&pane.content,Content::Text{document} if panel.pane_text(&pane.id).unwrap_or("").contains("tracked changed")))))).await?;
            step(app, window, |workspace, native, cx| {
                native_key(workspace, "q", native, cx)
            })?;
            until(app, window, "line history source restored", |workspace| {
                Ok(workspace.plugins.surface.native().is_none())
            })
            .await?;
            step(app, window, |workspace, _, _| {
                let doc = &workspace.projects.active().editor.vim().doc;
                ensure!(doc.location(doc.cursor).0 == if dirty { 2 } else { 1 });
                ensure!(doc.modified() == dirty);
                Ok(())
            })?;
            ensure!(git(&fixture.project, &["rev-parse", "HEAD"])? == head);
            ensure!(git(&fixture.project, &["status", "--porcelain"])?.is_empty());
            Ok(())
        },
    )
}

/// A small real DAG whose identities are recorded while constructing it, not by the query under test.
struct Fixture {
    _directory: tempfile::TempDir,
    project: PathBuf,
    profile: PathBuf,
    namespace: String,
    digest: String,
    root: String,
    merge: String,
    ordinary: String,
}

impl Fixture {
    /// Build an independent repository/profile and install the selected unmodified package.
    fn new() -> Result<Self> {
        let directory = tempfile::tempdir()?;
        let project = directory.path().join("历史 项目");
        let profile = directory.path().join("profile");
        fs::create_dir(&project)?;
        git(&project, &["init", "-b", "main"])?;
        git(&project, &["config", "user.name", "History Test"])?;
        git(
            &project,
            &["config", "user.email", "history@example.invalid"],
        )?;
        fs::write(project.join("first.txt"), "first version\n")?;
        git(&project, &["add", "."])?;
        git(&project, &["commit", "-m", "root"])?;
        let root = git(&project, &["rev-parse", "HEAD"])?;
        git(&project, &["checkout", "-b", "codex/side"])?;
        fs::write(project.join("side.txt"), "side\n")?;
        git(&project, &["add", "."])?;
        git(&project, &["commit", "-m", "side"])?;
        git(&project, &["checkout", "main"])?;
        fs::write(project.join("main.txt"), "main\n")?;
        git(&project, &["add", "."])?;
        git(&project, &["commit", "-m", "main"])?;
        git(
            &project,
            &["merge", "--no-ff", "codex/side", "-m", "joined work"],
        )?;
        let merge = git(&project, &["rev-parse", "HEAD"])?;
        git(
            &project,
            &[
                "commit",
                "--allow-empty",
                "-m",
                "Merge word in an ordinary commit",
            ],
        )?;
        let ordinary = git(&project, &["rev-parse", "HEAD"])?;
        let archive = std::env::var_os("NANOBUG_GIT_PLUGIN_ZIP")
            .map(PathBuf::from)
            .context("NANOBUG_GIT_PLUGIN_ZIP")?;
        let store = InstallStore::new(profile.clone());
        let prepared = store.prepare(&archive)?;
        let grants = prepared.release.manifest.permissions.clone();
        let installed = store.install(prepared, &grants)?;
        Ok(Self {
            _directory: directory,
            project,
            profile,
            namespace: installed.release.manifest.identity().namespace(),
            digest: installed.release.digest.clone(),
            root,
            merge,
            ordinary,
        })
    }

    /// Grant only this isolated fixture, configure its real Git, then enter through Leader.
    async fn open(
        &self,
        app: &gpui::AsyncApp,
        window: gpui::WindowHandle<Workspace>,
    ) -> Result<()> {
        if let Err(error) = until(app, window, "history fixture module", |workspace| {
            Ok(workspace
                .plugins
                .view
                .surfaces
                .keys()
                .any(|key| key.namespace == self.namespace))
        })
        .await
        {
            step(app, window, |workspace, _, _| {
                eprintln!(
                    "Modules: {:?}; logs: {:?}; message: {}",
                    workspace.plugins.view.modules,
                    workspace.plugins.view.logs,
                    workspace.plugins.view.message
                );
                Ok(())
            })?;
            return Err(error);
        }
        let executable = std::env::split_paths(&std::env::var_os("PATH").context("PATH")?)
            .map(|directory| directory.join("git.exe"))
            .find(|path| path.is_file())
            .context("Git executable")?;
        let (reply, applied) = async_channel::bounded(1);
        let before = step(app, window, |workspace, _, _| {
            let session = workspace.plugins.session.as_ref().context("Session")?;
            session.send(Action::SetProjectExecution(
                workspace.projects.active().plugin_scope,
                true,
            ))?;
            session.send(Action::WriteSettings(
                SettingsWrite::Manifest {
                    namespace: self.namespace.clone(),
                    digest: self.digest.clone(),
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
            Ok(workspace.plugins.view.runtime_status[&self.namespace].completed)
        })?;
        applied.recv().await?.map_err(anyhow::Error::msg)?;
        // A completed invocation alone does not establish that the first-open trust
        // dialog has released the keyboard. Observe both before sending Leader.
        until(
            app,
            window,
            "history fixture settings and input readiness",
            |workspace| {
                let view = &workspace.plugins.view;
                Ok(view
                    .project_execution
                    .get(&workspace.projects.active().plugin_scope)
                    == Some(&true)
                    && workspace.project_trust_area().is_none()
                    && view.modules.iter().any(|(key, state)| {
                        key.namespace == self.namespace && state == &State::Ready
                    })
                    && view
                        .runtime_status
                        .get(&self.namespace)
                        .is_some_and(|status| status.completed > before && status.pending == 0))
            },
        )
        .await?;
        step(app, window, |workspace, native, cx| {
            native_key(workspace, "space", native, cx)
        })?;
        observe_leader_labels(app, window, &["g", "Git"]).await?;
        step(app, window, |workspace, native, cx| {
            native_key(workspace, "g", native, cx)
        })?;
        observe_leader_labels(app, window, &["g"]).await?;
        step(app, window, |workspace, native, cx| {
            native_key(workspace, "g", native, cx)
        })?;
        until(app, window, "history fixture list", |workspace| {
            Ok(rows(workspace).is_some_and(|rows| rows.iter().any(|row| row.id == self.ordinary)))
        })
        .await?;
        // A real persisted profile can reopen in a detail pane instead of the fresh local list.
        step(app, window, |workspace, native, cx| {
            native_key(workspace, "2", native, cx)
        })?;
        until(app, window, "local reference focused", |workspace| {
            Ok(workspace
                .plugins
                .surface
                .native()
                .is_some_and(|panel| panel.focus() == "local"))
        })
        .await?;
        step(app, window, |workspace, native, cx| {
            native_key(workspace, "enter", native, cx)
        })?;
        until(app, window, "history focused", |workspace| {
            Ok(workspace
                .plugins
                .surface
                .native()
                .is_some_and(|panel| panel.focus() == "history")
                && workspace.plugins.view.repository_tools.is_empty()
                && workspace
                    .plugins
                    .view
                    .runtime_status
                    .values()
                    .all(|status| status.pending == 0))
        })
        .await
    }
}

/// Execute fixture Git without any network or inherited working-directory dependency.
fn git(project: &std::path::Path, args: &[&str]) -> Result<String> {
    let mut command = Command::new("git");
    command.current_dir(project).args(args);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x08000000);
    }
    let output = command.output()?;
    ensure!(
        output.status.success(),
        "Git {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    Ok(String::from_utf8(output.stdout)?.trim().into())
}

/// Read only the published list seen by the native window.
fn rows(workspace: &Workspace) -> Option<&nanobug_plugin_sdk::panel::Rows> {
    workspace
        .plugins
        .surface
        .native()?
        .frame()
        .panes
        .iter()
        .find_map(|pane| match &pane.content {
            Content::List { rows, .. } if pane.id == "history" => Some(rows),
            _ => None,
        })
}

/// Select a declared command with native navigation; other plugins may append their own entries.
fn editor_context_command(
    workspace: &mut Workspace,
    native: &mut gpui::Window,
    cx: &mut gpui::Context<Workspace>,
    id: &str,
) -> Result<()> {
    native_key(workspace, "home", native, cx)?;
    for _ in 0..64 {
        if workspace
            .vim_menu
            .as_ref()
            .and_then(|menu| menu.selected_command())
            .is_some_and(|command| command.id == id)
        {
            return native_key(workspace, "enter", native, cx);
        }
        native_key(workspace, "j", native, cx)?;
    }
    anyhow::bail!("missing context command {id}")
}

/// GH01: type comes from parent identities, and only merge descriptions are dimmed by default.
#[test]
#[ignore = "requires Windows GPUI, matching runtime and NANOBUG_GIT_PLUGIN_ZIP"]
fn native_git_history_uses_focused_file_context() -> Result<()> {
    let fixture = Fixture::new()?;
    let project = fixture.project.clone();
    run_native(
        project.clone(),
        options(&project, &fixture.profile)?,
        |_| {},
        async move |window, app| {
            fixture.open(app, window).await?;
            step(app, window, |workspace, native, cx| {
                native_key(workspace, "q", native, cx)
            })?;
            until(app, window, "Git closed", |workspace| {
                Ok(workspace
                    .plugins
                    .surface
                    .native()
                    .is_none_or(|panel| panel.frame().closed))
            })
            .await?;
            step(app, window, |workspace, native, cx| {
                workspace.open(fixture.project.join("first.txt"), native, cx);
                for key in ["space", "g", "h"] {
                    native_key(workspace, key, native, cx)?;
                }
                Ok(())
            })?;
            until(app, window, "Git file history", |workspace| {
                Ok(rows(workspace)
                    .is_some_and(|rows| rows.len() == 1 && rows[0].id == fixture.root))
            })
            .await?;
            step(app, window, |workspace, native, cx| {
                native_key(workspace, "enter", native, cx)
            })?;
            until(app,window,"file history content",|workspace|Ok(workspace.plugins.surface.native().is_some_and(|panel|
            panel.frame().panes.iter().any(|pane|pane.id=="new"&&matches!(&pane.content,Content::Text{document} if panel.pane_text(&pane.id).unwrap_or("")=="first version\n"))))).await?;
            step(app, window, |workspace, native, cx| {
                native_key(workspace, "q", native, cx)
            })?;
            until(app, window, "file history closed", |workspace| {
                Ok(workspace.plugins.surface.native().is_none())
            })
            .await?;
            step(app, window, |workspace, native, cx| {
                workspace.open(fixture.project.join("main.txt"), native, cx);
                let area = workspace.active_editor_area();
                workspace.right_mouse_down(
                    &gpui::MouseDownEvent {
                        button: gpui::MouseButton::Right,
                        position: workspace
                            .metrics
                            .at((area.x + 5) as f32, (area.y + 3) as f32),
                        click_count: 1,
                        ..Default::default()
                    },
                    native,
                    cx,
                );
                ensure!(workspace.vim_menu.is_some(), "editor context menu");
                editor_context_command(workspace, native, cx, "file-history")
            })?;
            until(app, window, "editor context Git history", |workspace| {
                Ok(rows(workspace)
                    .is_some_and(|rows| rows.len() == 1 && rows[0].columns[1].text == "main"))
            })
            .await?;
            step(app, window, |workspace, native, cx| {
                native_key(workspace, "q", native, cx)
            })?;
            until(app, window, "context history closed", |workspace| {
                Ok(workspace.plugins.surface.native().is_none())
            })
            .await?;
            step(app, window, |workspace, native, cx| {
                let path = fixture.project.join("side.txt").canonicalize()?;
                ensure!(
                    workspace
                        .projects
                        .active_mut()
                        .manager
                        .as_mut()
                        .context("manager")?
                        .reveal_path(&path)?
                );
                workspace
                    .projects
                    .active_mut()
                    .focus_pane(crate::grid::workspace::layout::Focus::Manager);
                workspace.sync(native, cx);
                let area = workspace.layout.tree;
                let manager = workspace
                    .projects
                    .active()
                    .manager
                    .as_ref()
                    .context("manager")?;
                let body = crate::grid::windows::manager::ManagerWindow::body(area);
                let row = manager
                    .tree()
                    .selected
                    .saturating_sub(manager.scroll().first_cell());
                workspace.right_mouse_down(
                    &gpui::MouseDownEvent {
                        button: gpui::MouseButton::Right,
                        position: workspace
                            .metrics
                            .at((body.x + 2) as f32, (body.y + row) as f32),
                        click_count: 1,
                        ..Default::default()
                    },
                    native,
                    cx,
                );
                ensure!(workspace.vim_menu.is_some(), "Explorer context menu");
                editor_context_command(workspace, native, cx, "file-history")
            })?;
            until(app, window, "Explorer Git history", |workspace| {
                Ok(rows(workspace)
                    .is_some_and(|rows| rows.len() == 1 && rows[0].columns[1].text == "side"))
            })
            .await?;
            ensure!(git(&fixture.project, &["rev-parse", "HEAD"])? == fixture.ordinary);
            Ok(())
        },
    )
}

/// Deleted historical paths must stay literal and retain their source detail on return.
#[test]
#[ignore = "requires Windows GPUI, matching runtime and NANOBUG_GIT_PLUGIN_ZIP"]
fn native_git_history_multiple_paths_and_root_scope() -> Result<()> {
    let fixture = Fixture::new()?;
    let project = fixture.project.clone();
    run_native(
        project.clone(),
        options(&project, &fixture.profile)?,
        |_| {},
        async move |window, app| {
            fixture.open(app, window).await?;
            step(app, window, |workspace, native, cx| {
                native_key(workspace, "q", native, cx)
            })?;
            until(app, window, "closed before Explorer", |workspace| {
                Ok(workspace.plugins.surface.native().is_none())
            })
            .await?;
            step(app, window, |workspace, native, cx| {
                workspace
                    .projects
                    .active_mut()
                    .focus_pane(crate::grid::workspace::layout::Focus::Manager);
                for name in ["first.txt", "main.txt"] {
                    ensure!(
                        workspace
                            .projects
                            .active_mut()
                            .manager
                            .as_mut()
                            .context("manager")?
                            .reveal_path(&fixture.project.join(name).canonicalize()?)?
                    );
                    workspace.sync(native, cx);
                    native_key(workspace, "s", native, cx)?;
                }
                for key in ["space", "g", "h"] {
                    native_key(workspace, key, native, cx)?;
                }
                Ok(())
            })?;
            until(app, window, "two literal paths", |workspace| {
                Ok(rows(workspace).is_some_and(|rows| {
                    rows.len() == 2 && rows.iter().any(|row| row.id == fixture.root)
                }))
            })
            .await?;
            step(app, window, |workspace, native, cx| {
                native_key(workspace, "F", native, cx)
            })?;
            until(app,window,"path filter",|workspace|Ok(workspace.plugins.surface.native().is_some_and(|panel|panel.frame().panes.iter().any(|pane|
            pane.id=="query-paths"&&matches!(&pane.content,Content::Text{document} if document.text=="first.txt\nmain.txt"))))).await?;
            step(app, window, |workspace, native, cx| {
                native_key(workspace, "escape", native, cx)?;
                native_key(workspace, "q", native, cx)
            })?;
            until(app, window, "closed with marked paths", |workspace| {
                Ok(workspace.plugins.surface.native().is_none())
            })
            .await?;
            step(app, window, |workspace, native, cx| {
                ensure!(
                    workspace
                        .projects
                        .active()
                        .manager
                        .as_ref()
                        .unwrap()
                        .tree()
                        .marked
                        .len()
                        == 2,
                    "original Explorer marks retained"
                );
                native_key(workspace, "escape", native, cx)?;
                native_key(workspace, "home", native, cx)?;
                for key in ["space", "g", "h"] {
                    native_key(workspace, key, native, cx)?;
                }
                Ok(())
            })?;
            until(app, window, "project root scope", |workspace| {
                Ok(rows(workspace).is_some_and(|rows| {
                    rows.len() == 5
                        && rows
                            .iter()
                            .map(|row| &row.id)
                            .collect::<std::collections::BTreeSet<_>>()
                            .len()
                            == 5
                }))
            })
            .await?;
            ensure!(git(&fixture.project, &["status", "--porcelain=v1"])?.is_empty());
            Ok(())
        },
    )
}

/// Deleted historical paths must stay literal and retain their source detail on return.
#[test]
#[ignore = "requires Windows GPUI, matching runtime and NANOBUG_GIT_PLUGIN_ZIP"]
fn native_git_history_deleted_literal_file_returns_to_detail() -> Result<()> {
    let mut fixture = Fixture::new()?;
    let name = "-中文 [one].txt";
    fs::write(fixture.project.join(name), "original literal file\n")?;
    git(&fixture.project, &["add", "--", name])?;
    git(&fixture.project, &["commit", "-m", "literal path"])?;
    let added = git(&fixture.project, &["rev-parse", "HEAD"])?;
    git(&fixture.project, &["rm", "--", name])?;
    git(&fixture.project, &["commit", "-m", "deleted literal path"])?;
    fixture.ordinary = git(&fixture.project, &["rev-parse", "HEAD"])?;
    let project = fixture.project.clone();
    run_native(
        project.clone(),
        options(&project, &fixture.profile)?,
        |_| {},
        async move |window, app| {
            fixture.open(app, window).await?;
            step(app, window, |workspace, native, cx| {
                native_key(workspace, "enter", native, cx)
            })?;
            until(app,window,"deleted file preview",|workspace|Ok(workspace.plugins.surface.native().is_some_and(|panel|
            panel.focus()=="files"&&panel.frame().panes.iter().any(|pane|pane.id=="old"&&matches!(&pane.content,Content::Text{document} if panel.pane_text(&pane.id).unwrap_or("")=="original literal file\n"))))).await?;
            step(app, window, |workspace, native, cx| {
                native_key(workspace, "m", native, cx)
            })?;
            until(app, window, "historical file menu", |workspace| {
                Ok(workspace.plugins.surface.native().is_some_and(|panel| {
                    panel.frame().menu.as_ref().is_some_and(|menu| {
                        menu.items.iter().any(|item| item.action == "file-history")
                    })
                }))
            })
            .await?;
            step(app, window, |workspace, native, cx| {
                let index = workspace
                    .plugins
                    .surface
                    .native()
                    .unwrap()
                    .frame()
                    .menu
                    .as_ref()
                    .unwrap()
                    .items
                    .iter()
                    .position(|item| item.action == "file-history")
                    .unwrap();
                native_key(workspace, "home", native, cx)?;
                for _ in 0..index {
                    native_key(workspace, "j", native, cx)?;
                }
                native_key(workspace, "enter", native, cx)
            })?;
            until(app, window, "literal deleted file history", |workspace| {
                Ok(rows(workspace)
                    .is_some_and(|rows| rows.len() == 2 && rows.iter().any(|row| row.id == added)))
            })
            .await?;
            step(app, window, |workspace, native, cx| {
                native_key(workspace, "escape", native, cx)
            })?;
            until(app,window,"original deleted file detail",|workspace|Ok(workspace.plugins.surface.native().is_some_and(|panel|
            panel.focus()=="files"&&panel.frame().panes.iter().any(|pane|pane.id=="old"&&matches!(&pane.content,Content::Text{document} if panel.pane_text(&pane.id).unwrap_or("")=="original literal file\n"))))).await?;
            ensure!(!fixture.project.join(name).exists());
            ensure!(git(&fixture.project, &["status", "--porcelain=v1"])?.is_empty());
            Ok(())
        },
    )
}

/// GH01: type comes from parent identities, and only merge descriptions are dimmed by default.
#[test]
#[ignore = "requires Windows GPUI, matching runtime and NANOBUG_GIT_PLUGIN_ZIP"]
fn native_git_history_classifies_and_dims_merges() -> Result<()> {
    let fixture = Fixture::new()?;
    let project = fixture.project.clone();
    let before = git(&project, &["status", "--porcelain=v1"])?;
    run_native(
        project.clone(),
        options(&project, &fixture.profile)?,
        |_| {},
        async move |window, app| {
            fixture.open(app, window).await?;
            step(app, window, |workspace, _, _| {
                let rows = rows(workspace).context("published history")?;
                let merge = serde_json::to_value(
                    rows.iter()
                        .find(|row| row.id == fixture.merge)
                        .context("merge row")?,
                )?;
                let ordinary = serde_json::to_value(
                    rows.iter()
                        .find(|row| row.id == fixture.ordinary)
                        .context("ordinary row")?,
                )?;
                ensure!(
                    merge["dimmed_columns"] == json!([1]),
                    "merge description must default to dimmed: {merge}"
                );
                ensure!(
                    ordinary
                        .get("dimmed_columns")
                        .is_none_or(|value| value == &json!([])),
                    "message text does not identify a merge"
                );
                Ok(())
            })?;
            step(app, window, |workspace, native, cx| {
                native_key(workspace, "m", native, cx)
            })?;
            until(app, window, "merge appearance menu", |workspace| {
                Ok(workspace
                    .plugins
                    .surface
                    .native()
                    .is_some_and(|panel| panel.frame().context_menu.is_some()))
            })
            .await?;
            step(app, window, |workspace, native, cx| {
                let menu = workspace
                    .plugins
                    .surface
                    .native()
                    .unwrap()
                    .frame()
                    .context_menu
                    .as_ref()
                    .unwrap();
                let count = menu.tree.levels["root"]
                    .items
                    .iter()
                    .filter(|item| {
                        item.enabled
                            && !matches!(item.kind, nanobug_plugin_sdk::panel::MenuKind::Separator)
                    })
                    .position(|item| item.id == "root:dim-merges")
                    .context("merge dimming action")?;
                native_key(workspace, "home", native, cx)?;
                for _ in 0..count {
                    native_key(workspace, "j", native, cx)?;
                }
                native_key(workspace, "enter", native, cx)
            })?;
            until(app, window, "merge description un-dimmed", |workspace| {
                Ok(workspace.plugins.surface.native().is_some_and(|panel| {
                    panel.frame().context_menu.is_none() && !panel.frame().dim_column_styles
                }))
            })
            .await?;
            step(app, window, |workspace, native, cx| {
                native_key(workspace, "end", native, cx)?;
                native_key(workspace, "enter", native, cx)
            })?;
            until(app,window,"root file initial content",|workspace|Ok(workspace.plugins.surface.native().is_some_and(|panel|
            panel.frame().panes.iter().any(|pane|pane.id=="new"&&matches!(&pane.content,Content::Text{document} if panel.pane_text(&pane.id).unwrap_or("")=="first version\n"))
            &&panel.frame().panes.iter().any(|pane|pane.id=="old"&&matches!(&pane.content,Content::Text{document} if panel.pane_text(&pane.id).unwrap_or("").is_empty()))))).await?;
            ensure!(
                git(&fixture.project, &["rev-parse", "HEAD"])? == fixture.ordinary,
                "read-only history moved HEAD"
            );
            ensure!(
                git(&fixture.project, &["status", "--porcelain=v1"])? == before,
                "read-only history changed files"
            );
            ensure!(!fixture.root.is_empty());
            Ok(())
        },
    )
}

/// GH02: all-reference queries include tag-only and remote-only heads, but never stash.
#[test]
#[ignore = "requires Windows GPUI, matching runtime and NANOBUG_GIT_PLUGIN_ZIP"]
fn native_git_history_all_references_freezes_page_roots() -> Result<()> {
    let fixture = Fixture::new()?;
    let tree = git(&fixture.project, &["rev-parse", "HEAD^{tree}"])?;
    let tag_only = git(&fixture.project, &["commit-tree", &tree, "-m", "tag only"])?;
    let remote_only = git(
        &fixture.project,
        &["commit-tree", &tree, "-m", "remote only"],
    )?;
    let stash = git(
        &fixture.project,
        &["commit-tree", &tree, "-m", "excluded stash"],
    )?;
    git(&fixture.project, &["tag", "standalone", &tag_only])?;
    git(
        &fixture.project,
        &["update-ref", "refs/remotes/origin/unmerged", &remote_only],
    )?;
    git(&fixture.project, &["update-ref", "refs/stash", &stash])?;
    let mut extra = Vec::new();
    let mut tip = fixture.root.clone();
    for index in 0..120 {
        tip = git(
            &fixture.project,
            &[
                "commit-tree",
                &tree,
                "-p",
                &tip,
                "-m",
                &format!("page {index}"),
            ],
        )?;
        extra.push(tip.clone());
    }
    git(
        &fixture.project,
        &["update-ref", "refs/heads/codex/paged", &tip],
    )?;
    let project = fixture.project.clone();
    run_native(
        project.clone(),
        options(&project, &fixture.profile)?,
        |_| {},
        async move |window, app| {
            fixture.open(app, window).await?;
            step(app, window, |workspace, native, cx| {
                native_key(workspace, "R", native, cx)
            })?;
            until(app, window, "history scope selector", |workspace| {
                Ok(workspace
                    .plugins
                    .surface
                    .native()
                    .is_some_and(|panel| panel.frame().menu.is_some()))
            })
            .await?;
            step(app, window, |workspace, native, cx| {
                let menu = workspace
                    .plugins
                    .surface
                    .native()
                    .unwrap()
                    .frame()
                    .menu
                    .as_ref()
                    .unwrap();
                let count = menu
                    .items
                    .iter()
                    .position(|item| item.argument["scope"] == "all")
                    .context("all references item")?;
                native_key(workspace, "home", native, cx)?;
                for _ in 0..count {
                    native_key(workspace, "j", native, cx)?;
                }
                native_key(workspace, "enter", native, cx)
            })?;
            until(app, window, "all reference first page", |workspace| {
                Ok(rows(workspace).is_some_and(|rows| rows.len() == 100))
            })
            .await?;
            // Mutations are explicit fixture actions after the query captured its roots.
            git(
                &fixture.project,
                &["update-ref", "-d", "refs/heads/codex/paged"],
            )?;
            let later = git(
                &fixture.project,
                &["commit-tree", &tree, "-p", &tip, "-m", "after snapshot"],
            )?;
            git(
                &fixture.project,
                &["update-ref", "refs/heads/codex/later", &later],
            )?;
            step(app, window, |workspace, native, cx| {
                native_key(workspace, "L", native, cx)
            })?;
            until(app, window, "all reference second page", |workspace| {
                Ok(rows(workspace).is_some_and(|rows| rows.len() == 127))
            })
            .await?;
            step(app, window, |workspace, _, _| {
                let published = rows(workspace).unwrap();
                let ids: std::collections::BTreeSet<_> =
                    published.iter().map(|row| row.id.clone()).collect();
                ensure!(
                    ids.len() == published.len(),
                    "no duplicate shared ancestors"
                );
                for oid in extra.iter().chain([&tag_only, &remote_only]) {
                    ensure!(ids.contains(oid), "snapshot lost {oid}");
                }
                ensure!(
                    !ids.contains(&stash) && !ids.contains(&later),
                    "mutable or excluded roots leaked into query"
                );
                Ok(())
            })?;
            ensure!(git(&fixture.project, &["rev-parse", "HEAD"])? == fixture.ordinary);
            ensure!(git(&fixture.project, &["status", "--porcelain=v1"])?.is_empty());
            Ok(())
        },
    )
}

/// Choose an existing flat-menu item using normal keys, preserving host selection semantics.
async fn scope(
    app: &gpui::AsyncApp,
    window: gpui::WindowHandle<Workspace>,
    kind: &str,
) -> Result<()> {
    step(app, window, |workspace, native, cx| {
        native_key(workspace, "R", native, cx)
    })?;
    until(app, window, "scope menu", |workspace| {
        Ok(workspace
            .plugins
            .surface
            .native()
            .is_some_and(|panel| panel.frame().menu.is_some()))
    })
    .await?;
    step(app, window, |workspace, native, cx| {
        let menu = workspace
            .plugins
            .surface
            .native()
            .unwrap()
            .frame()
            .menu
            .as_ref()
            .unwrap();
        let count = menu
            .items
            .iter()
            .position(|item| item.argument["scope"] == kind)
            .context("requested scope")?;
        native_key(workspace, "home", native, cx)?;
        for _ in 0..count {
            native_key(workspace, "j", native, cx)?;
        }
        native_key(workspace, "enter", native, cx)
    })
}

/// GH03: draft branch choices remain local until applied and cancellation preserves the list.
#[test]
#[ignore = "requires Windows GPUI, matching runtime and NANOBUG_GIT_PLUGIN_ZIP"]
fn native_git_history_multiple_branches_apply_and_cancel() -> Result<()> {
    let fixture = Fixture::new()?;
    let tree = git(&fixture.project, &["rev-parse", "HEAD^{tree}"])?;
    let orphan = git(
        &fixture.project,
        &["commit-tree", &tree, "-m", "unmerged scope"],
    )?;
    git(
        &fixture.project,
        &["update-ref", "refs/heads/codex/unmerged", &orphan],
    )?;
    run_native(
        fixture.project.clone(),
        options(&fixture.project, &fixture.profile)?,
        |_| {},
        async move |window, app| {
            fixture.open(app, window).await?;
            scope(app, window, "selected").await?;
            until(app, window, "branch multi-selector", |workspace| {
                Ok(workspace
                    .plugins
                    .surface
                    .native()
                    .is_some_and(|panel| panel.focus() == "query-refs"))
            })
            .await?;
            step(app, window, |workspace, native, cx| {
                native_key(workspace, "s", native, cx)?;
                native_key(workspace, "escape", native, cx)
            })?;
            until(app, window, "cancel scope", |workspace| {
                Ok(workspace
                    .plugins
                    .surface
                    .native()
                    .is_some_and(|panel| panel.focus() == "history"))
            })
            .await?;
            step(app, window, |workspace, _, _| {
                ensure!(rows(workspace).unwrap().len() == 5);
                Ok(())
            })?;
            scope(app, window, "selected").await?;
            until(app, window, "branch multi-selector again", |workspace| {
                Ok(workspace
                    .plugins
                    .surface
                    .native()
                    .is_some_and(|panel| panel.focus() == "query-refs"))
            })
            .await?;
            for id in ["refs/heads/codex/unmerged", "refs/heads/main"] {
                step(app, window, |workspace, native, cx| {
                    let pane = workspace
                        .plugins
                        .surface
                        .native()
                        .unwrap()
                        .frame()
                        .panes
                        .iter()
                        .find(|pane| pane.id == "query-refs")
                        .unwrap();
                    let Content::List { rows, .. } = &pane.content else {
                        unreachable!()
                    };
                    let count = rows
                        .iter()
                        .position(|row| row.id == id)
                        .context("branch choice")?;
                    native_key(workspace, "home", native, cx)?;
                    for _ in 0..count {
                        native_key(workspace, "j", native, cx)?;
                    }
                    native_key(workspace, "s", native, cx)
                })?;
                until(app,window,"branch checked",|workspace|Ok(workspace.plugins.surface.native().unwrap().frame().panes.iter().any(|pane|
                matches!(&pane.content,Content::List{rows,..} if pane.id=="query-refs"&&rows.iter().any(|row|row.id==id&&row.checkbox==Some(nanobug_plugin_sdk::panel::CheckState::Checked)))))).await?;
            }
            step(app, window, |workspace, native, cx| {
                native_key(workspace, "a", native, cx)
            })?;
            until(app, window, "selected union", |workspace| {
                Ok(rows(workspace)
                    .is_some_and(|rows| rows.len() == 6 && rows.iter().any(|row| row.id == orphan)))
            })
            .await?;
            ensure!(git(&fixture.project, &["rev-parse", "HEAD"])? == fixture.ordinary);
            Ok(())
        },
    )
}

/// GH04: a message outside the first page is found by its Unicode body, without querying per key.
#[test]
#[ignore = "requires Windows GPUI, matching runtime and NANOBUG_GIT_PLUGIN_ZIP"]
fn native_git_history_searches_full_messages() -> Result<()> {
    let fixture = Fixture::new()?;
    let tree = git(&fixture.project, &["rev-parse", "HEAD^{tree}"])?;
    let found = git(
        &fixture.project,
        &[
            "commit-tree",
            &tree,
            "-p",
            &fixture.root,
            "-m",
            "ordinary subject\n\n深层 Needle body",
        ],
    )?;
    let mut tip = found.clone();
    for index in 0..105 {
        tip = git(
            &fixture.project,
            &[
                "commit-tree",
                &tree,
                "-p",
                &tip,
                "-m",
                &format!("unrelated {index}"),
            ],
        )?;
    }
    git(
        &fixture.project,
        &["update-ref", "refs/heads/codex/search", &tip],
    )?;
    run_native(
        fixture.project.clone(),
        options(&fixture.project, &fixture.profile)?,
        |_| {},
        async move |window, app| {
            fixture.open(app, window).await?;
            scope(app, window, "all").await?;
            until(app, window, "search base page", |workspace| {
                Ok(rows(workspace).is_some_and(|rows| {
                    rows.len() == 100 && !rows.iter().any(|row| row.id == found)
                }))
            })
            .await?;
            step(app, window, |workspace, native, cx| {
                native_key(workspace, "F", native, cx)
            })?;
            until(app, window, "message filter form", |workspace| {
                Ok(workspace
                    .plugins
                    .surface
                    .native()
                    .is_some_and(|panel| panel.focus() == "query-message"))
            })
            .await?;
            let services = step(app, window, |workspace, native, cx| {
                let count = workspace
                    .plugins
                    .view
                    .runtime_status
                    .values()
                    .map(|runtime| runtime.service_requests)
                    .sum::<u64>();
                native_key(workspace, "i", native, cx)?;
                workspace.replace_text_in_range(None, "深层 needle", native, cx);
                native_key(workspace, "escape", native, cx)?;
                Ok(count)
            })?;
            until(app,window,"message draft acknowledged",|workspace|Ok(workspace.plugins.surface.native().is_some_and(|panel|
            panel.frame().panes.iter().any(|pane|matches!(&pane.content,Content::Text{document} if pane.id=="query-message"&&document.text=="深层 needle"))))).await?;
            step(app, window, |workspace, native, cx| {
                ensure!(
                    workspace
                        .plugins
                        .view
                        .runtime_status
                        .values()
                        .map(|runtime| runtime.service_requests)
                        .sum::<u64>()
                        == services,
                    "typing must not query Git"
                );
                native_key(workspace, "enter", native, cx)
            })?;
            until(app, window, "deep full-message result", |workspace| {
                Ok(rows(workspace).is_some_and(|rows| rows.len() == 1 && rows[0].id == found))
            })
            .await?;
            step(app, window, |workspace, _, _| {
                let row = serde_json::to_value(&rows(workspace).unwrap()[0])?;
                ensure!(
                    row["graph"]["omitted"] == true,
                    "filtered-out ancestry must be marked, not drawn as a loaded connection"
                );
                Ok(())
            })?;
            ensure!(git(&fixture.project, &["rev-parse", "HEAD"])? == fixture.ordinary);
            Ok(())
        },
    )
}

/// GH05: authors are an OR group, dates use commit time in UTC, and conditions intersect.
#[test]
#[ignore = "requires Windows GPUI, matching runtime and NANOBUG_GIT_PLUGIN_ZIP"]
fn native_git_history_jumps_to_deep_page_without_loading_prefix() -> Result<()> {
    use std::io::Write;
    let mut fixture = Fixture::new()?;
    let mut stream = String::new();
    for i in 0..2100 {
        let message = format!("deep commit {i}\n");
        stream.push_str(&format!("commit refs/heads/main\ncommitter History Test <history@example.invalid> {} +0000\ndata {}\n{message}",1600000000+i,message.len()));
        if i == 0 {
            stream.push_str(&format!("from {}\n", fixture.ordinary));
        }
        stream.push('\n');
    }
    let mut command = Command::new("git");
    command
        .current_dir(&fixture.project)
        .args(["fast-import", "--quiet"])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x08000000);
    }
    let mut child = command.spawn()?;
    child.stdin.take().unwrap().write_all(stream.as_bytes())?;
    let output = child.wait_with_output()?;
    ensure!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    fixture.ordinary = git(&fixture.project, &["rev-parse", "HEAD"])?;
    let target = git(&fixture.project, &["rev-parse", "HEAD~1800"])?;
    run_native(
        fixture.project.clone(),
        options(&fixture.project, &fixture.profile)?,
        |_| {},
        async move |window, app| {
            fixture.open(app, window).await?;
            for all in [false, true] {
                if all {
                    scope(app, window, "all").await?;
                    until(app, window, "scope selection closed", |workspace| {
                        Ok(workspace.plugins.surface.native().is_some_and(|panel| {
                            panel.frame().menu.is_none() && panel.focus() == "history"
                        }))
                    })
                    .await?;
                }
                step(app, window, |workspace, native, cx| {
                    native_key(workspace, "J", native, cx)
                })?;
                until(app, window, "deep locator input", |workspace| {
                    Ok(workspace
                        .plugins
                        .surface
                        .native()
                        .is_some_and(|panel| panel.focus() == "prompt"))
                })
                .await?;
                step(app, window, |workspace, native, cx| {
                    native_key(workspace, "i", native, cx)?;
                    workspace.replace_text_in_range(None, &target, native, cx);
                    native_key(workspace, "escape", native, cx)
                })?;
                until(app,window,"deep locator text accepted",|workspace|Ok(workspace.plugins.surface.native().is_some_and(|panel|panel.frame().panes.iter().any(|pane|pane.id=="prompt"&&matches!(&pane.content,Content::Text{document} if document.text==target))))).await?;
                let started = std::time::Instant::now();
                step(app, window, |workspace, native, cx| {
                    native_key(workspace, "enter", native, cx)
                })?;
                until(app,window,"deep commit selected",|workspace|Ok(workspace.plugins.surface.native().is_some_and(|panel|panel.frame().panes.iter().any(|pane|pane.id=="history"&&matches!(&pane.content,Content::List{selected,rows,..} if selected.as_ref()==Some(&target)&&rows.len()<=100))))).await?;
                eprintln!(
                    "HISTORY_DEEP_JUMP all={all} ms={:.3}",
                    started.elapsed().as_secs_f64() * 1000.
                );
                step(app, window, |workspace, native, cx| {
                    native_key(workspace, "L", native, cx)
                })?;
                until(
                    app,
                    window,
                    "located window pages with absolute offset",
                    |workspace| {
                        Ok(rows(workspace).is_some_and(|rows| {
                            rows.len() == 200
                                && rows
                                    .iter()
                                    .map(|row| &row.id)
                                    .collect::<std::collections::BTreeSet<_>>()
                                    .len()
                                    == 200
                        }))
                    },
                )
                .await?;
                step(app, window, |workspace, native, cx| {
                    native_key(workspace, "escape", native, cx)
                })?;
                until(
                    app,
                    window,
                    "deep locate returns to original head page",
                    |workspace| {
                        Ok(rows(workspace).is_some_and(|rows| {
                            rows.first().is_some_and(|row| row.id == fixture.ordinary)
                                && rows.len() <= 200
                        }))
                    },
                )
                .await?;
            }
            ensure!(git(&fixture.project, &["rev-parse", "HEAD"])? == fixture.ordinary);
            ensure!(git(&fixture.project, &["status", "--porcelain"])?.is_empty());
            Ok(())
        },
    )
}

/// GH05: authors are an OR group, dates use commit time in UTC, and conditions intersect.
#[test]
#[ignore = "requires Windows GPUI, matching runtime and NANOBUG_GIT_PLUGIN_ZIP"]
fn native_git_history_changes_graph_order() -> Result<()> {
    let mut fixture = Fixture::new()?;
    let project = fixture.project.clone();
    let tree = git(&project, &["rev-parse", "HEAD^{tree}"])?;
    let make = |parents: &[&str], subject: &str, date: &str| -> Result<String> {
        let mut command = Command::new("git");
        command
            .current_dir(&project)
            .args(["commit-tree", &tree, "-m", subject])
            .env("GIT_COMMITTER_DATE", date);
        for parent in parents {
            command.args(["-p", parent]);
        }
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            command.creation_flags(0x08000000);
        }
        let output = command.output()?;
        ensure!(output.status.success());
        Ok(String::from_utf8(output.stdout)?.trim().into())
    };
    let side = make(
        &[&fixture.root],
        "side newer parent",
        "2020-01-05T00:00:00Z",
    )?;
    let side_tip = make(&[&side], "side older child", "2020-01-02T00:00:00Z")?;
    let main = make(&[&fixture.root], "main between", "2020-01-04T00:00:00Z")?;
    fixture.ordinary = make(
        &[&main, &side_tip],
        "merge with older time",
        "2020-01-03T00:00:00Z",
    )?;
    git(
        &project,
        &["update-ref", "refs/heads/main", &fixture.ordinary],
    )?;
    let topo: Vec<_> = git(&project, &["log", "--topo-order", "--format=%H", "main"])?
        .lines()
        .map(str::to_owned)
        .collect();
    let dates: Vec<_> = git(&project, &["log", "--date-order", "--format=%H", "main"])?
        .lines()
        .map(str::to_owned)
        .collect();
    ensure!(topo != dates, "fixture must distinguish traversal orders");
    run_native(
        project.clone(),
        options(&project, &fixture.profile)?,
        |_| {},
        async move |window, app| {
            fixture.open(app, window).await?;
            graph_option(app, window, "date").await?;
            until(app, window, "commit-date order", |workspace| {
                Ok(rows(workspace).is_some_and(|rows| {
                    rows.iter().map(|row| row.id.clone()).collect::<Vec<_>>() == dates
                }))
            })
            .await?;
            graph_option(app, window, "topology").await?;
            until(app, window, "restored topology order", |workspace| {
                Ok(rows(workspace).is_some_and(|rows| {
                    rows.iter().map(|row| row.id.clone()).collect::<Vec<_>>() == topo
                }))
            })
            .await?;
            ensure!(git(&fixture.project, &["rev-parse", "HEAD"])? == fixture.ordinary);
            Ok(())
        },
    )
}

/// A renamed file keeps its real old path when opened from a working file context.
#[test]
#[ignore = "requires Windows GPUI, matching runtime and NANOBUG_GIT_PLUGIN_ZIP"]
fn native_git_history_compares_unsaved_file_without_saving() -> Result<()> {
    let fixture = Fixture::new()?;
    run_native(
        fixture.project.clone(),
        options(&fixture.project, &fixture.profile)?,
        |_| {},
        async move |window, app| {
            fixture.open(app, window).await?;
            step(app, window, |workspace, native, cx| {
                native_key(workspace, "q", native, cx)
            })?;
            until(app, window, "file comparison preparation", |workspace| {
                Ok(workspace.plugins.surface.native().is_none())
            })
            .await?;
            step(app, window, |workspace, native, cx| {
                workspace.open(fixture.project.join("first.txt"), native, cx);
                native_key(workspace, "i", native, cx)?;
                workspace.replace_text_in_range(None, "unsaved prefix\n", native, cx);
                native_key(workspace, "escape", native, cx)?;
                for key in ["space", "g", "h"] {
                    native_key(workspace, key, native, cx)?;
                }
                Ok(())
            })?;
            until(
                app,
                window,
                "single file history for local comparison",
                |workspace| {
                    Ok(rows(workspace)
                        .is_some_and(|rows| rows.len() == 1 && rows[0].id == fixture.root))
                },
            )
            .await?;
            commit_menu(app, window, "work-diff").await?;
            until(app,window,"unchanged disk file admitted for shared comparison",|workspace|Ok(workspace.plugins.surface.native().is_some_and(|panel|
            panel.frame().panes.iter().any(|pane|pane.id=="new"&&matches!(&pane.content,Content::Text{document} if document.binding.is_some()&&!document.read_only))&&
            panel.frame().panes.iter().any(|pane|pane.id=="old"&&matches!(&pane.content,Content::Text{document} if document.read_only&&panel.pane_text(&pane.id).unwrap_or("")=="first version\n"))))).await?;
            step(app, window, |workspace, native, cx| {
                native_key(workspace, "enter", native, cx)
            })?;
            // A shared buffer can update before the guest acknowledges its focus change.
            // Each return must start at the destination of the preceding action.
            let settled = |workspace: &Workspace, focus: &str| {
                workspace
                    .plugins
                    .view
                    .runtime_status
                    .get(&fixture.namespace)
                    .is_some_and(|status| status.pending == 0)
                    && workspace.plugins.surface.native().is_some_and(|panel| {
                        panel.focus() == focus && panel.frame().focus.as_deref() == Some(focus)
                    })
            };
            let draft = step(app, window, |workspace, _, _| {
                Ok(workspace.projects.active().editor.vim().doc.text.clone())
            })?;
            ensure!(draft.contains("unsaved prefix"));
            let draft_visible = |workspace: &Workspace| {
                settled(workspace, "new")
                    && workspace.projects.active().editor.vim().doc.text == draft
                    && workspace
                        .plugins
                        .surface
                        .native()
                        .and_then(|panel| panel.editor())
                        .is_some_and(|editor| {
                            editor.vim().doc.text == draft
                                && editor.vim().mode == nanobug::vim::Mode::Normal
                                && !editor.vim().awaiting_key()
                        })
            };
            until(app, window, "unsaved shared text", |workspace| {
                Ok(draft_visible(workspace))
            })
            .await?;
            step(app, window, |workspace, native, cx| {
                native_key(workspace, "i", native, cx)?;
                workspace.replace_text_in_range(None, "comparison edit", native, cx);
                native_key(workspace, "escape", native, cx)
            })?;
            until(app, window, "shared edit propagated", |workspace| {
                Ok(workspace
                    .projects
                    .active()
                    .editor
                    .vim()
                    .doc
                    .text
                    .contains("comparison edit"))
            })
            .await?;
            step(app, window, |workspace, native, cx| {
                native_key(workspace, "u", native, cx)
            })?;
            until(
                app,
                window,
                "shared undo preserves original dirty draft",
                |workspace| Ok(draft_visible(workspace)),
            )
            .await?;
            for focus in ["local-files", "history"] {
                step(app, window, |workspace, native, cx| {
                    native_key(workspace, "escape", native, cx)
                })?;
                until(app, window, focus, |workspace| {
                    Ok(settled(workspace, focus))
                })
                .await?;
            }
            ensure!(fs::read_to_string(fixture.project.join("first.txt"))? == "first version\n");
            ensure!(git(&fixture.project, &["rev-parse", "HEAD"])? == fixture.ordinary);
            Ok(())
        },
    )
}

/// Revision browsing is independent of today's file bytes and retains the accepted query.
#[test]
#[ignore = "requires Windows GPUI, matching runtime and NANOBUG_GIT_PLUGIN_ZIP"]
fn native_git_history_revision_tree_returns_to_query() -> Result<()> {
    let fixture = Fixture::new()?;
    fs::write(
        fixture.project.join("first.txt"),
        "working bytes must not appear\n",
    )?;
    run_native(
        fixture.project.clone(),
        options(&fixture.project, &fixture.profile)?,
        |_| {},
        async move |window, app| {
            fixture.open(app, window).await?;
            message_filter(app, window, "Merge word").await?;
            until(app, window, "selected revision query", |workspace| {
                Ok(rows(workspace)
                    .is_some_and(|rows| rows.len() == 1 && rows[0].id == fixture.ordinary))
            })
            .await?;
            commit_menu(app, window, "repository").await?;
            until(app,window,"complete revision root",|workspace|Ok(workspace.plugins.surface.native().is_some_and(|panel|panel.frame().panes.iter().any(|pane|
            pane.id=="revision-tree"&&matches!(&pane.content,Content::List{rows,..} if rows.iter().any(|row|row.id=="first.txt")&&rows.iter().any(|row|row.id=="side.txt")))))).await?;
            step(app, window, |workspace, native, cx| {
                native_key(workspace, "home", native, cx)?;
                native_key(workspace, "enter", native, cx)
            })?;
            until(app,window,"immutable revision file",|workspace|Ok(workspace.plugins.surface.native().is_some_and(|panel|panel.focus()=="revision-preview"&&panel.frame().panes.iter().any(|pane|
            pane.id=="revision-preview"&&matches!(&pane.content,Content::Text{document} if document.read_only&&document.text=="first version\n"))))).await?;
            for focus in ["revision-tree", "history"] {
                step(app, window, |workspace, native, cx| {
                    native_key(workspace, "escape", native, cx)
                })?;
                until(app, window, "revision return", |workspace| {
                    Ok(workspace
                        .plugins
                        .surface
                        .native()
                        .is_some_and(|panel| panel.focus() == focus))
                })
                .await?;
            }
            step(app, window, |workspace, _, _| {
                ensure!(
                    rows(workspace)
                        .is_some_and(|rows| rows.len() == 1 && rows[0].id == fixture.ordinary)
                );
                Ok(())
            })?;
            ensure!(
                fs::read_to_string(fixture.project.join("first.txt"))?
                    == "working bytes must not appear\n"
            );
            Ok(())
        },
    )
}

/// Pinning an immutable baseline permits comparison between unrelated branch endpoints.
#[test]
#[ignore = "requires Windows GPUI, matching runtime and NANOBUG_GIT_PLUGIN_ZIP"]
fn native_git_history_compares_fixed_nonancestor_endpoints() -> Result<()> {
    let fixture = Fixture::new()?;
    let base = git(&fixture.project, &["rev-parse", "codex/side"])?;
    let target = git(
        &fixture.project,
        &["rev-parse", &format!("{}^1", fixture.merge)],
    )?;
    run_native(
        fixture.project.clone(),
        options(&fixture.project, &fixture.profile)?,
        |_| {},
        async move |window, app| {
            fixture.open(app, window).await?;
            select_history(app, window, &base).await?;
            commit_menu(app, window, "compare-base").await?;
            until(app, window, "base accepted", |workspace| {
                Ok(workspace
                    .plugins
                    .surface
                    .native()
                    .is_some_and(|panel| panel.frame().context_menu.is_none()))
            })
            .await?;
            select_history(app, window, &target).await?;
            commit_menu(app, window, "compare-trees").await?;
            until(app,window,"nonancestor tree comparison",|workspace|Ok(workspace.plugins.surface.native().is_some_and(|panel|
            panel.frame().panes.iter().any(|pane|pane.id=="new"&&pane.title.contains(&target[..8])&&matches!(&pane.content,Content::Text{document} if document.read_only&&panel.pane_text(&pane.id).unwrap_or("")=="main\n"))&&
            panel.frame().panes.iter().any(|pane|pane.id=="old"&&pane.title.contains(&base[..8])&&matches!(&pane.content,Content::Text{document} if document.read_only&&panel.pane_text(&pane.id).unwrap_or("").is_empty()))))).await?;
            step(app, window, |workspace, native, cx| {
                native_key(workspace, "S", native, cx)
            })?;
            until(app,window,"swapped fixed endpoints",|workspace|Ok(workspace.plugins.surface.native().is_some_and(|panel|
            panel.frame().panes.iter().any(|pane|pane.id=="new"&&pane.title.contains(&base[..8])&&matches!(&pane.content,Content::Text{document} if document.read_only&&panel.pane_text(&pane.id).unwrap_or("").is_empty()))&&
            panel.frame().panes.iter().any(|pane|pane.id=="old"&&pane.title.contains(&target[..8])&&matches!(&pane.content,Content::Text{document} if document.read_only&&panel.pane_text(&pane.id).unwrap_or("")=="main\n"))))).await?;
            step(app, window, |workspace, native, cx| {
                native_key(workspace, "escape", native, cx)
            })?;
            until(
                app,
                window,
                "comparison returns original query",
                |workspace| {
                    Ok(rows(workspace).is_some_and(|rows| rows.len() == 5)
                        && workspace
                            .plugins
                            .surface
                            .native()
                            .is_some_and(|panel| panel.focus() == "history"))
                },
            )
            .await?;
            ensure!(git(&fixture.project, &["rev-parse", "HEAD"])? == fixture.ordinary);
            Ok(())
        },
    )
}

/// Select a recorded commit through list navigation, preserving the actual event/acknowledgement path.
async fn select_history(
    app: &gpui::AsyncApp,
    window: gpui::WindowHandle<Workspace>,
    oid: &str,
) -> Result<()> {
    step(app, window, |workspace, native, cx| {
        let index = rows(workspace)
            .context("history")?
            .iter()
            .position(|row| row.id == oid)
            .context("commit")?;
        native_key(workspace, "home", native, cx)?;
        for _ in 0..index {
            native_key(workspace, "j", native, cx)?;
        }
        Ok(())
    })?;
    until(app,window,"commit cursor",|workspace|Ok(workspace.plugins.surface.native().is_some_and(|panel|panel.frame().panes.iter().any(|pane|
        pane.id=="history"&&matches!(&pane.content,Content::List{selected,..} if selected.as_deref()==Some(oid)))))).await
}

/// Each merge group reads a different real parent lazily and keeps both immutable file sets.
#[test]
#[ignore = "requires Windows GPUI, matching runtime and NANOBUG_GIT_PLUGIN_ZIP"]
fn native_git_history_reviews_actual_three_parent_result() -> Result<()> {
    let mut fixture = Fixture::new()?;
    fs::write(fixture.project.join("first.txt"), "left parent\nshared\n")?;
    git(&fixture.project, &["commit", "-am", "left source"])?;
    let left = git(&fixture.project, &["rev-parse", "HEAD"])?;
    git(
        &fixture.project,
        &["checkout", "-b", "codex/other", &fixture.root],
    )?;
    fs::write(fixture.project.join("first.txt"), "right parent\nshared\n")?;
    git(&fixture.project, &["commit", "-am", "right source"])?;
    let right = git(&fixture.project, &["rev-parse", "HEAD"])?;
    git(&fixture.project, &["checkout", "main"])?;
    fs::write(
        fixture.project.join("first.txt"),
        "actual resolved result\nshared\n",
    )?;
    git(&fixture.project, &["add", "first.txt"])?;
    let tree = git(&fixture.project, &["write-tree"])?;
    fixture.ordinary = git(
        &fixture.project,
        &[
            "commit-tree",
            &tree,
            "-p",
            &left,
            "-p",
            &right,
            "-p",
            &fixture.merge,
            "-m",
            "actual three-parent result",
        ],
    )?;
    git(
        &fixture.project,
        &["update-ref", "refs/heads/main", &fixture.ordinary],
    )?;
    run_native(
        fixture.project.clone(),
        options(&fixture.project, &fixture.profile)?,
        |_| {},
        async move |window, app| {
            fixture.open(app, window).await?;
            step(app, window, |workspace, native, cx| {
                native_key(workspace, "enter", native, cx)
            })?;
            until(app,window,"review source loaded",|workspace|Ok(workspace.plugins.surface.native().is_some_and(|panel|panel.frame().panes.iter().any(|pane|
            pane.id=="new"&&matches!(&pane.content,Content::Text{document} if panel.pane_text(&pane.id).unwrap_or("")=="actual resolved result\nshared\n"))))).await?;
            step(app, window, |workspace, native, cx| {
                native_key(workspace, "m", native, cx)
            })?;
            flat_action(app, window, "history-merge-open").await?;
            until(app,window,"actual three readonly versions",|workspace|Ok(workspace.plugins.surface.native().is_some_and(|panel|
            [("review-left","left parent\nshared\n"),("review-result","actual resolved result\nshared\n"),("review-right","right parent\nshared\n")].iter().all(|(id,text)|
                panel.frame().panes.iter().any(|pane|pane.id==*id&&matches!(&pane.content,Content::Text{document} if document.text==*text&&document.read_only&&document.on_change.is_none())))
            &&!panel.frame().panes.iter().any(|pane|pane.id.starts_with("merge-actions"))))).await?;
            step(app, window, |workspace, native, cx| {
                for key in ["i", "x", "escape"] {
                    native_key(workspace, key, native, cx)?;
                }
                Ok(())
            })?;
            until(app, window, "review files return", |workspace| {
                Ok(workspace
                    .plugins
                    .surface
                    .native()
                    .is_some_and(|panel| panel.focus() == "files"))
            })
            .await?;
            step(app, window, |workspace, native, cx| {
                native_key(workspace, "m", native, cx)
            })?;
            flat_action(app, window, "history-merge-parents").await?;
            flat_action(app, window, "history-merge-left").await?;
            until(app, window, "right parent choices", |workspace| {
                Ok(workspace.plugins.surface.native().is_some_and(|panel| {
                    panel.frame().menu.as_ref().is_some_and(|menu| {
                        menu.items
                            .iter()
                            .any(|item| item.action == "history-merge-pair")
                    })
                }))
            })
            .await?;
            step(app, window, |workspace, native, cx| {
                native_key(workspace, "j", native, cx)?;
                native_key(workspace, "enter", native, cx)
            })?;
            until(app,window,"third parent keeps same result",|workspace|Ok(workspace.plugins.surface.native().is_some_and(|panel|
            panel.frame().panes.iter().any(|pane|pane.id=="review-right"&&pane.title.contains(&fixture.merge[..8])&&matches!(&pane.content,Content::Text{document} if document.text=="first version\n"))
            &&panel.frame().panes.iter().any(|pane|pane.id=="review-result"&&matches!(&pane.content,Content::Text{document} if document.text=="actual resolved result\nshared\n"))))).await?;
            step(app, window, |workspace, native, cx| {
                native_key(workspace, "m", native, cx)
            })?;
            flat_action(app, window, "history-merge-close").await?;
            until(app, window, "two-column result restored", |workspace| {
                Ok(workspace.plugins.surface.native().is_some_and(|panel| {
                    panel.frame().panes.iter().any(|pane| pane.id == "new")
                        && !panel
                            .frame()
                            .panes
                            .iter()
                            .any(|pane| pane.id == "review-result")
                }))
            })
            .await?;
            ensure!(git(&fixture.project, &["status", "--porcelain"])?.is_empty());
            ensure!(git(&fixture.project, &["rev-parse", "HEAD"])? == fixture.ordinary);
            Ok(())
        },
    )
}

/// Activate a real enabled flat-menu row by navigation, preserving menu ownership checks.
async fn flat_action(
    app: &gpui::AsyncApp,
    window: gpui::WindowHandle<Workspace>,
    action: &str,
) -> Result<()> {
    until(app, window, action, |workspace| {
        Ok(workspace.plugins.surface.native().is_some_and(|panel| {
            panel.frame().menu.as_ref().is_some_and(|menu| {
                menu.items
                    .iter()
                    .any(|item| item.action == action && !item.disabled)
            })
        }))
    })
    .await?;
    step(app, window, |workspace, native, cx| {
        let index = workspace
            .plugins
            .surface
            .native()
            .unwrap()
            .frame()
            .menu
            .as_ref()
            .unwrap()
            .items
            .iter()
            .filter(|item| !item.disabled)
            .position(|item| item.action == action)
            .context("flat menu action")?;
        native_key(workspace, "home", native, cx)?;
        for _ in 0..index {
            native_key(workspace, "j", native, cx)?;
        }
        native_key(workspace, "enter", native, cx)
    })
}

/// Each merge group reads a different real parent lazily and keeps both immutable file sets.
#[test]
#[ignore = "requires Windows GPUI, matching runtime and NANOBUG_GIT_PLUGIN_ZIP"]
fn native_git_history_groups_actual_merge_parents() -> Result<()> {
    let fixture = Fixture::new()?;
    let parents = git(
        &fixture.project,
        &["show", "-s", "--format=%P", &fixture.merge],
    )?;
    let parents: Vec<_> = parents.split_whitespace().map(str::to_owned).collect();
    run_native(
        fixture.project.clone(),
        options(&fixture.project, &fixture.profile)?,
        |_| {},
        async move |window, app| {
            fixture.open(app, window).await?;
            select_history(app, window, &fixture.merge).await?;
            step(app, window, |workspace, native, cx| {
                native_key(workspace, "enter", native, cx)
            })?;
            until(app,window,"two actual parent groups",|workspace|Ok(workspace.plugins.surface.native().is_some_and(|panel|
            panel.frame().panes.iter().any(|pane|pane.id=="files"&&matches!(&pane.content,Content::List{rows,..} if
                parents.iter().enumerate().all(|(index,oid)|rows.iter().any(|row|row.text==format!("父提交 {} · {}",index+1,&oid[..8])))
                &&rows.iter().any(|row|row.file.as_ref().is_some_and(|file|file.path=="side.txt"))
                &&!rows.iter().any(|row|row.file.as_ref().is_some_and(|file|file.path=="main.txt"))))))).await?;
            step(app, window, |workspace, native, cx| {
                native_key(workspace, "end", native, cx)?;
                native_key(workspace, "enter", native, cx)
            })?;
            until(app,window,"second parent files and diff",|workspace|Ok(workspace.plugins.surface.native().is_some_and(|panel|
            panel.frame().panes.iter().any(|pane|pane.id=="files"&&matches!(&pane.content,Content::List{rows,..} if
                ["main.txt","side.txt"].iter().all(|path|rows.iter().any(|row|row.file.as_ref().is_some_and(|file|file.path==*path)))))
            &&panel.frame().panes.iter().any(|pane|pane.id=="new"&&matches!(&pane.content,Content::Text{document} if panel.pane_text(&pane.id).unwrap_or("")=="main\n"))
            &&panel.frame().panes.iter().any(|pane|pane.id=="old"&&pane.title.contains(&parents[1][..8])&&matches!(&pane.content,Content::Text{document} if panel.pane_text(&pane.id).unwrap_or("").is_empty()))))).await?;
            step(app, window, |workspace, native, cx| {
                native_key(workspace, "home", native, cx)?;
                native_key(workspace, "j", native, cx)
            })?;
            until(app,window,"first parent cached selection",|workspace|Ok(workspace.plugins.surface.native().is_some_and(|panel|
            panel.frame().panes.iter().any(|pane|pane.id=="new"&&matches!(&pane.content,Content::Text{document} if panel.pane_text(&pane.id).unwrap_or("")=="side\n"))
            &&panel.frame().panes.iter().any(|pane|pane.id=="old"&&pane.title.contains(&parents[0][..8]))))).await?;
            step(app, window, |workspace, native, cx| {
                native_key(workspace, "enter", native, cx)
            })?;
            until(app, window, "group diff focused", |workspace| {
                Ok(workspace
                    .plugins
                    .surface
                    .native()
                    .is_some_and(|panel| panel.focus() == "new"))
            })
            .await?;
            step(app, window, |workspace, native, cx| {
                native_key(workspace, "escape", native, cx)
            })?;
            until(app, window, "group files focused", |workspace| {
                Ok(workspace
                    .plugins
                    .surface
                    .native()
                    .is_some_and(|panel| panel.focus() == "files"))
            })
            .await?;
            step(app, window, |workspace, native, cx| {
                native_key(workspace, "escape", native, cx)
            })?;
            until(app, window, "merge history restored", |workspace| {
                Ok(workspace
                    .plugins
                    .surface
                    .native()
                    .is_some_and(|panel| panel.focus() == "history"))
            })
            .await?;
            ensure!(git(&fixture.project, &["rev-parse", "HEAD"])? == fixture.ordinary);
            ensure!(git(&fixture.project, &["status", "--porcelain"])?.is_empty());
            Ok(())
        },
    )
}

/// Navigating a true parent outside the active filter requires an explicit scope change.
#[test]
#[ignore = "requires Windows GPUI, matching runtime and NANOBUG_GIT_PLUGIN_ZIP"]
fn native_git_history_parent_navigation_restores_filter() -> Result<()> {
    let fixture = Fixture::new()?;
    let parent = git(
        &fixture.project,
        &["rev-parse", &format!("{}^1", fixture.merge)],
    )?;
    run_native(
        fixture.project.clone(),
        options(&fixture.project, &fixture.profile)?,
        |_| {},
        async move |window, app| {
            fixture.open(app, window).await?;
            message_filter(app, window, "joined work").await?;
            until(app, window, "merge-only filter", |workspace| {
                Ok(rows(workspace)
                    .is_some_and(|rows| rows.len() == 1 && rows[0].id == fixture.merge))
            })
            .await?;
            for cancel in [true, false] {
                commit_menu(app, window, "parent").await?;
                until(app, window, "true parent choice", |workspace| {
                    Ok(workspace.plugins.surface.native().is_some_and(|panel| {
                        panel.frame().menu.as_ref().is_some_and(|menu| {
                            menu.items
                                .iter()
                                .filter(|item| item.action == "branch-navigate")
                                .count()
                                == 2
                                && menu.items[0].argument["oid"] == parent
                        })
                    }))
                })
                .await?;
                step(app, window, |workspace, native, cx| {
                    native_key(workspace, "home", native, cx)?;
                    native_key(workspace, "enter", native, cx)
                })?;
                until(app, window, "parent outside filter", |workspace| {
                    Ok(workspace.plugins.surface.native().is_some_and(|panel| {
                        panel.frame().menu.as_ref().is_some_and(|menu| {
                            menu.items
                                .iter()
                                .any(|item| item.action == "history-jump-apply")
                        })
                    }))
                })
                .await?;
                step(app, window, |workspace, native, cx| {
                    native_key(
                        workspace,
                        if cancel { "escape" } else { "enter" },
                        native,
                        cx,
                    )
                })?;
                if cancel {
                    until(app, window, "cancel retains query", |workspace| {
                        Ok(rows(workspace)
                            .is_some_and(|rows| rows.len() == 1 && rows[0].id == fixture.merge)
                            && workspace
                                .plugins
                                .surface
                                .native()
                                .is_some_and(|panel| panel.frame().menu.is_none()))
                    })
                    .await?;
                }
            }
            until(app, window, "actual first parent", |workspace| {
                Ok(rows(workspace).is_some_and(|rows| rows[0].id == parent))
            })
            .await?;
            step(app, window, |workspace, native, cx| {
                native_key(workspace, "escape", native, cx)
            })?;
            until(app, window, "restored filtered merge", |workspace| {
                Ok(rows(workspace)
                    .is_some_and(|rows| rows.len() == 1 && rows[0].id == fixture.merge))
            })
            .await?;
            ensure!(git(&fixture.project, &["rev-parse", "HEAD"])? == fixture.ordinary);
            Ok(())
        },
    )
}

/// Apply a message condition by typing into the real host input and activating its command.
async fn message_filter(
    app: &gpui::AsyncApp,
    window: gpui::WindowHandle<Workspace>,
    text: &str,
) -> Result<()> {
    step(app, window, |workspace, native, cx| {
        native_key(workspace, "F", native, cx)
    })?;
    until(app, window, "message form", |workspace| {
        Ok(workspace
            .plugins
            .surface
            .native()
            .is_some_and(|panel| panel.focus() == "query-message"))
    })
    .await?;
    step(app, window, |workspace, native, cx| {
        native_key(workspace, "i", native, cx)?;
        workspace.replace_text_in_range(None, text, native, cx);
        native_key(workspace, "escape", native, cx)
    })?;
    until(app, window, "message draft", |workspace| {
        Ok(workspace.plugins.surface.native().is_some_and(|panel| {
            panel.frame().panes.iter().any(|pane| {
                pane.id == "query-message"
                    && matches!(&pane.content,Content::Text{document} if document.text==text)
            })
        }))
    })
    .await?;
    step(app, window, |workspace, native, cx| {
        native_key(workspace, "enter", native, cx)
    })
}

/// Choose an enabled command through the editor's shared cascading menu, never calling guest internals.
async fn commit_menu(
    app: &gpui::AsyncApp,
    window: gpui::WindowHandle<Workspace>,
    command: &str,
) -> Result<()> {
    step(app, window, |workspace, native, cx| {
        native_key(workspace, "m", native, cx)
    })?;
    let id = format!("root:{command}");
    until(app, window, "commit command ready", |workspace| {
        Ok(workspace.plugins.surface.native().is_some_and(|panel| {
            panel.frame().context_menu.as_ref().is_some_and(|menu| {
                menu.tree.levels["root"]
                    .items
                    .iter()
                    .any(|item| item.id == id && item.enabled)
            })
        }))
    })
    .await?;
    step(app, window, |workspace, native, cx| {
        let menu = workspace
            .plugins
            .surface
            .native()
            .unwrap()
            .frame()
            .context_menu
            .as_ref()
            .unwrap();
        let index = menu.tree.levels["root"]
            .items
            .iter()
            .filter(|item| {
                item.enabled && !matches!(item.kind, nanobug_plugin_sdk::panel::MenuKind::Separator)
            })
            .position(|item| item.id == id)
            .context("command")?;
        native_key(workspace, "home", native, cx)?;
        for _ in 0..index {
            native_key(workspace, "j", native, cx)?;
        }
        native_key(workspace, "enter", native, cx)
    })
}

/// A renamed file keeps its real old path when opened from a working file context.
#[test]
#[ignore = "requires Windows GPUI, matching runtime and NANOBUG_GIT_PLUGIN_ZIP"]
fn native_git_history_follows_renames_and_reads_both_paths() -> Result<()> {
    let mut fixture = Fixture::new()?;
    let original = (0..30)
        .map(|line| format!("original line {line}\n"))
        .collect::<String>();
    fs::write(fixture.project.join("old name.txt"), &original)?;
    git(&fixture.project, &["add", "."])?;
    git(&fixture.project, &["commit", "-m", "file birth"])?;
    let birth = git(&fixture.project, &["rev-parse", "HEAD"])?;
    git(&fixture.project, &["mv", "old name.txt", "middle 中文.txt"])?;
    git(&fixture.project, &["commit", "-m", "first rename"])?;
    let first = git(&fixture.project, &["rev-parse", "HEAD"])?;
    git(
        &fixture.project,
        &["mv", "middle 中文.txt", "latest [one].txt"],
    )?;
    let changed = original.replace("original line 4", "changed line 4");
    fs::write(fixture.project.join("latest [one].txt"), &changed)?;
    git(&fixture.project, &["add", "."])?;
    git(
        &fixture.project,
        &["commit", "-m", "second rename with edit"],
    )?;
    fixture.ordinary = git(&fixture.project, &["rev-parse", "HEAD"])?;
    run_native(
        fixture.project.clone(),
        options(&fixture.project, &fixture.profile)?,
        |_| {},
        async move |window, app| {
            fixture.open(app, window).await?;
            step(app, window, |workspace, native, cx| {
                native_key(workspace, "q", native, cx)
            })?;
            until(app, window, "rename fixture closed", |workspace| {
                Ok(workspace.plugins.surface.native().is_none())
            })
            .await?;
            step(app, window, |workspace, native, cx| {
                workspace.open(fixture.project.join("latest [one].txt"), native, cx);
                for key in ["space", "g", "h"] {
                    native_key(workspace, key, native, cx)?;
                }
                Ok(())
            })?;
            until(app, window, "complete rename chain", |workspace| {
                Ok(rows(workspace).is_some_and(|rows| {
                    rows.iter().map(|row| row.id.as_str()).collect::<Vec<_>>()
                        == [fixture.ordinary.as_str(), first.as_str(), birth.as_str()]
                }))
            })
            .await?;
            step(app, window, |workspace, native, cx| {
                native_key(workspace, "enter", native, cx)
            })?;
            until(app,window,"renamed version pair",|workspace|Ok(workspace.plugins.surface.native().is_some_and(|panel|
            panel.frame().panes.iter().any(|pane|pane.id=="old"&&matches!(&pane.content,Content::Text{document} if panel.pane_text(&pane.id).unwrap_or("")==original&&document.path.as_deref()==Some("middle 中文.txt")))&&
            panel.frame().panes.iter().any(|pane|pane.id=="new"&&matches!(&pane.content,Content::Text{document} if panel.pane_text(&pane.id).unwrap_or("")==changed)) ))).await?;
            inspect_native(app, "history-renamed-paths").await?;
            ensure!(git(&fixture.project, &["rev-parse", "HEAD"])? == fixture.ordinary);
            Ok(())
        },
    )
}

/// A real shallow clone publishes a boundary cap instead of pretending to be a root commit.
#[test]
#[ignore = "requires Windows GPUI, matching runtime and NANOBUG_GIT_PLUGIN_ZIP"]
fn native_git_history_marks_shallow_boundary() -> Result<()> {
    let mut fixture = Fixture::new()?;
    let clone = fixture._directory.path().join("shallow");
    git(
        fixture._directory.path(),
        &[
            "clone",
            "--no-local",
            "--depth=1",
            fixture.project.to_str().context("source")?,
            clone.to_str().context("clone")?,
        ],
    )?;
    fixture.project = clone;
    run_native(
        fixture.project.clone(),
        options(&fixture.project, &fixture.profile)?,
        |_| {},
        async move |window, app| {
            fixture.open(app, window).await?;
            // Applying a scope uses the authoritative query channel rather than the legacy browse cache.
            scope(app, window, "all").await?;
            until(app, window, "shallow cap", |workspace| {
                Ok(rows(workspace).is_some_and(|rows| {
                    rows.len() == 1
                        && rows[0].id == fixture.ordinary
                        && rows[0]
                            .graph
                            .as_ref()
                            .is_some_and(|graph| graph.shallow && !graph.omitted)
                }))
            })
            .await?;
            inspect_native(app, "history-shallow-cap").await?;
            ensure!(git(&fixture.project, &["rev-parse", "HEAD"])? == fixture.ordinary);
            Ok(())
        },
    )
}

/// Copies and same-name rebirths expose their own history and a passive identity-boundary notice.
#[test]
#[ignore = "requires Windows GPUI, matching runtime and NANOBUG_GIT_PLUGIN_ZIP"]
fn native_git_history_keeps_copy_and_recreated_file_boundaries() -> Result<()> {
    let mut fixture = Fixture::new()?;
    fs::copy(
        fixture.project.join("first.txt"),
        fixture.project.join("copy 中文.txt"),
    )?;
    git(&fixture.project, &["add", "."])?;
    git(
        &fixture.project,
        &["commit", "-m", "copy is a new identity"],
    )?;
    let copied = git(&fixture.project, &["rev-parse", "HEAD"])?;
    git(&fixture.project, &["rm", "first.txt"])?;
    git(
        &fixture.project,
        &["commit", "-m", "delete former identity"],
    )?;
    fs::write(fixture.project.join("first.txt"), "unrelated replacement\n")?;
    git(&fixture.project, &["add", "."])?;
    git(
        &fixture.project,
        &["commit", "-m", "recreated name is a new identity"],
    )?;
    fixture.ordinary = git(&fixture.project, &["rev-parse", "HEAD"])?;
    run_native(
        fixture.project.clone(),
        options(&fixture.project, &fixture.profile)?,
        |_| {},
        async move |window, app| {
            fixture.open(app, window).await?;
            for (path, oid, stage) in [
                ("copy 中文.txt", &copied, "history-copy-boundary"),
                ("first.txt", &fixture.ordinary, "history-recreated-boundary"),
            ] {
                step(app, window, |workspace, native, cx| {
                    native_key(workspace, "q", native, cx)
                })?;
                until(app, window, "return to file editor", |workspace| {
                    Ok(workspace.plugins.surface.native().is_none())
                })
                .await?;
                step(app, window, |workspace, native, cx| {
                    workspace.open(fixture.project.join(path), native, cx);
                    for key in ["space", "g", "h"] {
                        native_key(workspace, key, native, cx)?;
                    }
                    Ok(())
                })?;
                until(app, window, "independent file birth", |workspace| {
                    Ok(
                        rows(workspace).is_some_and(|rows| rows.len() == 1 && rows[0].id == *oid)
                            && workspace.plugins.surface.native().is_some_and(|panel| {
                                panel.frame().notice.as_ref().is_some_and(|notice| {
                                    notice.message.contains("复制")
                                        && notice.message.contains("同名重建")
                                })
                            }),
                    )
                })
                .await?;
                inspect_native(app, stage).await?;
            }
            ensure!(git(&fixture.project, &["rev-parse", "HEAD"])? == fixture.ordinary);
            ensure!(git(&fixture.project, &["status", "--porcelain"])?.is_empty());
            Ok(())
        },
    )
}

/// Choose graph options through their actual native popup action rows.
async fn graph_option(
    app: &gpui::AsyncApp,
    window: gpui::WindowHandle<Workspace>,
    choice: &str,
) -> Result<()> {
    step(app, window, |workspace, native, cx| {
        native_key(workspace, "O", native, cx)
    })?;
    until(app, window, "graph options", |workspace| {
        Ok(workspace.plugins.surface.native().is_some_and(|panel| {
            panel.frame().menu.as_ref().is_some_and(|menu| {
                menu.items
                    .iter()
                    .any(|item| item.action == "history-graph-option")
            })
        }))
    })
    .await?;
    step(app, window, |workspace, native, cx| {
        let index = workspace
            .plugins
            .surface
            .native()
            .unwrap()
            .frame()
            .menu
            .as_ref()
            .unwrap()
            .items
            .iter()
            .filter(|item| !item.disabled)
            .position(|item| item.argument["choice"] == choice)
            .context("graph choice")?;
        native_key(workspace, "home", native, cx)?;
        for _ in 0..index {
            native_key(workspace, "j", native, cx)?;
        }
        native_key(workspace, "enter", native, cx)
    })
}

#[test]
#[ignore = "requires Windows GPUI, matching runtime and NANOBUG_GIT_PLUGIN_ZIP"]
fn native_git_history_simplifies_without_rewriting_parents() -> Result<()> {
    let fixture = Fixture::new()?;
    let project = fixture.project.clone();
    let side = git(&project, &["rev-parse", "codex/side"])?;
    run_native(
        project.clone(),
        options(&project, &fixture.profile)?,
        |_| {},
        async move |window, app| {
            fixture.open(app, window).await?;
            graph_option(app, window, "first-parent").await?;
            until(app, window, "first parent chain", |workspace| {
                Ok(rows(workspace).is_some_and(|rows| {
                    rows.len() == 4
                        && rows.iter().any(|row| row.id == fixture.merge)
                        && !rows.iter().any(|row| row.id == side)
                }))
            })
            .await?;
            graph_option(app, window, "no-merges").await?;
            until(
                app,
                window,
                "hidden merges with side history",
                |workspace| {
                    Ok(rows(workspace).is_some_and(|rows| {
                        rows.len() == 4
                            && !rows.iter().any(|row| row.id == fixture.merge)
                            && rows.iter().any(|row| row.id == side)
                    }))
                },
            )
            .await?;
            graph_option(app, window, "full").await?;
            until(app, window, "complete graph restored", |workspace| {
                Ok(rows(workspace).is_some_and(|rows| rows.len() == 5))
            })
            .await?;
            ensure!(git(&fixture.project, &["rev-parse", "HEAD"])? == fixture.ordinary);
            Ok(())
        },
    )
}

/// GH05: authors are an OR group, dates use commit time in UTC, and conditions intersect.
#[test]
#[ignore = "requires Windows GPUI, matching runtime and NANOBUG_GIT_PLUGIN_ZIP"]
fn native_git_history_locates_revision_and_restores_query() -> Result<()> {
    use gpui::EntityInputHandler;
    let fixture = Fixture::new()?;
    let project = fixture.project.clone();
    git(&project, &["branch", "same-name", &fixture.root])?;
    git(&project, &["tag", "same-name", &fixture.merge])?;
    run_native(
        project.clone(),
        options(&project, &fixture.profile)?,
        |_| {},
        async move |window, app| {
            fixture.open(app, window).await?;
            step(app, window, |workspace, native, cx| {
                native_key(workspace, "J", native, cx)
            })?;
            until(app, window, "revision input", |workspace| {
                Ok(workspace
                    .plugins
                    .surface
                    .native()
                    .is_some_and(|panel| panel.focus() == "prompt"))
            })
            .await?;
            step(app, window, |workspace, native, cx| {
                native_key(workspace, "i", native, cx)?;
                workspace.replace_text_in_range(None, "same-name", native, cx);
                native_key(workspace, "escape", native, cx)
            })?;
            until(app,window,"revision input received",|workspace|Ok(workspace.plugins.surface.native().is_some_and(|panel|panel.frame().panes.iter().any(|pane|
            pane.id=="prompt"&&matches!(&pane.content,Content::Text{document} if document.text=="same-name"))))).await?;
            step(app, window, |workspace, native, cx| {
                native_key(workspace, "enter", native, cx)
            })?;
            until(app, window, "ambiguous ref choice", |workspace| {
                Ok(workspace.plugins.surface.native().is_some_and(|panel| {
                    panel.frame().menu.as_ref().is_some_and(|menu| {
                        menu.items
                            .iter()
                            .filter(|item| item.action == "history-jump-candidate")
                            .count()
                            == 2
                    })
                }))
            })
            .await?;
            step(app, window, |workspace, native, cx| {
                native_key(workspace, "home", native, cx)?;
                native_key(workspace, "enter", native, cx)
            })?;
            until(app,window,"root located",|workspace|Ok(workspace.plugins.surface.native().is_some_and(|panel|panel.focus()=="history"&&panel.frame().panes.iter().any(|pane|
            pane.id=="history"&&matches!(&pane.content,Content::List{selected,..} if selected.as_deref()==Some(&fixture.root)))))).await?;
            step(app, window, |workspace, native, cx| {
                native_key(workspace, "escape", native, cx)
            })?;
            until(app, window, "query restored after locate", |workspace| {
                Ok(rows(workspace).is_some_and(|rows| rows.len() == 5)
                    && workspace
                        .plugins
                        .surface
                        .native()
                        .is_some_and(|panel| panel.focus() == "history"))
            })
            .await?;
            ensure!(git(&fixture.project, &["rev-parse", "HEAD"])? == fixture.ordinary);
            Ok(())
        },
    )
}

/// GH05: authors are an OR group, dates use local commit time, and conditions intersect.
#[test]
#[ignore = "requires Windows GPUI, matching runtime and NANOBUG_GIT_PLUGIN_ZIP"]
fn native_git_history_combines_authors_and_commit_dates() -> Result<()> {
    let fixture = Fixture::new()?;
    let tree = git(&fixture.project, &["rev-parse", "HEAD^{tree}"])?;
    let mut expected = Vec::new();
    for (index, author, date) in [
        (0, "Alice", "2020-01-02T08:00:00+08:00"),
        (1, "Bob", "2020-01-02T00:00:01+00:00"),
        (2, "Carol", "2020-01-02T00:00:00+00:00"),
        (3, "Alice", "2020-01-01T23:59:59+00:00"),
    ] {
        let mut command = Command::new("git");
        command
            .current_dir(&fixture.project)
            .args(["commit-tree", &tree, "-m", "matrix body"])
            .env("GIT_AUTHOR_NAME", author)
            .env("GIT_AUTHOR_DATE", "2001-01-01T00:00:00+00:00")
            .env("GIT_COMMITTER_DATE", date);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            command.creation_flags(0x08000000);
        }
        let output = command.output()?;
        ensure!(output.status.success());
        let oid = String::from_utf8(output.stdout)?.trim().to_owned();
        git(&fixture.project, &["tag", &format!("matrix-{index}"), &oid])?;
        if index < 2 {
            expected.push(oid);
        }
    }
    // Use the local timestamps shown by Git for the two inclusive endpoints.
    let local_time = |id: &str| {
        git(
            &fixture.project,
            &[
                "show",
                "-s",
                "--date=format-local:%Y-%m-%d %H:%M:%S",
                "--format=%cd",
                id,
            ],
        )
    };
    let after = local_time(&expected[0])?;
    let before = local_time(&expected[1])?;
    run_native(
        fixture.project.clone(),
        options(&fixture.project, &fixture.profile)?,
        |_| {},
        async move |window, app| {
            fixture.open(app, window).await?;
            scope(app, window, "all").await?;
            until(app, window, "date base", |workspace| {
                Ok(rows(workspace).is_some_and(|rows| rows.len() == 9))
            })
            .await?;
            step(app, window, |workspace, native, cx| {
                native_key(workspace, "F", native, cx)
            })?;
            until(app, window, "combined filter fields", |workspace| {
                Ok(workspace.plugins.surface.native().is_some_and(|panel| {
                    panel
                        .frame()
                        .panes
                        .iter()
                        .any(|pane| pane.id == "query-authors")
                }))
            })
            .await?;
            for (pane, text) in [
                ("query-message", "matrix"),
                ("query-authors", "Alice\nBob"),
                ("query-after", after.as_str()),
                ("query-before", before.as_str()),
            ] {
                until(app, window, "filter field focus", |workspace| {
                    Ok(workspace
                        .plugins
                        .surface
                        .native()
                        .is_some_and(|panel| panel.focus() == pane))
                })
                .await?;
                step(app, window, |workspace, native, cx| {
                    native_key(workspace, "i", native, cx)?;
                    workspace.replace_text_in_range(None, text, native, cx);
                    native_key(workspace, "escape", native, cx)
                })?;
                until(app,window,"filter draft text",|workspace|Ok(workspace.plugins.surface.native().is_some_and(|panel|
                panel.frame().panes.iter().any(|item|matches!(&item.content,Content::Text{document} if item.id==pane&&document.text==text))))).await?;
                if pane != "query-before" {
                    step(app, window, |workspace, native, cx| {
                        native_key(workspace, "ctrl-j", native, cx)
                    })?;
                }
            }
            step(app, window, |workspace, native, cx| {
                native_key(workspace, "enter", native, cx)
            })?;
            until(app, window, "author/date intersection", |workspace| {
                Ok(rows(workspace).is_some_and(|rows| {
                    rows.len() == 2
                        && expected
                            .iter()
                            .all(|id| rows.iter().any(|row| &row.id == id))
                }))
            })
            .await?;
            step(app, window, |workspace, _, _| {
                let published = rows(workspace).unwrap();
                for (id, timestamp) in expected.iter().zip([&after, &before]) {
                    ensure!(
                        published
                            .iter()
                            .any(|row| &row.id == id && &row.columns[4].text == timestamp),
                        "display and filter must use the same local commit time for {id}"
                    );
                }
                Ok(())
            })?;
            Ok(())
        },
    )
}
