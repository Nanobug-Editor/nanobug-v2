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

pub(super) fn rows(ws: &Workspace, id: &str) -> Result<usize> {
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
    settle_history(ws, w, cx)?;
    raw_click(ws, id, row, count, w, cx)?;
    settle_history(ws, w, cx)
}

pub(super) fn raw_click(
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
    let position = ws.metrics.at(
        area.x as f32 + if id == "changes" { 2.5 } else { 5. },
        (area.y + row) as f32 + 1.5,
    );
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
fn native_file_history_opens_and_restores_an_older_draft() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let project = temp.path().join("sample");
    std::fs::create_dir(&project)?;
    let file = project.join("draft.txt");
    std::fs::write(&file, "current\n")?;
    let store = Arc::new(HistoryStore::open(temp.path().join("history"))?);
    store.capture(&project, &file, b"older\n", HistorySource::Checkpoint, None)?;
    store.capture(
        &project,
        &file,
        b"protected\n",
        HistorySource::Protection,
        None,
    )?;
    store.capture(&project, &file, b"newer\n", HistorySource::Checkpoint, None)?;
    drop(store);
    let store = Arc::new(HistoryStore::open(temp.path().join("history"))?);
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
                ensure!(
                    rows(ws, "history")? == 2,
                    "only formal versions should be visible"
                );
                for key in ["m", "a"] {
                    press(ws, key, w, cx)?;
                }
                ensure!(
                    rows(ws, "history")? == 3,
                    "expected one intermediate version"
                );
                for key in ["j", "enter"] {
                    press(ws, key, w, cx)?;
                }
                let selected = ws
                    .file_history
                    .window
                    .as_ref()
                    .and_then(|h| h.comparison())
                    .context("protected preview")?;
                ensure!(selected.bytes.as_slice() == b"protected\n");
                for key in ["escape", "m", "a"] {
                    press(ws, key, w, cx)?;
                }
                ensure!(rows(ws, "history")? == 2);
                press(ws, "enter", w, cx)?;
                let left = |ws: &Workspace| -> Result<String> {
                    Ok(ws
                        .native_overlay()
                        .and_then(|panel| panel.editor())
                        .context("comparison left side")?
                        .vim()
                        .doc
                        .text
                        .to_string())
                };
                ensure!(left(ws)? == "older\n", "show operation preimage by default");
                press(ws, "t", w, cx)?;
                ensure!(
                    left(ws)? == "current\n",
                    "live contents should be selectable"
                );
                press(ws, "t", w, cx)?;
                ensure!(left(ws)? == "older\n", "operation preimage must be stable");
                press(ws, "escape", w, cx)?;
                press(ws, "space", w, cx)?;
                ensure!(rows(ws, "history")? == 2, "Space must not create groups");
                click_row(ws, "history", 1, 1, w, cx)?;
                ensure!(rows(ws, "history")? == 2, "single click selects the row");
                click_row(ws, "history", 1, 2, w, cx)?;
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
                press(ws, "/", w, cx)?;
                ensure!(
                    ws.accepts_text_input(w, cx),
                    "filter must accept Chinese input"
                );
                ws.replace_and_mark_text_in_range(None, "geng", Some(4..4), w, cx);
                ensure!(ws.marked_text_range(w, cx).is_some());
                press(ws, "escape", w, cx)?;
                ensure!(!ws.accepts_text_input(w, cx) && ws.marked_text_range(w, cx).is_none());
                press(ws, "/", w, cx)?;
                ws.replace_text_in_range(None, "更新问候语", w, cx);
                press(ws, "enter", w, cx)?;
                ensure!(rows(ws, "history")? == 1 && !ws.accepts_text_input(w, cx));
                press(ws, "/", w, cx)?;
                ws.replace_text_in_range(None, "missing", w, cx);
                press(ws, "enter", w, cx)?;
                ensure!(
                    rows(ws, "history")? == 0,
                    "a non-match should clear list selection"
                );
                for key in ["/", "tab", "tab", "tab", "c"] {
                    press(ws, key, w, cx)?;
                }
                ensure!(
                    rows(ws, "history")? == 1,
                    "clearing a filter must restore the list"
                );
                ensure!(rows(ws, "explorer")? == 3);
                ws.sync_native_plugin_panel();
                let panel = ws.native_overlay().context("panel")?;
                let left = panel.pane_area("explorer").context("explorer")?;
                let right = panel.pane_area("history").context("list")?;
                ensure!(left.x + left.w <= right.x && left.w > 0 && right.w > left.w);
                Ok(())
            })??;
            capture(handle, app, "project.png").await?;
            check_narrow_actions()?;
            handle.update(app, |ws, w, cx| -> Result<()> {
                press(ws, "/", w, cx)?;
                ws.replace_text_in_range(None, "更新问候语", w, cx);
                for key in ["tab", "tab", "tab", "s", "t", "n"] {
                    press(ws, key, w, cx)?;
                }
                Ok(())
            })??;
            capture(handle, app, "filter.png").await?;
            handle.update(app, |ws, w, cx| press(ws, "escape", w, cx))??;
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
                let tree_title = |ws: &Workspace| -> Result<String> {
                    Ok(ws
                        .file_history
                        .window
                        .as_ref()
                        .context("history")?
                        .snapshot()
                        .panes
                        .into_iter()
                        .find(|pane| pane.id == "changes")
                        .context("tree")?
                        .title)
                };
                ensure!(tree_title(ws)? == "变更文件 (2/3)", "{}", tree_title(ws)?);
                press(ws, "a", w, cx)?;
                ensure!(rows(ws, "changes")? == 4 && tree_title(ws)? == "变更文件 (3/3)");
                let file = |ws: &Workspace| -> Result<PathBuf> {
                    Ok(ws
                        .file_history
                        .window
                        .as_ref()
                        .and_then(|h| h.comparison())
                        .context("preview")?
                        .path
                        .clone())
                };
                ensure!(file(ws)?.ends_with("lib.rs"));
                press(ws, "home", w, cx)?;
                ensure!(file(ws)?.ends_with("README.md"));
                press(ws, "a", w, cx)?;
                ensure!(rows(ws, "changes")? == 2 && file(ws)?.ends_with("lib.rs"));
                ensure!(tree_title(ws)? == "变更文件 (2/3)");
                press(ws, "a", w, cx)?;
                click_row(ws, "changes", 1, 1, w, cx)?;
                ensure!(
                    tree_title(ws)?.ends_with("☑ 2"),
                    "directory checkbox: {}",
                    tree_title(ws)?
                );
                click_row(ws, "changes", 0, 1, w, cx)?;
                ensure!(tree_title(ws)?.ends_with("☑ 3"), "file checkbox");
                for key in ["a", "r"] {
                    press(ws, key, w, cx)?;
                }
                ensure!(
                    rows(ws, "restore-plan")? == 2,
                    "narrowing must forget the hidden check"
                );
                let panel = ws.file_history.window.as_ref().context("plan")?.snapshot();
                let Content::List { rows: plan, .. } = &panel.panes[0].content else {
                    anyhow::bail!("missing list");
                };
                let paths = plan
                    .iter()
                    .map(|row| row.columns[1].text.clone())
                    .collect::<Vec<_>>();
                for file in ["lib.rs", "main.rs"] {
                    ensure!(
                        paths.contains(&PathBuf::from("src").join(file).display().to_string()),
                        "indistinguishable paths: {paths:?}"
                    );
                }
                ensure!(
                    plan.iter().all(|row| row.columns.len() == 2),
                    "no empty conflict column"
                );
                for key in ["escape", "home"] {
                    press(ws, key, w, cx)?;
                }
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
            i18n::set_locale(i18n::Locale::English);
            handle.update(app, |ws, w, cx| -> Result<()> {
                for key in ["enter", "escape"] {
                    press(ws, key, w, cx)?;
                }
                let frame = ws
                    .file_history
                    .window
                    .as_ref()
                    .context("history")?
                    .snapshot();
                let Content::List { rows, .. } = &frame.panes[0].content else {
                    anyhow::bail!("summary")
                };
                ensure!(rows[0].columns[2].text.starts_with("2 files"));
                check_history_panel(ws)
            })??;
            capture(handle, app, "changes_en.png").await?;
            check_narrow_actions()?;
            handle.update(app, |ws, w, cx| press(ws, "r", w, cx))??;
            capture(handle, app, "review_en.png").await?;
            handle.update(app, |ws, w, cx| press(ws, "escape", w, cx))??;
            i18n::set_locale(i18n::Locale::SimplifiedChinese);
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

