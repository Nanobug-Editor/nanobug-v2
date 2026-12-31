//! Explorer filtering through the real command table, native input and a temporary project.
use super::*;
use nanobug::commands::{Call, Source};
use serde_json::json;
use std::path::PathBuf;

mod notice;

#[test]
#[ignore = "uses an isolated native Windows workspace"]
fn native_explorer_filter_narrow_window_keeps_search_and_selected_input_above_results() -> Result<()>
{
    let (_temp, root, options) = project()?;
    let name = "服务-入口.rs";
    fs::write(root.join(name), "web")?;
    fs::write(root.join("服务-测试.rs"), "test")?;
    fs::write(root.join("配置.toml"), "cfg")?;
    native_test::run_async(
        root.clone(),
        options,
        |ws| ws.projects.active_mut().focus_pane(Focus::Manager),
        async move |handle, app| {
            native_test::prepare_project_layout(handle, app).await?;
            handle.update(app, |ws, w, cx| press(ws, "/", w, cx))??;
            capture_filter(handle, app, "empty").await?;
            app.update_window(handle.into(), |_, w, _| w.resize(size(px(440.), px(330.))))?;
            app.background_executor()
                .timer(Duration::from_millis(60))
                .await;
            handle.update(app, |ws, w, cx| -> Result<()> {
                ws.sync(w, cx);
                let area = ws.manager_dialog_area().context("small dialog")?;
                ensure!(area.w < 68 && area.h >= 6, "unexpected dialog {area:?}");
                ws.replace_text_in_range(None, "服务", w, cx);
                press(ws, "ctrl-a", w, cx)?;
                let caret = ws.caret();
                let body = ws.tree_filter().unwrap().body(area);
                let title = ws.popup_panel.read(cx).row_labels(0).concat();
                ensure!(
                    title.ends_with("· 2")
                        && ws.spacing.columns(&title) <= area.border_title_columns(None).len(),
                    "clipped count in {title}"
                );
                ensure!(
                    caret.3
                        && caret.4
                        && caret.1 < body.y as f32
                        && caret.0 < (area.x + area.w - 1) as f32
                );
                ensure!(ws.last_cursor_space == Some(CursorSpace::FilePickerInput));
                ensure!(
                    ws.popup_panel
                        .read(cx)
                        .row_labels(caret.1 as usize - area.y)
                        .concat()
                        .contains("服务")
                );
                ensure!(
                    ws.palette_body
                        .read(cx)
                        .row_labels(0)
                        .concat()
                        .contains(name)
                );
                ensure!(body.y + body.h <= area.y + area.h - 3);
                Ok(())
            })??;
            capture_filter(handle, app, "narrow").await?;
            handle.update(app, |ws, w, cx| -> Result<()> {
                ws.replace_text_in_range(None, "测试", w, cx);
                press(ws, "enter", w, cx)?;
                let tree = ws.projects.active().manager.as_ref().unwrap().tree();
                ensure!(tree.entries[tree.selected].path == root.join("服务-测试.rs"));
                Ok(())
            })?
        },
    )
}

fn filter_button(ws: &Workspace, locate: bool) -> Result<gpui::Point<gpui::Pixels>> {
    use crate::ui::components::grid_confirm::ButtonAlign;
    let area = ws.manager_dialog_area().context("filter was dismissed")?;
    let buttons = ws
        .filter_controls()
        .0
        .slots(2..area.w - 2, ButtonAlign::Center, 2, &ws.spacing);
    let button = buttons
        .iter()
        .find(|slot| slot.action == locate)
        .context("missing filter button")?;
    Ok(ws.metrics.at(
        (area.x + button.columns.start) as f32 + 1.5,
        (area.y + area.h - 3) as f32 + 0.5,
    ))
}

