//! Keep pending actions tied to the displayed file during pointer input and later frames.
use super::*;
use gpui::{ScrollDelta, ScrollEvent, point};
use nanobug::animation::scroll::ScrollInput;
use serde_json::json;

#[test]
#[ignore = "uses an isolated native Windows workspace"]
fn native_explorer_filter_double_click_rejects_a_row_replaced_by_pending_text() -> Result<()> {
    let (_temp, root, options) = project()?;
    for name in ["a.rs", "bjj.rs", "cjj.rs"] {
        fs::write(root.join(name), "")?;
    }
    native_test::run_async(
        root.clone(),
        options,
        |ws| ws.projects.active_mut().focus_pane(Focus::Manager),
        async move |handle, app| {
            native_test::prepare_project_layout(handle, app).await?;
            let position = handle.update(app, |ws, w, cx| -> Result<_> {
                bind(
                    ws,
                    json!({
                        "keys":"j j", "text":true, "modal":"explorer_filter",
                        "command":"explorer.filter_accept"
                    }),
                    w,
                    cx,
                )?;
                press(ws, "/", w, cx)?;
                let body = ws
                    .tree_filter()
                    .unwrap()
                    .body(ws.manager_dialog_area().unwrap());
                ensure!(
                    ws.palette_body
                        .read(cx)
                        .row_labels(1)
                        .concat()
                        .contains("bjj.rs")
                );
                Ok(ws.metrics.at(body.x as f32 + 3.5, body.y as f32 + 1.5))
            })??;
            for attempt in 0..2 {
                handle.update(app, |ws, w, cx| -> Result<()> {
                    press(ws, "j", w, cx)?;
                    ensure!(ws.registered_hint().is_some());
                    Ok(())
                })??;
                for count in [1, 2] {
                    native_test::click_count(handle, app, position, count)?;
                }
                handle.update(app, |ws, _, cx| -> Result<()> {
                    let tree = ws.projects.active().manager.as_ref().unwrap().tree();
                    if attempt == 0 {
                        ensure!(
                            ws.tree_filter().is_some() && tree.selected == 0,
                            "double click located a replacement file: {:?}",
                            tree.entries[tree.selected].path
                        );
                        ensure!(ws.manager_dialog.as_ref().unwrap().value == "j");
                        ensure!(
                            ws.tree_filter().unwrap().selected().unwrap().path
                                == root.join("bjj.rs")
                        );
                        ensure!(
                            ws.palette_body
                                .read(cx)
                                .row_labels(1)
                                .concat()
                                .contains("cjj.rs")
                        );
                    } else {
                        ensure!(
                            ws.tree_filter().is_none()
                                && tree.entries[tree.selected].path == root.join("cjj.rs")
                        );
                    }
                    Ok(())
                })??;
            }
            Ok(())
        },
    )
}

fn finish_scroll(ws: &mut Workspace, w: &mut Window, cx: &mut Context<Workspace>) {
    ws.scroll_epoch -= Duration::from_secs(1);
    ws.scroll_frame([ScrollInput::Advance; 3], w, cx);
}

#[test]
#[ignore = "uses an isolated native Windows workspace"]
fn native_explorer_filter_keeps_text_typed_during_wheel_motion() -> Result<()> {
    let (_temp, root, options) = project()?;
    for index in 0..32 {
        fs::write(root.join(format!("jj-{index:02}.rs")), "")?;
    }
    native_test::run_async(
        root,
        options,
        |ws| ws.projects.active_mut().focus_pane(Focus::Manager),
        async move |handle, app| {
            native_test::prepare_project_layout(handle, app).await?;
            let click = handle.update(app, |ws, w, cx| -> Result<_> {
                bind(
                    ws,
                    json!({
                        "keys":"j j", "text":true, "modal":"explorer_filter",
                        "command":"explorer.filter_accept"
                    }),
                    w,
                    cx,
                )?;
                press(ws, "/", w, cx)?;
                let area = ws.manager_dialog_area().unwrap();
                let body = ws.tree_filter().unwrap().body(area);
                ws.scroll(
                    &ScrollEvent {
                        position: body.pixels(ws.metrics).center(),
                        delta: ScrollDelta::Lines(point(0., -6.)),
                        ..Default::default()
                    },
                    w,
                    cx,
                );
                ensure!(ws.tree_filter().unwrap().scrolling());
                press(ws, "j", w, cx)?;
                ensure!(
                    ws.registered_hint().is_some()
                        && ws.manager_dialog.as_ref().unwrap().value.is_empty()
                );
                finish_scroll(ws, w, cx);
                ensure!(
                    ws.manager_dialog.as_ref().unwrap().value == "j",
                    "moving the result lost the text held by the search field"
                );
                ensure!(ws.registered_hint().is_none());
                finish_scroll(ws, w, cx);
                press(ws, "j", w, cx)?;
                ensure!(ws.registered_hint().is_some());
                Ok(ws.metrics.at(body.x as f32 + 2.5, body.y as f32 + 1.5))
            })??;
            native_test::click(handle, app, click)?;
            handle.update(app, |ws, w, cx| -> Result<()> {
                ensure!(ws.manager_dialog.as_ref().unwrap().value == "jj");
                ensure!(ws.accepts_text_input(w, cx));
                ensure!(
                    ws.tree_filter()
                        .unwrap()
                        .selected()
                        .unwrap()
                        .path
                        .ends_with("jj-01.rs")
                );
                Ok(())
            })?
        },
    )
}