#[test]
#[ignore = "requires Windows DirectWrite and DirectX"]
fn native_file_history_chooses_both_versions_and_refuses_replaced_targets() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let project = temp.path().join("sample");
    std::fs::create_dir(&project)?;
    let path = project.join("file.txt");
    std::fs::write(&path, "live\n")?;
    let store = Arc::new(HistoryStore::open(temp.path().join("store"))?);
    store.capture(&project, &path, b"before\n", HistorySource::Baseline, None)?;
    store.capture(&project, &path, b"after\n", HistorySource::Saved, None)?;
    let options = Options::take(&mut vec!["--no-plugins".into()], temp.path())?;
    native_test::run_async(
        project,
        options,
        |_| {},
        async move |handle, app| {
            let _temp = temp;
            prepare_layout(handle, app).await?;
            handle.update(app, |ws, w, cx| -> Result<()> {
                ws.open(path.clone(), w, cx);
                ws.file_history.store = Some(store.clone());
                ws.open_file_history(w, cx);
                let prompt = |ws: &Workspace| -> Result<String> {
                    Ok(ws
                        .file_history
                        .window
                        .as_ref()
                        .context("history")?
                        .snapshot()
                        .menu
                        .context("confirmation")?
                        .title)
                };
                for key in ["enter", "b"] {
                    press(ws, key, w, cx)?;
                }
                let before = prompt(ws)?;
                press(ws, "c", w, cx)?;
                ensure!(ws.projects.active().editor.vim().doc.file_bytes() == b"live\n");
                press(ws, "r", w, cx)?;
                ensure!(
                    prompt(ws)? != before,
                    "explicit before/after must have different titles"
                );
                press(ws, "c", w, cx)?;
                for key in ["b", "y"] {
                    press(ws, key, w, cx)?;
                }
                ensure!(ws.file_history.window.is_none());
                ensure!(ws.projects.active().editor.vim().doc.file_bytes() == b"before\n");
                ensure!(std::fs::read(&path)? == b"live\n");
                let versions = store.list_file(&ws.projects.active().root, &path)?;
                let backup = versions
                    .iter()
                    .find(|v| v.source == HistorySource::BeforeRestore)
                    .context("backup")?;
                ensure!(store.read(backup)? == b"live\n");
                press(ws, "u", w, cx)?;
                ensure!(ws.projects.active().editor.vim().doc.file_bytes() == b"live\n");
                ws.open_file_history(w, cx);
                for key in ["end", "k", "enter", "r"] {
                    press(ws, key, w, cx)?;
                }
                std::fs::rename(&path, path.with_extension("moved"))?;
                std::fs::write(&path, b"live\n")?;
                press(ws, "y", w, cx)?;
                ensure!(
                    ws.file_history.window.is_some(),
                    "same bytes with a new identity must be rejected"
                );
                ensure!(ws.projects.active().editor.vim().doc.file_bytes() == b"live\n");
                Ok(())
            })?
        },
    )
}