#[test]
#[ignore = "uses an isolated native Windows workspace"]
fn native_explorer_filter_empty_and_collapsed_paths_keep_hidden_marks_and_allow_mouse_exit()
-> Result<()> {
    use nanobug::commands::{Origin, Status};
    let (_temp, root, options) = project()?;
    let folder = root.join("folder");
    let hidden = folder.join("隐藏.txt");
    fs::create_dir(&folder)?;
    fs::write(&hidden, "guard")?;
    native_test::run_async(
        root,
        options,
        |ws| ws.projects.active_mut().focus_pane(Focus::Manager),
        async move |handle, app| {
            native_test::prepare_project_layout(handle, app).await?;
            let (cancel, mark) = handle.update(app, |ws, w, cx| -> Result<_> {
                let restricted =
                    Call::restricted(Origin::User(Source::Keyboard), ["explorer.filter_paste"]);
                ensure!(
                    ws.execute_command("explorer.filter", json!({}), restricted.clone(), w, cx)
                        .status()
                        == Status::Denied
                );
                bind(
                    ws,
                    json!({"keys":"Escape","modal":"explorer_filter","unbind":true}),
                    w,
                    cx,
                )?;
                for key in ["down", "right", "down", "s", "left"] {
                    press(ws, key, w, cx)?;
                }
                let mark = ws
                    .notification_layer(cx)
                    .context("marked item notice")?
                    .panel;
                press(ws, "/", w, cx)?;
                ensure!(ws.tree_filter().context("filter")?.len() == 1);
                cx.write_to_clipboard(gpui::ClipboardItem::new_string("隐\r\n藏".into()));
                ensure!(
                    ws.execute_command("explorer.filter_paste", json!({}), restricted, w, cx)
                        .status()
                        == Status::Denied
                );
                ensure!(ws.manager_dialog.as_ref().unwrap().value.is_empty());
                press(ws, "ctrl-v", w, cx)?;
                ensure!(ws.manager_dialog.as_ref().unwrap().value == "隐藏");
                ensure!(ws.tree_filter().unwrap().len() == 0);
                ensure!(
                    ws.palette_body
                        .read(cx)
                        .row_labels(0)
                        .concat()
                        .contains(nanobug::i18n::text("picker.no_matches")),
                    "wrong empty-state message"
                );
                press(ws, "ctrl-a", w, cx)?;
                press(ws, "backspace", w, cx)?;
                ensure!(
                    ws.tree_filter()
                        .unwrap()
                        .selected()
                        .is_some_and(|entry| entry.path == folder)
                );
                press(ws, "ctrl-a", w, cx)?;
                ws.replace_text_in_range(None, "absent", w, cx);
                press(ws, "enter", w, cx)?;
                ensure!(ws.notification_layer(cx).is_some());
                press(ws, "escape", w, cx)?;
                Ok((
                    filter_button(ws, false).context("unbound escape dismissed filter")?,
                    mark,
                ))
            })??;
            native_test::click(handle, app, cancel)?;
            handle.update(app, |ws, w, cx| -> Result<()> {
                ensure!(ws.tree_filter().is_none());
                let remaining = ws.notification_layers(cx);
                ensure!(
                    remaining.len() == 1 && remaining[0].0.panel == mark,
                    "clicking Cancel should leave only the mark notice"
                );
                let tree = ws.projects.active().manager.as_ref().unwrap().tree();
                ensure!(
                    tree.entries[tree.selected].path == folder
                        && tree.marked.contains(&hidden)
                        && !tree.expanded.contains(&folder)
                );
                press(ws, "left", w, cx)?;
                press(ws, "/", w, cx)?;
                press(ws, "enter", w, cx)?;
                ensure!(
                    ws.tree_filter()
                        .context("empty filter closed on confirmation")?
                        .len()
                        == 0
                );
                ensure!(fs::read_to_string(&hidden)? == "guard");
                Ok(())
            })?
        },
    )
}

