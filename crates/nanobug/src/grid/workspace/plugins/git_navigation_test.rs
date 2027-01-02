//! Real native reference activation, deleted-file preview and local layout publication.

use super::*;

/// Reuse the installed guest in an isolated fixture, extending its history with a deletion.
pub(super) fn verify_reference_and_deleted_file(
    project: &std::path::Path,
    profile: &std::path::Path,
) -> Result<()> {
    let deleted = (0..2_000)
        .map(|line| format!("fn deleted_{line}() {{}}\n"))
        .collect::<String>();
    fs::write(project.join("deleted.rs"), &deleted)?;
    fixture_git(project, &["add", "deleted.rs"])?;
    fixture_git(project, &["commit", "-m", "add deletion fixture"])?;
    fixture_git(project, &["rm", "deleted.rs"])?;
    fixture_git(project, &["commit", "-m", "delete native fixture"])?;
    fixture_git(project, &["tag", "ui-publication-check"])?;
    fixture_git(project, &["update-ref", "refs/remotes/origin/main", "HEAD"])?;
    let deleted_commit = fs::read_to_string(project.join(".git/refs/heads/main"))?
        .trim()
        .to_owned();
    run_native(
        project.to_path_buf(),
        options(project, profile)?,
        |_| {},
        async move |window, app| {
            until(app, window, "navigation module ready", |workspace| {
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
                    .context("Session")?
                    .send(Action::SetProjectExecution(
                        workspace.projects.active().plugin_scope,
                        true,
                    ))?;
                for token in ["space", "g", "g"] {
                    native_key(workspace, token, native, cx)?;
                }
                Ok(())
            })?;
            until(app, window, "updated cached reference rows", |workspace| Ok(workspace.plugins.surface.native().is_some_and(|panel|
            panel.frame().panes.iter().any(|pane| matches!(&pane.content, Content::List { rows, .. }
                if pane.id == "tags" && rows.iter().any(|row| row.id == "refs/tags/ui-publication-check")))))).await?;
            for (section, shortcut, selected, offset) in [
                ("tags", "1", "refs/tags/ui-publication-check", 0usize),
                ("remote", "3", "refs/remotes/origin/main", 1usize),
            ] {
                step(app, window, |workspace, native, cx| {
                    native_key(workspace, shortcut, native, cx)
                })?;
                observe_publication(app, window, "reference region", |workspace| {
                    workspace.plugins.surface.native().is_some_and(|panel| {
                        panel.focus() == section && panel.frame().focus.as_deref() == Some(section)
                    })
                })
                .await?;
                step(app, window, |workspace, native, cx| {
                    native_key(workspace, "home", native, cx)?;
                    for _ in 0..offset {
                        native_key(workspace, "j", native, cx)?;
                    }
                    Ok(())
                })?;
                observe_list_selection(app, window, section, selected).await?;
                step(app, window, |workspace, native, cx| {
                    native_key(workspace, "enter", native, cx)
                })?;
                observe_publication(app, window, "reference entered current history", |workspace| workspace.plugins.surface.native().is_some_and(|panel| panel.focus() == "history"
                // Retained rows intentionally remain visible during branch reconciliation,
                // whose temporary frame title differs until the new reference is accepted.
                && panel.frame_areas().iter().any(|(title, _)| title == "提交历史")
                && panel.frame().panes.iter().any(|pane| pane.id == "history" && matches!(&pane.content,
                    Content::List { rows, .. } if rows.first().is_some_and(|row| row.id == deleted_commit))))).await?;
                step(app, window, |workspace, native, cx| {
                    native_key(workspace, "home", native, cx)?;
                    native_key(workspace, "enter", native, cx)
                })?;
                observe_publication(app, window, "deleted file automatically previewed", |workspace| workspace.plugins.surface.native().is_some_and(|panel| {
                panel.focus() == "files" && panel.frame().panes.iter().any(|pane| matches!(&pane.content,
                    Content::Text { document } if pane.id == "old" && panel.pane_text(&pane.id).unwrap_or("") == deleted))
                    && panel.frame().panes.iter().any(|pane| matches!(&pane.content,
                    Content::Text { document } if pane.id == "new" && document.path.as_deref() == Some("deleted.rs") && panel.pane_text(&pane.id).unwrap_or("").is_empty()))
            })).await?;
                step(app, window, |workspace, native, cx| {
                    native_key(workspace, "enter", native, cx)
                })?;
                observe_publication(app, window, "deleted empty side entered", |workspace| {
                    workspace
                        .plugins
                        .surface
                        .native()
                        .is_some_and(|panel| panel.focus() == "new")
                })
                .await?;
                step(app, window, |workspace, native, cx| {
                    let old_width = workspace
                        .plugins
                        .surface
                        .native()
                        .unwrap()
                        .pane_area("new")
                        .unwrap()
                        .w;
                    native_key(workspace, "ctrl-right", native, cx)?;
                    ensure!(
                        workspace
                            .plugins
                            .surface
                            .native()
                            .unwrap()
                            .pane_area("new")
                            .unwrap()
                            .w
                            != old_width,
                        "Ctrl+Right must resize the focused diff"
                    );
                    native_key(workspace, "alt-z", native, cx)?;
                    native_key(workspace, "escape", native, cx)
                })?;
                observe_publication(app, window, "deleted diff returns to files", |workspace| {
                    workspace
                        .plugins
                        .surface
                        .native()
                        .is_some_and(|panel| panel.focus() == "files")
                })
                .await?;
                for expected in ["history", section] {
                    step(app, window, |workspace, native, cx| {
                        native_key(workspace, "escape", native, cx)
                    })?;
                    observe_publication(app, window, "reference return flow", |workspace| {
                        workspace
                            .plugins
                            .surface
                            .native()
                            .is_some_and(|panel| panel.focus() == expected)
                    })
                    .await?;
                }
                // Check and press in one app turn: a legacy reply can replace the accepted source
                // between two await points. Wait without sending input until that source is painted.
                for click_count in [1, 2] {
                    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
                    loop {
                        let pressed = step(app, window, |workspace, native, cx| {
                            let surface_area =
                                workspace.plugin_surface_area().context("surface bounds")?;
                            if !workspace.plugins.surface.native_hits_current(
                                surface_area,
                                workspace.metrics,
                                cx,
                            ) {
                                return Ok(false);
                            }
                            let area = workspace
                                .plugins
                                .surface
                                .native()
                                .unwrap()
                                .pane_area(section)
                                .context("reference window")?;
                            let position = workspace
                                .metrics
                                .at(area.x as f32 + 5.5, area.y as f32 + offset as f32 + 1.5);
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
                            Ok(true)
                        })?;
                        if pressed {
                            break;
                        }
                        ensure!(
                            std::time::Instant::now() < deadline,
                            "reference {section} was not painted for click {click_count}"
                        );
                        app.background_executor()
                            .timer(std::time::Duration::from_millis(5))
                            .await;
                    }
                }
                observe_publication(
                    app,
                    window,
                    "reference double click entered history",
                    |workspace| {
                        workspace
                            .plugins
                            .surface
                            .native()
                            .is_some_and(|panel| panel.focus() == "history")
                    },
                )
                .await?;
                eprintln!(
                    "native navigation verified {section}: Enter/Esc, deleted file, fold, width, double click"
                );
            }
            Ok(())
        },
    )
}

