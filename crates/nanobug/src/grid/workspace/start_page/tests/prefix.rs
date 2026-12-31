//! The current recent-project row owns the pending navigation count and shortcuts.
use super::*;
use anyhow::Context as _;
use gpui::{AsyncApp, WindowHandle};

#[test]
#[ignore = "requires an isolated native Windows workspace"]
fn native_recent_shortcut_follows_only_the_original_project() -> Result<()> {
    with_recent_projects(async move |handle, app, recent| {
        let second = handle.update(app, |ws, w, cx| -> Result<_> {
            ws.execute_command(
                "keymap.edit",
                json!({"scope":"session","bindings":[
                    {"keys":"F8","modal":"recent","command":"project.remove_recent"},
                    {"keys":"F8 F9","modal":"recent","command":"project.remove_recent"}
                ]}),
                Call::user(Source::Menu),
                w,
                cx,
            )
            .into_ready()
            .unwrap()?;
            for (rows, index, timeout) in [(1., 1, false), (-1., 0, true)] {
                key(ws, "f8", w, cx)?;
                ensure!(ws.keymap.resolver.prefix().is_some());
                wheel(ws, 0.25, rows, w, cx);
                ensure!(selected(ws) == Some(recent[index].as_path()));
                if timeout {
                    ws.expire_registered_prefix(Instant::now() + Duration::from_secs(5), w, cx);
                } else {
                    key(ws, "f9", w, cx)?;
                }
                ensure!(
                    ws.remove_recent_project.is_none(),
                    "wheel retargeted the old shortcut"
                );
                ensure!(ws.keymap.resolver.prefix().is_none() && ws.sequence_hint_area().is_none());
            }
            key(ws, "f8", w, cx)?;
            wheel(ws, 0.75, 2., w, cx);
            wheel(ws, 0.25, -1., w, cx);
            key(ws, "f9", w, cx)?;
            ensure!(
                ws.remove_recent_project
                    .as_ref()
                    .is_some_and(|p| p.root == recent[0]),
                "preview or boundary scrolling cancelled the shortcut"
            );
            key(ws, "escape", w, cx)?;
            let area = ws.start_layout().unwrap().frame_area();
            Ok(
                StartPage::content_metrics(ws.metrics)
                    .at(area.x as f32 + 12.5, area.y as f32 + 4.5),
            )
        })??;
        for same_row in [false, true] {
            handle.update(app, |ws, w, cx| key(ws, "f8", w, cx))??;
            native_test::click(handle, app, second)?;
            handle.update(app, |ws, w, cx| -> Result<()> {
                ensure!(selected(ws) == Some(recent[1].as_path()));
                key(ws, "f9", w, cx)?;
                ensure!(
                    ws.remove_recent_project.is_some() == same_row,
                    "click did not respect the selected project (same_row={same_row})"
                );
                if same_row {
                    key(ws, "escape", w, cx)?;
                }
                ensure!(ws.recent_projects.roots == recent && !w.is_window_active());
                Ok(())
            })??;
        }
        Ok(())
    })
}

#[test]
#[ignore = "requires an isolated native Windows workspace"]
fn native_recent_double_click_rechecks_the_row_before_root_capture_filters_it() -> Result<()> {
    with_recent_projects(async move |handle, app, recent| {
        let position = handle.update(app, |ws, w, cx| -> Result<_> {
            key(ws, "/", w, cx)?;
            key(ws, "x", w, cx)?;
            ensure!(
                ws.pending_text_opening().is_some() && selected(ws) == Some(recent[0].as_path())
            );
            let area = ws.start_layout().unwrap().frame_area();
            Ok(
                StartPage::content_metrics(ws.metrics)
                    .at(area.x as f32 + 12.5, area.y as f32 + 4.5),
            )
        })??;
        native_test::click(handle, app, position)?;
        let unchanged = handle.update(app, |ws, _, _| {
            ws.accepts_native_text() && selected(ws) == Some(recent[1].as_path())
        })?;
        native_test::click_count(handle, app, position, 2)?;
        handle.update(app, |ws, w, cx| -> Result<()> {
            ensure!(
                ws.projects.active_project().is_none(),
                "double click opened a replacement row"
            );
            ensure!(unchanged, "first click selected a replacement row");
            ensure!(ws.recent_picker().and_then(|p| p.row_root(1)) == Some(recent[2].as_path()));
            // Replacing the same query keeps the newly drawn row under the pointer.
            key(ws, "ctrl-a", w, cx)?;
            key(ws, "x", w, cx)?;
            ensure!(ws.pending_text_opening().is_some());
            Ok(())
        })??;
        // A new double click on the newly drawn row can now open it.
        native_test::click(handle, app, position)?;
        native_test::click_count(handle, app, position, 2)?;
        ensure!(handle.update(app, |ws, _, _| {
            ws.projects
                .active_project()
                .is_some_and(|project| project.root == recent[2])
        })?);
        Ok(())
    })
}

fn with_recent_projects(
    test: impl AsyncFnOnce(WindowHandle<Workspace>, &mut AsyncApp, [PathBuf; 4]) -> Result<()> + 'static,
) -> Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path().canonicalize()?;
    let recent = ["base", "x项目-1", "x项目-2", "x项目-3"].map(|name| root.join(name));
    for dir in &recent {
        fs::create_dir(dir)?;
    }
    let options = recent_test_options(&root)?;
    native_test::run_async(
        root,
        options,
        |_| {},
        async move |handle, app| {
            let _keep = temp;
            native_test::prepare_project_layout(handle, app).await?;
            handle.update(app, |ws, w, cx| open_with_prefix(ws, &recent, w, cx))??;
            test(handle, app, recent).await
        },
    )
}