#[test]
#[ignore = "uses an isolated native Windows workspace"]
fn native_explorer_filter_retires_when_project_or_focus_changes_and_rejects_stale_files()
-> Result<()> {
    use nanobug::commands::{Status, Target};
    let (_temp, root, options) = project()?;
    let next = root.with_file_name("other");
    fs::create_dir(&next)?;
    let victim = root.join("needle.txt");
    fs::write(&victim, "old")?;
    fs::write(next.join("needle.txt"), "other")?;
    fs::write(root.join("guard.txt"), "guard")?;
    native_test::run_async(
        root.clone(),
        options,
        |ws| ws.projects.active_mut().focus_pane(Focus::Manager),
        async move |handle, app| {
            native_test::prepare_project_layout(handle, app).await?;
            handle.update(app, |ws, w, cx| -> Result<()> {
                let call = Call::user(Source::Direct);
                let first = ws.projects.active().plugin_scope;
                ws.execute_command(
                    "explorer.select",
                    json!({"path":root.join("guard.txt")}),
                    call.clone(),
                    w,
                    cx,
                )
                .into_ready()
                .unwrap()?;
                press(ws, "/", w, cx)?;
                press(ws, "ctrl-v", w, cx)?;
                ensure!(ws.notification_layer(cx).is_some());
                ws.replace_and_mark_text_in_range(None, "原", None, w, cx);
                ws.open_project(&next, w, cx);
                ws.sync(w, cx);
                ensure!(
                    ws.projects.active().root == next && ws.shortcut_modal().is_none(),
                    "previous project's filter survived tab switch"
                );
                ensure!(ws.marked_text_range(w, cx).is_none());
                ensure!(ws.notification_layers(cx).is_empty());
                ws.projects.active_mut().focus_pane(Focus::Manager);
                let stale = call.clone().with_target(Target {
                    project: Some(first),
                    ..Default::default()
                });
                ensure!(
                    ws.execute_command("explorer.filter", json!({}), stale, w, cx)
                        .status()
                        == Status::Unavailable
                );
                press(ws, "/", w, cx)?;
                press(ws, "ctrl-v", w, cx)?;
                ensure!(ws.notification_layer(cx).is_some());
                ws.projects.active_mut().focus_pane(Focus::Editor);
                ws.sync(w, cx);
                ensure!(ws.notification_layers(cx).is_empty());
                ensure!(
                    ws.shortcut_modal().is_none(),
                    "orphaned filter captured editor input"
                );
                ensure!(ws.select_tab(0, w, cx));
                ws.sync(w, cx);
                ensure!(ws.projects.active().focus == Focus::Manager);
                for change in ["rename", "delete", "directory"] {
                    press(ws, "/", w, cx)?;
                    ws.replace_text_in_range(None, "needle", w, cx);
                    ensure!(
                        ws.execute_command(
                            "files.rename",
                            json!({"name":"wrong.txt"}),
                            call.clone(),
                            w,
                            cx
                        )
                        .status()
                            == Status::Unavailable
                    );
                    match change {
                        "rename" => fs::rename(&victim, root.join("moved.txt"))?,
                        "delete" => fs::remove_file(&victim)?,
                        _ => {
                            fs::remove_file(&victim)?;
                            fs::create_dir(&victim)?;
                        }
                    }
                    press(ws, "enter", w, cx)?;
                    ensure!(!ws.accepts_text_input(w, cx));
                    let tree = ws.projects.active().manager.as_ref().unwrap().tree();
                    ensure!(tree.entries[tree.selected].path == root.join("guard.txt"));
                    ensure!(
                        !root.join("wrong.txt").exists()
                            && fs::read_to_string(root.join("guard.txt"))? == "guard"
                    );
                    ensure!(ws.notifications.latest().is_some_and(|notice| {
                        notice.matches_message(
                            crate::grid::render::MessageLevel::Warning,
                            nanobug::i18n::text("manager.filter_changed"),
                        )
                    }));
                    if change != "directory" {
                        fs::write(&victim, "old")?;
                    }
                }
                ensure!(fs::read_to_string(next.join("needle.txt"))? == "other");
                Ok(())
            })?
        },
    )
}