/// Check the actual displayed hit targets, including the longest set of conflict choices.
fn check_narrow_actions() -> Result<()> {
    use crate::grid::{
        render::Rect,
        windows::file_history::{HistoryWindow, Review, ReviewItem, Scope},
    };
    use crate::ui::{
        components::{grid_button_row::BorrowedButtonRow, grid_shortcut::GridShortcut},
        text::TextSpacing,
    };
    let spacing = TextSpacing::new(
        std::sync::Arc::new(gpui::NoopTextSystem::new()),
        gpui::FontId(0),
        16.,
        9.,
    );
    let mut view = HistoryWindow::new("root".into(), "root".into(), vec![], Scope::Project, 1);
    for id in ["filter-options", "restore-buttons"] {
        if id == "filter-options" {
            view.handle_action("filter", &serde_json::Value::Null)?;
            view.handle_action("filter_source", &serde_json::Value::Null)?;
            view.handle_action("filter_kind", &serde_json::Value::Null)?;
        } else {
            view.handle_action("filter_cancel", &serde_json::Value::Null)?;
            view.review_restore(Review {
                items: [false, true]
                    .into_iter()
                    .map(|conflict| ReviewItem {
                        path: if conflict {
                            "old".into()
                        } else {
                            "fresh".into()
                        },
                        destination: None,
                        effect: "file_history.restore_draft",
                        conflict: conflict.then(|| "occupied".to_string()),
                    })
                    .collect(),
                before: true,
                has_moves: true,
                has_creations: true,
            });
        }
        let frame = view.snapshot();
        let Some(Content::Buttons { items }) =
            frame.panes.iter().find(|p| p.id == id).map(|p| &p.content)
        else {
            anyhow::bail!("missing {id}");
        };
        check_buttons(items)?;
        let buttons = BorrowedButtonRow::new(
            items
                .iter()
                .enumerate()
                .map(|(n, item)| (n, GridShortcut::localized_button(&item.label))),
        );
        for w in [68, 112] {
            view.panel.layout(Rect {
                w,
                h: 24,
                ..Default::default()
            });
            let area = view.panel.pane_area(id).context("footer")?;
            let slots = buttons.trailing(0..area.w, 0..area.h, 1, &spacing);
            for slot in &slots {
                ensure!(
                    slot.columns.len() == slot.caption.columns(&spacing),
                    "{id} {w} {area:?}: clipped {}: {:?} / {}",
                    items[slot.action].label,
                    slot.columns,
                    slot.caption.columns(&spacing)
                );
                ensure!(
                    BorrowedButtonRow::hit_at(&slots, slot.columns.start, slot.row)
                        == Some(slot.action)
                );
            }
        }
    }
    Ok(())
}

