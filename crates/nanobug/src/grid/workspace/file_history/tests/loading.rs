//! Exercise the real UI event loop while another process owns the history lock.
use super::{
    browser::{raw_click, rows},
    *,
};
use nanobug::file_history::{ChangeInput, ChangeSetInput};
use std::{
    path::Path,
    sync::mpsc,
    time::{Duration, Instant},
};

fn hold_lock(root: &Path) -> Result<mpsc::Sender<()>> {
    let file = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(root.join("history.lock"))?;
    file.lock()?;
    let (release, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = rx.recv_timeout(Duration::from_millis(1100));
        drop(file);
    });
    Ok(release)
}

async fn until(
    handle: WindowHandle<Workspace>,
    app: &mut AsyncApp,
    condition: impl Fn(&Workspace) -> bool,
) -> Result<()> {
    for _ in 0..200 {
        if handle.update(app, |ws, _, _| condition(ws))? {
            return Ok(());
        }
        app.background_executor()
            .timer(Duration::from_millis(10))
            .await;
    }
    anyhow::bail!("history did not reach the requested state")
}

#[test]
#[ignore = "requires Windows DirectWrite and DirectX"]
fn native_file_history_locked_queries_and_previews_discard_stale_results() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let project = temp.path().join("project");
    std::fs::create_dir_all(&project)?;
    let root = temp.path().join("history");
    let store = Arc::new(HistoryStore::open(&root)?);
    let mut changes = Vec::new();
    for (name, bytes) in [
        ("a.txt", b"old a".as_slice()),
        ("b.txt", b"old b"),
        ("c.txt", b"\xff"),
    ] {
        let path = project.join(name);
        std::fs::write(&path, format!("current {name}"))?;
        changes.push(ChangeInput::snapshot(path, bytes));
    }
    store.commit(ChangeSetInput {
        scope: project.clone(),
        source: HistorySource::FileOperation,
        label: Some("sample".into()),
        timestamp_ms: None,
        changes,
    })?;
    let options = Options::take(&mut vec!["--no-plugins".into()], temp.path())?;
    native_test::run_async(
        project,
        options,
        |_| {},
        async move |handle, app| {
            let _temp = temp;
            prepare_layout(handle, app).await?;
            let release = hold_lock(&root)?;
            handle.update(app, |ws, w, cx| -> Result<()> {
                ws.file_history.store = Some(store);
                let manager = ws
                    .projects
                    .active_mut()
                    .manager
                    .as_mut()
                    .context("manager")?;
                let root = manager.tree().root.clone();
                ensure!(manager.select_path(&root));
                let start = Instant::now();
                raw_key(ws, "alt-h", w, cx)?;
                ensure!(ws.file_history.window.is_some());
                raw_key(ws, "escape", w, cx)?;
                ensure!(
                    ws.file_history.window.is_none(),
                    "closing cannot wait for history"
                );
                ensure!(
                    start.elapsed() < Duration::from_millis(300),
                    "history open blocked for {:?}",
                    start.elapsed()
                );
                raw_key(ws, "alt-h", w, cx)?;
                raw_click(ws, "explorer", 1, 1, w, cx)?;
                raw_click(ws, "explorer", 0, 1, w, cx)?;
                raw_key(ws, "tab", w, cx)?;
                raw_key(ws, "/", w, cx)?;
                ensure!(ws.accepts_text_input(w, cx));
                ws.replace_text_in_range(None, "sample", w, cx);
                raw_key(ws, "enter", w, cx)?;
                ensure!(
                    start.elapsed() < Duration::from_millis(600),
                    "browse or filter waited on the lock"
                );
                Ok(())
            })??;
            drop(release);
            until(handle, app, |ws| rows(ws, "history").ok() == Some(1)).await?;
            let release = hold_lock(&root)?;
            handle.update(app, |ws, w, cx| -> Result<()> {
                let start = Instant::now();
                raw_key(ws, "enter", w, cx)?;
                ensure!(rows(ws, "changes")? == 3);
                raw_key(ws, "j", w, cx)?;
                raw_key(ws, "r", w, cx)?;
                ensure!(
                    ws.file_history
                        .window
                        .as_ref()
                        .unwrap()
                        .comparison()
                        .is_none()
                );
                raw_key(ws, "escape", w, cx)?;
                ensure!(rows(ws, "history")? == 1);
                raw_key(ws, "enter", w, cx)?;
                raw_key(ws, "j", w, cx)?;
                ensure!(
                    start.elapsed() < Duration::from_millis(500),
                    "comparison waited on the lock"
                );
                Ok(())
            })??;
            drop(release);
            until(handle, app, |ws| {
                ws.file_history
                    .window
                    .as_ref()
                    .and_then(|h| h.comparison())
                    .is_some_and(|c| c.path.ends_with("b.txt"))
            })
            .await?;
            handle.update(app, |ws, w, cx| -> Result<()> {
                let h = ws.file_history.window.as_ref().context("history")?;
                let detail = h.comparison().context("second preview")?;
                ensure!(detail.bytes.as_slice() == b"old b" && detail.current == b"current b.txt");
                ensure!(format!("{:?}", h.snapshot().layout).contains("b.txt"));
                raw_key(ws, "j", w, cx)?;
                ensure!(
                    ws.file_history
                        .window
                        .as_ref()
                        .unwrap()
                        .comparison()
                        .is_none(),
                    "previous preview retained"
                );
                Ok(())
            })??;
            app.background_executor()
                .timer(Duration::from_millis(150))
                .await;
            handle.update(app, |ws, w, cx| -> Result<()> {
                raw_key(ws, "r", w, cx)?;
                let h = ws.file_history.window.as_ref().context("history")?;
                ensure!(
                    h.comparison().is_none() && h.snapshot().menu.is_none(),
                    "failed preview exposed stale restore"
                );
                raw_key(ws, "escape", w, cx)?;
                ensure!(rows(ws, "history")? == 1);
                Ok(())
            })??;
            let release = hold_lock(&root)?;
            handle.update(app, |ws, w, cx| -> Result<()> {
                raw_key(ws, "enter", w, cx)?;
                ws.click_activity_for_test(0, w, cx)?;
                ensure!(ws.file_history.window.is_none());
                Ok(())
            })??;
            drop(release);
            app.background_executor()
                .timer(Duration::from_millis(150))
                .await;
            handle.update(app, |ws, _, _| ensure_closed(ws))?
        },
    )
}

