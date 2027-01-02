//! Compare retained picker hints with actions routed to the same preview.
use super::{fields::session_keys, plain::set_vim, *};
mod provider;

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_picker_pending_mark_stays_with_the_selected_file() -> Result<()> {
    use gpui::{ScrollDelta, ScrollEvent, point};

    run_key_test(async move |handle, app| {
        let dir = tempfile::tempdir()?;
        let root = dir.path().canonicalize()?;
        for name in ["a.txt", "b.txt", "c.txt"] {
            fs::write(root.join(name), "preview\n".repeat(100))?;
        }
        handle
            .update(app, |ws, w, cx| -> Result<_> {
                session_keys(
                    ws,
                    json!([
                        {"modal":"picker","keys":"F8","command":"picker.mark"},
                        {"modal":"picker","keys":"F8 F9","command":"picker.mark"}
                    ]),
                    w,
                    cx,
                )?;
                Ok(ws.execute_command(
                    "picker.open",
                    json!({"path":root}),
                    Call::user(Source::Menu),
                    w,
                    cx,
                ))
            })??
            .wait()
            .await?;
        let click = handle.update(app, |ws, w, cx| -> Result<_> {
            let layout = ws.file_picker_layout();
            let position = |x, y| {
                ws.metrics.at(
                    (layout.area.x + x) as f32 + 0.5,
                    (layout.area.y + y) as f32 + 0.5,
                )
            };
            let list = position(layout.current.x, layout.current.y);
            let preview = position(layout.preview.x, layout.preview.y);
            let wheel = |position, delta| ScrollEvent {
                position,
                delta: ScrollDelta::Lines(point(0., delta)),
                ..Default::default()
            };
            for (name, timeout) in [("b.txt", false), ("c.txt", true)] {
                key(ws, "f8", false, w, cx)?;
                let due = ws.registered_hint().unwrap().deadline.unwrap();
                ws.scroll(&wheel(list, -1.), w, cx);
                ensure!(
                    ws.file_picker.as_ref().unwrap().state.entry().unwrap().path == root.join(name)
                );
                if timeout {
                    ws.expire_registered_prefix(due, w, cx);
                } else {
                    key(ws, "f9", false, w, cx)?;
                }
                ensure!(
                    ws.file_picker.as_ref().unwrap().state.marked.is_empty(),
                    "the previous file's pending mark targeted {name}"
                );
                ensure!(ws.registered_hint().is_none());
            }
            key(ws, "f8", false, w, cx)?;
            ws.scroll(&wheel(list, -1.), w, cx);
            ws.scroll(&wheel(preview, -3.), w, cx);
            key(ws, "f9", false, w, cx)?;
            ensure!(
                ws.file_picker
                    .as_ref()
                    .unwrap()
                    .state
                    .marked
                    .contains(&root.join("c.txt"))
            );
            key(ws, "f8", false, w, cx)?;
            ensure!(ws.registered_hint().is_some());
            Ok(list)
        })??;
        native_test::click(handle, app, click)?;
        handle.update(app, |ws, w, cx| -> Result<()> {
            key(ws, "f9", false, w, cx)?;
            let picker = &ws.file_picker.as_ref().unwrap().state;
            ensure!(picker.entry().unwrap().path == root.join("a.txt"));
            ensure!(picker.marked.len() == 1 && picker.marked.contains(&root.join("c.txt")));
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_picker_filter_commits_pending_text_without_activating_a_replacement_file() -> Result<()> {
    run_key_test(async move |handle, app| {
        let dir = tempfile::tempdir()?;
        let root = dir.path().canonicalize()?;
        for name in ["a.txt", "b.rs", "c.rs"] {
            fs::write(root.join(name), "")?;
        }
        handle
            .update(app, |ws, w, cx| -> Result<_> {
                session_keys(
                    ws,
                    json!([{
                        "keys":"r r","modal":"picker","text":true,"command":"picker.cancel"
                    }]),
                    w,
                    cx,
                )?;
                Ok(ws.execute_command(
                    "picker.open",
                    json!({"path":root}),
                    Call::user(Source::Menu),
                    w,
                    cx,
                ))
            })??
            .wait()
            .await?;
        let point = handle.update(app, |ws, w, cx| -> Result<_> {
            key(ws, "f", false, w, cx)?;
            key(ws, "r", false, w, cx)?;
            ensure!(ws.registered_hint().is_some() && ws.accepts_native_text());
            let state = &ws.file_picker.as_ref().unwrap().state;
            ensure!(state.entry_at(1).unwrap().path == root.join("b.rs"));
            let layout = ws.file_picker_layout();
            Ok(ws.metrics.at(
                (layout.area.x + layout.current.x) as f32 + 0.5,
                (layout.area.y + layout.current.y) as f32 + 1.5,
            ))
        })??;
        for count in [1, 2] {
            native_test::click_count(handle, app, point, count)?;
            handle.update(app, |ws, _, _| -> Result<()> {
                ensure!(ws.accepts_native_text());
                let state = &ws.file_picker.as_ref().unwrap().state;
                ensure!(state.prompt.as_ref().unwrap().value == "r");
                ensure!(state.entry_at(1).unwrap().path == root.join("c.rs"));
                ensure!(state.entry().unwrap().path == root.join("b.rs"));
                Ok(())
            })??;
        }
        Ok(())
    })
}

async fn open_text_preview(
    handle: gpui::WindowHandle<Workspace>,
    app: &mut gpui::AsyncApp,
) -> Result<()> {
    for command in ["picker.open", "picker.enter"] {
        handle
            .update(app, |ws, w, cx| {
                let args = if command == "picker.open" {
                    json!({"path":ws.projects.active().root})
                } else {
                    json!({})
                };
                ws.execute_command(command, args, Call::user(Source::Menu), w, cx)
            })?
            .wait()
            .await?;
    }
    Ok(())
}

fn footer(ws: &Workspace, cx: &Context<Workspace>) -> String {
    ws.file_picker
        .as_ref()
        .unwrap()
        .footer_panel
        .read(cx)
        .row_labels(0)
        .concat()
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_command_coverage_pointer_selects_only_the_focused_preview() -> Result<()> {
    use gpui::{MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent};
    use nanobug::commands::Status;
    run_key_test(async move |handle, app| {
        open_text_preview(handle, app).await?;
        handle.update(app, |ws, w, cx| -> Result<()> {
            let area = ws.file_picker_layout().preview_editor_area();
            let body = ws
                .file_picker
                .as_ref()
                .unwrap()
                .focused_editor()
                .unwrap()
                .text_area(area);
            let start = ws.metrics.at(body.x as f32 + 1.2, body.y as f32 + 0.5);
            let end = ws.metrics.at(body.x as f32 + 3.2, body.y as f32 + 0.5);
            ws.mouse_down(
                &MouseDownEvent {
                    position: start,
                    button: MouseButton::Left,
                    click_count: 1,
                    ..Default::default()
                },
                w,
                cx,
            );
            ws.mouse_move(
                &MouseMoveEvent {
                    position: end,
                    pressed_button: Some(MouseButton::Left),
                    ..Default::default()
                },
                w,
                cx,
            );
            ws.mouse_up(
                &MouseUpEvent {
                    position: end,
                    button: MouseButton::Left,
                    ..Default::default()
                },
                w,
                cx,
            );
            let vim = ws
                .file_picker
                .as_ref()
                .unwrap()
                .focused_editor()
                .unwrap()
                .vim();
            ensure!(vim.mode.is_visual() && vim.anchor == 1 && vim.doc.cursor == 3);
            let call = || Call::user(Source::Menu);
            let range = json!({"cursor":2});
            ensure!(
                ws.execute_command("command_history.select_range", range.clone(), call(), w, cx)
                    .status()
                    == Status::Unavailable
            );
            ensure!(
                ws.execute_command("picker.select_range", json!({"cursor":99}), call(), w, cx)
                    .status()
                    == Status::Failed
            );
            ws.execute_command("picker.select_range", range, call(), w, cx)
                .into_ready()
                .unwrap()?;
            ensure!(
                ws.file_picker
                    .as_ref()
                    .unwrap()
                    .focused_editor()
                    .unwrap()
                    .vim()
                    .doc
                    .cursor
                    == 2
            );
            ensure!(ws.projects.active().editor.vim().doc.cursor == 0);
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_command_coverage_picker_wait_has_its_own_target() -> Result<()> {
    use nanobug::commands::Status;
    run_key_test(async move |handle, app| {
        open_text_preview(handle, app).await?;
        let wait = handle.update(app, |ws, w, cx| -> Result<_> {
            let args = json!({"millis":10});
            for id in ["vim.wait", "command_history.wait"] {
                ensure!(
                    ws.execute_command(id, args.clone(), Call::user(Source::Keyboard), w, cx)
                        .status()
                        == Status::Unavailable
                );
            }
            let wait = ws.execute_command("picker.wait", args, Call::user(Source::Keyboard), w, cx);
            ensure!(wait.status() == Status::Running);
            Ok(wait)
        })??;
        wait.wait().await?;
        handle.update(app, |ws, _, _| -> Result<()> {
            ensure!(ws.editor_sleep.is_none());
            ensure!(ws.file_picker.as_ref().unwrap().focused_editor().is_some());
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_command_coverage_picker_prompt_preserves_restricted_authority() -> Result<()> {
    use nanobug::commands::{Origin, Status};
    run_key_test(async move |handle, app| {
        open_text_preview(handle, app).await?;
        handle.update(app, |ws, w, cx| -> Result<()> {
            let submit = |ws: &mut Workspace,
                          w: &mut Window,
                          cx: &mut Context<Workspace>,
                          text: &str,
                          permissions: &[&str]|
             -> Result<_> {
                key(ws, "shift-;", false, w, cx)?;
                ws.deliver_typed_text(text, w, cx);
                let call = Call::restricted(
                    Origin::User(Source::Keyboard),
                    std::iter::once("edit.vim").chain(permissions.iter().copied()),
                );
                Ok(ws
                    .execute_command(
                        "picker.vim",
                        json!({"operation":"vim.prompt.submit"}),
                        call,
                        w,
                        cx,
                    )
                    .status())
            };
            ensure!(submit(ws, w, cx, "e README.md", &[])? == Status::Denied);
            ensure!(submit(ws, w, cx, "q", &[])? == Status::Denied);
            ensure!(ws.file_picker.as_ref().unwrap().focused_editor().is_some());
            ensure!(submit(ws, w, cx, "q", &["picker.back"])? == Status::Success);
            ensure!(ws.file_picker.as_ref().unwrap().focused_editor().is_none());
            ensure!(ws.projects.active().editor.vim().doc.text == "abcd");
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_command_coverage_picker_rebinds_vim_without_touching_source() -> Result<()> {
    run_key_test(async move |handle, app| {
        open_text_preview(handle, app).await?;
        handle.update(app, |ws, w, cx| -> Result<()> {
            session_keys(ws, json!([
                {"modal":"picker","mode":"normal","keys":"l","unbind":true},
                {"modal":"picker","mode":"normal","keys":"F8","command":"picker.vim","args":{"operation":"vim.motion.right"},"primary":true}
            ]), w, cx)?;
            let cursor = |ws:&Workspace| ws.file_picker.as_ref().unwrap().focused_editor().unwrap().vim().doc.cursor;
            let labels = footer(ws,cx);
            ensure!(labels.contains("h/j/k/F8"), "{labels}");
            key(ws,"2",false,w,cx)?;
            key(ws,"l",false,w,cx)?;
            ensure!(cursor(ws) == 0);
            ensure!(!ws.file_picker.as_ref().unwrap().focused_editor().unwrap().vim().awaiting_key());
            key(ws,"2",false,w,cx)?;
            key(ws,"f8",false,w,cx)?;
            ensure!(cursor(ws) == 2);
            key(ws,"h",false,w,cx)?;
            ensure!(cursor(ws) == 1);
            ensure!(ws.projects.active().editor.vim().doc.cursor == 0);
            key(ws,"escape",false,w,cx)?;
            ensure!(ws.file_picker.as_ref().unwrap().focused_editor().is_none());
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_picker_external_hints_track_browse_and_preview_without_launching_files() -> Result<()> {
    use crate::grid::windows::file_picker::Preview;
    use std::time::{Duration, Instant};

    run_key_test(async move |handle, app| {
        let dir = tempfile::tempdir()?;
        for name in ["a.bin", "b.exe"] {
            fs::write(dir.path().join(name), [0, 1, 2])?;
        }
        handle
            .update(app, |ws, w, cx| -> Result<_> {
                session_keys(
                    ws,
                    json!([
                        {"modal":"picker","keys":"O","unbind":true},
                        {"modal":"picker","mode":"browse","keys":"F8","command":"picker.external"},
                        {"modal":"picker","mode":"preview","keys":"F9","command":"picker.external"}
                    ]),
                    w,
                    cx,
                )?;
                Ok(ws.execute_command(
                    "picker.open",
                    json!({"path":dir.path()}),
                    Call::user(Source::Menu),
                    w,
                    cx,
                ))
            })??
            .wait()
            .await?;
        for name in ["a.bin", "b.exe"] {
            let until = Instant::now() + Duration::from_secs(4);
            loop {
                if handle.update(app, |ws, _, _| {
                    let state = &ws.file_picker.as_ref().unwrap().state;
                    matches!(state.preview, Preview::Unavailable)
                        && state
                            .entry()
                            .is_some_and(|entry| entry.path.ends_with(name))
                })? {
                    break;
                }
                ensure!(Instant::now() < until, "preview missing for {name}");
                app.background_executor()
                    .timer(Duration::from_millis(10))
                    .await;
            }
            handle.update(app, |ws, w, cx| -> Result<()> {
                let labels = footer(ws, cx);
                let row = ws.file_picker_layout().preview.y + 1;
                let body = ws
                    .file_picker
                    .as_ref()
                    .unwrap()
                    .content_panel
                    .read(cx)
                    .row_labels(row)
                    .concat();
                ensure!(
                    labels.contains("F8") && !labels.contains("F9") && !body.contains("Shift+O"),
                    "{name} still advertises a stale binding: {labels} / {body}"
                );
                key(ws, "shift-o", false, w, cx)?;
                ensure!(ws.command_prompt.is_none());
                key(ws, "f8", false, w, cx)?;
                ensure!(ws.command_prompt.is_some());
                key(ws, "escape", false, w, cx)?;
                ensure!(ws.command_prompt.is_none());
                if name == "a.bin" {
                    key(ws, "j", false, w, cx)?;
                }
                Ok(())
            })??;
        }
        handle
            .update(app, |ws, w, cx| {
                ws.execute_command("picker.enter", json!({}), Call::user(Source::Menu), w, cx)
            })?
            .wait()
            .await?;
        handle.update(app, |ws, w, cx| -> Result<()> {
            let labels = footer(ws, cx);
            ensure!(labels.contains("F9") && !labels.contains("F8"), "{labels}");
            session_keys(
                ws,
                json!([
                    {"modal":"picker","keys":"O","unbind":true},
                    {"modal":"picker","mode":"preview","keys":"F9","unbind":true}
                ]),
                w,
                cx,
            )?;
            let labels = footer(ws, cx);
            ensure!(
                !labels.contains("F9") && !labels.contains("Shift+O"),
                "{labels}"
            );
            key(ws, "f9", false, w, cx)?;
            ensure!(ws.command_prompt.is_none());
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_picker_find_prompt_hints_follow_the_live_search_owner() -> Result<()> {
    use gpui::EntityInputHandler;

    run_key_test(async move |handle, app| {
        open_text_preview(handle, app).await?;
        handle.update(app, |ws, w, cx| -> Result<()> {
            set_vim(ws, false, w, cx)?;
            key(ws, "ctrl-f", false, w, cx)?;
            ws.replace_text_in_range(None, "bc", w, cx);
            let original = footer(ws, cx);
            ensure!(
                original.contains("Enter") && original.contains("Esc"),
                "{original}"
            );
            session_keys(
                ws,
                json!([
                    {"modal":"picker","mode":"search","keys":"Enter","unbind":true},
                    {"modal":"picker","mode":"search","keys":"F3","unbind":true},
                    {"modal":"picker","mode":"search","keys":"Shift+Enter","unbind":true},
                    {"modal":"picker","mode":"search","keys":"Shift+F3","unbind":true},
                    {"modal":"picker","mode":"search","keys":"Escape","unbind":true},
                    {"modal":"picker","mode":"search","keys":"F8","command":"search.next"},
                    {"modal":"picker","mode":"search","keys":"F9","command":"search.close"},
                    {"modal":"picker","mode":"search","keys":"F10","command":"search.previous"}
                ]),
                w,
                cx,
            )?;
            let labels = footer(ws, cx);
            ensure!(
                labels.contains("bc")
                    && labels.contains("F8")
                    && labels.contains("F9")
                    && labels.contains("F10")
                    && !labels.contains("Enter")
                    && !labels.contains("Esc"),
                "rebound find prompt: {labels}"
            );
            for k in ["enter", "escape"] {
                key(ws, k, false, w, cx)?;
                ensure!(ws.accepts_native_text());
            }
            key(ws, "f8", false, w, cx)?;
            let editor = ws.file_picker.as_ref().unwrap().focused_editor().unwrap();
            ensure!(editor.vim().selection_text().as_deref() == Some("bc"));
            key(ws, "ctrl-f", false, w, cx)?;
            key(ws, "f9", false, w, cx)?;
            ensure!(!ws.accepts_native_text());
            set_vim(ws, true, w, cx)?;
            key(ws, "escape", false, w, cx)?;
            key(ws, "/", false, w, cx)?;
            ensure!(ws.shortcut_context().mode == "search");
            let labels = footer(ws, cx);
            ensure!(
                !labels.contains("Enter") && !labels.contains("Esc") && !labels.contains("F8"),
                "masked Vim prompt keys: {labels}"
            );
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_picker_narrow_preview_omits_masked_vim_keys_and_incomplete_hints() -> Result<()> {
    use gpui::{AppContext, px, size};

    run_key_test(async move |handle, app| {
        open_text_preview(handle, app).await?;
        app.update_window(handle.into(), |_, w, _| w.resize(size(px(570.), px(365.))))?;
        app.background_executor()
            .timer(std::time::Duration::from_millis(110))
            .await;
        handle.update(app, |ws, w, cx| -> Result<()> {
            session_keys(ws, json!([
                {"modal":"picker","mode":"normal","keys":"l","unbind":true},
                {"modal":"picker","mode":"normal","keys":"F9","command":"shortcuts.open"}
            ]), w, cx)?;
            let labels = footer(ws, cx);
            ensure!(
                labels.contains("F9") && !labels.contains("Space ?")
                    && labels.contains("h/j/k") && !labels.contains("h/j/k/l"),
                "masked Vim motion or stale help key: {labels}"
            );
            key(ws, "l", false, w, cx)?;
            ensure!(ws.file_picker.as_ref().unwrap().focused_editor().unwrap().vim().doc.cursor == 0);
            key(ws, "f9", false, w, cx)?;
            ensure!(ws.help.is_open());
            key(ws, "q", false, w, cx)?;
            set_vim(ws, false, w, cx)?;
            session_keys(ws, json!([
                {"modal":"picker","mode":"plain","keys":"Ctrl+Shift+K Ctrl+Alt+F12 Ctrl+Shift+F11","command":"edit.move","args":{"to":"left"},"primary":true}
            ]), w, cx)?;
            let labels = footer(ws, cx);
            ensure!(
                labels.contains("Ctrl+F") && !labels.contains("Ctrl+Shift+K")
                    && !labels.contains("h/j/k") && !labels.ends_with(" | "),
                "narrow plain preview hints: {labels}"
            );
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_picker_preview_hints_follow_plain_motion_bindings_and_vim_switches() -> Result<()> {
    run_key_test(async move |handle, app| {
        open_text_preview(handle, app).await?;
        handle.update(app, |ws, w, cx| -> Result<()> {
            ensure!(footer(ws, cx).contains("h/j/k/l"));
            set_vim(ws, false, w, cx)?;
            let labels = footer(ws, cx);
            ensure!(
                labels.contains("Right") && labels.contains("Ctrl+F")
                    && labels.contains("Ctrl+C") && !labels.contains("h/j/k/l")
                    && !labels.contains("v/V"),
                "plain preview hints: {labels}"
            );
            session_keys(ws, json!([
                {"modal":"picker","mode":"plain","keys":"Right","unbind":true},
                {"modal":"picker","mode":"plain","keys":"Down","unbind":true},
                {"modal":"picker","mode":"plain","keys":"F8","command":"edit.move","args":{"to":"right"}},
                {"modal":"picker","mode":"plain","keys":"Ctrl+f","unbind":true},
                {"modal":"picker","mode":"plain","keys":"F9","command":"search.open"},
                {"modal":"picker","mode":"plain","keys":"Ctrl+c","unbind":true},
                {"modal":"picker","mode":"plain","keys":"Ctrl+Insert","unbind":true},
                {"modal":"picker","mode":"plain","keys":"F10","command":"edit.copy"}
            ]), w, cx)?;
            let labels = footer(ws, cx);
            ensure!(
                labels.contains("F8") && labels.contains("F9") && labels.contains("F10")
                    && !labels.contains("Ctrl+F") && !labels.contains("Ctrl+C")
                    && !labels.contains("/Down") && !labels.contains("/Right"),
                "rebound preview hints: {labels}"
            );
            for k in ["right", "f8"] {
                key(ws, k, false, w, cx)?;
            }
            ensure!(ws.file_picker.as_ref().unwrap().focused_editor().unwrap().vim().doc.cursor == 1);
            set_vim(ws, true, w, cx)?;
            let labels = footer(ws, cx);
            ensure!(labels.contains("h/j/k/l") && !labels.contains("F8"), "{labels}");
            set_vim(ws, false, w, cx)?;
            key(ws, "ctrl-f", false, w, cx)?;
            ensure!(!ws.accepts_native_text());
            key(ws, "f9", false, w, cx)?;
            ensure!(ws.accepts_native_text() && ws.shortcut_context().mode == "search");
            Ok(())
        })?
    })
}