#[test]
#[ignore = "requires Windows DirectWrite and DirectX"]
fn native_file_history_batch_conflicts_are_rechecked_before_group_undo() -> Result<()> {
    use nanobug::commands::{Call, Source};
    use nanobug_plugin_sdk::panel::CheckState;
    let tmp = tempfile::tempdir()?;
    let project = tmp.path().join("project");
    std::fs::create_dir_all(project.join("src"))?;
    let store = Arc::new(HistoryStore::open(tmp.path().join("store"))?);
    let paths: Vec<_> = (0..20)
        .map(|i| project.join(format!("src/{i:02}.txt")))
        .collect();
    let mut changes = Vec::new();
    for path in &paths {
        std::fs::write(path, b"live\n")?;
        changes.push(
            ChangeInput::snapshot(path, b"after\n")
                .with_original(nanobug::file_history::Original::Bytes(b"before\n".to_vec())),
        );
    }
    store.commit(ChangeSetInput {
        scope: project.clone(),
        source: HistorySource::FileOperation,
        label: None,
        timestamp_ms: None,
        changes,
    })?;
    let options = Options::take(&mut vec!["--no-plugins".into()], tmp.path())?;
    native_test::run_async(
        project,
        options,
        |_| {},
        async move |handle, app| {
            let _tmp = tmp;
            prepare_layout(handle, app).await?;
            handle.update(app, |ws, w, cx| -> Result<()> {
                ws.file_history.store = Some(store.clone());
                let manager = ws
                    .projects
                    .active_mut()
                    .manager
                    .as_mut()
                    .context("manager")?;
                let root = manager.tree().root.clone();
                ensure!(manager.select_path(&root));
                let state = |ws: &Workspace, id: &str| -> Result<Vec<_>> {
                    let panel = ws
                        .file_history
                        .window
                        .as_ref()
                        .context("history")?
                        .snapshot();
                    let pane = panel
                        .panes
                        .iter()
                        .find(|p| p.id == id)
                        .with_context(|| format!("missing {id}"))?;
                    let Content::List { rows, .. } = &pane.content else {
                        anyhow::bail!("list")
                    };
                    Ok(rows.iter().map(|row| row.checkbox).collect())
                };
                for key in ["alt-h", "enter", "home", "space"] {
                    press(ws, key, w, cx)?;
                }
                ensure!(
                    state(ws, "changes")? == vec![Some(CheckState::Checked); 21],
                    "parent should select 20 files"
                );
                for key in ["j", "space"] {
                    press(ws, key, w, cx)?;
                }
                ensure!(state(ws, "changes")?[0] == Some(CheckState::Mixed));
                for key in ["k", "space", "b"] {
                    press(ws, key, w, cx)?;
                }
                ensure!(
                    rows(ws, "restore-plan")? == 20,
                    "parent and child must not duplicate files"
                );
                press(ws, "enter", w, cx)?;
                ensure!(
                    ws.file_history.window.is_some(),
                    "default decision must cancel"
                );
                ensure!(store.list_scope(&root, None)?.len() == 20);
                press(ws, "b", w, cx)?;
                for path in &paths[1..3] {
                    std::fs::write(path, b"other\n")?;
                }
                press(ws, "y", w, cx)?;
                ensure!(rows(ws, "restore-plan")? == 20);
                ensure!(store.list_scope(&root, None)?.len() == 20);
                std::fs::write(&paths[3], b"late\n")?;
                press(ws, "s", w, cx)?;
                ensure!(
                    ws.file_history.window.is_some(),
                    "a third conflict must require another decision"
                );
                ensure!(store.list_scope(&root, None)?.len() == 20);
                press(ws, "escape", w, cx)?;
                for path in &paths[1..4] {
                    std::fs::write(path, b"live\n")?;
                }
                press(ws, "b", w, cx)?;
                for path in &paths[1..3] {
                    std::fs::write(path, b"other\n")?;
                }
                for key in ["y", "s"] {
                    press(ws, key, w, cx)?;
                }
                ensure!(
                    ws.file_history.window.is_none(),
                    "explicit skip should restore 18 files"
                );
                let count = |ws: &Workspace, text: &str| {
                    ws.projects
                        .active()
                        .editor
                        .buffers()
                        .iter()
                        .filter(|b| b.vim.doc.text == text)
                        .count()
                };
                ensure!(count(ws, "before\n") == 18);
                let backups: Vec<_> = store
                    .list_scope(&root, None)?
                    .into_iter()
                    .filter(|e| e.source == HistorySource::BeforeRestore)
                    .collect();
                ensure!(backups.len() == 18);
                for item in &backups {
                    ensure!(
                        store.read(item)? == b"live\n" && item.change_set == backups[0].change_set
                    );
                }
                for (i, path) in paths.iter().enumerate() {
                    ensure!(
                        std::fs::read_to_string(path)?
                            == if (1..3).contains(&i) {
                                "other\n"
                            } else {
                                "live\n"
                            }
                    );
                }
                let group =
                    |ws: &mut Workspace, id: &str, w: &mut Window, cx: &mut Context<Workspace>| {
                        ws.execute_command(
                            id,
                            serde_json::json!({}),
                            Call::user(Source::Palette),
                            w,
                            cx,
                        )
                        .into_ready()
                        .expect("synchronous history")
                    };
                std::fs::write(&paths[4], b"external\n")?;
                ensure!(
                    group(ws, "workspace.undo_group", w, cx).unwrap_err().code == "stale_group"
                );
                ensure!(
                    count(ws, "before\n") == 18,
                    "external disk edit should reject the entire undo"
                );
                std::fs::write(&paths[4], b"live\n")?;
                group(ws, "workspace.undo_group", w, cx)?;
                ensure!(
                    count(ws, "live\n") == 18 && count(ws, "before\n") == 0,
                    "group undo"
                );
                std::fs::write(&paths[5], b"external\n")?;
                ensure!(
                    group(ws, "workspace.redo_group", w, cx).unwrap_err().code == "stale_group"
                );
                ensure!(count(ws, "live\n") == 18, "redo must also recheck disk");
                std::fs::write(&paths[5], b"live\n")?;
                group(ws, "workspace.redo_group", w, cx)?;
                ensure!(count(ws, "before\n") == 18);
                press(ws, "u", w, cx)?;
                ensure!(
                    count(ws, "before\n") == 17 && count(ws, "live\n") == 1,
                    "u is local"
                );
                press(ws, "ctrl-r", w, cx)?;
                ensure!(count(ws, "before\n") == 18);
                ensure!(
                    group(ws, "workspace.undo_group", w, cx).unwrap_err().code == "stale_group"
                );
                ensure!(
                    ws.projects
                        .active_mut()
                        .manager
                        .as_mut()
                        .context("manager")?
                        .select_path(&root)
                );
                for key in ["alt-h", "end", "enter", "x", "y"] {
                    press(ws, key, w, cx)?;
                }
                ensure!(count(ws, "after\n") == 20, "whole operation");
                let changed = ws.projects.active().editor.vim().doc.buffer_number();
                press(ws, "i", w, cx)?;
                ws.replace_text_in_range(None, "later ", w, cx);
                press(ws, "escape", w, cx)?;
                ensure!(
                    count(ws, "after\n") == 19,
                    "one edited buffer expected, got {}",
                    count(ws, "after\n")
                );
                let another = ws
                    .projects
                    .active()
                    .editor
                    .buffers()
                    .iter()
                    .find(|b| b.vim.doc.text == "after\n" && b.vim.doc.buffer_number() != changed)
                    .context("other buffer")?
                    .vim
                    .doc
                    .buffer_number();
                ensure!(ws.projects.active_mut().select_session_buffer(another, 0.));
                ensure!(
                    group(ws, "workspace.undo_group", w, cx).unwrap_err().code == "stale_group"
                );
                ensure!(
                    count(ws, "after\n") == 19,
                    "must reject partial undo, got {} unchanged",
                    count(ws, "after\n")
                );
                Ok(())
            })?
        },
    )
}