fn ensure_closed(ws: &Workspace) -> Result<()> {
    ensure!(
        ws.file_history.window.is_none(),
        "late completion reopened the history"
    );
    Ok(())
}

#[test]
#[ignore = "requires Windows DirectWrite and DirectX"]
fn native_file_history_late_first_project_cannot_replace_second_project_target() -> Result<()> {
    use nanobug::file_history::Original;
    let temp = tempfile::tempdir()?;
    let a = temp.path().join("first");
    let b = temp.path().join("second");
    let locked = temp.path().join("locked");
    let make = |project: &Path, root: &Path, label: &str| -> Result<Arc<HistoryStore>> {
        std::fs::create_dir(project)?;
        let file = project.join("same.txt");
        std::fs::write(&file, format!("live {label}"))?;
        let store = Arc::new(HistoryStore::open(root)?);
        store.commit(ChangeSetInput {
            scope: project.to_owned(),
            source: HistorySource::FileOperation,
            label: Some(label.to_owned()),
            timestamp_ms: None,
            changes: vec![
                ChangeInput::snapshot(file, format!("after {label}").into_bytes())
                    .with_original(Original::Bytes(format!("before {label}").into_bytes())),
            ],
        })?;
        Ok(store)
    };
    let first = make(&a, &locked, "first")?;
    let second = make(&b, &temp.path().join("available"), "second")?;
    let old = a.join("same.txt");
    let live = b.join("same.txt");
    let options = Options::take(&mut vec!["--no-plugins".into()], temp.path())?;
    native_test::run_async(
        a,
        options,
        |_| {},
        async move |handle, app| {
            let _temp = temp;
            prepare_layout(handle, app).await?;
            handle.update(app, |ws, w, cx| -> Result<()> {
                ws.file_history.store = Some(first);
                let manager = ws
                    .projects
                    .active_mut()
                    .manager
                    .as_mut()
                    .context("manager")?;
                let root = manager.tree().root.clone();
                ensure!(manager.select_path(&root));
                press(ws, "alt-h", w, cx)?;
                ensure!(rows(ws, "history")? == 1);
                Ok(())
            })??;
            let release = hold_lock(&locked)?;
            handle.update(app, |ws, w, cx| raw_key(ws, "enter", w, cx))??;
            app.background_executor()
                .timer(Duration::from_millis(20))
                .await;
            let start = Instant::now();
            handle.update(app, |ws, w, cx| -> Result<()> {
                ws.file_history.store = Some(second);
                let (tab, _) = ws.projects.add(b, None);
                ensure!(ws.select_tab(tab, w, cx));
                let manager = ws
                    .projects
                    .active_mut()
                    .manager
                    .as_mut()
                    .context("manager")?;
                let root = manager.tree().root.clone();
                ensure!(manager.select_path(&root));
                raw_key(ws, "alt-h", w, cx)?;
                Ok(())
            })??;
            until(handle, app, |ws| rows(ws, "history").ok() == Some(1)).await?;
            handle.update(app, |ws, w, cx| raw_key(ws, "enter", w, cx))??;
            until(handle, app, |ws| {
                ws.file_history
                    .window
                    .as_ref()
                    .and_then(|h| h.comparison())
                    .is_some()
            })
            .await?;
            ensure!(
                start.elapsed() < Duration::from_millis(800),
                "old store blocked a different project"
            );
            drop(release);
            app.background_executor()
                .timer(Duration::from_millis(80))
                .await;
            handle.update(app, |ws, w, cx| -> Result<()> {
                let h = ws.file_history.window.as_ref().context("second project")?;
                let detail = h.comparison().context("second project comparison")?;
                ensure!(
                    detail.current == b"live second" && detail.bytes.as_slice() == b"after second"
                );
                ensure!(super::super::actions::same_path(&detail.path, &live));
                let frame = h.snapshot();
                for (id, text) in [("current", "before second"), ("snapshot", "after second")] {
                    let pane = frame
                        .panes
                        .iter()
                        .find(|p| p.id == id)
                        .context("diff side")?;
                    let nanobug_plugin_sdk::panel::Content::Text { document } = &pane.content
                    else {
                        anyhow::bail!("missing diff")
                    };
                    ensure!(document.text == text, "{id} = {:?}", document.text);
                }
                for key in ["r", "y"] {
                    press(ws, key, w, cx)?;
                }
                ensure!(ws.projects.active().editor.vim().doc.file_bytes() == b"after second");
                ensure!(
                    std::fs::read(old)? == b"live first" && std::fs::read(live)? == b"live second"
                );
                Ok(())
            })?
        },
    )
}