/// The image is deliberately absent from disk. Only the selected commit has its contents.
pub(super) fn verify_image_snapshot(
    project: &std::path::Path,
    profile: &std::path::Path,
) -> Result<()> {
    let path = project.join("logo.PNG");
    fs::write(
        &path,
        include_bytes!(concat!(
            env!("NANOBUG_WORKSPACE_DIR"),
            "/assets/nanobug-logo.png"
        )),
    )?;
    fixture_git(project, &["add", "logo.PNG"])?;
    fixture_git(project, &["commit", "-m", "large preview snapshot"])?;
    fixture_git(project, &["tag", "aaa-preview"])?;
    fs::remove_file(path)?;
    let commit = fs::read_to_string(project.join(".git/refs/heads/main"))?
        .trim()
        .to_owned();
    run_native(
        project.to_path_buf(),
        options(project, profile)?,
        |_| {},
        async move |window, app| {
            until(app, window, "preview modules", |workspace| {
                Ok(!workspace.plugins.view.preview_providers.is_empty()
                    && workspace
                        .plugins
                        .view
                        .surfaces
                        .values()
                        .any(|surface| surface.frame.panel.is_some()))
            })
            .await?;
            step(app, window, |workspace, native, cx| {
                workspace
                    .plugins
                    .session
                    .as_ref()
                    .context("Session")?
                    .send(Action::SetProjectExecution(
                        workspace.projects.active().plugin_scope,
                        true,
                    ))?;
                for token in ["space", "g", "g"] {
                    native_key(workspace, token, native, cx)?;
                }
                Ok(())
            })?;
            observe_publication(app, window, "image tag", |workspace| workspace.plugins.surface.native().is_some_and(|panel|
            panel.frame().panes.iter().any(|pane| matches!(&pane.content, Content::List { rows, .. }
                if pane.id == "tags" && rows.first().is_some_and(|row| row.id == "refs/tags/aaa-preview"))))).await?;
            step(app, window, |workspace, native, cx| {
                native_key(workspace, "1", native, cx)
            })?;
            observe_publication(app, window, "image tags focus", |workspace| {
                workspace
                    .plugins
                    .surface
                    .native()
                    .is_some_and(|panel| panel.focus() == "tags")
            })
            .await?;
            step(app, window, |workspace, native, cx| {
                native_key(workspace, "home", native, cx)
            })?;
            observe_list_selection(app, window, "tags", "refs/tags/aaa-preview").await?;
            step(app, window, |workspace, native, cx| {
                native_key(workspace, "enter", native, cx)
            })?;
            observe_publication(app, window, "image commit", |workspace| {
                workspace.plugins.surface.native().is_some_and(|panel| {
                    panel.focus() == "history"
                        && panel.frame().panes.iter().any(|pane| {
                            matches!(&pane.content, Content::List { rows, .. }
                if pane.id == "history" && rows.first().is_some_and(|row| row.id == commit))
                        })
                })
            })
            .await?;
            step(app, window, |workspace, native, cx| {
                native_key(workspace, "home", native, cx)
            })?;
            observe_list_selection(app, window, "history", &commit).await?;
            step(app, window, |workspace, native, cx| {
                native_key(workspace, "enter", native, cx)
            })?;
            observe_publication(app, window, "image raster", |workspace| {
                workspace.plugins.surface.native().is_some_and(|panel| {
                    panel.focus() == "files"
                        && panel.preview_state("new").is_some()
                        && panel.preview_state("old").is_none()
                })
            })
            .await?;
            step(app, window, |workspace, native, cx| {
                native_key(workspace, "enter", native, cx)
            })?;
            observe_publication(app, window, "image focus", |workspace| {
                workspace
                    .plugins
                    .surface
                    .native()
                    .is_some_and(|panel| panel.focus() == "new")
            })
            .await?;
            let before = step(app, window, |workspace, native, cx| {
                let state = workspace
                    .plugins
                    .surface
                    .native()
                    .unwrap()
                    .preview_state("new")
                    .context("image state")?
                    .to_owned();
                if let Some(id) = workspace
                    .plugins
                    .registrations
                    .iter()
                    .find(|(_, cmd)| {
                        cmd.declaration().preview.is_some() && cmd.declaration().id == "zoom-in"
                    })
                    .map(|(id, _)| id.clone())
                {
                    use nanobug::commands::{Call, Source};
                    use nanobug_plugin_sdk::preview::Event;
                    let zoom_count = |ws: &Workspace| {
                        ws.native_overlay()
                            .unwrap()
                            .preview_events("new")
                            .iter()
                            .filter(|e| matches!(e, Event::Key(_) | Event::Command(_)))
                            .count()
                    };
                    ensure!(workspace.command_hints().keys(&id, &json!({})).len() == 2);
                    workspace
                        .execute_command(
                            "keymap.edit",
                            json!({"scope":"session","bindings":[
                                {"keys":"=","focus":"native","unbind":true},
                                {"keys":"F9","command":id,"primary":true}
                            ]}),
                            Call::user(Source::Menu),
                            native,
                            cx,
                        )
                        .into_ready()
                        .unwrap()?;
                    let n = zoom_count(workspace);
                    native_key(workspace, "=", native, cx)?;
                    ensure!(zoom_count(workspace) == n);
                    native_key(workspace, "f9", native, cx)?;
                    ensure!(zoom_count(workspace) == n + 1);
                    ensure!(
                        matches!(workspace.native_overlay().unwrap().preview_events("new").last(),Some(Event::Command(id)) if id == "zoom-in")
                    );
                } else {
                    native_key(workspace, "=", native, cx)?;
                }
                Ok(state)
            })?;
            observe_publication(app, window, "viewer zoom", |workspace| {
                workspace
                    .plugins
                    .surface
                    .native()
                    .and_then(|panel| panel.preview_state("new"))
                    .is_some_and(|state| state != before)
            })
            .await?;
            let (position, center, radius) = step(app, window, |workspace, native, _| {
                let panel = workspace.plugins.surface.native().context("image panel")?;
                let bounds = panel
                    .pane_area("new")
                    .context("image pane")?
                    .pixels(workspace.metrics);
                let to_px = |v: gpui::Pixels| (f32::from(v) * native.scale_factor()).round() as u32;
                let center = bounds.center();
                Ok((
                    center,
                    (to_px(center.x), to_px(center.y)),
                    to_px(bounds.size.width.min(bounds.size.height)) / 3,
                ))
            })?;
            let image = app.update_window(window.into(), |_, native, cx| {
                native.draw(cx).clear(cx);
                native.render_to_image()
            })??;
            let mut colors = std::collections::HashSet::new();
            for y in (center.1 - radius..center.1 + radius).step_by(3) {
                for x in (center.0 - radius..center.0 + radius).step_by(3) {
                    colors.insert(image.get_pixel(x, y).0);
                }
            }
            ensure!(
                colors.len() > 64,
                "expected rendered logo inside comparison, got {} colors",
                colors.len()
            );
            step(app, window, |workspace, native, cx| {
                use gpui::{MouseMoveEvent, MouseUpEvent, ScrollDelta, ScrollEvent, point, px};
                use nanobug_plugin_sdk::preview::Event;
                workspace.scroll(
                    &ScrollEvent {
                        position,
                        delta: ScrollDelta::Pixels(point(px(0.), px(120.))),
                        ..Default::default()
                    },
                    native,
                    cx,
                );
                workspace.mouse_down(
                    &MouseDownEvent {
                        position,
                        button: MouseButton::Left,
                        click_count: 1,
                        ..Default::default()
                    },
                    native,
                    cx,
                );
                let end = position + point(px(30.), px(15.));
                workspace.mouse_move(
                    &MouseMoveEvent {
                        position: end,
                        pressed_button: Some(MouseButton::Left),
                        ..Default::default()
                    },
                    native,
                    cx,
                );
                workspace.mouse_up(
                    &MouseUpEvent {
                        position: end,
                        button: MouseButton::Left,
                        ..Default::default()
                    },
                    native,
                    cx,
                );
                let events = workspace
                    .plugins
                    .surface
                    .native()
                    .context("image panel")?
                    .preview_events("new");
                ensure!(
                    matches!(
                        events,
                        [
                            Event::Wheel(_),
                            Event::Press(_),
                            Event::Drag(_),
                            Event::Release
                        ]
                    ),
                    "unexpected viewer events {events:?}"
                );
                Ok(())
            })?;
            step(app, window, |workspace, native, cx| {
                native_key(workspace, "escape", native, cx)
            })?;
            observe_publication(app, window, "image returns to files", |workspace| {
                workspace
                    .plugins
                    .surface
                    .native()
                    .is_some_and(|panel| panel.focus() == "files")
            })
            .await?;
            Ok(())
        },
    )
}