#[test]
#[ignore = "requires Windows DirectWrite and DirectX"]
fn native_file_history_visual_restore_uses_only_the_displayed_hunk() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let project = tmp.path().join("project");
    std::fs::create_dir(&project)?;
    let path = project.join("doc.txt");
    let live = b"\xef\xbb\xbflocal\r\nhead\r\nnew\r\ntail\r\n";
    std::fs::write(&path, live)?;
    let store = Arc::new(HistoryStore::open(tmp.path().join("store"))?);
    store.capture(
        &project,
        &path,
        b"head\nold\ntail\n",
        HistorySource::Baseline,
        None,
    )?;
    store.capture(
        &project,
        &path,
        b"head\nnew\ntail\n",
        HistorySource::Saved,
        None,
    )?;
    let options = Options::take(&mut vec!["--no-plugins".into()], tmp.path())?;
    native_test::run_async(
        project,
        options,
        |_| {},
        async move |handle, app| {
            let _tmp = tmp;
            prepare_layout(handle, app).await?;
            handle.update(app, |ws, w, cx| -> Result<()> {
                ws.open(path.clone(), w, cx);
                ws.file_history.store = Some(store);
                ws.open_file_history(w, cx);
                for key in ["enter", "j", "shift-v", "r", "y"] {
                    press(ws, key, w, cx)?;
                }
                ensure!(
                    ws.file_history.window.is_none(),
                    "complete hunk was not restored"
                );
                ensure!(
                    ws.projects.active().editor.vim().doc.file_bytes()
                        == b"\xef\xbb\xbflocal\r\nhead\r\nold\r\ntail\r\n",
                    "unrelated insertion, BOM, CRLF and unselected edits must survive"
                );
                ensure!(std::fs::read(&path)? == live);
                Ok(())
            })?
        },
    )
}