#[test]
#[ignore = "requires Windows DirectWrite and DirectX"]
fn native_file_history_new_publications_refresh_an_idle_list_without_stealing_focus() -> Result<()>
{
    let temp = tempfile::tempdir()?;
    let project = temp.path().join("project");
    std::fs::create_dir_all(&project)?;
    let file = project.join("live.txt");
    std::fs::write(&file, b"first")?;
    let store = Arc::new(HistoryStore::open(temp.path().join("history"))?);
    let first = store
        .capture(&project, &file, b"first", HistorySource::Baseline, None)?
        .context("first")?;
    let options = Options::take(&mut vec!["--no-plugins".into()], temp.path())?;
    native_test::run_async(
        project.clone(),
        options,
        |_| {},
        async move |handle, app| {
            let _temp = temp;
            prepare_layout(handle, app).await?;
            handle.update(app, |ws, w, cx| -> Result<()> {
                ws.file_history.store = Some(store.clone());
                ws.start_file_history(w, cx);
                raw_key(ws, "alt-h", w, cx)
            })??;
            until(handle, app, |ws| rows(ws, "history").ok() == Some(1)).await?;
            std::fs::write(&file, b"second")?;
            store.capture(
                &project,
                &file,
                b"second",
                HistorySource::ExternalChange,
                None,
            )?;
            until(handle, app, |ws| rows(ws, "history").ok() == Some(2)).await?;
            handle.update(app, |ws, w, cx| -> Result<()> {
                let panel = ws.native_overlay().context("history")?;
                ensure!(
                    panel.list_navigation("history").context("selection")?.0
                        == Some(first.id.clone())
                );
                press(ws, "enter", w, cx)?;
                ensure!(
                    ws.file_history
                        .window
                        .as_ref()
                        .and_then(|h| h.comparison())
                        .is_some_and(|d| d.entry.id == first.id)
                );
                Ok(())
            })??;
            store.capture(
                &project,
                &file,
                b"third",
                HistorySource::ManualLabel,
                Some("third"),
            )?;
            app.background_executor()
                .timer(Duration::from_millis(1150))
                .await;
            handle.update(app, |ws, w, cx| -> Result<()> {
                ensure!(
                    ws.file_history
                        .window
                        .as_ref()
                        .and_then(|h| h.comparison())
                        .is_some_and(|d| d.entry.id == first.id),
                    "a publication replaced the comparison"
                );
                raw_key(ws, "escape", w, cx)
            })??;
            until(handle, app, |ws| rows(ws, "history").ok() == Some(3)).await?;
            Ok(())
        },
    )
}