#[test]
#[ignore = "uses an isolated native Windows workspace"]
fn native_explorer_filter_scroll_stays_in_the_list_and_cancel_preserves_the_tree_anchor()
-> Result<()> {
    let (_temp, root, options) = project()?;
    for index in 0..64 {
        fs::write(root.join(format!("sample-{index:02}.rs")), "")?;
    }
    native_test::run_async(
        root,
        options,
        |ws| ws.projects.active_mut().focus_pane(Focus::Manager),
        async move |handle, app| {
            native_test::prepare_project_layout(handle, app).await?;
            let initial = handle.update(app, |ws, w, cx| -> Result<_> {
                press(ws, "end", w, cx)?;
                press(ws, "s", w, cx)?;
                let state = ws
                    .projects
                    .active()
                    .manager
                    .as_ref()
                    .unwrap()
                    .project_snapshot();
                press(ws, "/", w, cx)?;
                ws.replace_text_in_range(None, "sample-", w, cx);
                let area = ws.manager_dialog_area().context("filter area")?;
                let wheel =
                    |ws: &mut Workspace, lines, w: &mut Window, cx: &mut Context<Workspace>| {
                        ws.scroll(
                            &gpui::ScrollEvent {
                                position: area.pixels(ws.metrics).center(),
                                delta: gpui::ScrollDelta::Lines(gpui::point(0., lines)),
                                ..Default::default()
                            },
                            w,
                            cx,
                        );
                    };
                wheel(ws, -5., w, cx);
                ensure!(
                    ws.tree_filter().unwrap().scrolling(),
                    "wheel did not start a smooth list scroll"
                );
                wheel(ws, -8., w, cx);
                wheel(ws, 80., w, cx);
                wheel(ws, -80., w, cx);
                Ok(state)
            })??;
            let deadline = std::time::Instant::now() + Duration::from_secs(4);
            loop {
                if handle.update(app, |ws, w, cx| {
                    ws.scroll_frame([nanobug::animation::scroll::ScrollInput::Advance; 3], w, cx);
                    !ws.tree_filter().unwrap().scrolling()
                })? {
                    break;
                }
                ensure!(std::time::Instant::now() < deadline);
                app.background_executor()
                    .timer(Duration::from_millis(12))
                    .await;
            }
            handle.update(app, |ws, w, cx| -> Result<()> {
                let area = ws.manager_dialog_area().context("filter area")?;
                let filter = ws.tree_filter().unwrap();
                ensure!(filter.fraction() == 0.);
                let last = filter.body(area).h - 1;
                ensure!(
                    ws.palette_body
                        .read(cx)
                        .row_labels(last)
                        .concat()
                        .contains("sample-63.rs")
                );
                for _ in 0..8 {
                    press(ws, "down", w, cx)?;
                }
                press(ws, "escape", w, cx)?;
                ensure!(
                    ws.projects
                        .active()
                        .manager
                        .as_ref()
                        .unwrap()
                        .project_snapshot()
                        == initial
                );
                ensure!(ws.projects.active().editor.buffer().scroll.y().target() == 0);
                Ok(())
            })?
        },
    )
}