#[test]
#[ignore = "requires Windows DirectWrite and DirectX"]
fn native_history_commands_wait_for_real_revisions_and_refuse_stale_restore() -> Result<()> {
    use nanobug::commands::{Call, Source, Status, Target};
    use serde_json::json;
    let temp = tempfile::tempdir()?;
    let root = temp.path().join("sample");
    std::fs::create_dir(&root)?;
    let file = root.join("draft.txt");
    std::fs::write(&file, "current\n")?;
    let store = Arc::new(HistoryStore::open(temp.path().join("history"))?);
    store.capture(&root, &file, b"older\n", HistorySource::Checkpoint, None)?;
    store.capture(&root, &file, b"newer\n", HistorySource::Checkpoint, None)?;
    let options = Options::take(
        &mut vec![
            "--no-plugins".into(),
            "--plugin-profile".into(),
            temp.path().join("profile").into_os_string(),
        ],
        temp.path(),
    )?;
    native_test::run_async(
        root,
        options,
        |_| {},
        async move |handle, app| {
            let _temp = temp;
            prepare_layout(handle, app).await?;
            let call = Call::user(Source::Menu);
            let open = handle.update(app, |ws, w, cx| {
                ws.open(file.clone(), w, cx);
                ws.file_history.store = Some(store.clone());
                ws.execute_command("history.open", json!({}), call.clone(), w, cx)
            })?;
            ensure!(
                open.status() == Status::Running,
                "must wait for the real index, got {:?}",
                open.status()
            );
            open.wait().await?;
            let preview = handle.update(app, |ws, w, cx| -> Result<_> {
                ensure!(rows(ws, "history")? == 2);
                for binding in [
                    json!({"focus":"native","keys":"j","unbind":true}),
                    json!({"focus":"native","keys":"F8","command":"history.down","primary":true}),
                ] {
                    ws.execute_command(
                        "keymap.edit",
                        json!({"scope":"session","binding":binding}),
                        call.clone(),
                        w,
                        cx,
                    )
                    .into_ready()
                    .unwrap()?;
                }
                press(ws, "j", w, cx)?;
                ws.refresh_footer(cx);
                let hints = ws.footer_panel.read(cx).row_labels(0).concat();
                ensure!(
                    hints.contains("F8") && !hints.contains("j/k"),
                    "history hints: {hints}"
                );
                press(ws, "enter", w, cx)?;
                ensure!(
                    ws.file_history
                        .window
                        .as_ref()
                        .unwrap()
                        .comparison()
                        .context("newer")?
                        .bytes
                        .as_slice()
                        == b"newer\n"
                );
                press(ws, "escape", w, cx)?;
                press(ws, "f8", w, cx)?;
                ensure!(
                    ws.execute_command(
                        "history.compare",
                        json!({"id":"missing-row"}),
                        call.clone(),
                        w,
                        cx
                    )
                    .status()
                        == Status::Unavailable
                );
                let stale = call.clone().with_target(Target {
                    project: Some(u64::MAX),
                    ..Default::default()
                });
                ensure!(
                    ws.execute_command("history.compare", json!({}), stale, w, cx)
                        .status()
                        == Status::Unavailable
                );
                Ok(ws.execute_command("history.compare", json!({}), call.clone(), w, cx))
            })??;
            preview.wait().await?;
            let restore=handle.update(app,|ws,w,cx|->Result<_>{
            ensure!(ws.file_history.window.as_ref().unwrap().comparison().context("older")?.bytes.as_slice()==b"older\n");
            for binding in [json!({"focus":"native","keys":"y","unbind":true}),json!({"focus":"native","keys":"Y","unbind":true}),json!({"focus":"native","keys":"F9","command":"history.confirm","primary":true})]{
                ws.execute_command("keymap.edit",json!({"scope":"session","binding":binding}),call.clone(),w,cx).into_ready().unwrap()?;
            }
            let pending=ws.execute_command("history.restore",json!({}),call.clone(),w,cx);
            ensure!(pending.status()==Status::Running);
            ensure!(ws.execute_command("history.confirm",json!({}),Call::user(Source::Direct),w,cx).status()==Status::Denied);
            press(ws,"y",w,cx)?;
            ensure!(ws.file_history.window.as_ref().is_some_and(|history|history.confirming()),"old mnemonic accepted the restore");
            let area=ws.plugin_surface_area().context("history area")?;
            let layers=ws.native_panel_layers(area,w,cx).context("history layers")?;
            let items=layers.iter().filter(|layer|ws.native_overlay().unwrap().is_menu_layer(layer)).map(|layer|layer.panel.read(cx).row_labels(1).concat()).collect::<Vec<_>>();
            ensure!(items.iter().any(|row|row.contains("F9")),"stale button {items:?}");
            std::fs::write(&file,"external\n")?;
            press(ws,"f9",w,cx)?;
            ensure!(ws.file_history.window.as_ref().is_none_or(|history|!history.confirming()));
            Ok(pending)
        })??;
            ensure!(restore.wait().await.is_err());
            ensure!(std::fs::read(&file)? == b"external\n");
            handle.update(app, |ws, _, _| -> Result<()> {
                ensure!(ws.projects.active().editor.vim().doc.file_bytes() != b"older\n");
                Ok(())
            })?
        },
    )
}