#[test]
#[ignore = "requires Windows DirectWrite and DirectX"]
fn native_file_history_double_click_archives_original_without_another_command() -> Result<()> {
    open_and_check_baseline(false)
}

#[test]
#[ignore = "requires Windows DirectWrite and DirectX"]
fn native_file_history_enter_archives_original_without_another_command() -> Result<()> {
    open_and_check_baseline(true)
}

fn open_and_check_baseline(enter: bool) -> Result<()> {
    use crate::grid::windows::manager::ManagerWindow;
    use gpui::{MouseButton, MouseDownEvent, MouseUpEvent};
    let temp = tempfile::tempdir()?;
    let project = temp.path().join("project");
    std::fs::create_dir_all(&project)?;
    let file = project.join("clicked.txt");
    std::fs::write(&file, b"original\r\n")?;
    let root = temp.path().join("history");
    let store = Arc::new(HistoryStore::open(&root)?);
    let options = Options::take(&mut vec!["--no-plugins".into()], temp.path())?;
    native_test::run_async(
        project.clone(),
        options,
        {
            let store = store.clone();
            move |ws| ws.file_history.store = Some(store)
        },
        async move |handle, app| {
            let _temp = temp;
            prepare_layout(handle, app).await?;
            handle.update(app, |ws, w, cx| ws.sync(w, cx))?;
            app.update_window(handle.into(), |_, w, cx| w.draw(cx).clear(cx))?;
            ensure!(store.list_file(&project, &file)?.is_empty());
            let release = hold_lock(&root)?;
            let start = Instant::now();
            handle.update(app, |ws, w, cx| -> Result<()> {
                let body = ManagerWindow::body(ws.layout.tree);
                let position = ws.metrics.at(body.x as f32 + 3.5, body.y as f32 + 1.5);
                let clicks = if enter { 1 } else { 2 };
                for click_count in 1..=clicks {
                    ws.mouse_down(
                        &MouseDownEvent {
                            button: MouseButton::Left,
                            position,
                            click_count,
                            ..Default::default()
                        },
                        w,
                        cx,
                    );
                    ws.mouse_up(
                        &MouseUpEvent {
                            button: MouseButton::Left,
                            position,
                            click_count,
                            ..Default::default()
                        },
                        w,
                        cx,
                    );
                }
                if enter {
                    raw_key(ws, "enter", w, cx)?;
                }
                ensure!(ws.projects.active().editor.vim().doc.file_bytes() == b"original\r\n");
                Ok(())
            })??;
            ensure!(
                start.elapsed() < Duration::from_millis(300),
                "open waited for the history lock"
            );
            drop(release);
            // No sync, keystroke or history activation may be needed to drain the baseline.
            for _ in 0..150 {
                let entries = store.list_file(&project, &file)?;
                if let Some(entry) = entries.first() {
                    ensure!(entries.len() == 1 && entry.source == HistorySource::Baseline);
                    ensure!(store.read(entry)? == b"original\r\n");
                    return Ok(());
                }
                app.background_executor()
                    .timer(Duration::from_millis(10))
                    .await;
            }
            anyhow::bail!("opening a file did not archive the original until the next command")
        },
    )
}