#[test]
#[ignore = "uses an isolated native Windows workspace"]
fn native_explorer_filter_draws_matching_paths_and_picks_the_clicked_result_after_reorder()
-> Result<()> {
    let (_temp, root, options) = project()?;
    fs::write(root.join("alpha.txt"), "")?;
    fs::write(root.join("beta.rs"), "")?;
    fs::write(root.join("gamma.rs"), "")?;
    let deep = root.join("src/中文");
    fs::create_dir_all(&deep)?;
    fs::write(deep.join("unloaded.rs"), "")?;
    native_test::run_async(
        root.clone(),
        options,
        |ws| ws.projects.active_mut().focus_pane(Focus::Manager),
        async move |handle, app| {
            native_test::prepare_project_layout(handle, app).await?;
            handle.update(app, |ws, w, cx| -> Result<()> {
                press(ws, "/", w, cx)?;
                let field = || ws.popup_panel.read(cx).row_labels(2).concat();
                ensure!(
                    field().contains(nanobug::i18n::text("manager.filter_placeholder")),
                    "empty field lacks a path prompt"
                );
                ws.replace_text_in_range(None, ".rs", w, cx);
                let area = ws.manager_dialog_area().context("filter dialog")?;
                ensure!(area.h >= 7, "missing the scrollable result list");
                ensure!(
                    ws.popup_panel
                        .read(cx)
                        .row_labels(2)
                        .concat()
                        .contains(".rs")
                );
                let caret = ws.manager_dialog.as_ref().unwrap().caret(area, &ws.spacing);
                ensure!(caret.1 == (area.y + 2) as f32);
                ws.mouse_down(
                    &MouseDownEvent {
                        button: MouseButton::Left,
                        position: ws.metrics.at(area.x as f32 + 4.1, caret.1 + 0.5),
                        click_count: 1,
                        ..Default::default()
                    },
                    w,
                    cx,
                );
                ws.replace_text_in_range(None, "x", w, cx);
                ensure!(
                    ws.manager_dialog.as_ref().unwrap().value == "x.rs",
                    "search icon and field use different hit geometry"
                );
                press(ws, "backspace", w, cx)?;
                let labels = |row| ws.palette_body.read(cx).row_labels(row).concat();
                ensure!(labels(0).contains("beta.rs") && labels(1).contains("gamma.rs"));
                ensure!(
                    labels(2).is_empty(),
                    "filter must not scan unopened directories"
                );
                press(ws, "end", w, cx)?;
                Ok(())
            })??;
            capture_filter(handle, app, "").await?;
            let second = handle.update(app, |ws, w, cx| -> Result<_> {
                let tree = ws.projects.active_mut().manager.as_mut().unwrap();
                fs::write(root.join("aaa.rs"), "")?;
                tree.refresh()?;
                ws.sync(w, cx);
                ensure!(
                    ws.palette_body
                        .read(cx)
                        .row_labels(1)
                        .concat()
                        .contains("gamma.rs")
                );
                let area = ws.manager_dialog_area().context("filter after refresh")?;
                let body = ws.tree_filter().unwrap().body(area);
                Ok(ws.metrics.at(body.x as f32 + 4.5, body.y as f32 + 1.5))
            })??;
            capture_filter(handle, app, "refresh").await?;
            native_test::click(handle, app, second)?;
            handle.update(app, |ws, w, cx| -> Result<()> {
                ensure!(ws.accepts_text_input(w, cx));
                ws.mouse_down(
                    &MouseDownEvent {
                        button: MouseButton::Left,
                        position: second,
                        click_count: 2,
                        ..Default::default()
                    },
                    w,
                    cx,
                );
                ensure!(!ws.accepts_text_input(w, cx));
                let tree = ws.projects.active().manager.as_ref().unwrap().tree();
                ensure!(tree.entries[tree.selected].path == root.join("gamma.rs"));
                ensure!(!tree.expanded.contains(&root.join("src")));
                Ok(())
            })?
        },
    )
}

async fn capture_filter(
    handle: WindowHandle<Workspace>,
    app: &mut AsyncApp,
    state: &str,
) -> Result<()> {
    let Some(dir) = std::env::var_os("NANOBUG_MANAGER_MENU_CAPTURE") else {
        return Ok(());
    };
    let deadline = std::time::Instant::now() + Duration::from_secs(4);
    loop {
        app.update_window(handle.into(), |_, w, cx| w.draw(cx).clear(cx))?;
        if handle.update(app, |ws, _, _| ws.motion.dialog.pose().opacity == 1.)? {
            break;
        }
        ensure!(
            std::time::Instant::now() < deadline,
            "filter did not settle"
        );
        app.background_executor()
            .timer(Duration::from_millis(16))
            .await;
    }
    let locale = nanobug::i18n::locale().tag();
    let suffix = if state.is_empty() {
        String::new()
    } else {
        format!("{state}-")
    };
    fs::create_dir_all(&dir)?;
    app.update_window(handle.into(), |_, w, _| {
        w.render_to_image()?
            .save(PathBuf::from(dir).join(format!("filter-{suffix}{locale}.png")))?;
        Ok(())
    })?
}