#[test]
#[ignore = "requires Windows DirectWrite and DirectX"]
fn native_history_restore_cancels_old_answers_on_project_switch() -> Result<()> {
    use nanobug::commands::{Call, Source, Status, Target};
    use serde_json::json;
    let temp = tempfile::tempdir()?;
    let roots = [temp.path().join("first"), temp.path().join("second")];
    let store = Arc::new(HistoryStore::open(temp.path().join("store"))?);
    for dir in &roots {
        std::fs::create_dir(dir)?;
        let file = dir.join("same.txt");
        std::fs::write(&file, b"live")?;
        store.capture(dir, &file, b"draft", HistorySource::Checkpoint, None)?;
    }
    let options = Options::take(
        &mut vec![
            "--no-plugins".into(),
            "--plugin-profile".into(),
            temp.path().join("profile").into_os_string(),
        ],
        temp.path(),
    )?;
    native_test::run_async(
        roots[0].clone(),
        options,
        |_| {},
        async move |handle, app| {
            let _temp = temp;
            prepare_layout(handle, app).await?;
            let call = Call::user(Source::Menu);
            let pending = handle.update(app, |ws, w, cx| -> Result<_> {
                ws.file_history.store = Some(store);
                ws.open(roots[0].join("same.txt"), w, cx);
                let previous = ws.projects.active().plugin_scope;
                let stale = call.clone().with_target(Target {
                    project: Some(previous),
                    ..Default::default()
                });
                for key in ["space", "f", "h", "enter"] {
                    press(ws, key, w, cx)?;
                }
                let pending = ws.execute_command("history.restore", json!({}), call.clone(), w, cx);
                ensure!(pending.status() == Status::Running);
                let (tab, _) = ws.projects.add(roots[1].clone(), None);
                ensure!(ws.select_tab(tab, w, cx));
                ensure!(ws.file_history.window.is_none());
                ensure!(
                    ws.execute_command("history.confirm_save", json!({}), stale.clone(), w, cx)
                        .status()
                        == Status::Unavailable
                );
                ws.open(roots[1].join("same.txt"), w, cx);
                press(ws, "alt-h", w, cx)?;
                press(ws, "enter", w, cx)?;
                let current = ws.execute_command("history.restore", json!({}), call.clone(), w, cx);
                ensure!(current.status() == Status::Running);
                ensure!(
                    ws.execute_command("history.confirm_save", json!({}), stale, w, cx)
                        .status()
                        == Status::Unavailable
                );
                ensure!(ws.projects.active().editor.vim().doc.file_bytes() == b"live");
                press(ws, "escape", w, cx)?;
                ensure!(
                    ws.execute_command("history.confirm_save", json!({}), call.clone(), w, cx)
                        .status()
                        == Status::Unavailable
                );
                for key in ["escape", "escape"] {
                    press(ws, key, w, cx)?;
                }
                ensure!(ws.file_history.window.is_none());
                for keys in ["<Leader> f h", "<Leader> E"] {
                    let binding = json!({"keys":keys,"unbind":true});
                    ws.execute_command(
                        "keymap.edit",
                        json!({"scope":"session","binding":binding}),
                        call.clone(),
                        w,
                        cx,
                    )
                    .into_ready()
                    .unwrap()?;
                }
                for key in ["space", "f", "h", "space", "shift-e"] {
                    press(ws, key, w, cx)?;
                }
                ensure!(ws.file_history.window.is_none() && ws.file_picker.is_none());
                Ok([pending, current])
            })??;
            for job in pending {
                ensure!(job.wait().await.is_err());
            }
            for dir in roots {
                ensure!(std::fs::read(dir.join("same.txt"))? == b"live");
            }
            Ok(())
        },
    )
}

#[test]
#[ignore = "requires Windows DirectWrite and DirectX"]
fn native_history_restore_rejects_revised_hidden_draft_even_when_bytes_match() -> Result<()> {
    use nanobug::commands::{Call, Source, Status};
    use serde_json::json;
    let temp = tempfile::tempdir()?;
    let root = temp.path().join("sample");
    std::fs::create_dir(&root)?;
    let root = root.canonicalize()?;
    let path = root.join("draft.txt");
    std::fs::write(&path, b"live")?;
    let store = Arc::new(HistoryStore::open(temp.path().join("store"))?);
    store.capture(&root, &path, b"older", HistorySource::Checkpoint, None)?;
    let options = Options::take(
        &mut vec![
            "--no-plugins".into(),
            "--plugin-profile".into(),
            temp.path().join("profile").into_os_string(),
        ],
        temp.path(),
    )?;
    native_test::run_async(
        root,
        options,
        |_| {},
        async move |handle, app| {
            let _temp = temp;
            prepare_layout(handle, app).await?;
            let job = handle.update(app, |ws, w, cx| -> Result<_> {
                ws.file_history.store = Some(store);
                let mut hidden = ws.projects.active_mut().comparison_document(&path)?;
                hidden.replace(0..1, "L", true);
                ws.sync(w, cx);
                let opening = ws.projects.active().editor.vim().doc.opening;
                ensure!(
                    ws.projects
                        .active_mut()
                        .manager
                        .as_mut()
                        .unwrap()
                        .select_path(&path)
                );
                for key in ["alt-h", "enter"] {
                    press(ws, key, w, cx)?;
                }
                let description = ws
                    .file_history
                    .window
                    .as_ref()
                    .unwrap()
                    .comparison()
                    .context("hidden comparison")?;
                ensure!(description.current == b"Live");
                let revision = hidden.revision;
                let call = Call::user(Source::Keyboard);
                let job =
                    ws.execute_command("history.restore", json!({}), call.macro_playback(), w, cx);
                ensure!(job.status() == Status::Running);
                ensure!(
                    ws.execute_command(
                        "history.confirm_save",
                        json!({}),
                        call.macro_playback(),
                        w,
                        cx
                    )
                    .status()
                        == Status::Denied
                );
                hidden.replace(1..2, "I", true);
                hidden.replace(1..2, "i", true);
                ws.sync(w, cx);
                ensure!(revision != hidden.revision && hidden.file_bytes() == b"Live");
                ws.execute_command("history.confirm_save", json!({}), call, w, cx);
                hidden.refresh_shared();
                ensure!(hidden.file_bytes() == b"Live" && hidden.modified());
                ensure!(ws.projects.active().editor.vim().doc.opening == opening);
                Ok(job)
            })??;
            ensure!(job.wait().await.is_err() && std::fs::read(path)? == b"live");
            Ok(())
        },
    )
}

