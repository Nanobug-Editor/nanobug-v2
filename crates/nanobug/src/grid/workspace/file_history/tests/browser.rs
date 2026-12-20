//! Native history browser transitions with a multi-file operation and a nested directory.
use super::*;
use crate::grid::windows::file_history::Query;
use nanobug::file_history::{ChangeInput, ChangeSetInput};
use nanobug_plugin_sdk::panel::Content;
use std::path::PathBuf;

async fn capture(handle: WindowHandle<Workspace>, app: &mut AsyncApp, name: &str) -> Result<()> {
    let Some(directory) = std::env::var_os("NANOBUG_HISTORY_CAPTURE") else {
        return Ok(());
    };
    // Hidden GPUI windows need explicit frames for comparison highlighting and cursor travel.
    for _ in 0..45 {
        app.background_executor()
            .timer(std::time::Duration::from_millis(16))
            .await;
        app.update_window(handle.into(), |_, w, cx| w.draw(cx).clear(cx))?;
    }
    let image = app.update_window(handle.into(), |_, w, cx| {
        w.draw(cx).clear(cx);
        w.render_to_image()
    })??;
    image.save(PathBuf::from(directory).join(name))?;
    Ok(())
}

fn rows(ws: &Workspace, id: &str) -> Result<usize> {
    let panel = ws
        .file_history
        .window
        .as_ref()
        .context("history")?
        .snapshot();
    panel.validate().map_err(anyhow::Error::msg)?;
    let pane = panel
        .panes
        .iter()
        .find(|p| p.id == id)
        .with_context(|| format!("missing pane {id}"))?;
    let Content::List { rows, .. } = &pane.content else {
        anyhow::bail!("expected a list")
    };
    Ok(rows.len())
}

fn click_row(
    ws: &mut Workspace,
    id: &str,
    row: usize,
    count: usize,
    w: &mut Window,
    cx: &mut Context<Workspace>,
) -> Result<()> {
    ws.sync_native_plugin_panel();
    let area = ws
        .native_overlay()
        .context("panel")?
        .pane_area(id)
        .context("pane")?;
    let position = ws
        .metrics
        .at(area.x as f32 + 5., (area.y + row) as f32 + 1.5);
    for click_count in 1..=count {
        ws.mouse_down(
            &gpui::MouseDownEvent {
                button: gpui::MouseButton::Left,
                position,
                click_count,
                ..Default::default()
            },
            w,
            cx,
        );
        ws.mouse_up(
            &gpui::MouseUpEvent {
                button: gpui::MouseButton::Left,
                position,
                ..Default::default()
            },
            w,
            cx,
        );
    }
    Ok(())
}

#[test]
#[ignore = "requires Windows DirectWrite and DirectX"]
fn native_file_history_expands_and_restores_an_older_draft() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let project = temp.path().join("sample");
    std::fs::create_dir(&project)?;
    let file = project.join("draft.txt");
    std::fs::write(&file, "current\n")?;
    let store = Arc::new(HistoryStore::open(temp.path().join("history"))?);
    for text in [b"older\n", b"newer\n"] {
        store.capture(&project, &file, text, HistorySource::Checkpoint, None)?;
    }
    let options = Options::take(&mut vec!["--no-plugins".into()], temp.path())?;
    native_test::run_async(
        project,
        options,
        |_| {},
        async move |handle, app| {
            let _temp = temp;
            prepare_layout(handle, app).await?;
            handle.update(app, |ws, w, cx| -> Result<()> {
                ws.open(file.clone(), w, cx);
                ws.file_history.store = Some(store.clone());
                let manager = ws
                    .projects
                    .active_mut()
                    .manager
                    .as_mut()
                    .context("manager")?;
                ensure!(manager.reveal_path(&file.canonicalize()?)?);
                press(ws, "alt-h", w, cx)?;
                ensure!(rows(ws, "history")? == 1, "drafts should start folded");
                press(ws, "space", w, cx)?;
                ensure!(
                    rows(ws, "history")? == 3,
                    "Space must reveal both revisions"
                );
                press(ws, "j", w, cx)?;
                press(ws, "space", w, cx)?;
                ensure!(rows(ws, "history")? == 1, "collapse from child");
                click_row(ws, "history", 0, 1, w, cx)?;
                ensure!(rows(ws, "history")? == 3, "summary click must expand");
                click_row(ws, "history", 2, 2, w, cx)?;
                let detail = ws
                    .file_history
                    .window
                    .as_ref()
                    .context("history")?
                    .comparison()
                    .context("preview")?;
                ensure!(detail.bytes.as_slice() == b"older\n");
                for key in ["r", "y"] {
                    press(ws, key, w, cx)?;
                }
                ensure!(ws.file_history.window.is_none());
                ensure!(ws.projects.active().editor.vim().doc.file_bytes() == b"older\n");
                ensure!(std::fs::read(&file)? == b"current\n");
                let entries = store.list_file(&ws.projects.active().root, &file)?;
                ensure!(
                    entries
                        .iter()
                        .any(|e| e.source == HistorySource::BeforeRestore)
                );
                Ok(())
            })?
        },
    )
}

