//! Native user-path regressions using the independently built Git plugin package.

use super::{Workspace, native_editing_tests::options};
use crate::grid::workspace::native_test;
use anyhow::{Context, Result, ensure};
use gpui::{AppContext, EntityInputHandler, KeyDownEvent, Keystroke, MouseButton, MouseDownEvent};
use nanobug::plugins::{
    package::InstallStore,
    session::{Action, ConfigScope, SettingPatch, SettingsWrite, State},
};
use nanobug_plugin_sdk::panel::Content;
use serde_json::json;
use std::collections::BTreeMap;
use std::{fs, path::PathBuf, process::Command};

#[path = "git_navigation_test.rs"]
mod navigation;

#[path = "git_menu_test.rs"]
mod menus;

#[path = "git_working_navigation_test.rs"]
mod working_navigation;

#[path = "git_history_test.rs"]
mod history;

// Git commands follow Files and History. Plugins and Settings form the bottom group.
const COMMIT_ACTIVITY: usize = 2;
const GIT_ACTIVITY: usize = 3;
const PLUGINS_ACTIVITY: usize = 4;

/// Deliver only the requested action. Session subscriptions, reconciliation and repaint must
/// progress through production callbacks, never through a test's pre-action data pull.
fn step<T>(
    app: &gpui::AsyncApp,
    window: gpui::WindowHandle<Workspace>,
    action: impl FnOnce(&mut Workspace, &mut gpui::Window, &mut gpui::Context<Workspace>) -> Result<T>,
) -> Result<T> {
    app.update(|app| window.update(app, action))?
}