#[test]
#[ignore = "uses an isolated native Windows workspace"]
fn native_explorer_filter_pending_accept_stays_with_the_original_result() -> Result<()> {
    let (_temp, root, options) = project()?;
    for index in 0..32 {
        fs::write(root.join(format!("sample-{index:02}.rs")), "")?;
    }
    native_test::run_async(
        root.clone(),
        options,
        |ws| ws.projects.active_mut().focus_pane(Focus::Manager),
        async move |handle, app| {
            native_test::prepare_project_layout(handle, app).await?;
            handle.update(app, |ws, w, cx| -> Result<()> {
                for keys in ["F8", "F8 F9"] {
                    bind(ws, json!({"keys":keys,"modal":"explorer_filter","command":"explorer.filter_accept"}), w, cx)?;
                }
                Ok(())
            })??;
            let mut wrong = Vec::new();
            for (action, timeout) in [("click", false), ("wheel", true), ("same", false)] {
                let (point, due) = handle.update(app, |ws, w, cx| -> Result<_> {
                    press(ws, "/", w, cx)?;
                    ws.replace_text_in_range(None, "sample-", w, cx);
                    let filter = ws.tree_filter().context("filter")?;
                    ensure!(filter.selected().unwrap().path == root.join("sample-00.rs"));
                    let body = filter.body(ws.manager_dialog_area().unwrap());
                    let y = if action == "click" { 1.5 } else { 0.5 };
                    let point = ws.metrics.at(body.x as f32 + 2.5, body.y as f32 + y);
                    press(ws, "f8", w, cx)?;
                    Ok((point, ws.registered_hint().unwrap().deadline.unwrap()))
                })??;
                if action != "wheel" {
                    native_test::click(handle, app, point)?;
                }
                handle.update(app, |ws, w, cx| -> Result<()> {
                    if action != "click" {
                        let lines = if action == "wheel" { -6. } else { 6. };
                        ws.scroll(
                            &ScrollEvent {
                                position: point,
                                delta: ScrollDelta::Lines(gpui::point(0., lines)),
                                ..Default::default()
                            },
                            w,
                            cx,
                        );
                        finish_scroll(ws, w, cx);
                    }
                    let selected = ws.tree_filter().unwrap().selected().unwrap().path.clone();
                    ensure!((selected == root.join("sample-00.rs")) == (action == "same"));
                    if timeout {
                        ws.expire_registered_prefix(due, w, cx);
                    } else {
                        press(ws, "f9", w, cx)?;
                    }
                    if ws.tree_filter().is_some() {
                        ensure!(action != "same" && ws.accepts_text_input(w, cx));
                        press(ws, "escape", w, cx)?;
                    } else {
                        let tree = ws.projects.active().manager.as_ref().unwrap().tree();
                        ensure!(tree.entries[tree.selected].path == selected);
                        if action != "same" {
                            wrong.push((action, selected));
                        }
                    }
                    Ok(())
                })??;
            }
            ensure!(
                wrong.is_empty(),
                "pending shortcut accepted new results: {wrong:?}"
            );
            Ok(())
        },
    )
}