#[test]
#[ignore = "uses a native Windows window and its isolated test clipboard"]
fn native_history_menu_and_text_commands_follow_the_live_selection_and_context() -> Result<()> {
    use nanobug::commands::{Call, Origin, Source, Status};
    use serde_json::json;
    let temp = tempfile::tempdir()?;
    let root = temp.path().join("sample");
    std::fs::create_dir(&root)?;
    let file = root.join("draft.txt");
    std::fs::write(&file, "current\n")?;
    let store = Arc::new(HistoryStore::open(temp.path().join("history"))?);
    store.capture(&root, &file, b"original\n", HistorySource::Checkpoint, None)?;
    let options = Options::take(
        &mut vec![
            "--no-plugins".into(),
            "--plugin-profile".into(),
            temp.path().join("profile").into_os_string(),
        ],
        temp.path(),
    )?;
    native_test::run_async(
        root.clone(),
        options,
        |_| {},
        async move |handle, app| {
            let _temp = temp;
            prepare_layout(handle, app).await?;
            let call = Call::user(Source::Menu);
            handle
                .update(app, |ws, w, cx| {
                    ws.open(file.clone(), w, cx);
                    ws.file_history.store = Some(store.clone());
                    ws.execute_command("history.open", json!({}), call.clone(), w, cx)
                })?
                .wait()
                .await?;
            handle.update(app,|ws,w,cx|->Result<()>{
                ws.execute_command("history.scroll_panel",json!({"rows":1,"columns":-2}),call.clone(),w,cx)
                    .into_ready().unwrap()?;
                ensure!(ws.execute_command("panel.scroll",json!({"rows":1}),call.clone(),w,cx)
                    .into_ready().unwrap().is_err());
            press(ws,"m",w,cx)?;
            for _ in 0..3 {press(ws,"down",w,cx)?;}
            ensure!(ws.native_overlay().unwrap().selected_menu_action()==Some("label"));
            press(ws,"enter",w,cx)?;
            ensure!(ws.accepts_text_input(w,cx),"selected menu row should open the label field");
            for binding in [json!({"focus":"native","text":true,"keys":"Ctrl+v","unbind":true}),json!({"focus":"native","text":true,"keys":"F8","command":"history.paste_text","primary":true})]{
                ws.execute_command("keymap.edit",json!({"scope":"session","binding":binding}),call.clone(),w,cx).into_ready().unwrap()?;
            }
            cx.write_to_clipboard(gpui::ClipboardItem::new_string("校验".into()));
            let restricted=Call::restricted(Origin::User(Source::Menu),["history.read"]);
            ensure!(ws.execute_command("history.paste_text",json!({}),restricted,w,cx).status()==Status::Denied);
            ensure!(ws.execute_command("history.paste_text",json!({}),Call::user(Source::Direct),w,cx)
                .into_ready().unwrap().is_err(),"history accepted non-interactive paste");
            press(ws,"ctrl-v",w,cx)?;
            ensure!(ws.native_overlay().unwrap().editor().unwrap().vim().doc.text.is_empty(),"unbound history paste still inserted text");
            press(ws,"f8",w,cx)?;
            ensure!(ws.native_overlay().unwrap().editor().unwrap().vim().doc.text=="校验");
                ensure!(ws.execute_command("history.select_range",json!({"cursor":1}),call.clone(),w,cx)
                    .into_ready().unwrap().is_err(),"cursor split a UTF-8 character");
                ws.execute_command("history.select_range",json!({"cursor":3}),call.clone(),w,cx)
                    .into_ready().unwrap()?;
                ensure!(ws.native_overlay().unwrap().editor().unwrap().vim().doc.cursor==3);
            press(ws,"enter",w,cx)?;
            ensure!(store.list_file(&root,&file)?.iter().any(|e|e.label.as_deref()==Some("校验")));
            ensure!(ws.execute_command("history.paste_text",json!({}),call.clone(),w,cx).status()==Status::Unavailable);
            press(ws,"/",w,cx)?;
            for (index, value) in ["校验", "2024-01-01", "2025-01-01"].into_iter().enumerate() {
                if index > 0 {
                    press(ws,"tab",w,cx)?;
                }
                ensure!(ws.accepts_text_input(w, cx));
                cx.write_to_clipboard(gpui::ClipboardItem::new_string(value.into()));
                press(ws,"ctrl-v",w,cx)?;
                ensure!(ws.native_overlay().unwrap().editor().unwrap().vim().doc.text.is_empty(),
                    "unbound paste changed a history filter");
                press(ws,"f8",w,cx)?;
                ensure!(ws.native_overlay().unwrap().editor().unwrap().vim().doc.text == value);
            }
            press(ws,"escape",w,cx)?;
            ensure!(!ws.accepts_text_input(w,cx) && ws.projects.active().editor.vim().doc.text == "current\n");
            Ok(())
        })??;
            handle
                .update(app, |ws, w, cx| {
                    ws.execute_command(
                        "history.checkpoint",
                        json!({"label":"second-version"}),
                        call.clone(),
                        w,
                        cx,
                    )
                })?
                .wait()
                .await?;
            ensure!(
                store
                    .list_file(&root, &file)?
                    .iter()
                    .any(|e| e.label.as_deref() == Some("second-version"))
            );
            handle
                .update(app, |ws, w, cx| {
                    ws.execute_command(
                        "history.filter",
                        json!({"text":"second-version"}),
                        call.clone(),
                        w,
                        cx,
                    )
                })?
                .wait()
                .await?;
            handle.update(app, |ws, _, _| -> Result<()> {
                ensure!(rows(ws, "history")? == 1);
                Ok(())
            })??;
            Ok(())
        },
    )
}