#[test]
#[ignore = "uses an isolated native Windows workspace"]
fn native_explorer_filter_uses_the_same_rebound_action_from_title_menu_and_palette() -> Result<()> {
    use nanobug::i18n;
    let (_temp, root, options) = project()?;
    fs::write(root.join("entry.rs"), "")?;
    native_test::run_async(
        root,
        options,
        |ws| ws.projects.active_mut().focus_pane(Focus::Manager),
        async move |handle, app| {
            native_test::prepare_project_layout(handle, app).await?;
            let button = handle.update(app, |ws, w, cx| -> Result<_> {
                for binding in [
                    json!({"keys":"/","focus":"explorer","unbind":true}),
                    json!({"keys":"F8","focus":"explorer","command":"explorer.filter","primary":true}),
                ] {
                    bind(ws, binding, w, cx)?;
                }
                let labels = ws.manager_chrome.read(cx).row_labels(0).concat();
                ensure!(labels.contains("F8") && !labels.contains('/'), "missing rebound title button in {labels}");
                let area = ws.layout.tree;
                let left = area.x + area.border_title_columns(None).start;
                let caption = ws.spacing.columns(i18n::text("manager.title"));
                Ok(ws.metrics.at((left + caption) as f32 + 2.5, area.y as f32 + 0.5))
            })??;
            native_test::click(handle, app, button)?;
            handle.update(app, |ws, w, cx| -> Result<()> {
                ensure!(ws.shortcut_modal() == Some("explorer_filter"));
                press(ws, "escape", w, cx)?;
                let body = ManagerWindow::body(ws.layout.tree);
                ws.right_mouse_down(
                    &MouseDownEvent {
                        button: MouseButton::Right,
                        click_count: 1,
                        position: ws.metrics.at(body.x as f32 + 2.5, body.y as f32 + 3.5),
                        ..Default::default()
                    },
                    w,
                    cx,
                );
                press(ws, "end", w, cx)?;
                press(ws, "up", w, cx)?;
                let item = ws
                    .cursor_menu()
                    .and_then(|menu| menu.selected())
                    .context("filter menu item")?;
                ensure!(item.id == "manager_menu.filter" && item.shortcut.as_deref() == Some("F8"));
                press(ws, "i", w, cx)?;
                ensure!(ws.shortcut_modal() == Some("explorer_filter"));
                press(ws, "escape", w, cx)?;
                press(ws, "ctrl-shift-p", w, cx)?;
                ws.replace_text_in_range(None, "explorer.filter", w, cx);
                let row = ws
                    .palette
                    .as_ref()
                    .and_then(|palette| palette.selected())
                    .context("filter command")?;
                ensure!(row.id == "explorer.filter" && row.disabled.is_none());
                press(ws, "enter", w, cx)?;
                ensure!(ws.shortcut_modal() == Some("explorer_filter"));
                press(ws, "escape", w, cx)?;
                ensure!(ws.projects.active().focus == Focus::Manager);
                Ok(())
            })?
        },
    )
}