#[test]
#[ignore = "uses an isolated native Windows workspace"]
fn native_explorer_wheel_keeps_pending_marks_and_counts_with_the_original_file() -> Result<()> {
    let (_temp, root, options) = project()?;
    for index in 0..100 {
        fs::write(root.join(format!("file-{index:02}.txt")), "")?;
    }
    native_test::run_async(
        root.clone(),
        options,
        |ws| ws.projects.active_mut().focus_pane(Focus::Manager),
        async move |handle, app| {
            native_test::prepare_project_layout(handle, app).await?;
            let click = handle.update(app, |ws, w, cx| -> Result<_> {
                for keys in ["F8", "F8 F9"] {
                    bind(
                        ws,
                        json!({"keys":keys,"focus":"explorer","command":"explorer.mark"}),
                        w,
                        cx,
                    )?;
                }
                for key in ["j", "2", "f8"] {
                    press(ws, key, w, cx)?;
                }
                ensure!(ws.registered_hint().is_some());
                let body = ManagerWindow::body(ws.layout.tree);
                Ok(ws.metrics.at(body.x as f32 + 2.5, body.y as f32 + 2.5))
            })??;
            native_test::click(handle, app, click)?;
            handle.update(app, |ws, w, cx| -> Result<()> {
                let row = |ws: &Workspace| {
                    ws.projects
                        .active()
                        .manager
                        .as_ref()
                        .unwrap()
                        .tree()
                        .selected
                };
                let wheel =
                    |ws: &mut Workspace, lines, w: &mut Window, cx: &mut Context<Workspace>| {
                        ws.scroll(
                            &ScrollEvent {
                                position: ws.layout.tree.pixels(ws.metrics).center(),
                                delta: ScrollDelta::Lines(point(0., lines)),
                                ..Default::default()
                            },
                            w,
                            cx,
                        );
                        finish_scroll(ws, w, cx);
                    };
                // A direct click already cancels both the old shortcut and its count.
                ensure!(row(ws) == 2 && ws.registered_hint().is_none());
                press(ws, "f9", w, cx)?;
                press(ws, "j", w, cx)?;
                ensure!(row(ws) == 3);
                ensure!(
                    ws.projects
                        .active()
                        .manager
                        .as_ref()
                        .unwrap()
                        .tree()
                        .marked
                        .is_empty()
                );
                for key in ["g", "g"] {
                    press(ws, key, w, cx)?;
                }
                ensure!(row(ws) == 0);

                // At the top edge both the prefix and an ordinary repeat count survive.
                press(ws, "j", w, cx)?;
                press(ws, "f8", w, cx)?;
                wheel(ws, 3., w, cx);
                press(ws, "f9", w, cx)?;
                ensure!(
                    ws.projects
                        .active()
                        .manager
                        .as_ref()
                        .unwrap()
                        .tree()
                        .marked
                        .contains(&root.join("file-00.txt"))
                );
                press(ws, "2", w, cx)?;
                wheel(ws, 3., w, cx);
                press(ws, "j", w, cx)?;
                ensure!(row(ws) == 3);

                press(ws, "2", w, cx)?;
                press(ws, "f8", w, cx)?;
                ensure!(ws.registered_hint().is_some());
                press(ws, "escape", w, cx)?;
                ensure!(ws.registered_hint().is_none());
                press(ws, "j", w, cx)?;
                ensure!(
                    row(ws) == 4,
                    "a cancelled sequence kept its count: row {}",
                    row(ws)
                );

                for timeout in [false, true] {
                    let before = row(ws);
                    press(ws, "f8", w, cx)?;
                    let due = ws.registered_hint().unwrap().deadline.unwrap();
                    wheel(ws, -8., w, cx);
                    ensure!(row(ws) > before && row(ws) < 98);
                    if timeout {
                        ws.expire_registered_prefix(due, w, cx);
                    } else {
                        press(ws, "f9", w, cx)?;
                    }
                }
                let before = row(ws);
                press(ws, "2", w, cx)?;
                wheel(ws, -8., w, cx);
                let after = row(ws);
                ensure!(after > before && after < 98);
                press(ws, "j", w, cx)?;
                let tree = ws.projects.active().manager.as_ref().unwrap().tree();
                ensure!(
                    tree.marked.len() == 1 && tree.selected == after + 1,
                    "expected only the original mark and one row down, got {} marks and {} rows",
                    tree.marked.len(),
                    tree.selected - after
                );
                ensure!(tree.marked.contains(&root.join("file-00.txt")));

                // A wheel over the unfocused tree must leave editor shortcuts alone.
                bind(
                    ws,
                    json!({"keys":"F8 F9","focus":"editor","command":"buffer.pin"}),
                    w,
                    cx,
                )?;
                for key in ["ctrl-w", "l", "f8"] {
                    press(ws, key, w, cx)?;
                }
                ensure!(
                    ws.projects.active().focus == Focus::Editor && ws.registered_hint().is_some()
                );
                let before = row(ws);
                wheel(ws, -8., w, cx);
                ensure!(row(ws) > before);
                press(ws, "f9", w, cx)?;
                ensure!(ws.projects.active().editor.buffer().pinned());
                Ok(())
            })?
        },
    )
}