#[test]
#[ignore = "requires an isolated native Windows workspace"]
fn native_recent_count_stops_at_the_removal_confirmation() -> Result<()> {
    with_recent_projects(async move |handle, app, recent| {
        let cancel = handle.update(app, |ws, w, cx| -> Result<_> {
            ensure!(selected(ws) == Some(recent[0].as_path()));
            key(ws, "2", w, cx)?;
            key(ws, "d", w, cx)?;
            let area = ws.remove_recent_project_area().context("removal prompt")?;
            let y = area.y + area.h - 1;
            let x = (area.x..area.x + area.w)
                .find(|&x| {
                    RemoveProject::click_choice(area, (x, y), &ws.spacing, ws.removal_keys())
                        == Some(false)
                })
                .context("cancel button")?;
            Ok(ws.metrics.at(x as f32 + 0.5, y as f32 + 0.5))
        })??;
        native_test::click(handle, app, cancel)?;
        handle.update(app, |ws, w, cx| -> Result<()> {
            ensure!(ws.remove_recent_project.is_none() && ws.recent_projects.roots == recent);
            key(ws, "j", w, cx)?;
            ensure!(
                selected(ws) == Some(recent[1].as_path()),
                "the count survived a cancelled removal"
            );
            for stroke in ["2", "d", "escape", "j"] {
                key(ws, stroke, w, cx)?;
            }
            ensure!(selected(ws) == Some(recent[2].as_path()));
            key(ws, "k", w, cx)?;
            key(ws, "2", w, cx)?;
            key(ws, "j", w, cx)?;
            ensure!(selected(ws) == Some(recent[3].as_path()));
            ensure!(!w.is_window_active());
            Ok(())
        })?
    })
}

#[test]
#[ignore = "requires an isolated native Windows workspace"]
fn native_recent_count_belongs_only_to_the_current_navigation() -> Result<()> {
    with_recent_projects(async move |handle, app, recent| {
        let same_row = handle.update(app, |ws, w, cx| -> Result<_> {
            let user = Call::user(Source::Menu);
            ws.execute_command(
                "keymap.edit",
                json!({"scope":"session","binding":{
                    "keys":"F8 F9","command":"project.recent_down","modal":"recent","timeout_ms":4000
                }}),
                user.clone(),
                w,
                cx,
            )
            .into_ready()
            .unwrap()?;
            for action in [
                "complete", "boundary", "change", "invalid", "timeout", "palette", "tab", "cancel",
            ] {
                ws.execute_command(
                    "project.recent_select",
                    json!({"index":0}),
                    user.clone(),
                    w,
                    cx,
                )
                .into_ready()
                .unwrap()?;
                key(ws, "2", w, cx)?;
                match action {
                    "palette" => {
                        ws.execute_command("palette.open", json!({}), user.clone(), w, cx)
                            .into_ready()
                            .unwrap()?;
                        ensure!(ws.palette.is_some());
                        key(ws, "escape", w, cx)?;
                    }
                    "tab" => {
                        for index in [0, 1] {
                            ws.execute_command(
                                "project.select",
                                json!({"index":index}),
                                user.clone(),
                                w,
                                cx,
                            )
                            .into_ready()
                            .unwrap()?;
                            ensure!(ws.projects.selected == index);
                        }
                    }
                    _ => {
                        key(ws, "f8", w, cx)?;
                        ensure!(ws.keymap.resolver.prefix().is_some());
                        match action {
                            "complete" => key(ws, "f9", w, cx)?,
                            "boundary" => {
                                wheel(ws, 0.25, -1., w, cx);
                                ensure!(ws.keymap.resolver.prefix().is_some());
                                key(ws, "f9", w, cx)?;
                            }
                            "change" => {
                                wheel(ws, 0.25, 1., w, cx);
                                ensure!(selected(ws) == Some(recent[1].as_path()));
                            }
                            "invalid" => key(ws, "f10", w, cx)?,
                            "timeout" => {
                                ws.expire_registered_prefix(
                                    Instant::now() + Duration::from_secs(5),
                                    w,
                                    cx,
                                );
                            }
                            "cancel" => key(ws, "escape", w, cx)?,
                            _ => unreachable!(),
                        }
                    }
                }
                ensure!(
                    ws.shortcut_modal() == Some("recent") && ws.keymap.resolver.prefix().is_none()
                );
                if matches!(action, "complete" | "boundary") {
                    ensure!(
                        selected(ws) == Some(recent[2].as_path()),
                        "the count was lost on {action}"
                    );
                } else {
                    key(ws, "j", w, cx)?;
                    let next = if action == "change" { 2 } else { 1 };
                    ensure!(
                        selected(ws) == Some(recent[next].as_path()),
                        "the count survived {action}"
                    );
                }
            }
            key(ws, "2", w, cx)?;
            key(ws, "f8", w, cx)?;
            let area = ws.start_layout().unwrap().frame_area();
            Ok(StartPage::content_metrics(ws.metrics)
                .at(area.x as f32 + 12.5, area.y as f32 + 4.5))
        })??;
        native_test::click(handle, app, same_row)?;
        ensure!(handle.update(app, |ws, _, _| selected(ws) == Some(recent[1].as_path()))?);
        native_test::wait_for_hint(handle, app).await?;
        let row = handle.update(app, |ws, _, _| {
            let area = ws.sequence_hint_area().unwrap();
            ws.metrics.at(area.x as f32 + 3.5, area.y as f32 + 1.5)
        })?;
        native_test::click(handle, app, row)?;
        handle.update(app, |ws, _, _| -> Result<()> {
            ensure!(
                selected(ws) == Some(recent[3].as_path()),
                "clicking a valid continuation lost the count"
            );
            Ok(())
        })?
    })
}