#[test]
#[ignore = "uses an isolated native Windows workspace"]
fn native_explorer_filter_rebinds_modal_keys_and_keeps_ime_text_local() -> Result<()> {
    let (_temp, root, options) = project()?;
    for name in ["a.rs", "b.rs", "中文j.rs"] {
        fs::write(root.join(name), name)?;
    }
    native_test::run_async(
        root.clone(),
        options,
        |ws| ws.projects.active_mut().focus_pane(Focus::Manager),
        async move |handle, app| {
            native_test::prepare_project_layout(handle, app).await?;
            handle.update(app, |ws, w, cx| -> Result<()> {
                press(ws, "/", w, cx)?;
                ensure!(ws.accepts_text_input(w, cx), "missing default Explorer filter key");
                ws.replace_and_mark_text_in_range(None, "中", None, w, cx);
                ensure!(ws.marked_text_range(w, cx).is_some());
                press(ws, "enter", w, cx)?;
                ensure!(ws.marked_text_range(w, cx).is_some());
                ws.replace_text_in_range(None, "中文j", w, cx);
                press(ws, "enter", w, cx)?;
                ensure!(!ws.accepts_text_input(w, cx));
                let selected = |ws: &Workspace| {
                    let tree = ws.projects.active().manager.as_ref().unwrap().tree();
                    tree.entries[tree.selected].path.clone()
                };
                ensure!(selected(ws) == root.join("中文j.rs"));
                press(ws, "k", w, cx)?;
                ensure!(selected(ws) == root.join("b.rs"));
                for binding in [
                    json!({"keys":"/","focus":"explorer","unbind":true}),
                    json!({"keys":"F8","focus":"explorer","command":"explorer.filter","primary":true}),
                    json!({"keys":"Enter","modal":"explorer_filter","unbind":true}),
                    json!({"keys":"F9","modal":"explorer_filter","command":"explorer.filter_accept","primary":true}),
                ] {
                    bind(ws, binding, w, cx)?;
                }
                press(ws, "/", w, cx)?;
                ensure!(!ws.accepts_native_text());
                ensure!(ws.command_hints().primary("explorer.filter").as_deref() == Some("F8"));
                press(ws, "f8", w, cx)?;
                ws.replace_text_in_range(None, ".rs", w, cx);
                press(ws, "down", w, cx)?;
                press(ws, "left", w, cx)?;
                press(ws, "enter", w, cx)?;
                ensure!(ws.accepts_native_text() && selected(ws) == root.join("b.rs"));
                press(ws, "escape", w, cx)?;
                ensure!(!ws.accepts_native_text() && selected(ws) == root.join("b.rs"));
                press(ws, "f8", w, cx)?;
                ws.replace_text_in_range(None, ".bad", w, cx);
                press(ws, "f9", w, cx)?;
                ensure!(ws.accepts_native_text(), "unmatched query must remain editable");
                press(ws, "ctrl-a", w, cx)?;
                ws.replace_text_in_range(None, ".rs", w, cx);
                press(ws, "down", w, cx)?;
                press(ws, "down", w, cx)?;
                press(ws, "f9", w, cx)?;
                ensure!(!ws.accepts_native_text() && selected(ws) == root.join("中文j.rs"));
                Ok(())
            })?
        },
    )
}

#[test]
#[ignore = "uses an isolated native Windows workspace"]
fn native_explorer_filter_locates_loaded_paths_without_opening_or_losing_marks() -> Result<()> {
    let (_temp, root, options) = project()?;
    let src = root.join("src");
    let child = src.join("项目");
    let target = child.join("记录.RS");
    let other = root.join("记录.rs");
    fs::create_dir_all(&child)?;
    fs::write(&target, "inside")?;
    fs::write(&other, "outside")?;
    native_test::run_async(
        root,
        options,
        |ws| ws.projects.active_mut().focus_pane(Focus::Manager),
        async move |handle, app| {
            native_test::prepare_project_layout(handle, app).await?;
            handle.update(app, |ws, w, cx| -> Result<()> {
                let call = Call::user(Source::Direct);
                for path in [&src, &child, &other] {
                    ws.execute_command(
                        "explorer.select",
                        json!({"path":path}),
                        call.clone(),
                        w,
                        cx,
                    )
                    .into_ready()
                    .unwrap()?;
                    press(ws, if path == &other { "s" } else { "right" }, w, cx)?;
                }
                ws.execute_command("explorer.filter", json!({}), call, w, cx)
                    .into_ready()
                    .unwrap()?;
                ensure!(ws.accepts_text_input(w, cx));
                ws.replace_text_in_range(None, "SRC/项目/记录.rs", w, cx);
                press(ws, "enter", w, cx)?;
                ensure!(!ws.accepts_text_input(w, cx));
                let project = ws.projects.active();
                let tree = project.manager.as_ref().unwrap().tree();
                ensure!(
                    project.focus == Focus::Manager && tree.entries[tree.selected].path == target
                );
                ensure!(tree.marked.contains(&other) && tree.expanded.contains(&child));
                ensure!(project.editor.vim().doc.path.is_none());
                press(ws, "enter", w, cx)?;
                ensure!(ws.projects.active().editor.vim().doc.path.as_ref() == Some(&target));
                Ok(())
            })?
        },
    )
}