/// Verify the installed manifest through the same pointer path as the built-in activities.
#[test]
#[ignore = "requires Windows GPUI, matching runtime and NANOBUG_GIT_PLUGIN_ZIP"]
fn native_git_activity_opens_installed_panel() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let project = temp.path().join("project");
    let profile = temp.path().join("profile");
    fs::create_dir(&project)?;
    fixture_git(&project, &["init", "-b", "main"])?;
    fixture_git(
        &project,
        &[
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@example.invalid",
            "commit",
            "--allow-empty",
            "-m",
            "first",
        ],
    )?;
    let store = InstallStore::new(profile.clone());
    let archive = PathBuf::from(
        std::env::var_os("NANOBUG_GIT_PLUGIN_ZIP").context("NANOBUG_GIT_PLUGIN_ZIP")?,
    );
    let prepared = store.prepare(&archive)?;
    let grants = prepared.release.manifest.permissions.clone();
    let installed = store.install(prepared, &grants)?;
    let namespace = installed.release.manifest.identity().namespace();
    let executable = std::env::split_paths(&std::env::var_os("PATH").context("PATH")?)
        .map(|directory| directory.join("git.exe"))
        .find(|path| path.is_file())
        .context("installed Git executable")?;
    run_native(
        project.clone(),
        options(&project, &profile)?,
        |_| {},
        async move |window, app| {
            until(app, window, "activity layout", |ws| {
                Ok(ws.layout.pane_area().w >= 80)
            })
            .await?;
            until(app, window, "Git activity", |ws| {
                Ok(ws
                    .plugins
                    .view
                    .modules
                    .iter()
                    .any(|(key, state)| key.namespace == namespace && state == &State::Ready))
            })
            .await?;
            let (reply, applied) = async_channel::bounded(1);
            step(app, window, |ws, _, _| {
                let session = ws.plugins.session.as_ref().context("session")?;
                session.send(Action::SetProjectExecution(
                    ws.projects.active().plugin_scope,
                    true,
                ))?;
                session.send(Action::WriteSettings(
                    SettingsWrite::Manifest {
                        namespace: namespace.clone(),
                        digest: installed.release.digest.clone(),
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
                Ok(())
            })?;
            applied.recv().await?.map_err(anyhow::Error::msg)?;
            until(app, window, "project execution", |ws| {
                Ok(ws
                    .plugins
                    .view
                    .project_execution
                    .get(&ws.projects.active().plugin_scope)
                    == Some(&true))
            })
            .await?;
            step(app, window, |ws, native, cx| {
                ws.click_activity_for_test(PLUGINS_ACTIVITY, native, cx)?;
                ensure!(ws.docked_plugins() && ws.plugin_popup_area().is_none());
                ensure!(
                    ws.plugin_manager_area() == ws.layout.visible_region(ws.layout.pane_area())
                );
                let list = ws
                    .plugin_manager_view()
                    .plugin_list_layout(ws.plugin_manager_area());
                ensure!(!list.compact && list.detail.x > list.entries.x + list.entries.w);
                native_key(ws, "/", native, cx)?;
                ensure!(ws.accepts_text_input(native, cx));
                ws.replace_and_mark_text_in_range(None, "cha", Some(3..3), native, cx);
                native_key(ws, "alt-g", native, cx)?;
                ensure!(ws.docked_plugins() && ws.marked_text_range(native, cx).is_some());
                ws.click_activity_for_test(0, native, cx)?;
                ensure!(
                    !ws.accepts_text_input(native, cx)
                        && ws.marked_text_range(native, cx).is_none()
                );
                ws.click_activity_for_test(PLUGINS_ACTIVITY, native, cx)?;
                native_key(ws, "/", native, cx)?;
                ws.replace_and_mark_text_in_range(None, "cha", Some(3..3), native, cx);
                ws.replace_text_in_range(None, "查", native, cx);
                ensure!(ws.plugins.manager.search.is_empty());
                ensure!(
                    ws.plugins
                        .manager
                        .prompt
                        .as_ref()
                        .is_some_and(|p| p.value == "查")
                );
                native_key(ws, "enter", native, cx)?;
                ensure!(ws.plugins.manager.search == "查" && !ws.accepts_text_input(native, cx));
                native_key(ws, "escape", native, cx)?;
                ensure!(ws.plugins.open && ws.plugins.manager.search.is_empty());
                ws.click_activity_for_test(GIT_ACTIVITY, native, cx)?;
                ensure!(!ws.plugins.open);
                let opening = ws.plugins.request_id;
                ws.click_activity_for_test(GIT_ACTIVITY, native, cx)?;
                ensure!(
                    ws.plugins.request_id == opening,
                    "second click queued a second toggle"
                );
                Ok(())
            })?;
            until(app,window,"Git native panel from activity",|ws| Ok(
                ws.plugins.surface.key.as_ref().is_some_and(|key| key.namespace == namespace)
                && ws.plugins.surface.native().is_some_and(|panel|
                    panel.frame().panes.iter().any(|pane| pane.id == "local" &&
                        matches!(&pane.content, Content::List { rows, .. } if rows.iter().any(|row| row.current))))
            )).await?;
            for (key, section) in [
                ("1", "tags"),
                ("3", "remote"),
                ("2", "local"),
                ("4", "commit"),
                ("2", "local"),
            ] {
                step(app, window, |ws, native, cx| {
                    native_key(ws, key, native, cx)
                })?;
                until(app, window, "Git title mnemonic", |ws| {
                    Ok(verify_sidebar_windows(ws, section).is_ok()
                        && ws
                            .plugins
                            .view
                            .runtime_status
                            .values()
                            .all(|status| status.pending == 0))
                })
                .await?;
                observe_native_hit_frame(app, window).await?;
                step(app, window, |ws, _, cx| {
                    let panel = ws.plugins.surface.native().context("section panel")?;
                    let labels = panel
                        .rendered_title_labels(section, cx)
                        .context("section title")?;
                    ensure!(
                        labels.last().is_some_and(|label| label == key)
                            && !labels.concat().contains(['&', '[', ']']),
                        "unexpected title {labels:?}"
                    );
                    Ok(())
                })?;
            }
            step(app, window, |ws, native, cx| {
                let request = ws.plugins.request_id;
                let key = ws.plugins.surface.key.clone();
                let focus = ws
                    .plugins
                    .surface
                    .native()
                    .context("Git panel")?
                    .focus()
                    .to_owned();
                ws.click_activity_for_test(GIT_ACTIVITY, native, cx)?;
                ensure!(
                    ws.plugins.request_id == request,
                    "selected activity invoked the command again"
                );
                ensure!(ws.plugins.surface.key == key && !ws.plugins.open);
                let panel = ws
                    .plugins
                    .surface
                    .native()
                    .context("Git panel after second click")?;
                ensure!(panel.focus() == focus);
                for via in [0, PLUGINS_ACTIVITY, 5, 0] {
                    ws.click_activity_for_test(via, native, cx)?;
                    match via {
                        0 => ensure!(ws.plugins.surface.key.is_none() && ws.layout.tree.w > 0),
                        PLUGINS_ACTIVITY => ensure!(ws.docked_plugins()),
                        5 => ensure!(ws.settings.is_some()),
                        _ => unreachable!(),
                    }
                    ws.click_activity_for_test(GIT_ACTIVITY, native, cx)?;
                    ensure!(
                        ws.plugins.request_id == request,
                        "returning from activity {via} toggled an already open Git panel"
                    );
                    ensure!(
                        ws.plugins.surface.key == key && !ws.plugins.open && ws.settings.is_none()
                    );
                    let panel = ws
                        .plugins
                        .surface
                        .native()
                        .context("Git after switching back")?;
                    ensure!(ws.plugins.surface.focused && panel.focus() == focus);
                }
                Ok(())
            })?;
            for (index, command, other, section, shortcut) in [
                (COMMIT_ACTIVITY, "commit-files", "open", "commit", None),
                (GIT_ACTIVITY, "open", "commit-files", "local", None),
                (
                    COMMIT_ACTIVITY,
                    "commit-files",
                    "open",
                    "commit",
                    Some("alt-c"),
                ),
                (GIT_ACTIVITY, "open", "commit-files", "local", Some("alt-g")),
            ] {
                step(app, window, |ws, native, cx| {
                    if let Some(key) = shortcut {
                        native_key(ws, key, native, cx)?;
                    } else {
                        ws.click_activity_for_test(index, native, cx)?;
                    }
                    let request = ws.plugins.request_id;
                    ws.click_activity_for_test(index, native, cx)?;
                    ensure!(
                        ws.plugins.request_id == request,
                        "duplicate activity request"
                    );
                    Ok(())
                })?;
                until(app, window, command, |ws| {
                    Ok(verify_sidebar_windows(ws, section).is_ok()
                        && ws.plugins.surface.key.as_ref().is_some_and(|key| {
                            ws.plugin_activity_selected(key, command)
                                && !ws.plugin_activity_selected(key, other)
                        })
                        && ws
                            .plugins
                            .view
                            .runtime_status
                            .values()
                            .all(|runtime| runtime.pending == 0))
                })
                .await?;
                step(app, window, |ws, native, cx| {
                    let request = ws.plugins.request_id;
                    ws.click_activity_for_test(index, native, cx)?;
                    ensure!(ws.plugins.request_id == request);
                    verify_sidebar_windows(ws, section)
                })?;
            }
            step(app, window, |ws, native, cx| {
                let request = ws.plugins.request_id;
                native_key(ws, "alt-p", native, cx)?;
                ensure!(ws.docked_plugins());
                native_key(ws, "alt-g", native, cx)?;
                native_key(ws, "alt-g", native, cx)?;
                ensure!(!ws.docked_plugins() && ws.plugins.request_id == request);
                verify_sidebar_windows(ws, "local")?;
                ws.click_activity_for_test(0, native, cx)?;
                ws.verify_activity_drag(native, cx)
            })
        },
    )
}

/// Exercise the actual installed WASM, leader input, native windows and project draft store.
#[test]
#[ignore = "requires Windows GPUI, matching runtime and NANOBUG_GIT_PLUGIN_ZIP"]
fn native_git_panel_opens_from_leader_without_changing_head() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let project = temp.path().join("工作 项目");
    let profile = temp.path().join("profile");
    fs::create_dir(&project)?;
    let git = |args: &[&str]| -> Result<String> {
        let mut command = Command::new("git");
        command.args(args).current_dir(&project);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            command.creation_flags(0x08000000);
        }
        let output = command.output()?;
        ensure!(
            output.status.success(),
            "Git {args:?} ({:?}): {} / {}",
            output.status,
            String::from_utf8_lossy(&output.stderr),
            String::from_utf8_lossy(&output.stdout)
        );
        Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
    };
    git(&["init", "-b", "main"])?;
    git(&["config", "user.name", "Native Test"])?;
    git(&["config", "user.email", "native@example.invalid"])?;
    fs::write(project.join("test.txt"), "first\n")?;
    git(&["add", "."])?;
    git(&["commit", "-m", "first"])?;
    let first_commit = git(&["rev-parse", "HEAD"])?;
    // The initial file addition remains below the viewport so expanding it exercises scroll restoration.
    for index in 1..49 {
        git(&[
            "commit",
            "--allow-empty",
            "-m",
            &format!(
                "history row {index} {}",
                "很长的提交描述 with combining a\u{301} and enough text to exceed its column "
                    .repeat(3)
            ),
        ])?;
    }
    git(&["branch", "feat/xiaoming/v1.0.8"])?;
    git(&[
        "branch",
        "very-long-reference-to-verify-independent-history-columns-and-preserve-the-visible-author-and-commit-time",
    ])?;
    let before = git(&["rev-parse", "HEAD"])?;
    let archive = std::env::var_os("NANOBUG_GIT_PLUGIN_ZIP")
        .map(PathBuf::from)
        .context("NANOBUG_GIT_PLUGIN_ZIP")?;
    let store = InstallStore::new(profile.clone());
    let prepared = store.prepare(&archive)?;
    let grants = prepared.release.manifest.permissions.clone();
    let installed = store.install(prepared, &grants)?;
    let namespace = installed.release.manifest.identity().namespace();
    let digest = installed.release.digest.clone();
    let executable = std::env::split_paths(&std::env::var_os("PATH").context("PATH")?)
        .map(|directory| directory.join("git.exe"))
        .find(|path| path.is_file())
        .context("installed Git executable")?;
    run_native(
        project.clone(),
        options(&project, &profile)?,
        |_| {},
        async move |window, app| {
            until(app, window, "native window geometry", |workspace| {
                Ok(workspace.layout.pane_area().h >= 18 && workspace.layout.pane_area().w >= 80)
            })
            .await?;
            until(app, window, "Git module ready", |workspace| {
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
            let settings_baseline = step(app, window, |workspace, _, _| {
                let revision = workspace
                    .plugins
                    .view
                    .surfaces
                    .iter()
                    .find(|(key, _)| key.namespace == namespace)
                    .context("initial Git publication")?
                    .1
                    .revision;
                let scope = workspace.projects.active().plugin_scope;
                let session = workspace.plugins.session.as_ref().context("Session")?;
                session.send(Action::SetProjectExecution(scope, true))?;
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
                Ok((
                    revision,
                    workspace.plugins.view.runtime_status[&namespace].completed,
                ))
            })?;
            applied.recv().await?.map_err(anyhow::Error::msg)?;
            // Identical modern declarations do not publish a new frame. Observe completion of
            // the settings invocation; legacy packages still produce a replacement frame.
            until(app, window, "Git settings adopted", |workspace| {
                Ok(workspace
                    .plugins
                    .view
                    .surfaces
                    .iter()
                    .any(|(key, surface)| {
                        key.namespace == namespace
                            && (if surface.publication.is_some() {
                                workspace
                                    .plugins
                                    .view
                                    .runtime_status
                                    .get(&namespace)
                                    .is_some_and(|status| {
                                        status.completed > settings_baseline.1
                                            && status.pending == 0
                                    })
                            } else {
                                surface.revision > settings_baseline.0
                            })
                            && surface
                                .frame
                                .panel
                                .as_ref()
                                .is_some_and(|panel| panel.closed)
                    }))
            })
            .await?;
            step(app, window, |workspace, native, cx| {
                native_key(workspace, "space", native, cx)
            })?;
            observe_leader_labels(app, window, &["g", "Git"]).await?;
            step(app, window, |workspace, native, cx| {
                native_key(workspace, "g", native, cx)
            })?;
            let open_label = if nanobug::i18n::locale() == nanobug::i18n::Locale::SimplifiedChinese
            {
                "打开 Git 面板"
            } else {
                "Open Git panel"
            };
            observe_leader_labels(app, window, &["g", open_label]).await?;
            step(app, window, |workspace, native, cx| {
                native_key(workspace, "backspace", native, cx)
            })?;
            observe_leader_labels(app, window, &["g", "Git"]).await?;
            step(app, window, |workspace, native, cx| {
                native_key(workspace, "escape", native, cx)?;
                ensure!(
                    workspace.keymap.resolver.prefix().is_none()
                        && workspace.sequence_hint_area().is_none()
                );
                ensure!(
                    workspace.plugins.surface.native().is_none(),
                    "cancel must not open Git"
                );
                Ok(())
            })?;
            // Use the visible row twice. Each click must toggle Files exactly once and release
            // the original prefix before another shortcut can target the new active pane.
            for hidden in [true, false] {
                step(app, window, |workspace, native, cx| {
                    native_key(workspace, "space", native, cx)
                })?;
                observe_leader_labels(app, window, &["e"]).await?;
                let position = step(app, window, |workspace, _, cx| {
                    let area = workspace
                        .sequence_hint_area()
                        .context("visible Leader popup")?;
                    let row = (1..area.h - 3)
                        .find(|&row| {
                            workspace
                                .popup_panel
                                .read(cx)
                                .row_labels(row)
                                .first()
                                .is_some_and(|label| label == "e")
                        })
                        .context("visible Files shortcut")?;
                    Ok(workspace
                        .metrics
                        .at(area.x as f32 + 2.5, (area.y + row) as f32 + 0.5))
                })?;
                native_test::click(window, app, position)?;
                step(app, window, |workspace, _, _| {
                    ensure!(
                        workspace.keymap.resolver.prefix().is_none()
                            && workspace.sequence_hint_area().is_none(),
                        "clicked Leader action must consume its prefix"
                    );
                    ensure!(
                        (workspace.projects.active().hidden_pane
                            == Some(crate::grid::workspace::layout::Focus::Manager))
                            == hidden,
                        "clicking the visible Files shortcut did not toggle Explorer"
                    );
                    Ok(())
                })?;
            }
            step(app, window, |workspace, native, cx| {
                for key in ["space", "g", "g"] {
                    workspace.key_down(
                        &KeyDownEvent {
                            keystroke: Keystroke::parse(key)?,
                            is_held: false,
                            prefer_character_input: false,
                        },
                        native,
                        cx,
                    );
                }
                Ok(())
            })?;
            until(app, window, "native Git reference tree", |workspace| Ok(workspace.plugins.surface.native().is_some_and(|panel| panel.frame().panes.iter().any(|pane| pane.id == "local" && matches!(&pane.content, Content::List { rows, selected, .. } if selected.as_deref() == Some("refs/heads/main") && rows.iter().any(|row| row.id == "refs/heads/main" && row.current) && rows.iter().any(|row| row.id == "refs/heads/feat/xiaoming/v1.0.8" && row.depth == 2)))))).await?;
            step(app, window, |workspace, _, _| {
                verify_sidebar_windows(workspace, "local")
            })?;
            let branch_cursor = observe_native_cursor(app, window, "local", false).await?;
            step(app, window, verify_native_cursor_effect_keys)?;
            for (section, bottom_border) in [("tags", false), ("remote", true), ("local", false)] {
                observe_native_hit_frame(app, window).await?;
                step(app, window, |workspace, native, cx| {
                    click_collapsed_section(workspace, section, bottom_border, native, cx)
                })?;
                until(app, window, "clicked sidebar expands", |workspace| {
                    Ok(workspace.plugins.surface.native().is_some_and(|panel| {
                        panel.focus() == section
                            && panel.frame().focus.as_deref() == Some(section)
                            && verify_sidebar_windows(workspace, section).is_ok()
                    }))
                })
                .await?;
                step(app, window, |workspace, _, _| {
                    verify_sidebar_windows(workspace, section)
                })?;
            }
            step(app, window, |workspace, native, cx| {
                let local = workspace
                    .plugins
                    .surface
                    .native()
                    .context("native sidebar")?
                    .pane_area("local")
                    .context("local branch bounds")?;
                // The project tab row is deliberately outside the full-screen plugin's cover.
                workspace.mouse_down(
                    &MouseDownEvent {
                        button: MouseButton::Left,
                        position: workspace.metrics.at(2.5, 0.5),
                        click_count: 1,
                        ..Default::default()
                    },
                    native,
                    cx,
                );
                ensure!(
                    !workspace.plugins.surface.focused,
                    "clicking outside the native panel must release its input ownership"
                );
                ensure!(
                    workspace.plugin_caret().is_some_and(|caret| !caret.4),
                    "inactive native panel must hide its logical caret"
                );
                workspace.mouse_down(
                    &MouseDownEvent {
                        button: MouseButton::Left,
                        position: workspace
                            .metrics
                            .at(local.x as f32 + 2.5, local.y as f32 + 0.5),
                        click_count: 1,
                        ..Default::default()
                    },
                    native,
                    cx,
                );
                ensure!(
                    workspace.plugins.surface.focused,
                    "clicking back into a native pane must restore keyboard input ownership"
                );
                ensure!(
                    workspace.focus_handle.is_focused(native),
                    "the native pane must restore the workspace's GPUI focus"
                );
                native_key(workspace, "tab", native, cx)?;
                ensure!(
                    workspace
                        .plugins
                        .surface
                        .native()
                        .is_some_and(|panel| panel.focus() == "local"),
                    "Tab must leave the restored Git focus unchanged"
                );
                native_key(workspace, "shift-tab", native, cx)?;
                ensure!(
                    workspace
                        .plugins
                        .surface
                        .native()
                        .is_some_and(|panel| panel.focus() == "local"),
                    "Shift-Tab must leave the local branch focused"
                );
                Ok(())
            })?;

            observe_publication(app, window, "sidebar focus changes settled", |workspace| {
                workspace.plugins.surface.native().is_some_and(|panel| {
                    panel.focus() == "local" && panel.frame().focus.as_deref() == Some("local")
                }) && workspace
                    .plugins
                    .view
                    .runtime_status
                    .get(&namespace)
                    .is_some_and(|runtime| runtime.pending == 0)
            })
            .await?;
            step(app, window, |workspace: &mut Workspace, native, cx| {
                let covered = workspace.plugin_surface_area().context("native cover")?;
                ensure!(covered.x == 0 && covered.y == 1 && covered.w == workspace.layout.cols);
                ensure!(
                    covered == workspace.layout.pane_area(),
                    "native panel must use the editor allocation without losing the last row"
                );
                ensure!(!workspace.accepts_native_text());
                workspace.key_down(
                    &KeyDownEvent {
                        keystroke: Keystroke::parse("k")?,
                        is_held: false,
                        prefer_character_input: false,
                    },
                    native,
                    cx,
                );
                ensure!(
                    workspace
                        .plugins
                        .surface
                        .native()
                        .unwrap()
                        .frame()
                        .panes
                        .iter()
                        .any(|pane| pane.id == "history")
                );
                Ok(())
            })?;
            observe_list_selection(app, window, "local", "refs/heads/feat/xiaoming/v1.0.8").await?;
            step(app, window, |workspace, native, cx| {
                native_key(workspace, "enter", native, cx)
            })?;
            until(app, window, "Git history focus", |workspace| Ok(workspace.plugins.surface.native().is_some_and(|panel| panel.focus() == "history" && panel.frame().panes.iter().any(|pane| pane.id == "history" && matches!(&pane.content, Content::List { rows, .. } if rows.len() == 49))))).await?;
            observe_history_columns(app, window).await?;
            observe_history_header(app, window, "history").await?;
            let history_cursor = observe_native_cursor(app, window, "history", false).await?;
            ensure!(
                branch_cursor != history_cursor,
                "history must own an independent cursor viewport"
            );
            step(app, window, |workspace, native, cx| {
                native_key(workspace, "shift-g", native, cx)
            })?;
            until(app, window, "scrolled history selection", |workspace| {
                Ok(workspace.plugins.surface.native().is_some_and(|panel| {
                    panel
                        .list_navigation("history")
                        .is_some_and(|(selected, position, target)| {
                            selected.as_deref() == Some(first_commit.as_str())
                                && target > 0
                                && (position - target as f32).abs() < 0.01
                        })
                }))
            })
            .await?;
            observe_list_selection(app, window, "history", &first_commit).await?;
            observe_native_cursor(app, window, "history", false).await?;
            // History scope switches can briefly publish a title qualified by a branch.
            // Wait for the real frame without advancing the worker or drawing a replacement.
            observe_publication(app, window, "settled outer history window", |ws| {
                ws.plugins.surface.native().is_some_and(|panel| {
                    panel
                        .frame_areas()
                        .iter()
                        .any(|(title, _)| title == "提交历史")
                })
            })
            .await?;
            let history_before = step(app, window, |workspace, _, _| {
                let panel = workspace
                    .plugins
                    .surface
                    .native()
                    .context("history panel")?;
                Ok((
                    panel
                        .list_navigation("history")
                        .context("history navigation")?,
                    panel
                        .frame_areas()
                        .into_iter()
                        .find(|(title, _)| title == "提交历史")
                        .context("outer history window")?
                        .1,
                ))
            })?;
            step(app, window, |workspace, native, cx| {
                let area = workspace
                    .plugins
                    .surface
                    .native()
                    .unwrap()
                    .pane_area("history")
                    .context("history header hit area")?;
                let position = workspace
                    .metrics
                    .at(area.x as f32 + 0.5, area.y as f32 + 0.5);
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
                    workspace
                        .plugins
                        .surface
                        .native()
                        .unwrap()
                        .list_navigation("history")
                        .is_some_and(|navigation| navigation.0 == history_before.0.0),
                    "clicking the fixed heading must not select the first visible commit"
                );
                Ok(())
            })?;
            step(app, window, |workspace, native, cx| {
                native_key(workspace, "enter", native, cx)
            })?;
            until(app, window, "history changed files", |workspace| {
                Ok(workspace
                    .plugins
                    .surface
                    .native()
                    .is_some_and(|panel| panel.focus() == "files"))
            })
            .await?;
            observe_history_header(app, window, "history-summary").await?;
            // Layout appears before the service reply; wait separately for actual file data.
            until(app, window, "history detail data", |workspace| {
                Ok(workspace.plugins.surface.native().is_some_and(|panel| {
                    panel.frame().panes.iter().any(|pane| {
                        pane.id == "files"
                            && matches!(&pane.content, Content::List { rows, selected, .. }
                            if rows.iter().any(|row| row.id == "test.txt")
                                && selected.as_deref() == Some("test.txt"))
                    }) && panel.frame().panes.iter().any(|pane| {
                        pane.id == "message"
                            && matches!(&pane.content, Content::Text { document }
                                if document.id == format!("message:{first_commit}"))
                    })
                }))
            })
            .await?;
            observe_file_row(app, window, "files", "test.txt").await?;
            let files_cursor = observe_native_cursor(app, window, "files", false).await?;
            ensure!(
                files_cursor != history_cursor,
                "file tree must detach history cursor effects"
            );
            step(app, window, |workspace, _, _| {
                let panel = workspace
                    .plugins
                    .surface
                    .native()
                    .context("expanded history")?;
                ensure!(
                    panel.frame().panes.iter().any(|pane| pane.id == "history-summary"
                        && matches!(&pane.content, Content::List { rows, .. }
                            if rows.len() == 1 && rows[0].id == first_commit && rows[0].columns.len() == 5)),
                    "expanded history must retain the selected commit's five-field row"
                );
                verify_nested_history(workspace, history_before.1)
            })?;
            step(app, window, |workspace, native, cx| {
                native_key(workspace, "enter", native, cx)
            })?;
            until(app, window, "native history diff", |workspace| {
                Ok(workspace.plugins.surface.native().is_some_and(|panel| {
                    panel.focus() == "new"
                        && panel
                            .editor()
                            .is_some_and(|editor| editor.vim().doc.text == "first\n")
                }))
            })
            .await?;
            inspect_native(app, "history-diff").await?;
            let diff_cursor = observe_native_cursor(app, window, "new", false).await?;
            ensure!(
                diff_cursor != files_cursor,
                "diff text must own the cursor and its glyph effects"
            );
            step(app, window, verify_native_cursor_effect_keys)?;
            step(app, window, |workspace, native, cx| {
                native_key(workspace, "ctrl-l", native, cx)
            })?;
            step(app, window, |workspace, _, _| {
                let panel = workspace
                    .plugins
                    .surface
                    .native()
                    .context("empty parent side")?;
                ensure!(
                    panel.focus() == "old"
                        && panel
                            .editor()
                            .is_some_and(|editor| editor.vim().doc.text.is_empty()),
                    "expected empty parent, focus={} text length={:?} old={:?} new={:?}",
                    panel.focus(),
                    panel.editor().map(|editor| editor.vim().doc.text.len()),
                    panel.pane_area("old"),
                    panel.pane_area("new")
                );
                ensure!(
                    workspace.plugin_caret().is_some_and(|caret| !caret.4),
                    "the absent parent of a root commit contains alignment placeholders, not a logical caret row"
                );
                Ok(())
            })?;
            step(app, window, |workspace, native, cx| {
                native_key(workspace, "ctrl-h", native, cx)
            })?;
            step(app, window, |workspace, native, cx| {
                let panel = workspace.plugins.surface.native().unwrap();
                let area = panel.pane_area("new").context("diff bounds")?;
                let editor = panel.editor().context("diff editor")?;
                ensure!(
                    editor.text_area(area).x
                        > crate::grid::windows::editor::EditorWindow::body(area).x,
                    "left comparison gutter must precede the text"
                );
                native_key(workspace, "i", native, cx)?;
                ensure!(
                    !workspace.accepts_native_text(),
                    "history documents must remain read-only"
                );
                native_key(workspace, "/", native, cx)?;
                native_clipboard(workspace, "first", "ctrl-v", native, cx)?;
                ensure!(
                    workspace
                        .plugins
                        .surface
                        .native()
                        .unwrap()
                        .editor()
                        .unwrap()
                        .vim()
                        .command
                        == "first"
                );
                let caret = workspace.plugin_caret().context("native search caret")?;
                ensure!(
                    (f32::from(
                        workspace.metrics.at(caret.0, caret.1).y - workspace.footer_bounds().top()
                    ))
                    .abs()
                        < 0.1,
                    "search input must use the visible footer and IME anchor"
                );
                Ok(())
            })?;
            inspect_native(app, "search-input").await?;
            step(app, window, |workspace, native, cx| {
                native_key(workspace, "escape", native, cx)?;
                native_key(workspace, "escape", native, cx)
            })?;
            until(
                app,
                window,
                "return from comparison to files",
                |workspace| {
                    Ok(workspace.plugins.surface.native().is_some_and(|panel| {
                        panel.focus() == "files"
                            && panel.list_navigation("files").is_some_and(|navigation| {
                                navigation.0.as_deref() == Some("test.txt")
                            })
                    }))
                },
            )
            .await?;
            step(app, window, |workspace, native, cx| {
                native_key(workspace, "escape", native, cx)
            })?;
            until(app, window, "return from files to history", |workspace| {
                Ok(workspace
                    .plugins
                    .surface
                    .native()
                    .is_some_and(|panel| panel.focus() == "history"))
            })
            .await?;
            until(app, window, "restored history position", |workspace| {
                Ok(workspace.plugins.surface.native().is_some_and(|panel| {
                    panel.list_navigation("history").is_some_and(|restored| {
                        restored.0 == history_before.0.0
                            && (restored.1 - history_before.0.1).abs() < 0.01
                            && restored.2 == history_before.0.2
                    })
                }))
            })
            .await?;
            step(app, window, |workspace, _, _| {
                let panel = workspace
                    .plugins
                    .surface
                    .native()
                    .context("restored history")?;
                ensure!(
                    panel.pane_area("history-summary").is_none(),
                    "Esc must remove the inline detail summary"
                );
                ensure!(
                    ["files", "message", "new", "old"]
                        .iter()
                        .all(|id| panel.pane_area(id).is_none()),
                    "Esc must remove the detail panes"
                );
                Ok(())
            })?;
            // Expand a commit with at least three successors and double click its summary to return.
            let tail = step(app, window, |workspace, _, _| {
                let panel = workspace
                    .plugins
                    .surface
                    .native()
                    .context("restored history")?;
                let rows = panel
                    .frame()
                    .panes
                    .iter()
                    .find_map(|pane| {
                        if pane.id == "history"
                            && let Content::List { rows, .. } = &pane.content
                        {
                            Some(rows)
                        } else {
                            None
                        }
                    })
                    .context("complete history")?;
                ensure!(rows.len() >= 4);
                Ok(rows
                    .slice(rows.len() - 4..)
                    .iter()
                    .map(|row| row.id.clone())
                    .collect::<Vec<_>>())
            })?;
            for next in (0..3).rev() {
                step(app, window, |workspace, native, cx| {
                    native_key(workspace, "k", native, cx)
                })?;
                observe_list_selection(app, window, "history", &tail[next]).await?;
            }
            step(app, window, |workspace, native, cx| {
                native_key(workspace, "enter", native, cx)
            })?;
            until(app, window, "single commit summary", |workspace| {
                Ok(workspace.plugins.surface.native().is_some_and(|panel| {
                    panel.focus() == "files"
                        && panel.frame().panes.iter().any(|pane| {
                            pane.id == "history-summary"
                                && matches!(&pane.content, Content::List { rows, .. }
                            if rows.len() == 1 && rows[0].id == tail[0] && rows[0].graph.is_none())
                        })
                }))
            })
            .await?;
            step(app, window, |workspace, native, cx| {
                verify_nested_history(workspace, history_before.1)?;
                let summary = workspace
                    .plugins
                    .surface
                    .native()
                    .context("detail")?
                    .pane_area("history-summary")
                    .context("summary")?;
                workspace.mouse_down(
                    &MouseDownEvent {
                        button: MouseButton::Left,
                        position: workspace
                            .metrics
                            .at(summary.x as f32 + 6.5, summary.y as f32 + 1.5),
                        click_count: 2,
                        ..Default::default()
                    },
                    native,
                    cx,
                );
                Ok(())
            })?;
            until(app, window, "return from summary", |workspace| {
                Ok(workspace.plugins.surface.native().is_some_and(|panel| {
                    panel.focus() == "history"
                        && panel.list_navigation("history").is_some_and(|navigation| {
                            navigation.0.as_deref() == Some(tail[0].as_str())
                        })
                }))
            })
            .await?;
            step(app, window, |workspace, native, cx| {
                workspace.key_down(
                    &KeyDownEvent {
                        keystroke: Keystroke::parse("escape")?,
                        is_held: false,
                        prefer_character_input: false,
                    },
                    native,
                    cx,
                );
                Ok(())
            })?;
            until(app, window, "Git local focus", |workspace| {
                Ok(workspace
                    .plugins
                    .surface
                    .native()
                    .is_some_and(|panel| panel.focus() == "local"))
            })
            .await?;
            step(app, window, |workspace, native, cx| {
                workspace.click_activity_for_test(COMMIT_ACTIVITY, native, cx)
            })?;
            return_to_commit_message(app, window).await?;
            until(app, window, "native commit message", |workspace| {
                Ok(workspace.plugins.surface.native().is_some_and(|panel| {
                    panel.focus() == "commit"
                        && panel.frame().focus.as_deref() == Some("commit")
                        && panel.editor().is_some()
                        && verify_sidebar_windows(workspace, "commit").is_ok()
                }))
            })
            .await?;
            step(app, window, |workspace, _, _| {
                verify_sidebar_windows(workspace, "commit")
            })?;
            step(app, window, |workspace, native, cx| {
                native_key(workspace, "i", native, cx)?;
                ensure!(
                    workspace
                        .plugin_caret()
                        .is_some_and(|caret| caret.3 && caret.4),
                    "commit input must expose the shared visible insertion caret"
                );
                Ok(())
            })?;
            observe_native_cursor(app, window, "commit", false).await?;
            let draft_cursor = step(app, window, |workspace, native, cx| {
                ensure!(workspace.accepts_native_text());
                workspace.replace_and_mark_text_in_range(None, "第一行", Some(0..3), native, cx);
                let effect = workspace.cursor.read(cx).effect();
                native_key(workspace, "f6", native, cx)?;
                ensure!(
                    workspace.cursor.read(cx).effect() == effect,
                    "native IME composition must retain its function keys"
                );
                workspace.replace_text_in_range(None, "第一行", native, cx);
                native_key(workspace, "enter", native, cx)?;
                workspace.replace_text_in_range(None, "second line", native, cx);
                native_clipboard(workspace, " + pasted", "ctrl-shift-v", native, cx)?;
                native_key(workspace, "escape", native, cx)?;
                ensure!(!workspace.accepts_native_text());
                native_key(workspace, "k", native, cx)?;
                let editor = workspace
                    .plugins
                    .surface
                    .native()
                    .unwrap()
                    .editor()
                    .unwrap();
                ensure!(editor.vim().doc.text == "第一行\nsecond line + pasted");
                ensure!(editor.vim().doc.location(editor.vim().doc.cursor).0 == 0);
                Ok(editor.vim().doc.cursor)
            })?;
            // Entering the commit section also starts a snapshot. Its result must be
            // published before the next independent action captures a panel revision.
            observe_publication(app, window, "commit snapshot settled", |workspace| {
                workspace
                    .plugins
                    .view
                    .runtime_status
                    .get(&namespace)
                    .is_some_and(|runtime| runtime.pending == 0)
            })
            .await?;
            for section in ["local", "commit"] {
                observe_native_hit_frame(app, window).await?;
                let focus_revision = step(app, window, |workspace, native, cx| {
                    let focus_revision = workspace
                        .plugins
                        .surface
                        .native()
                        .context("draft sidebar panel")?
                        .frame()
                        .focus_revision;
                    workspace.click_activity_for_test(
                        if section == "local" {
                            GIT_ACTIVITY
                        } else {
                            COMMIT_ACTIVITY
                        },
                        native,
                        cx,
                    )?;
                    Ok(focus_revision)
                })?;
                if section == "commit" {
                    return_to_commit_message(app, window).await?;
                }
                until(app, window, "draft sidebar restored", |workspace| {
                    Ok(workspace.plugins.surface.native().is_some_and(|panel| {
                        panel.focus() == section
                            && panel.frame().focus.as_deref() == Some(section)
                            && panel.frame().focus_revision > focus_revision
                            && verify_sidebar_windows(workspace, section).is_ok()
                    }) && workspace
                        .plugins
                        .view
                        .runtime_status
                        .get(&namespace)
                        .is_some_and(|runtime| runtime.pending == 0))
                })
                .await?;
            }
            step(app, window, |workspace, native, cx| {
                let editor = workspace
                    .plugins
                    .surface
                    .native()
                    .context("commit panel")?
                    .editor()
                    .context("commit message")?;
                ensure!(
                    editor.vim().doc.cursor == draft_cursor,
                    "switching activities lost the draft cursor"
                );
                native_key(workspace, "q", native, cx)
            })?;
            until(app, window, "Git panel closed", |workspace| {
                Ok(workspace.plugin_surface_area().is_none())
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
    ensure!(git(&["rev-parse", "HEAD"])? == before);
    fs::write(project.join("test.txt"), "first\nselected\nremaining\n")?;
    let staged_project = project.clone();
    run_native(
        project.clone(),
        options(&project, &profile)?,
        |_| {},
        async move |window, app| {
            until(app, window, "restarted native geometry", |workspace| {
                Ok(workspace.layout.pane_area().h >= 18 && workspace.layout.pane_area().w >= 80)
            })
            .await?;
            until(app, window, "restarted Git module", |workspace| {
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
            observe_publication(app, window, "restarted native panel", |workspace| workspace.plugins.surface.native().is_some_and(|panel| panel.frame().panes.iter().any(|pane| matches!(&pane.content, Content::List { rows, .. } if pane.id == "local" && rows.iter().any(|row| row.current))))).await?;
            step(app, window, |workspace, native, cx| {
                let labels = workspace.footer_panel.read(cx).row_labels(0);
                ensure!(
                    labels.iter().any(|text| text.contains("返回: Esc"))
                        && !labels.iter().any(|text| text.contains("UTF-8")),
                    "first native publication retained ordinary editor footer: {labels:?}"
                );
                ensure!(
                    !workspace.native_plugin_key(
                        &KeyDownEvent {
                            keystroke: Keystroke::parse("alt-f4")?,
                            is_held: false,
                            prefer_character_input: false
                        },
                        native,
                        cx
                    ),
                    "system close must bubble past native plugin input"
                );
                Ok(())
            })?;
            step(app, window, |workspace, native, cx| {
                native_key(workspace, "4", native, cx)
            })?;
            return_to_commit_message(app, window).await?;
            until(app, window, "durable native draft", |workspace| {
                Ok(workspace
                    .plugins
                    .surface
                    .native()
                    .and_then(|panel| panel.editor())
                    .is_some_and(|editor| editor.vim().doc.text == "第一行\nsecond line + pasted"))
            })
            .await?;
            until(app, window, "working file rows", |workspace| Ok(workspace.plugins.surface.native().is_some_and(|panel| panel.frame().panes.iter().any(|pane| matches!(&pane.content, Content::List { rows, .. } if pane.id == "work-files" && rows.iter().any(|row| row.id == "unstaged:test.txt")))))).await?;
            observe_file_row(app, window, "work-files", "unstaged:test.txt").await?;
            step(app, window, |workspace, native, cx| {
                ensure!(
                    workspace
                        .plugins
                        .surface
                        .native()
                        .is_some_and(|panel| panel.focus() == "commit")
                );
                for (key, expected) in [
                    ("ctrl-l", "new"),
                    ("ctrl-h", "work-files"),
                    ("ctrl-l", "new"),
                    ("ctrl-h", "work-files"),
                ] {
                    native_key(workspace, key, native, cx)?;
                    let panel = workspace.plugins.surface.native().context("commit panel")?;
                    ensure!(
                        panel.focus() == expected,
                        "{key} reached {} instead of {expected}",
                        panel.focus()
                    );
                }
                ensure!(
                    workspace
                        .plugins
                        .surface
                        .native()
                        .and_then(|panel| panel.list_navigation("work-files"))
                        .is_some_and(
                            |navigation| navigation.0.as_deref() == Some("unstaged:test.txt")
                        ),
                    "entering commit mode must select the first changed file automatically"
                );
                Ok(())
            })?;
            observe_stationary_git_checks(app, window).await?;
            step(app, window, |workspace, native, cx| {
                native_key(workspace, "enter", native, cx)
            })?;
            until(app, window, "working difference", |workspace| {
                Ok(workspace.plugins.surface.native().is_some_and(|panel| {
                    panel.focus() == "new"
                        && panel.editor().is_some_and(|editor| {
                            editor.vim().doc.text == "first\nselected\nremaining\n"
                        })
                }))
            })
            .await?;
            inspect_native(app, "working-diff").await?;
            step(app, window, |workspace, _, _| {
                let panel = workspace
                    .plugins
                    .surface
                    .native()
                    .context("working comparison")?;
                let files = panel
                    .pane_area("work-files")
                    .context("working file column")?;
                let new = panel.pane_area("new").context("working new side")?;
                let old = panel.pane_area("old").context("working old side")?;
                ensure!(
                    files.x + files.w + 1 == new.x && new.x + new.w + 1 == old.x,
                    "working comparison must reserve one grid column between sibling windows"
                );
                ensure!(
                    files.y == new.y
                        && new.y == old.y
                        && new.h == old.h
                        && files.h + panel.pane_area("commit").context("draft area")?.h == new.h,
                    "working comparison panes must retain aligned top and bottom edges"
                );
                Ok(())
            })?;
            let work_cursor = observe_native_cursor(app, window, "new", false).await?;
            step(app, window, |workspace, native, cx| {
                native_key(workspace, "ctrl-l", native, cx)
            })?;
            let old_cursor = observe_native_cursor(app, window, "old", false).await?;
            ensure!(
                old_cursor != work_cursor,
                "comparison sides must not share cursor effects"
            );
            step(app, window, |workspace, native, cx| {
                native_key(workspace, "ctrl-h", native, cx)
            })?;
            step(app, window, |workspace, native, cx| {
                native_key(workspace, "j", native, cx)?;
                native_key(workspace, "shift-v", native, cx)?;
                native_key(workspace, "m", native, cx)
            })?;
            until(app, window, "visual change menu", |workspace| {
                Ok(workspace.plugins.surface.native().is_some_and(|panel| {
                    panel.frame().menu.as_ref().is_some_and(|menu| {
                        menu.items
                            .iter()
                            .any(|item| item.action == "add-lines" && !item.disabled)
                    })
                }))
            })
            .await?;
            let menu_cursor = observe_native_cursor(app, window, "new", true).await?;
            ensure!(
                menu_cursor != work_cursor,
                "menu must take cursor ownership from its underlying diff"
            );
            step(app, window, |workspace, native, cx| {
                activate_menu(workspace, "add-lines", native, cx)
            })?;
            until(app, window, "partial selection enables commit", |workspace| Ok(workspace.plugins.surface.native().is_some_and(|panel| panel.frame().panes.iter().any(|pane| matches!(&pane.content, Content::Buttons { items } if items.iter().any(|item| item.action == "commit" && !item.disabled))) && panel.frame().panes.iter().any(|pane| matches!(&pane.content, Content::List { rows, .. } if rows.iter().enumerate().any(|(index, row)| row.id == "unstaged:test.txt" && panel.frame().row(&pane.id, index, row).checkbox == Some(nanobug_plugin_sdk::panel::CheckState::Mixed))))))).await?;
            observe_file_row(app, window, "work-files", "unstaged:test.txt").await?;
            step(app, window, |workspace, native, cx| {
                // Escape leaves the visual line selection. Return to the sidebar.
                native_key(workspace, "escape", native, cx)?;
                native_key(workspace, "ctrl-h", native, cx)
            })?;
            cross_commit_draft(app, window, "commit-buttons", "ctrl-j").await?;
            step(app, window, |workspace, native, cx| {
                native_key(workspace, "c", native, cx)
            })?;
            until(app, window, "selected commit clears draft", |workspace| {
                Ok(workspace.plugins.view.surfaces.values().any(|surface| {
                    surface.draft.is_empty()
                        && surface.frame.panel.as_ref().is_some_and(|panel| {
                            panel
                                .notice
                                .as_ref()
                                .is_some_and(|notice| notice.message.contains("提交"))
                        })
                }))
            })
            .await?;
            fs::write(staged_project.join("test.txt"), "staged content\n")?;
            fixture_git(&staged_project, &["add", "test.txt"])?;
            fs::write(staged_project.join("test.txt"), "working content\n")?;
            cross_commit_draft(app, window, "work-files", "ctrl-k").await?;
            step(app, window, |workspace, native, cx| {
                native_key(workspace, "r", native, cx)
            })?;
            until(app, window, "independent staged row", |workspace| Ok(workspace.plugins.surface.native().is_some_and(|panel| panel.frame().panes.iter().any(|pane| matches!(&pane.content, Content::List { rows, .. } if pane.id == "work-files" && rows.iter().any(|row| row.id == "staged:test.txt")))))).await?;
            observe_file_row(app, window, "work-files", "staged:test.txt").await?;
            step(app, window, |workspace, native, cx| {
                for key in ["home", "j"] {
                    native_key(workspace, key, native, cx)?;
                }
                Ok(())
            })?;
            enter_work_preview(app, window, "unstaged:test.txt").await?;
            until(app, window, "unstaged native comparison", |workspace| {
                Ok(workspace.plugins.surface.native().is_some_and(|panel| {
                    panel.focus() == "new"
                        && panel
                            .editor()
                            .is_some_and(|editor| editor.vim().doc.text == "working content\n")
                }))
            })
            .await?;
            step(app, window, |workspace, native, cx| {
                native_key(workspace, "ctrl-l", native, cx)?;
                ensure!(
                    workspace
                        .plugins
                        .surface
                        .native()
                        .unwrap()
                        .editor()
                        .unwrap()
                        .vim()
                        .doc
                        .text
                        == "staged content\n"
                );
                focus_with_ctrl_keys(workspace, "work-files", "ctrl-h", native, cx)?;
                for key in ["home", "j", "j", "j"] {
                    native_key(workspace, key, native, cx)?;
                }
                Ok(())
            })?;
            enter_work_preview(app, window, "staged:test.txt").await?;
            until(
                app,
                window,
                "staged native document replaces unstaged identity",
                |workspace| {
                    Ok(workspace.plugins.surface.native().is_some_and(|panel| {
                        panel.focus() == "new"
                            && panel
                                .editor()
                                .is_some_and(|editor| editor.vim().doc.text == "staged content\n")
                    }))
                },
            )
            .await?;
            step(app, window, |workspace, native, cx| {
                native_key(workspace, "ctrl-l", native, cx)?;
                ensure!(
                    workspace
                        .plugins
                        .surface
                        .native()
                        .unwrap()
                        .editor()
                        .unwrap()
                        .vim()
                        .doc
                        .text
                        == "first\nselected\n"
                );
                Ok(())
            })?;
            fs::write(
                staged_project.join("test.txt"),
                "first\nselected\nremaining\n",
            )?;
            fixture_git(&staged_project, &["reset", "--", "test.txt"])?;
            // Escape stops at the draft; q independently dismisses without discarding that page.
            for (key, expected) in [
                ("escape", Some("work-files")),
                ("escape", Some("commit")),
                ("q", None),
            ] {
                step(app, window, |workspace, native, cx| {
                    native_key(workspace, key, native, cx)
                })?;
                observe_publication(app, window, "working navigation return", |workspace| {
                    match expected {
                        Some(focus) => workspace
                            .plugins
                            .surface
                            .native()
                            .is_some_and(|panel| panel.focus() == focus),
                        None => workspace.plugins.surface.native().is_none(),
                    }
                })
                .await?;
            }
            step(app, window, |workspace, _, cx| {
                let labels = workspace.footer_panel.read(cx).row_labels(0);
                ensure!(
                    labels.iter().any(|text| text.contains("UTF-8"))
                        && !labels.iter().any(|text| text.contains("返回: Esc")),
                    "native close did not restore editor footer: {labels:?}"
                );
                Ok(())
            })?;
            step(app, window, |workspace, native, cx| {
                for key in ["space", "g", "g"] {
                    native_key(workspace, key, native, cx)?;
                }
                Ok(())
            })?;
            until(app, window, "navigation fixture reopened", |workspace| {
                Ok(workspace.plugins.surface.native().is_some())
            })
            .await?;
            step(app, window, |workspace, native, cx| {
                native_key(workspace, "4", native, cx)
            })?;
            until(app, window, "navigation working file ready", |workspace| Ok(workspace.plugins.surface.native().is_some_and(|panel|
                panel.focus() == "work-files" && panel.frame().panes.iter().any(|pane| pane.id == "new" && matches!(&pane.content,Content::Text { document }
                    if document.binding.map_or(!document.text.is_empty(), |handle| panel.bound_document("new", handle)))))
                && workspace.plugins.view.runtime_status.values().all(|runtime| runtime.pending == 0))).await?;
            step(app, window, |workspace, native, cx| {
                native_key(workspace, "enter", native, cx)
            })?;
            until(
                app,
                window,
                "navigation entered current diff",
                |workspace| {
                    Ok(workspace.plugins.surface.native().is_some_and(|panel| {
                        panel.focus() == "new"
                            && panel.frame().focus.as_deref() == Some("new")
                            && panel
                                .editor()
                                .is_some_and(|editor| editor.vim().doc.text.contains("first"))
                    }))
                },
            )
            .await?;
            step(app, window, |workspace, native, cx| {
                native_key(workspace, "m", native, cx)
            })?;
            until(app, window, "open actual file menu", |workspace| {
                Ok(workspace.plugins.surface.native().is_some_and(|panel| {
                    panel.frame().menu.as_ref().is_some_and(|menu| {
                        menu.items
                            .iter()
                            .any(|item| item.action == "open-actual-file")
                    })
                }))
            })
            .await?;
            step(app, window, |workspace, native, cx| {
                activate_menu_matching(
                    workspace,
                    |item| item.action == "open-actual-file",
                    native,
                    cx,
                )
            })?;
            until(
                app,
                window,
                "business navigation opens editor independently of publication",
                |workspace| {
                    Ok(workspace.plugins.surface.native().is_none()
                        && workspace
                            .projects
                            .active()
                            .editor
                            .vim()
                            .doc
                            .path
                            .as_ref()
                            .is_some_and(|path| {
                                path.file_name().is_some_and(|name| name == "test.txt")
                            }))
                },
            )
            .await?;
            Ok(())
        },
    )?;
    ensure!(
        git(&["show", "HEAD:test.txt"])? == "first\nselected",
        "only the visual line should enter the commit"
    );
    ensure!(fs::read_to_string(project.join("test.txt"))? == "first\nselected\nremaining\n");
    git(&["add", "test.txt"])?;
    git(&["commit", "-m", "remaining fixture"])?;
    fs::write(project.join("conflict.txt"), "base\n")?;
    git(&["add", "conflict.txt"])?;
    git(&["commit", "-m", "merge base"])?;
    git(&["checkout", "-b", "conflict-source"])?;
    fs::write(project.join("conflict.txt"), "incoming\n")?;
    git(&["commit", "-am", "incoming"])?;
    git(&["checkout", "main"])?;
    fs::write(project.join("conflict.txt"), "current\n")?;
    git(&["commit", "-am", "current"])?;
    run_native(
        project.clone(),
        options(&project, &profile)?,
        |_| {},
        async move |window, app| {
            until(app, window, "merge native geometry", |workspace| {
                Ok(workspace.layout.pane_area().h >= 18 && workspace.layout.pane_area().w >= 80)
            })
            .await?;
            until(app, window, "merge module ready", |workspace| {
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
            until(app, window, "merge branch tree", |workspace| Ok(workspace.plugins.surface.native().is_some_and(|panel| panel.frame().panes.iter().any(|pane| matches!(&pane.content, Content::List { rows, .. } if pane.id == "local" && rows.iter().any(|row| row.id == "refs/heads/conflict-source")))))).await?;
            // Reopening may restore a draft/diff focus; choose the owning branch before its menu.
            step(app, window, |workspace, native, cx| {
                click_collapsed_section(workspace, "local", false, native, cx)
            })?;
            until(app, window, "merge local section", |workspace| {
                Ok(workspace.plugins.surface.native().is_some_and(|panel| {
                    panel.focus() == "local" && panel.frame().focus.as_deref() == Some("local")
                }) && verify_sidebar_windows(workspace, "local").is_ok())
            })
            .await?;
            step(app, window, |workspace, native, cx| {
                native_key(workspace, "home", native, cx)
            })?;
            observe_list_selection(app, window, "local", "refs/heads/conflict-source").await?;
            step(app, window, |workspace, native, cx| {
                native_key(workspace, "m", native, cx)
            })?;
            until(app, window, "merge branch menu", |workspace| {
                Ok(workspace.plugins.surface.native().is_some_and(|panel| {
                    panel.frame().context_menu.as_ref().is_some_and(|menu| {
                        menu.tree.levels["root"]
                            .items
                            .iter()
                            .any(|entry| entry.id == "root:merge" && entry.enabled)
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
                let moves = menu.tree.levels["root"]
                    .items
                    .iter()
                    .filter(|entry| {
                        entry.enabled
                            && !matches!(entry.kind, nanobug_plugin_sdk::panel::MenuKind::Separator)
                    })
                    .position(|entry| entry.id == "root:merge")
                    .context("enabled merge action")?;
                native_key(workspace, "home", native, cx)?;
                for _ in 0..moves {
                    native_key(workspace, "j", native, cx)?;
                }
                native_key(workspace, "enter", native, cx)
            })?;
            until(app, window, "conflict file list", |workspace| Ok(workspace.plugins.surface.native().is_some_and(|panel| panel.focus() == "conflicts" && panel.frame().panes.iter().any(|pane| matches!(&pane.content, Content::List { rows, .. } if pane.id == "conflicts" && rows.iter().any(|row| row.id == "conflict.txt")))))).await?;
            step(app, window, |workspace, native, cx| {
                native_key(workspace, "enter", native, cx)
            })?;
            until(app, window, "three native merge editors", |workspace| {
                Ok(workspace.plugins.surface.native().is_some_and(|panel| {
                    panel.focus() == "merge-result"
                        && panel
                            .editor()
                            .is_some_and(|editor| editor.vim().doc.text.contains("<<<<<<<"))
                        && ["merge-current", "merge-result", "merge-incoming"]
                            .iter()
                            .all(|id| panel.frame().panes.iter().any(|pane| pane.id == *id))
                }))
            })
            .await?;
            inspect_native(app, "three-way-merge").await?;
            step(app, window, |workspace, native, cx| {
                for key in ["g", "g", "d", "shift-g", "i"] {
                    native_key(workspace, key, native, cx)?;
                }
                ensure!(workspace.accepts_native_text());
                workspace.replace_and_mark_text_in_range(None, "手动合并", Some(0..4), native, cx);
                workspace.replace_text_in_range(None, "手动合并", native, cx);
                native_key(workspace, "escape", native, cx)?;
                native_key(workspace, "k", native, cx)?;
                ensure!(!workspace.accepts_native_text());
                ensure!(
                    workspace
                        .plugins
                        .surface
                        .native()
                        .unwrap()
                        .editor()
                        .unwrap()
                        .vim()
                        .doc
                        .text
                        == "手动合并"
                );
                Ok(())
            })?;
            until(app, window, "merge native text acknowledged", |workspace| Ok(workspace.plugins.surface.native().is_some_and(|panel| panel.frame().panes.iter().any(|pane| matches!(&pane.content, Content::Text { document } if pane.id == "merge-result" && document.text == "手动合并"))))).await?;
            step(app, window, |workspace, native, cx| {
                focus_with_ctrl_keys(workspace, "merge-actions", "ctrl-j", native, cx)?;
                native_key(workspace, "a", native, cx)
            })?;
            until(app, window, "resolved merge can finish", |workspace| Ok(workspace.plugins.surface.native().is_some_and(|panel| panel.frame().panes.iter().any(|pane| matches!(&pane.content, Content::Buttons { items } if pane.id == "merge-actions" && items.iter().any(|item| item.action == "merge-finish" && !item.disabled)))))).await?;
            step(app, window, |workspace, native, cx| {
                focus_with_ctrl_keys(workspace, "merge-actions", "ctrl-j", native, cx)?;
                native_key(workspace, "f", native, cx)
            })?;
            until(
                app,
                window,
                "merge completion returns references",
                |workspace| {
                    Ok(workspace.plugins.surface.native().is_some_and(|panel| {
                        panel.focus() == "local"
                            && !panel
                                .frame()
                                .panes
                                .iter()
                                .any(|pane| pane.id == "merge-actions")
                    }))
                },
            )
            .await?;
            Ok(())
        },
    )?;
    ensure!(git(&["show", "HEAD:conflict.txt"])? == "手动合并");
    ensure!(
        git(&["rev-list", "--parents", "-n", "1", "HEAD"])?
            .split_whitespace()
            .count()
            == 3,
        "accepted merge creates its merge commit"
    );
    ensure!(!project.join(".git/MERGE_HEAD").exists());
    navigation::verify_reference_and_deleted_file(&project, &profile)?;
    if let Some(archive) = std::env::var_os("NANOBUG_IMAGE_PLUGIN_ZIP") {
        let package = store.prepare(std::path::Path::new(&archive))?;
        let grants = package.release.manifest.permissions.clone();
        store.install(package, &grants)?;
        navigation::verify_image_snapshot(&project, &profile)?;
    }
    Ok(())
}

/// Fixture setup remains isolated from interactive consoles and from the user's repositories.
pub(super) fn fixture_git(project: &std::path::Path, args: &[&str]) -> Result<Vec<u8>> {
    let mut command = Command::new("git");
    command.args(args).current_dir(project);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x08000000);
    }
    let output = command.output()?;
    ensure!(
        output.status.success(),
        "Fixture Git {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    Ok(output.stdout)
}

/// An explicitly requested inspection keeps real native windows visible in an isolated profile.
fn run_native(
    project: PathBuf,
    options: nanobug::plugins::session::Options,
    initialize: impl FnOnce(&mut Workspace) + 'static,
    test: impl AsyncFnOnce(gpui::WindowHandle<Workspace>, &mut gpui::AsyncApp) -> Result<()> + 'static,
) -> Result<()> {
    native_test::run_async_visible(project, options, initialize, test)
}

/// Pause only an opted-in visual inspection, allowing the UI thread to render and respond.
async fn inspect_native(app: &gpui::AsyncApp, stage: &str) -> Result<()> {
    let Some(directory) = std::env::var_os("NANOBUG_GIT_PANEL_INSPECT_DIR").map(PathBuf::from)
    else {
        return Ok(());
    };
    fs::create_dir_all(&directory)?;
    fs::write(
        directory.join(format!("{stage}.ready")),
        "Native Git inspection ready",
    )?;
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(180);
    while !directory.join(format!("{stage}.continue")).exists()
        && std::time::Instant::now() < deadline
    {
        app.background_executor()
            .timer(std::time::Duration::from_millis(50))
            .await;
    }
    Ok(())
}

/// Cursor shortcuts must retain native focus, selected rows and editor contents.
fn verify_native_cursor_effect_keys(
    workspace: &mut Workspace,
    native: &mut gpui::Window,
    cx: &mut gpui::Context<Workspace>,
) -> Result<()> {
    let before = workspace.cursor.read(cx).effect();
    let snapshot = |workspace: &Workspace| -> Result<_> {
        let panel = workspace
            .plugins
            .surface
            .native()
            .context("native effect owner")?;
        Ok((
            panel.focus().to_owned(),
            panel.list_navigation(panel.focus()).map(|state| state.0),
            panel
                .editor()
                .map(|editor| (editor.vim().doc.text.clone(), editor.vim().doc.cursor)),
        ))
    };
    let state = snapshot(workspace)?;
    native_key(workspace, "f6", native, cx)?;
    ensure!(
        workspace.cursor.read(cx).effect() == before.next(false),
        "native plugin swallowed the shared F6 cursor shortcut"
    );
    workspace.key_down(
        &KeyDownEvent {
            keystroke: Keystroke::parse("f6")?,
            is_held: true,
            prefer_character_input: false,
        },
        native,
        cx,
    );
    ensure!(
        workspace.cursor.read(cx).effect() == before.next(false),
        "holding F6 must not repeatedly cycle native cursor effects"
    );
    native_key(workspace, "shift-f6", native, cx)?;
    ensure!(
        workspace.cursor.read(cx).effect() == before,
        "Shift-F6 must restore the previous shared cursor effect"
    );
    ensure!(
        snapshot(workspace)? == state,
        "cursor effects must not navigate or edit native panes"
    );
    Ok(())
}

/// Six real WASM actions must update ancestor and button pixels without moving the selection.
async fn observe_stationary_git_checks(
    app: &gpui::AsyncApp,
    window: gpui::WindowHandle<Workspace>,
) -> Result<()> {
    use crate::ui::grid_geometry::Rect;
    use nanobug_plugin_sdk::panel::CheckState;
    use std::time::{Duration, Instant};
    let regions = app.update(|app| {
        window.update(app, |workspace, native, _| -> Result<_> {
            let panel = workspace
                .plugins
                .surface
                .native()
                .context("working panel")?;
            let files = panel.pane_area("work-files").context("file list area")?;
            let buttons = panel
                .pane_area("commit-buttons")
                .context("commit button area")?;
            // Exclude the animated caret margin; only checkbox and button pixels are under test.
            Ok([
                Rect {
                    x: files.x + 2,
                    y: files.y + 1,
                    w: 2,
                    h: 1,
                },
                buttons,
            ]
            .map(|area| {
                let bounds = area.pixels(workspace.metrics);
                let pixel = |v: gpui::Pixels| (f32::from(v) * native.scale_factor()).round() as u32;
                (
                    pixel(bounds.left()),
                    pixel(bounds.top()),
                    pixel(bounds.right()),
                    pixel(bounds.bottom()),
                )
            }))
        })
    })??;
    app.background_executor()
        .timer(Duration::from_millis(350))
        .await;
    // The caret trail from the previous pane can still cross the checkbox at capture time.
    // Settle it only for the baseline. Each toggle must still repaint on its own.
    step(app, window, |workspace, native, cx| {
        workspace
            .cursor
            .update(cx, |cursor, cx| cursor.settle_for_capture(native, cx));
        Ok(())
    })?;
    let mut before = app.update(|app| {
        app.update_window(window.into(), |_, native, cx| {
            native.draw(cx).clear(cx);
            native.render_to_image()
        })
    })??;
    let unchecked = before.clone();
    for cycle in 0..6 {
        let checked = cycle % 2 == 0;
        step(app, window, |workspace, native, cx| {
            native_key(workspace, "s", native, cx)
        })?;
        observe_publication(app, window, "stationary Git checkbox and buttons", |workspace| {
            workspace.plugins.surface.native().is_some_and(|panel| {
                panel.focus() == "work-files"
                    && panel.list_navigation("work-files").is_some_and(|nav| nav.0.as_deref() == Some("unstaged:test.txt"))
                    && panel.frame().panes.iter().any(|pane| matches!(&pane.content,
                        Content::List { rows, .. } if pane.id == "work-files"
                            && rows.iter().enumerate().filter(|(_, row)| row.id == "unstaged:test.txt" || row.id == "group:unstaged")
                                .all(|(index, row)| panel.frame().row(&pane.id, index, row).checkbox == Some(if checked { CheckState::Checked } else { CheckState::Unchecked }))))
                    && panel.frame().panes.iter().any(|pane| matches!(&pane.content,
                        Content::Buttons { items } if items.iter().any(|item| item.action == "commit" && item.disabled != checked)))
            })
        }).await?;
        let started = Instant::now();
        loop {
            let after = app.update(|app| {
                app.update_window(window.into(), |_, native, _| native.render_to_image())
            })??;
            let changed = regions.iter().all(|&(left, top, right, bottom)| {
                (top..bottom)
                    .any(|y| (left..right).any(|x| before.get_pixel(x, y) != after.get_pixel(x, y)))
            });
            let restored = checked
                || regions.iter().all(|&(left, top, right, bottom)| {
                    (top..bottom).all(|y| {
                        (left..right).all(|x| unchecked.get_pixel(x, y) == after.get_pixel(x, y))
                    })
                });
            if changed && restored {
                eprintln!(
                    "Git checkbox {cycle}: accepted-to-readback upper bound {:?}",
                    started.elapsed()
                );
                before = after;
                break;
            }
            if started.elapsed() >= Duration::from_secs(2) {
                let directory = native_test::unified_ui_output()?;
                unchecked.save(directory.join("git-check-baseline.png"))?;
                after.save(directory.join("git-check-after.png"))?;
                anyhow::bail!(
                    "Git checkbox {cycle} did not repaint/restore without followup input; regions={regions:?}"
                );
            }
            app.background_executor()
                .timer(Duration::from_millis(5))
                .await;
        }
    }
    Ok(())
}

/// Observe the installed plugin's ordinary paint path, without calling cursor synchronization in the test.
async fn observe_native_cursor(
    app: &gpui::AsyncApp,
    window: gpui::WindowHandle<Workspace>,
    focus: &str,
    menu: bool,
) -> Result<crate::grid::workspace::viewport::CursorSpace> {
    use crate::grid::workspace::viewport::CursorSpace;
    use std::time::{Duration, Instant};

    let deadline = Instant::now() + Duration::from_secs(5);
    let space = loop {
        let ready = app.update(|app| {
            window.update(app, |workspace, native, cx| -> Result<_> {
                let panel = workspace.plugins.surface.native().context("native cursor panel")?;
                ensure!(panel.focus() == focus && panel.frame().menu.is_some() == menu);
                let Some(viewport) = panel.cursor_viewport(workspace.metrics) else { return Ok(None); };
                let Some((x, y, _, _, visible)) = workspace.plugin_caret() else { return Ok(None); };
                let Some(space) = workspace.last_cursor_space else { return Ok(None); };
                ensure!(space != CursorSpace::PluginInput,
                    "native {focus} cursor still uses the legacy one-line plugin input coordinate space");
                // A published focus can precede its next paint; observe the new owner only after
                // the production animation path has adopted that pane's retained text layer.
                if space != CursorSpace::NativePlugin(viewport.panel.entity_id()) { return Ok(None); }
                if !visible { return Ok(None); }
                let (body, area, clip) = workspace.plugin_cursor_panel().context("native cursor owner")?;
                ensure!(body.entity_id() == viewport.panel.entity_id() && area == viewport.area
                    && clip == Some(viewport.clip),
                    "native caret effects must use its actually painted layer and viewport");
                let point = workspace.metrics.at(x, y);
                ensure!(viewport.clip.contains(&point),
                    "native {focus} cursor escaped its visible viewport");
                // A passive warning may deliberately cover this cell. Wait for normal dismissal
                // instead of testing pixels belonging to the toast or dismissing it in the test.
                if workspace.notification_layer(cx).is_some_and(|layer| layer.bounds.contains(&point)) {
                    return Ok(None);
                }
                // Avoid the idle blink hiding a valid cursor during a pixel assertion.
                workspace.cursor.update(cx, |cursor, cx| cursor.activity(native, cx));
                Ok(Some(space))
            })
        })??;
        if let Some(space) = ready {
            break space;
        }
        if Instant::now() >= deadline {
            let diagnostic = app.update(|app| {
                window.update(app, |workspace, _, _| {
                    format!(
                        "space={:?} viewport={:?} caret={:?} focused={}",
                        workspace.last_cursor_space.map(|space| match space {
                            CursorSpace::NativePlugin(id) => Some(id),
                            _ => None,
                        }),
                        workspace
                            .plugins
                            .surface
                            .native()
                            .and_then(|panel| panel.cursor_viewport(workspace.metrics))
                            .map(|viewport| viewport.panel.entity_id()),
                        workspace.plugin_caret(),
                        workspace.plugins.surface.focused
                    )
                })
            })?;
            anyhow::bail!("native {focus} cursor did not become visible: {diagnostic}");
        }
        app.background_executor()
            .timer(Duration::from_millis(5))
            .await;
    };

    // Settle the same shared animation used by the editor, then inspect its narrow leading cell.
    app.background_executor()
        .timer(Duration::from_millis(350))
        .await;
    let (point, metrics, scale) = app.update(|app| {
        window.update(app, |workspace, native, _| -> Result<_> {
            let (x, y, _, _, visible) = workspace.plugin_caret().context("painted native caret")?;
            ensure!(visible);
            Ok((
                workspace.metrics.at(x, y),
                workspace.metrics,
                native.scale_factor(),
            ))
        })
    })??;
    app.update(|app| {
        app.update_window(window.into(), |_, native, app| -> Result<()> {
            native.draw(app).clear(app);
            let image = native.render_to_image()?;
            let left = (f32::from(point.x) * scale).floor().max(0.) as u32;
            let top = ((f32::from(point.y) + metrics.lh * 0.25) * scale)
                .floor()
                .max(0.) as u32;
            let right = (left + (metrics.cw * scale * 0.6).ceil() as u32).min(image.width());
            let bottom = (top + (metrics.lh * scale * 0.5).ceil() as u32).min(image.height());
            let cursor_painted = (left..right).any(|x| (top..bottom).any(|y| {
                    let pixel = image.get_pixel(x, y);
                    i16::from(pixel[1]) - i16::from(pixel[0]) > 25
                        && i16::from(pixel[1]) - i16::from(pixel[2]) > 10
                }));
            if !cursor_painted {
                let directory = native_test::unified_ui_output()?;
                image.save(directory.join(format!("cursor-{focus}-{menu}.png")))?;
                eprintln!("Cursor sample bounds {left},{top}..{right},{bottom}; scale={scale}, point={point:?}");
            }
            ensure!(cursor_painted,
                "shared cursor did not paint at the native {focus} anchor (menu={menu})"
            );
            Ok(())
        })
    })??;
    Ok(space)
}

/// Wait until the guest acknowledges `selected` in `pane_id`, rather than only local cursor movement.
/// Use this before a revision-bound follow-up action on a list with an `on_select` callback.
async fn observe_list_selection(
    app: &gpui::AsyncApp,
    window: gpui::WindowHandle<Workspace>,
    pane_id: &str,
    selected: &str,
) -> Result<()> {
    let result = observe_publication(
        app,
        window,
        &format!("{pane_id} selection {selected}"),
        |workspace| {
            workspace.plugins.surface.native().is_some_and(|panel| {
                panel
                    .list_navigation(pane_id)
                    .is_some_and(|navigation| navigation.0.as_deref() == Some(selected))
                    && panel.frame().panes.iter().any(|pane| {
                        pane.id == pane_id
                            && matches!(&pane.content, Content::List { selected: published, .. }
                        if published.as_deref() == Some(selected))
                    })
            })
        },
    )
    .await;
    if result.is_err() {
        app.update(|app| window.update(app, |workspace, _, _| {
            if let Some(panel) = workspace.plugins.surface.native() {
                eprintln!("Comparison grants {:?}; pane sources {:?}", workspace.plugins.view.comparison_bindings.keys(),
                    panel.snapshot_bindings().iter().map(|(pane, source)| (pane, source, panel.has_snapshot(pane, *source), panel.pane_text(pane).map(str::len))).collect::<Vec<_>>());
                eprintln!("Runtime counters: {:?}; binding handles: {:?}; bound panes: {:?}",
                    workspace.plugins.view.runtime_status, workspace.plugins.view.document_bindings.keys(),
                    panel.document_bindings().iter().map(|(pane, handle)| (pane, handle, panel.bound_document(pane, *handle))).collect::<Vec<_>>());
                let published = panel.frame().panes.iter().find(|pane| pane.id == pane_id).and_then(|pane| {
                    if let Content::List { selected, .. } = &pane.content { Some(selected) } else { None }
                });
                eprintln!("selection failure: focus={} local={:?} guest={published:?} runtime={:?} logs={:?}",
                    panel.focus(), panel.list_navigation(pane_id), workspace.plugins.view.runtime_status, workspace.plugins.view.logs);
            }
        }))?;
    }
    result
}

/// Observe production subscriptions without helping them reconcile Session or repaint the UI.
async fn observe_publication(
    app: &gpui::AsyncApp,
    window: gpui::WindowHandle<Workspace>,
    what: &str,
    ready: impl Fn(&Workspace) -> bool,
) -> Result<()> {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    loop {
        if app.update(|app| window.update(app, |workspace, _, _| ready(workspace)))? {
            return Ok(());
        }
        if std::time::Instant::now() >= deadline {
            app.update(|app| window.update(app, |workspace, _, _| {
                if let Some(panel) = workspace.plugins.surface.native() {
                    let panes = panel.frame().panes.iter().map(|pane| match &pane.content {
                        Content::Text { document } => format!("{}: doc={} path={:?} bytes={} retained={}", pane.id, document.id, document.path, document.text.len(), document.retain_content),
                        Content::List { rows, selected, .. } => format!("{}: first={:?} selected={selected:?}", pane.id, rows.first().map(|row| &row.id)),
                        _ => pane.id.clone(),
                    }).collect::<Vec<_>>();
                    eprintln!("publication timeout {what}: focus={} frame_focus={:?} panes={panes:?} runtime={:?}", panel.focus(), panel.frame().focus, workspace.plugins.view.runtime_status);
                } else {
                    let plugins = &workspace.plugins;
                    eprintln!("no panel for {what}, pending={:?}, feedback={:?}, message={}, runtime={:?}, logs={:?}",
                        plugins.pending_native_open, workspace.notifications.latest().map(|toast| toast.message()), plugins.view.message,
                        plugins.view.runtime_status, plugins.view.logs);
                }
            }))?;
            anyhow::bail!("Timed out observing {what}");
        }
        app.background_executor()
            .timer(std::time::Duration::from_millis(5))
            .await;
    }
}

/// Verify the installed ZIP's file paths, colored names, separate annotations and graphical checkboxes.
async fn observe_file_row(
    app: &gpui::AsyncApp,
    window: gpui::WindowHandle<Workspace>,
    pane_id: &str,
    row_id: &str,
) -> Result<()> {
    use crate::ui::components::{
        grid_checkbox::{CheckState, GridCheckbox},
        grid_file_row::{FileStatus, name_ink},
    };
    use nanobug_plugin_sdk::panel::CheckState as State;

    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    loop {
        let observed = app.update(|app| {
            window.update(app, |workspace, _, cx| -> Result<_> {
                let panel = workspace
                    .plugins
                    .surface
                    .native()
                    .context("native file tree")?;
                let pane = panel
                    .frame()
                    .panes
                    .iter()
                    .find(|pane| pane.id == pane_id)
                    .context("file pane")?;
                let Content::List { rows, .. } = &pane.content else {
                    anyhow::bail!("file pane must remain a native list");
                };
                let (index, row) = rows
                    .iter()
                    .enumerate()
                    .find(|(_, row)| row.id == row_id)
                    .with_context(|| format!("file row {row_id}"))?;
                let row = panel.frame().row(pane_id, index, row);
                let metadata = row
                    .file
                    .as_ref()
                    .context("installed Git ZIP omitted semantic file metadata")?;
                ensure!(
                    metadata.path == "test.txt",
                    "unexpected semantic path: {}",
                    metadata.path
                );
                let status = if pane_id == "files" {
                    FileStatus::Added
                } else {
                    FileStatus::Modified
                };
                ensure!(
                    row.file_status == Some(status),
                    "unexpected status for {row_id}: {:?}",
                    row.file_status
                );
                ensure!(row.checked.is_none());
                ensure!(row.checkbox.is_some() == (pane_id == "work-files"));
                let expected_check = row.checkbox.map(|state| GridCheckbox {
                    enabled: !row.disabled,
                    state: match state {
                        State::Checked => CheckState::Checked,
                        State::Unchecked => CheckState::Unchecked,
                        State::Mixed => CheckState::Mixed,
                    },
                });
                let first = panel
                    .list_navigation(pane_id)
                    .context("file navigation")?
                    .1
                    .floor() as usize;
                let Some(offset) = index.checked_sub(first) else {
                    return Ok(None);
                };
                let Some(list) = panel.rendered_list(pane_id, cx) else {
                    return Ok(None);
                };
                let ink = list.first_label_ink(offset);
                let check = list.row_checkbox(offset);
                let labels = list.row_labels(offset);
                let decoration = &metadata.decoration;
                let matches = |label: &str, full: &str| {
                    label == full
                        || label
                            .strip_suffix('…')
                            .is_some_and(|prefix| full.starts_with(prefix))
                };
                // A guest response can arrive before its new marks reach the retained layer.
                let ready = ink == Some(name_ink(Some(status), 0))
                    && check == expected_check
                    && labels.len()
                        == 1 + usize::from(!decoration.is_empty()) + usize::from(row.current)
                    && matches(&labels[0], "test.txt")
                    && (decoration.is_empty() || matches(&labels[1], decoration))
                    && (!row.current || labels.last().is_some_and(|label| label == "●"));
                Ok(Some((
                    ready,
                    labels,
                    ink,
                    check,
                    decoration.clone(),
                    expected_check,
                )))
            })
        })??;
        if matches!(observed, Some((true, ..))) {
            return Ok(());
        }
        ensure!(
            std::time::Instant::now() < deadline,
            "file row {pane_id}/{row_id} did not paint separate semantic labels: {observed:?}"
        );
        app.background_executor()
            .timer(std::time::Duration::from_millis(5))
            .await;
    }
}

/// Observe the actual Leader popup so mapped commands cannot execute through an invisible prefix.
async fn observe_leader_labels(
    app: &gpui::AsyncApp,
    window: gpui::WindowHandle<Workspace>,
    expected: &[&str],
) -> Result<()> {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    loop {
        let labels = app.update(|app| {
            window.update(app, |workspace, _, cx| {
                workspace.sequence_hint_area().map(|area| {
                    (0..area.h)
                        .flat_map(|row| workspace.popup_panel.read(cx).row_labels(row))
                        .collect::<Vec<_>>()
                })
            })
        })?;
        if labels.as_ref().is_some_and(|labels| {
            expected
                .iter()
                .all(|expected| labels.iter().any(|label| label == expected))
        }) {
            return Ok(());
        }
        // A smaller editor viewport can place plugin bindings on a later page.
        // Page only a visible hint so a missing popup never scrolls the editor.
        if labels.is_some() {
            step(app, window, |workspace, _, cx| {
                workspace.page_sequence_hint(1, cx);
                Ok(())
            })?;
        }
        ensure!(
            std::time::Instant::now() < deadline,
            "mapped Leader hint missing {expected:?}: {labels:?}"
        );
        app.background_executor()
            .timer(std::time::Duration::from_millis(12))
            .await;
    }
}

/// Verify author/time survived real native painting when refs contain a much longer branch name.
async fn observe_history_columns(
    app: &gpui::AsyncApp,
    window: gpui::WindowHandle<Workspace>,
) -> Result<()> {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    loop {
        let labels = app.update(|app| {
            window.update(app, |workspace, _, cx| {
                workspace
                    .plugins
                    .surface
                    .native()
                    .and_then(|panel| panel.rendered_list("history", cx))
                    .map(|list| list.row_labels(0))
            })
        })?;
        if let Some(labels) = labels.as_ref().filter(|labels| labels.len() == 5) {
            ensure!(
                labels[1].ends_with('…'),
                "a long commit subject must show an overflow ellipsis: {labels:?}"
            );
            ensure!(
                labels[3].starts_with("Native") && labels[4].starts_with("20"),
                "history author/time were clipped by refs: {labels:?}"
            );
            return Ok(());
        }
        ensure!(
            std::time::Instant::now() < deadline,
            "History did not paint five independently clipped fields: {labels:?}"
        );
        app.background_executor()
            .timer(std::time::Duration::from_millis(5))
            .await;
    }
}

/// Observe the five metadata headings in the actual retained native paint for the named list.
async fn observe_history_header(
    app: &gpui::AsyncApp,
    window: gpui::WindowHandle<Workspace>,
    pane: &str,
) -> Result<()> {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    loop {
        let labels = app.update(|app| {
            window.update(app, |workspace, _, cx| {
                workspace
                    .plugins
                    .surface
                    .native()
                    .and_then(|panel| panel.rendered_header_labels(pane, cx))
            })
        })?;
        if let Some(labels) = labels.as_ref().filter(|labels| labels.len() == 5) {
            ensure!(
                labels == &["哈希", "提交描述", "标签", "提交者", "提交时间"],
                "the historical list heading must survive expansion: {labels:?}"
            );
            return Ok(());
        }
        ensure!(
            std::time::Instant::now() < deadline,
            "No painted five-column heading for {pane}: {labels:?}"
        );
        app.background_executor()
            .timer(std::time::Duration::from_millis(5))
            .await;
    }
}

/// With no files marked the commit activity starts on the list. Escape moves to its draft.
async fn return_to_commit_message(
    app: &gpui::AsyncApp,
    window: gpui::WindowHandle<Workspace>,
) -> Result<()> {
    until(app, window, "pending files above commit message", |ws| {
        Ok(ws
            .plugins
            .surface
            .native()
            .is_some_and(|panel| panel.focus() == "work-files")
            && verify_sidebar_windows(ws, "commit").is_ok())
    })
    .await?;
    step(app, window, |ws, native, cx| {
        native_key(ws, "escape", native, cx)
    })
}

/// Verify only the visible sidebar of the selected activity, including the draft footer.
fn verify_sidebar_windows(workspace: &Workspace, expanded: &str) -> Result<()> {
    let panel = workspace
        .plugins
        .surface
        .native()
        .context("native sidebar")?;
    if expanded == "commit" {
        ensure!(panel.frame().activity_command.as_deref() == Some("commit-files"));
        ensure!(
            ["tags", "local", "remote", "history"]
                .iter()
                .all(|id| panel.pane_area(id).is_none())
        );
        let files = panel.pane_area("work-files").context("pending files")?;
        let area = panel.pane_area("commit").context("commit message")?;
        ensure!(files.x == area.x && files.w == area.w && files.y + files.h == area.y);
        let footer = panel
            .pane_area("commit-buttons")
            .context("commit buttons")?;
        ensure!(
            footer.x > area.x
                && footer.x + footer.w < area.x + area.w
                && footer.y > area.y
                && footer.y + footer.h < area.y + area.h,
            "commit buttons must be inside their owning border"
        );
        if panel.focus() == "commit" {
            let viewport = panel
                .cursor_viewport(workspace.metrics)
                .context("draft viewport")?;
            ensure!(
                viewport.area.y + viewport.area.h <= footer.y,
                "draft scrolling and caret must exclude the fixed buttons"
            );
        }
        return Ok(());
    }
    ensure!(panel.frame().activity_command.as_deref() == Some("open"));
    ensure!(
        ["commit", "work-files", "commit-buttons"]
            .iter()
            .all(|id| panel.pane_area(id).is_none())
    );
    let compact_rows = 2 * 6;
    let remaining = workspace
        .plugin_surface_area()
        .context("sidebar outer area")?
        .h
        .saturating_sub(compact_rows);
    let mut previous: Option<crate::grid::render::Rect> = None;
    for id in ["tags", "local", "remote"] {
        let area = panel
            .pane_area(id)
            .with_context(|| format!("sidebar {id}"))?;
        if let Some(previous) = previous {
            ensure!(
                previous.x == area.x && previous.w == area.w && previous.y + previous.h == area.y,
                "stacked sidebar windows must share grid seams; their outlines provide the visible spacing"
            );
        }
        previous = Some(area);
        let body = crate::grid::windows::editor::EditorWindow::body(
            panel.editor_area(id).context("sidebar content area")?,
        );
        if id == expanded {
            ensure!(
                area.h == remaining && body.h > 0,
                "expanded {id} must use the remaining {remaining} rows: {area:?}"
            );
        } else {
            ensure!(
                body.h == 4,
                "compact {id} must keep four content rows outside borders and actions: {area:?}"
            );
        }
    }
    Ok(())
}

/// Use the visible title or collapsed bottom border without relocating the retained draft cursor.
fn click_collapsed_section(
    workspace: &mut Workspace,
    id: &str,
    bottom_border: bool,
    native: &mut gpui::Window,
    cx: &mut gpui::Context<Workspace>,
) -> Result<()> {
    let area = workspace
        .plugins
        .surface
        .native()
        .context("native sidebar")?
        .pane_area(id)
        .context("collapsed sidebar bounds")?;
    let row = area.y
        + if bottom_border {
            area.h.saturating_sub(1)
        } else {
            0
        };
    let position = workspace.metrics.at(area.x as f32 + 2.5, row as f32 + 0.5);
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
    let panel = workspace
        .plugins
        .surface
        .native()
        .context("focused sidebar")?;
    ensure!(panel.focus() == id, "border click must focus {id}");
    Ok(())
}

/// Details occupy the history frame below the summary, including the former graph and footer.
fn verify_nested_history(
    workspace: &Workspace,
    previous_outer: crate::grid::render::Rect,
) -> Result<()> {
    let panel = workspace
        .plugins
        .surface
        .native()
        .context("native detail panel")?;
    let frames = panel.frame_areas();
    let outer = frames
        .iter()
        .find(|(title, _)| title == "提交历史")
        .context("history window frame")?
        .1;
    ensure!(
        frames.iter().all(|(title, _)| title != "提交详情"),
        "detail panes must not add a second enclosing frame"
    );
    ensure!(
        outer == previous_outer,
        "Enter must preserve the original history window bounds"
    );
    let summary = panel
        .pane_area("history-summary")
        .context("current commit row")?;
    let summary_top = panel
        .pane_area("history-tools")
        .map_or(outer.y + 1, |tools| tools.y + tools.h);
    ensure!(
        summary.h == 2 && summary.y == summary_top,
        "history summary {summary:?}, expected top {summary_top}"
    );
    ensure!(
        summary.x == outer.x + 1 && summary.w + 2 == outer.w,
        "history content must sit half a cell from the border centerlines"
    );
    ensure!(panel.pane_area("history-next").is_none());
    let detail_bottom = outer.y + outer.h - 1;
    let area = |id| {
        panel
            .pane_area(id)
            .with_context(|| format!("detail pane {id}"))
    };
    let files = area("files")?;
    let message = area("message")?;
    let new = area("new")?;
    let old = area("old")?;
    for part in [files, message, new, old] {
        ensure!(
            part.w > 0
                && part.h > 0
                && part.x > outer.x
                && part.y >= summary.y + summary.h
                && part.x + part.w < outer.x + outer.w
                && part.y + part.h <= detail_bottom,
            "detail content must stay directly inside the history window: {outer:?} / {part:?}"
        );
    }
    ensure!(files.x == message.x && files.w == message.w && files.y + files.h == message.y);
    ensure!(
        files.x == summary.x
            && files.y == summary.y + summary.h
            && files.y == new.y
            && files.x + files.w + 1 == new.x
            && message.y + message.h == new.y + new.h
            && new.y + new.h == detail_bottom,
        "details must reach the left and bottom edges of the history content"
    );
    ensure!(
        new.y == old.y
            && new.h == old.h
            && new.x + new.w + 1 == old.x
            && new.w.abs_diff(old.w) <= 1,
        "history comparison sides must share the remaining width around a one-column gap"
    );
    ensure!(
        files.w < new.w,
        "the file/message column must be narrower than either comparison editor"
    );
    Ok(())
}

/// Move twice without waiting between keys. The draft's delayed on_focus reply must
/// preserve the second move before the next action captures the published revision.
async fn cross_commit_draft(
    app: &gpui::AsyncApp,
    window: gpui::WindowHandle<Workspace>,
    destination: &str,
    key: &'static str,
) -> Result<()> {
    let revision = step(app, window, |workspace, native, cx| {
        let revision = workspace
            .plugins
            .surface
            .native()
            .context("sidebar")?
            .frame()
            .focus_revision;
        for expected in ["commit", destination] {
            native_key(workspace, key, native, cx)?;
            let panel = workspace
                .plugins
                .surface
                .native()
                .context("commit sidebar")?;
            ensure!(
                panel.focus() == expected,
                "{key} reached {} instead of {expected}",
                panel.focus()
            );
        }
        Ok(revision)
    })?;
    until(
        app,
        window,
        "sidebar focus after draft reply",
        |workspace| {
            Ok(workspace.plugins.surface.native().is_some_and(|panel| {
                panel.focus() == destination && panel.frame().focus_revision > revision
            }))
        },
    )
    .await
}

/// Activate the selected file once the plugin has published its preview for this row.
async fn enter_work_preview(
    app: &gpui::AsyncApp,
    window: gpui::WindowHandle<Workspace>,
    row: &str,
) -> Result<()> {
    until(app, window, "selected working file preview", |workspace| {
        Ok(workspace.plugins.surface.native().is_some_and(|panel| {
            panel.focus() == "work-files"
                && panel.frame().panes.iter().any(|pane| pane.id == "work-files"
                    && matches!(&pane.content, Content::List { selected, .. } if selected.as_deref() == Some(row)))
                && panel.frame().panes.iter().any(|pane| pane.id == "new"
                    && matches!(&pane.content, Content::Text { document } if document.snapshot.is_some() || !document.text.is_empty()))
        }) && workspace.plugins.view.runtime_status.values().all(|runtime| runtime.pending == 0))
    }).await?;
    step(app, window, |workspace, native, cx| {
        native_key(workspace, "enter", native, cx)
    })
}

/// Navigate visible native panes with their normal key sequence without mutating focus state.
fn focus_with_ctrl_keys(
    workspace: &mut Workspace,
    pane: &str,
    key: &'static str,
    native: &mut gpui::Window,
    cx: &mut gpui::Context<Workspace>,
) -> Result<()> {
    for _ in 0..2 {
        if workspace
            .plugins
            .surface
            .native()
            .is_some_and(|panel| panel.focus() == pane)
        {
            return Ok(());
        }
        native_key(workspace, key, native, cx)?;
    }
    let current = workspace
        .plugins
        .surface
        .native()
        .context("native panel")?
        .focus();
    ensure!(current == pane, "{key} reached {current} instead of {pane}");
    Ok(())
}

/// Select a published menu command using the native menu's ordinary j/Enter keys.
fn activate_menu(
    workspace: &mut Workspace,
    action: &str,
    native: &mut gpui::Window,
    cx: &mut gpui::Context<Workspace>,
) -> Result<()> {
    activate_menu_matching(workspace, |item| item.action == action, native, cx)
}

/// Match the displayed target, not just shared menu action names such as branch-execute.
fn activate_menu_matching(
    workspace: &mut Workspace,
    predicate: impl FnMut(&nanobug_plugin_sdk::panel::MenuItem) -> bool,
    native: &mut gpui::Window,
    cx: &mut gpui::Context<Workspace>,
) -> Result<()> {
    let index = workspace
        .plugins
        .surface
        .native()
        .and_then(|panel| panel.frame().menu.as_ref())
        .and_then(|menu| menu.items.iter().position(predicate))
        .context("native menu action")?;
    for _ in 0..index {
        native_key(workspace, "j", native, cx)?;
    }
    native_key(workspace, "enter", native, cx)
}

/// Exercise the same clipboard and native key dispatch as every other window.
fn native_clipboard(
    workspace: &mut Workspace,
    text: &str,
    key: &'static str,
    window: &mut gpui::Window,
    cx: &mut gpui::Context<Workspace>,
) -> Result<()> {
    cx.write_to_clipboard(gpui::ClipboardItem::new_string(text.to_owned()));
    native_key(workspace, key, window, cx)
}

/// Use the ordinary native key route, including mode changes and first-key IME synchronization.
pub(super) fn native_key(
    workspace: &mut Workspace,
    key: &'static str,
    window: &mut gpui::Window,
    cx: &mut gpui::Context<Workspace>,
) -> Result<()> {
    workspace.key_down(
        &KeyDownEvent {
            keystroke: Keystroke::parse(key)?,
            is_held: false,
            prefer_character_input: false,
        },
        window,
        cx,
    );
    Ok(())
}

/// Include the published scene on failure so native/guest contract regressions are diagnosable.
async fn until(
    app: &gpui::AsyncApp,
    window: gpui::WindowHandle<Workspace>,
    what: &str,
    mut ready: impl FnMut(&mut Workspace) -> Result<bool>,
) -> Result<()> {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    let result = loop {
        // Observe the production subscriber; polling must not pull or publish Session data.
        if app.update(|app| window.update(app, |workspace, _, _| ready(workspace)))?? {
            break Ok(());
        }
        if std::time::Instant::now() >= deadline {
            break Err(anyhow::anyhow!("Timed out waiting for {what}"));
        }
        app.background_executor()
            .timer(std::time::Duration::from_millis(5))
            .await;
    };
    if result.is_err() {
        step(app, window, |workspace, _, _| {
            eprintln!(
                "Modules: {:?}; logs: {:?}; message: {}",
                workspace.plugins.view.modules,
                workspace.plugins.view.logs,
                workspace.plugins.view.message
            );
            eprintln!(
                "Published panels: {:?}; runtime: {:?}",
                workspace
                    .plugins
                    .view
                    .surfaces
                    .values()
                    .map(|surface| (
                        surface.generation,
                        surface.revision,
                        surface.frame.panel.as_ref().map(|panel| (
                            &panel.id,
                            panel.closed,
                            &panel.focus,
                            panel.revision
                        ))
                    ))
                    .collect::<Vec<_>>(),
                workspace.plugins.view.runtime_status
            );
            if let Some(panel) = workspace.plugins.surface.native() {
                eprintln!(
                    "Runtime counters: {:?}; binding handles: {:?}; bound panes: {:?}",
                    workspace.plugins.view.runtime_status,
                    workspace.plugins.view.document_bindings.keys(),
                    panel
                        .document_bindings()
                        .iter()
                        .map(|(pane, handle)| (pane, handle, panel.bound_document(pane, *handle)))
                        .collect::<Vec<_>>()
                );
                eprintln!(
                    "Native focus {}: {}",
                    panel.focus(),
                    serde_json::to_string(panel.frame())?
                );
            }
            Ok(())
        })?;
    }
    result?;
    observe_native_hit_frame(app, window)
        .await
        .with_context(|| format!("painted layout after {what}"))
}

/// Pointer fixtures target the actual displayed layout, never a merely accepted replacement.
/// This observation does not synchronize data, force a draw or send a compensating input.
async fn observe_native_hit_frame(
    app: &gpui::AsyncApp,
    window: gpui::WindowHandle<Workspace>,
) -> Result<()> {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    loop {
        let ready = app.update(|app| {
            window.update(app, |workspace, _, cx| {
                workspace.plugin_surface_area().is_none_or(|area| {
                    workspace.plugins.surface.native().is_none()
                        || workspace.plugins.surface.native_hits_current(
                            area,
                            workspace.metrics,
                            cx,
                        )
                })
            })
        })?;
        if ready {
            return Ok(());
        }
        if std::time::Instant::now() >= deadline {
            let detail = app.update(|app| {
                window.update(app, |workspace, _, cx| {
                    workspace.plugin_surface_area().map(|area| {
                        workspace
                            .plugins
                            .surface
                            .native_hit_diagnostic(area, workspace.metrics, cx)
                    })
                })
            })?;
            anyhow::bail!("native pointer layout was not painted: {detail:?}");
        }
        app.background_executor()
            .timer(std::time::Duration::from_millis(5))
            .await;
    }
}