#[test]
#[ignore = "requires Windows DirectWrite and DirectX"]
fn native_file_history_scrolling_and_checks_keep_restoration_on_the_visible_row() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let project = temp.path().join("project");
    std::fs::create_dir_all(&project)?;
    let store = Arc::new(HistoryStore::open(temp.path().join("history"))?);
    let mut changes = Vec::new();
    let mut names = std::collections::HashMap::new();
    for i in 0..90 {
        let name = format!("item{i:02}.txt");
        let path = project.join(&name);
        std::fs::write(&path, format!("live {i}\n").repeat(110))?;
        changes.push(ChangeInput::snapshot(
            path,
            format!("old {i}\n").repeat(110).into_bytes(),
        ));
    }
    store.commit(ChangeSetInput {
        scope: project.clone(),
        source: HistorySource::FileOperation,
        label: None,
        timestamp_ms: None,
        changes,
    })?;
    for entry in store.list_scope(&project, None)? {
        names.insert(entry.id, entry.path);
    }
    let options = Options::take(&mut vec!["--no-plugins".into()], temp.path())?;
    native_test::run_async(
        project,
        options,
        |_| {},
        async move |handle, app| {
            let _temp = temp;
            prepare_layout(handle, app).await?;
            let verify = |ws: &Workspace| -> Result<()> {
                let panel = ws.native_overlay().context("panel")?;
                let row = panel
                    .list_navigation("changes")
                    .and_then(|n| n.0)
                    .context("tree selection")?;
                let c = ws
                    .file_history
                    .window
                    .as_ref()
                    .and_then(|h| h.comparison())
                    .context("detail")?;
                ensure!(
                    row == c.entry.id,
                    "selected {:?} but preview is {:?}",
                    names.get(&row),
                    c.path
                );
                Ok(())
            };
            handle.update(app, |ws, w, cx| -> Result<()> {
                ws.file_history.store = Some(store);
                let manager = ws
                    .projects
                    .active_mut()
                    .manager
                    .as_mut()
                    .context("manager")?;
                let root = manager.tree().root.clone();
                ensure!(manager.select_path(&root));
                for key in ["alt-h", "enter"] {
                    press(ws, key, w, cx)?;
                }
                raw_click(ws, "changes", 2, 1, w, cx)?;
                settle_history(ws, w, cx)?;
                verify(ws)?;
                press(ws, "space", w, cx)?;
                let panel = ws.native_overlay().context("panel")?;
                let area = panel.pane_area("changes").context("changes")?;
                let position = ws.metrics.at(area.x as f32 + 4., area.y as f32 + 5.);
                ws.scroll(
                    &gpui::ScrollEvent {
                        position,
                        delta: gpui::ScrollDelta::Lines(gpui::point(0., -300.)),
                        ..Default::default()
                    },
                    w,
                    cx,
                );
                settle_history(ws, w, cx)?;
                verify(ws)?;
                Ok(())
            })??;
            // The test window is hidden. Drive the production animation frames explicitly.
            for tick in 0..90 {
                app.background_executor()
                    .timer(Duration::from_millis(12))
                    .await;
                let (_, at, target) = handle.update(app, |ws, w, cx| -> Result<_> {
                    ws.scroll_frame([nanobug::animation::scroll::ScrollInput::Advance; 3], w, cx);
                    settle_history(ws, w, cx)?;
                    verify(ws)?;
                    ws.native_overlay()
                        .and_then(|panel| panel.list_navigation("changes"))
                        .context("changes")
                })??;
                ensure!(
                    target > 50,
                    "tree lost the bottom scroll target {target} at {at}"
                );
                if target as f32 == at {
                    break;
                }
                ensure!(tick < 89, "tree failed to settle {at} -> {target}");
            }
            handle.update(app, |ws, w, cx| -> Result<()> {
                verify(ws)?;
                press(ws, "enter", w, cx)?;
                let panel = ws.native_overlay().context("panel")?;
                ensure!(panel.focus() == "current");
                let tree = panel.list_navigation("changes").unwrap();
                let area = panel.pane_area("snapshot").context("diff right")?;
                let position = ws.metrics.at(area.x as f32 + 3., area.y as f32 + 3.);
                let mut previous = 0;
                for delta in [-6., -3., 4.] {
                    ws.scroll(
                        &gpui::ScrollEvent {
                            position,
                            delta: gpui::ScrollDelta::Lines(gpui::point(0., delta)),
                            ..Default::default()
                        },
                        w,
                        cx,
                    );
                    let panel = ws.native_overlay().context("panel")?;
                    ensure!(panel.list_navigation("changes").unwrap().0 == tree.0);
                    let next = panel.editor().context("diff")?.buffer().scroll.y().target();
                    ensure!(
                        if delta < 0. {
                            next > previous
                        } else {
                            next < previous
                        },
                        "scroll delta {delta}: {previous} -> {next}"
                    );
                    previous = next;
                }
                verify(ws)?;
                let target = ws
                    .file_history
                    .window
                    .as_ref()
                    .unwrap()
                    .comparison()
                    .unwrap()
                    .bytes
                    .clone();
                for key in ["escape", "r", "y"] {
                    press(ws, key, w, cx)?;
                }
                ensure!(ws.projects.active().editor.vim().doc.file_bytes() == *target);
                Ok(())
            })?
        },
    )
}