#[test]
#[ignore = "requires Windows DirectWrite and DirectX"]
fn native_file_history_tracks_explorer_and_groups_changes() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let project = temp.path().join("sample");
    std::fs::create_dir_all(project.join("src"))?;
    let store = Arc::new(HistoryStore::open(temp.path().join("history"))?);
    let mut changes = Vec::new();
    for path in ["src/lib.rs", "src/main.rs", "README.md"] {
        let file = project.join(path);
        std::fs::write(&file, "fn main() {\n    println!(\"Hello\");\n}\n")?;
        changes.push(ChangeInput::snapshot(
            file,
            b"fn main() {\n    println!(\"Welcome\");\n}\n",
        ));
    }
    store.commit(ChangeSetInput {
        scope: project.clone(),
        source: HistorySource::FileOperation,
        label: Some("更新问候语".into()),
        timestamp_ms: None,
        changes,
    })?;
    let options = Options::take(&mut vec!["--no-plugins".into()], temp.path())?;
    let original = i18n::locale();
    i18n::set_locale(i18n::Locale::SimplifiedChinese);
    let result = native_test::run_async(
        project,
        options,
        |_| {},
        async move |handle, app| {
            let _temp = temp;
            prepare_layout(handle, app).await?;
            handle.update(app, |ws, w, cx| -> Result<()> {
                // Attach after the initial disk observer so the fixture has exactly one operation.
                ws.file_history.store = Some(store);
                let manager = ws
                    .projects
                    .active_mut()
                    .manager
                    .as_mut()
                    .context("explorer")?;
                let root = manager.tree().root.clone();
                ensure!(manager.select_path(&root));
                press(ws, "alt-h", w, cx)?;
                ensure!(matches!(
                    ws.file_history.window.as_ref().context("history")?.query(),
                    Query::Project
                ));
                let count = rows(ws, "history")?;
                ensure!(count == 1, "one operation displayed {count} rows");
                ensure!(rows(ws, "explorer")? == 3);
                ws.sync_native_plugin_panel();
                let panel = ws.native_overlay().context("panel")?;
                let left = panel.pane_area("explorer").context("explorer")?;
                let right = panel.pane_area("history").context("list")?;
                ensure!(left.x + left.w <= right.x && left.w > 0 && right.w > left.w);
                Ok(())
            })??;
            capture(handle, app, "project.png").await?;
            handle.update(app, |ws, w, cx| -> Result<()> {
                for key in ["ctrl-h", "j", "enter"] {
                    press(ws, key, w, cx)?;
                    let view = ws.file_history.window.as_ref().context("view")?;
                    ensure!(
                        view.panel.focus() == "explorer",
                        "focus after {key}: {}",
                        view.panel.focus()
                    );
                    if key != "ctrl-h" {
                        ensure!(
                            view.target().ends_with("src"),
                            "after {key} scope {:?}, cursor {:?}",
                            view.target().file_name(),
                            view.panel.list_navigation("explorer")
                        );
                    }
                }
                ensure!(
                    matches!(ws.file_history.window.as_ref().context("history")?.query(),
                    Query::Directory(path) if path.ends_with("src")),
                    "directory not selected"
                );
                ensure!(rows(ws, "explorer")? == 5);
                click_row(ws, "explorer", 0, 1, w, cx)?;
                ensure!(rows(ws, "explorer")? == 5);
                ensure!(matches!(
                    ws.file_history.window.as_ref().context("root")?.query(),
                    Query::Project
                ));
                click_row(ws, "explorer", 1, 1, w, cx)?;
                ensure!(rows(ws, "explorer")? == 5);
                ensure!(matches!(
                    ws.file_history.window.as_ref().context("src")?.query(),
                    Query::Directory(_)
                ));
                click_row(ws, "explorer", 1, 2, w, cx)?;
                ensure!(rows(ws, "explorer")? == 3, "double-click should fold once");
                click_row(ws, "explorer", 1, 1, w, cx)?;
                ensure!(rows(ws, "explorer")? == 3);
                click_row(ws, "explorer", 1, 2, w, cx)?;
                ensure!(
                    rows(ws, "explorer")? == 5,
                    "double-click should expand once"
                );
                ensure!(rows(ws, "history")? == 1);
                Ok(())
            })??;
            capture(handle, app, "list.png").await?;
            handle.update(app, |ws, w, cx| -> Result<()> {
                for key in ["ctrl-l", "end", "enter"] {
                    press(ws, key, w, cx)?;
                }
                ensure!(rows(ws, "changes")? == 2, "directory should exclude README");
                let history = ws.file_history.window.as_ref().context("detail")?;
                ensure!(history.panel.focus() == "changes");
                ensure!(
                    history
                        .comparison()
                        .context("first preview")?
                        .path
                        .ends_with("lib.rs")
                );
                press(ws, "j", w, cx)?;
                let detail = ws
                    .file_history
                    .window
                    .as_ref()
                    .context("second")?
                    .comparison()
                    .context("second preview")?;
                ensure!(detail.path.ends_with("main.rs"));
                ensure!(detail.bytes.as_slice() != detail.current);
                Ok(())
            })??;
            capture(handle, app, "changes.png").await?;
            handle.update(app, |ws, w, cx| -> Result<()> {
                press(ws, "enter", w, cx)?;
                ensure!(ws.native_overlay().context("diff")?.focus() == "current");
                press(ws, "escape", w, cx)?;
                ensure!(ws.native_overlay().context("tree")?.focus() == "changes");
                press(ws, "escape", w, cx)?;
                ensure!(ws.native_overlay().context("list")?.focus() == "history");
                for key in ["ctrl-h", "j", "enter", "enter"] {
                    press(ws, key, w, cx)?;
                }
                let history = ws.file_history.window.as_ref().context("file")?;
                ensure!(matches!(history.query(),Query::File(path) if path.ends_with("lib.rs")));
                ensure!(history.comparison().is_some() && history.panel.focus() == "current");
                ensure!(
                    !history
                        .snapshot()
                        .panes
                        .iter()
                        .any(|p| p.id == "changes" || p.id == "explorer")
                );
                Ok(())
            })??;
            capture(handle, app, "file.png").await?;
            handle.update(app, |ws, w, cx| -> Result<()> {
                for key in ["escape", "ctrl-h", "home", "ctrl-l", "end", "enter"] {
                    press(ws, key, w, cx)?;
                }
                ensure!(rows(ws, "changes")? == 4, "three files and their folder");
                for key in ["end", "h"] {
                    press(ws, key, w, cx)?;
                }
                ensure!(rows(ws, "changes")? == 2, "folder should collapse");
                press(ws, "enter", w, cx)?;
                ensure!(rows(ws, "changes")? == 4);
                press(ws, "escape", w, cx)?;
                click_row(ws, "explorer", 2, 1, w, cx)?;
                ensure!(
                    matches!(ws.file_history.window.as_ref().context("clicked file")?.query(),
                    Query::File(path) if path.ends_with("lib.rs"))
                );
                click_row(ws, "history", 0, 2, w, cx)?;
                ensure!(ws.native_overlay().context("double-click")?.focus() == "current");
                Ok(())
            })?
        },
    );
    i18n::set_locale(original);
    result
}