/// Cross-pane mouse focus and immediate activation must survive asynchronous selection replies.
async fn verify_pointer_focus_hops(
    app: &gpui::AsyncApp,
    window: gpui::WindowHandle<Workspace>,
) -> Result<()> {
    for round in 0..6 {
        for (section, row) in [("local", 0), ("tags", 0), ("remote", 1)] {
            observe_native_hit_frame(app, window).await?;
            step(app, window, |workspace, native, cx| {
                let area = workspace
                    .plugins
                    .surface
                    .native()
                    .context("Git panel")?
                    .pane_area(section)
                    .context("reference pane")?;
                let position = workspace
                    .metrics
                    .at(area.x as f32 + 5.5, area.y as f32 + row as f32 + 1.5);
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
                ensure!(
                    workspace.plugins.surface.native().unwrap().focus() == section,
                    "round {round}: mouse did not focus {section}"
                );
                if round % 2 == 0 {
                    native_key(workspace, "enter", native, cx)?;
                }
                Ok(())
            })?;
            if round % 2 == 1 {
                // A real second click targets a presented frame, after accordion geometry settles.
                observe_native_hit_frame(app, window).await?;
                step(app, window, |workspace, native, cx| {
                    let area = workspace
                        .plugins
                        .surface
                        .native()
                        .unwrap()
                        .pane_area(section)
                        .unwrap();
                    let position = workspace
                        .metrics
                        .at(area.x as f32 + 5.5, area.y as f32 + row as f32 + 1.5);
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
            }
            until(
                app,
                window,
                &format!("round {round}: {section} mouse activation enters history"),
                |workspace| {
                    Ok(workspace
                        .plugins
                        .surface
                        .native()
                        .is_some_and(|panel| panel.focus() == "history"))
                },
            )
            .await?;
        }
    }
    Ok(())
}

/// The summary requires a double click to collapse, retaining history navigation across reflow.
async fn verify_summary_double_click_collapse(
    app: &gpui::AsyncApp,
    window: gpui::WindowHandle<Workspace>,
) -> Result<()> {
    for from_diff in [false, true] {
        if from_diff {
            observe_native_hit_frame(app, window).await?;
            step(app, window, |workspace, native, cx| {
                let area = workspace
                    .plugins
                    .surface
                    .native()
                    .context("Git panel")?
                    .pane_area("new")
                    .context("current diff")?;
                let position = workspace
                    .metrics
                    .at(area.x as f32 + 3.5, area.y as f32 + 1.5);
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
            until(
                app,
                window,
                "diff focused before summary click",
                |workspace| {
                    Ok(workspace
                        .plugins
                        .surface
                        .native()
                        .is_some_and(|panel| panel.focus() == "new"))
                },
            )
            .await?;
        }
        observe_native_hit_frame(app, window).await?;
        let (position, navigation) = step(app, window, |workspace, native, cx| {
            let panel = workspace.plugins.surface.native().context("Git panel")?;
            let area = panel
                .pane_area("history-summary")
                .context("expanded summary")?;
            let navigation = panel
                .list_navigation("history")
                .context("retained history")?;
            let position = workspace
                .metrics
                .at(area.x as f32 + 8.5, area.y as f32 + 1.5);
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
            Ok((position, navigation))
        })?;
        // Give an accidental single-click action time to publish before asserting it stayed open.
        app.background_executor()
            .timer(std::time::Duration::from_millis(80))
            .await;
        observe_native_hit_frame(app, window).await?;
        step(app, window, |workspace, _, _| {
            let panel = workspace.plugins.surface.native().context("Git panel")?;
            ensure!(
                panel.focus() == "history-summary" && panel.pane_area("history-summary").is_some(),
                "a single click must select the summary without collapsing the detail"
            );
            Ok(())
        })?;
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
            "summary double click returns to history",
            |workspace| {
                Ok(workspace.plugins.surface.native().is_some_and(|panel| {
                    panel.focus() == "history"
                        && panel.pane_area("history-summary").is_none()
                        && panel.list_navigation("history").as_ref() == Some(&navigation)
                }))
            },
        )
        .await?;
        step(app, window, |workspace, native, cx| {
            native_key(workspace, "enter", native, cx)
        })?;
        until(
            app,
            window,
            "history Enter can reopen after summary collapse",
            |workspace| {
                Ok(workspace.plugins.surface.native().is_some_and(|panel| {
                    panel.focus() == "files"
                        && panel
                            .pane_text("new")
                            .is_some_and(|text| text.contains("fn main"))
                }))
            },
        )
        .await?;
    }
    Ok(())
}

/// Exercise pointer navigation separately from merge/write scenarios for a short feedback loop.
#[test]
#[ignore = "requires Windows GPUI, matching runtime and NANOBUG_GIT_PLUGIN_ZIP"]
fn native_git_pointer_navigation_survives_cross_pane_clicks() -> Result<()> {
    run_git_navigation(false)
}

#[test]
#[ignore = "requires Windows GPUI, matching runtime and NANOBUG_GIT_PLUGIN_ZIP"]
fn native_git_file_save_binding_and_checkout_barrier() -> Result<()> {
    run_git_navigation(true)
}

fn run_git_navigation(save_only: bool) -> Result<()> {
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
    fs::create_dir_all(project.join("src/nested"))?;
    fs::write(project.join("src/nested/first.rs"), "fn main() {}\n")?;
    for args in [
        vec!["add", "."],
        vec!["commit", "-m", "first"],
        vec!["tag", "v1"],
        vec!["update-ref", "refs/remotes/origin/main", "HEAD"],
    ] {
        fixture_git(&project, &args)?;
    }
    for index in 1..=2 {
        fs::write(
            project.join("src/nested/first.rs"),
            format!("fn main() {{}}\n// revision {index}\n"),
        )?;
        fixture_git(&project, &["commit", "-am", &format!("change {index}")])?;
    }
    // Collect the independent Git expectations before the native event loop starts.
    // Blocking it between a menu publication and Enter can leave a stale menu on screen.
    let head = String::from_utf8(fixture_git(&project, &["rev-parse", "HEAD"])?)?;
    let commits = String::from_utf8(fixture_git(&project, &["log", "-2", "--format=%H"])?)?;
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
            until(app, window, "Git references loaded", |workspace| Ok(workspace.plugins.surface.native()
            .is_some_and(|panel| panel.frame().panes.iter().any(|pane| pane.id == "remote"
                && matches!(&pane.content, Content::List { rows, .. } if rows.iter().any(|row| row.id == "refs/remotes/origin/main")))))).await?;
            if save_only {
                super::menus::verify_checkout_save_barrier(app, window, &project).await?;
                return super::menus::verify_shared_local_comparison(app, window, &project).await;
            }
            super::menus::verify_context_menus(app, window, head.trim(), commits.trim()).await?;
            verify_pointer_focus_hops(app, window).await?;
            // Verify the same host arrows and real guest folding used for reference and file trees.
            until(app, window, "history ready for files", |workspace| {
                Ok(workspace.plugins.surface.native().is_some_and(|panel| {
                    panel
                        .frame_areas()
                        .iter()
                        .any(|(title, _)| title == "提交历史")
                }))
            })
            .await?;
            step(app, window, |workspace, native, cx| {
                native_key(workspace, "enter", native, cx)
            })?;
            until(app, window, "nested file preview", |workspace| {
                Ok(workspace.plugins.surface.native().is_some_and(|panel| {
                    panel.focus() == "files"
                        && panel
                            .pane_text("new")
                            .is_some_and(|text| text.contains("fn main"))
                }))
            })
            .await?;
            for (key, directory, expanded) in [
                ("left", "history-dir:src/nested", false),
                ("right", "history-dir:src/nested", true),
                ("left", "history-dir:src/nested", false),
                ("h", "history-dir:src", false),
                ("right", "history-dir:src", true),
            ] {
                step(app, window, |workspace, native, cx| {
                    native_key(workspace, key, native, cx)
                })?;
                until(app, window, "file folder follows Explorer arrows", |workspace| Ok(workspace.plugins.surface.native()
                .is_some_and(|panel| panel.frame().panes.iter().any(|pane| pane.id == "files"
                    && matches!(&pane.content, Content::List { rows, selected, .. }
                        if selected.as_deref() == Some(directory) && rows.iter().any(|row| row.id == directory && row.expanded == Some(expanded))))))).await?;
            }
            for click_count in [1, 2] {
                observe_native_hit_frame(app, window).await?;
                step(app, window, |workspace, native, cx| {
                    let area = workspace
                        .plugins
                        .surface
                        .native()
                        .unwrap()
                        .pane_area("files")
                        .unwrap();
                    let position = workspace
                        .metrics
                        .at(area.x as f32 + 6.5, area.y as f32 + 1.5);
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
            until(
                app,
                window,
                "file folder double click collapses",
                |workspace| {
                    Ok(workspace.plugins.surface.native().is_some_and(|panel| {
                        panel.frame().panes.iter().any(|pane| {
                            pane.id == "files"
                                && matches!(&pane.content,
                Content::List { rows, .. } if rows.len() == 1 && rows[0].expanded == Some(false))
                        })
                    }))
                },
            )
            .await?;
            verify_summary_double_click_collapse(app, window).await?;
            super::menus::verify_checkout_save_barrier(app, window, &project).await?;
            super::menus::verify_shared_local_comparison(app, window, &project).await?;
            Ok(())
        },
    )
}
