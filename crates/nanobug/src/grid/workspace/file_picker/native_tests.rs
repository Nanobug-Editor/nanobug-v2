//! Timer and drawing integration for transient picker feedback.

use super::*;
use crate::grid::workspace::native_test;
use anyhow::{Context as _, Result, ensure};
use nanobug::plugins::session::Options;
use std::time::Duration;

#[test]
#[ignore = "uses native offscreen Windows workspace"]
fn native_plain_file_preview_reads_selects_and_searches_without_writing() -> Result<()> {
    use gpui::{EntityInputHandler, KeyDownEvent, Keystroke};
    use nanobug::commands::{Call, Source};
    let temp = tempfile::tempdir()?;
    let project = temp.path().join("project");
    fs::create_dir(&project)?;
    let path = project.join("peek.txt");
    fs::write(project.join("README.md"), "source")?;
    fs::write(&path, "one\n中文")?;
    let options = Options::take(
        &mut vec![
            "--no-plugins".into(),
            "--plugin-profile".into(),
            temp.path().join("profile").into_os_string(),
        ],
        temp.path(),
    )?;
    native_test::run_async(
        project,
        options,
        |_| {},
        async move |handle, app| {
            native_test::prepare_project_layout(handle, app).await?;
            handle.update(app, |ws, window, cx| -> Result<()> {
                ws.execute_command(
                    "keymap.set_vim",
                    serde_json::json!({"enabled":false}),
                    Call::user(Source::Menu),
                    window,
                    cx,
                )
                .into_ready()
                .unwrap()?;
                let root = ws.projects.active().root.clone();
                ws.start_file_picker(
                    PickerMode::Open,
                    Some(Browse::Path(root, None)),
                    None,
                    window,
                    cx,
                );
                Ok(())
            })??;
            for _ in 0..100 {
                if handle.update(app, |ws, _, _| !ws.file_picker.as_ref().unwrap().state.busy)? {
                    break;
                }
                app.background_executor()
                    .timer(Duration::from_millis(20))
                    .await;
            }
            handle.update(app, |ws, window, cx| {
                ws.enter_file_preview(path.clone(), window, cx)
            })?;
            for _ in 0..100 {
                if handle.update(app, |ws, _, _| {
                    ws.file_picker.as_ref().unwrap().focused_editor().is_some()
                })? {
                    break;
                }
                app.background_executor()
                    .timer(Duration::from_millis(20))
                    .await;
            }
            handle.update(app, |ws, window, cx| -> Result<()> {
                ensure!(ws.shortcut_context().mode == "plain" && !ws.accepts_native_text());
                let press = |ws: &mut Workspace,
                             name: &'static str,
                             window: &mut Window,
                             cx: &mut Context<Workspace>|
                 -> Result<()> {
                    ws.key_down(
                        &KeyDownEvent {
                            keystroke: Keystroke::parse(name)?,
                            is_held: false,
                            prefer_character_input: false,
                        },
                        window,
                        cx,
                    );
                    Ok(())
                };
                for key in [
                    "ctrl-a", "ctrl-c", "delete", "ctrl-x", "ctrl-v", "ctrl-z", ":",
                ] {
                    press(ws, key, window, cx)?;
                }
                ensure!(
                    cx.read_from_clipboard()
                        .and_then(|item| item.text())
                        .as_deref()
                        == Some("one\n中文")
                );
                ensure!(!ws.accepts_native_text());
                press(ws, "ctrl-f", window, cx)?;
                ensure!(ws.accepts_native_text());
                ws.replace_text_in_range(None, "中文", window, cx);
                press(ws, "enter", window, cx)?;
                let vim = ws
                    .file_picker
                    .as_ref()
                    .unwrap()
                    .focused_editor()
                    .unwrap()
                    .vim();
                ensure!(
                    vim.doc.text == "one\n中文" && vim.selection_text().as_deref() == Some("中文")
                );
                press(ws, "escape", window, cx)?;
                ensure!(!ws.file_picker.as_ref().unwrap().previewing_file());
                ensure!(fs::read_to_string(&path)? == "one\n中文");
                ensure!(ws.projects.active().editor.vim().doc.text == "source");
                Ok(())
            })?
        },
    )
}

/// Real workspace routing shares GridView geometry across clipped layers and fractional clicks.
#[test]
#[ignore = "requires the Windows DirectWrite and DirectX renderer"]
fn native_grid_view_picker_scroll_and_pointer_share_clips() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let project = temp.path().join("project");
    fs::create_dir(&project)?;
    for index in 0..80 {
        fs::write(
            project.join(format!("file-{index:03}.rs")),
            "fn main() {}\n",
        )?;
    }
    let options = Options::take(
        &mut vec![
            "--no-plugins".into(),
            "--plugin-profile".into(),
            temp.path().join("profile").into_os_string(),
        ],
        temp.path(),
    )?;
    native_test::run_async_visible(
        project,
        options,
        |_| {},
        async move |handle, app| {
            let _temp = temp;
            handle.update(app, |workspace, window, cx| {
                let root = workspace.projects.active().root.clone();
                workspace.start_file_picker(
                    PickerMode::Open,
                    Some(Browse::Path(root, None)),
                    None,
                    window,
                    cx,
                );
            })?;
            let mut ready = false;
            for _ in 0..40 {
                app.background_executor()
                    .timer(Duration::from_millis(25))
                    .await;
                ready = handle.update(app, |workspace, _, _| {
                    workspace.file_picker.as_ref().is_some_and(|session| {
                        !session.state.busy && session.state.visible_count() == 80
                    })
                })?;
                if ready {
                    break;
                }
            }
            ensure!(ready, "picker scan did not finish");
            handle.update(app, |workspace, window, cx| -> Result<()> {
                let session = workspace.file_picker.as_mut().context("picker")?;
                let owner = session.panel.entity_id();
                let old = session.scan_request;
                session.scan_request += 1;
                session.state.busy = true;
                ensure!(!workspace.complete_picker_scan(
                    owner,
                    old,
                    Err(anyhow::anyhow!("stale result")),
                    window,
                    cx
                ));
                let session = workspace.file_picker.as_mut().unwrap();
                ensure!(
                    session.state.busy && session.state.visible_count() == 80,
                    "stale result replaced current listing"
                );
                session.state.busy = false;
                Ok(())
            })??;
            handle.update(app, |workspace, window, cx| -> Result<()> {
                let layout = workspace.file_picker_layout();
                let now = workspace.scroll_epoch.elapsed().as_secs_f64();
                let session = workspace.file_picker.as_mut().context("picker")?;
                session.state.select_row(layout.current.h - 1);
                session.state.advance(layout, now);
                session.state.advance(layout, now + 1. / 30.);
                let editor_top = workspace
                    .projects
                    .active()
                    .editor
                    .buffer()
                    .scroll
                    .y()
                    .target();
                workspace.refresh_file_picker(cx);
                let session = workspace
                    .file_picker
                    .as_ref()
                    .context("picker after refresh")?;
                let scroll = session.state.current_rows(layout.current.h).position();
                ensure!(
                    scroll.fract() > 0.,
                    "test must exercise a partial row: position={scroll}, height={}",
                    layout.current.h
                );
                let local = layout.current;
                let clip = Rect {
                    x: layout.area.x + local.x,
                    y: layout.area.y + local.y,
                    ..local
                }
                .pixels(workspace.metrics);
                let layers = workspace.file_picker_layers().context("picker layers")?;
                let layer = layers
                    .iter()
                    .find(|layer| layer.clip == Some(clip))
                    .context("separate list clip")?;
                ensure!(
                    (f32::from(
                        layer.bounds.origin.y - layout.area.pixels(workspace.metrics).origin.y
                    ) + scroll.fract() * workspace.metrics.lh)
                        .abs()
                        < 0.01
                );
                let expected = scroll.floor() as usize + 1;
                let event = MouseDownEvent {
                    position: workspace.metrics.at(
                        (layout.area.x + local.x) as f32 + 2.,
                        (layout.area.y + local.y) as f32 + 1. - scroll.fract() / 2.,
                    ),
                    click_count: 1,
                    ..Default::default()
                };
                workspace.press_file_picker(&event, window, cx);
                ensure!(
                    workspace
                        .file_picker
                        .as_ref()
                        .context("clicked picker")?
                        .state
                        .selected_row()
                        == Some(expected),
                    "fractional row click chose another file"
                );
                ensure!(
                    workspace
                        .projects
                        .active()
                        .editor
                        .buffer()
                        .scroll
                        .y()
                        .target()
                        == editor_top,
                    "picker scroll moved the editor"
                );
                Ok(())
            })??;
            Ok(())
        },
    )
}

/// A blank message clears the old timer and the replacement stays up until its own deadline.
#[test]
#[ignore = "requires the Windows native renderer"]
fn native_picker_toast_replacement_has_its_own_deadline() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let project = temp.path().join("project");
    fs::create_dir(&project)?;
    let options = Options::take(
        &mut vec![
            "--no-plugins".into(),
            "--plugin-profile".into(),
            temp.path().join("profile").into_os_string(),
        ],
        temp.path(),
    )?;
    native_test::run_async(
        project,
        options,
        |_| {},
        async |handle, app| {
            app.update(|app| {
                handle.update(app, |workspace, window, cx| {
                    workspace.open_file_picker(window, cx);
                    workspace.show_picker_message(MessageLevel::Info, "First".into(), window, cx);
                })
            })?;
            app.background_executor()
                .timer(Duration::from_millis(1100))
                .await;
            app.update(|app| {
                handle.update(app, |workspace, window, cx| -> Result<()> {
                    workspace.show_picker_message(MessageLevel::Warning, "   ".into(), window, cx);
                    ensure!(workspace.notifications.latest().is_none());
                    workspace.show_picker_message(
                        MessageLevel::Error,
                        "确认\n第二条消息".into(),
                        window,
                        cx,
                    );
                    let message = workspace
                        .notifications
                        .latest()
                        .context("replacement toast")?;
                    let viewport = Rect {
                        x: 3,
                        y: 7,
                        w: 60,
                        h: 10,
                    };
                    let (area, lines) = message.layout(viewport, 54, &workspace.spacing);
                    ensure!(lines.as_slice() == ["确认 第二条消息"]);
                    ensure!(
                        area.x + area.w == viewport.x + viewport.w - 3 && area.y == viewport.y + 1
                    );
                    let (tiny, _) =
                        message.layout(Rect { h: 1, ..viewport }, 2, &workspace.spacing);
                    ensure!(tiny.w == 2 && tiny.h == 1 && tiny.y == viewport.y);
                    Ok(())
                })
            })??;
            app.background_executor()
                .timer(Duration::from_millis(1100))
                .await;
            app.update(|app| {
                handle.update(app, |workspace, _, _| -> Result<()> {
                    let message = workspace
                        .notifications
                        .latest()
                        .context("first timer dismissed replacement")?;
                    ensure!(message.level == MessageLevel::Error);
                    Ok(())
                })
            })??;
            app.background_executor()
                .timer(Duration::from_millis(1100))
                .await;
            app.update(|app| {
                handle.update(app, |workspace, _, _| -> Result<()> {
                    ensure!(
                        workspace.notifications.latest().is_none(),
                        "replacement did not expire"
                    );
                    Ok(())
                })
            })??;
            Ok(())
        },
    )
}

#[test]
#[ignore = "uses an isolated native Windows workspace"]
fn native_picker_commands_wait_for_scans_rebind_and_filter_actual_files() -> Result<()> {
    use gpui::{EntityInputHandler, Keystroke};
    use nanobug::commands::{Call, Source, Status};
    use serde_json::json;
    let temp = tempfile::tempdir()?;
    let root = temp.path().join("project");
    fs::create_dir(&root)?;
    let root = root.canonicalize()?;
    fs::write(root.join("a.txt"), "abc")?;
    fs::write(root.join("新.txt"), "def")?;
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
            native_test::prepare_project_layout(handle, app).await?;
            let pending = handle.update(app, |ws, w, cx| {
                ws.execute_command(
                    "picker.open",
                    json!({"path":root}),
                    Call::user(Source::Direct),
                    w,
                    cx,
                )
            })?;
            ensure!(
                pending.status() == Status::Running,
                "picker must wait for scan, got {:?}",
                pending.status()
            );
            pending.wait().await?;
            handle.update(app, |ws, w, cx| -> Result<()> {
                let key = |ws: &mut Workspace,
                           name: &'static str,
                           w: &mut Window,
                           cx: &mut Context<Workspace>|
                 -> Result<()> {
                    ws.key_down(
                        &KeyDownEvent {
                            keystroke: Keystroke::parse(name)?,
                            is_held: false,
                            prefer_character_input: false,
                        },
                        w,
                        cx,
                    );
                    Ok(())
                };
                let call = Call::user(Source::Menu);
                let selected =
                    |ws: &Workspace| ws.file_picker.as_ref().unwrap().state.selected_row();
                ensure!(selected(ws) == Some(0) && ws.shortcut_context().modal == Some("picker"));
                for binding in [
                    json!({"keys":"j","modal":"picker","unbind":true}),
                    json!({"keys":"F8","modal":"picker","command":"picker.down","primary":true}),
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
                key(ws, "j", w, cx)?;
                ws.refresh_file_picker(cx);
                let hints = ws
                    .file_picker
                    .as_ref()
                    .unwrap()
                    .footer_panel
                    .read(cx)
                    .row_labels(0)
                    .concat();
                ensure!(
                    hints.contains("F8") && !hints.contains("j/k"),
                    "picker hints: {hints}"
                );
                ensure!(selected(ws) == Some(0));
                key(ws, "f8", w, cx)?;
                ensure!(selected(ws) == Some(1));
                key(ws, "f", w, cx)?;
                ensure!(ws.accepts_text_input(w, cx));
                ws.replace_text_in_range(None, "新", w, cx);
                key(ws, "enter", w, cx)?;
                ensure!(!ws.accepts_text_input(w, cx));
                ensure!(
                    ws.file_picker.as_ref().unwrap().state.entry().unwrap().path
                        == root.join("新.txt")
                );
                key(ws, "s", w, cx)?;
                ensure!(
                    ws.file_picker
                        .as_ref()
                        .unwrap()
                        .state
                        .marked
                        .contains(&root.join("新.txt"))
                );
                key(ws, "escape", w, cx)?;
                ensure!(ws.file_picker.as_ref().unwrap().state.visible_count() == 2);
                key(ws, "escape", w, cx)?;
                ensure!(ws.file_picker.is_none());
                Ok(())
            })?
        },
    )
}

#[test]
#[ignore = "uses an isolated native Windows workspace"]
fn native_picker_navigation_tracks_filtered_rows_during_scroll_and_empty_results() -> Result<()> {
    use gpui::Keystroke;
    use nanobug::commands::Status;

    let temp = tempfile::tempdir()?;
    let root = temp.path().join("project");
    fs::create_dir(&root)?;
    let root = root.canonicalize()?;
    for index in 0..80 {
        fs::write(root.join(format!("file-{index:02}.txt")), "")?;
    }
    fs::write(root.join("other.rs"), "")?;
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
            native_test::prepare_project_layout(handle, app).await?;
            let call = Call::user(Source::Direct);
            handle
                .update(app, |ws, w, cx| {
                    ws.execute_command("picker.open", json!({"path":root}), call.clone(), w, cx)
                })?
                .wait()
                .await?;
            handle.update(app, |ws, w, cx| -> Result<()> {
                let key = |name: &'static str| -> Result<_> {
                    Ok(KeyDownEvent {
                        keystroke: Keystroke::parse(name)?,
                        is_held: false,
                        prefer_character_input: false,
                    })
                };
                let editor_top = ws.projects.active().editor.buffer().scroll.y().target();
                let selected = |ws: &Workspace| {
                    ws.file_picker
                        .as_ref()
                        .unwrap()
                        .state
                        .entry()
                        .map(|entry| entry.path.clone())
                };
                let layout = ws.file_picker_layout();
                let x = layout.area.x + layout.current.x + 1;
                let y = layout.area.y + layout.current.y;
                let click = MouseDownEvent {
                    position: ws.metrics.at(x as f32, y as f32 + 1.5),
                    click_count: 1,
                    ..Default::default()
                };
                ws.execute_command("picker.filter", json!({"text":".txt"}), call.clone(), w, cx)
                    .into_ready()
                    .unwrap()?;
                ws.press_file_picker(&click, w, cx);
                ensure!(selected(ws) == Some(root.join("file-01.txt")));
                ws.scroll_file_picker(x, y, layout.current.h as isize - 2, w, cx);
                ensure!(ws.file_picker.as_ref().unwrap().state.scrolling());
                let now = ws.scroll_epoch.elapsed().as_secs_f64();
                let state = &mut ws.file_picker.as_mut().unwrap().state;
                state.advance(layout, now + 1. / 30.);
                let position = state.current_rows(layout.current.h).position();
                ensure!(position.fract() > 0.);
                let row = position.floor() as usize + 1;
                let partial = MouseDownEvent {
                    position: ws
                        .metrics
                        .at(x as f32, y as f32 + 1. - position.fract() / 2.),
                    ..click.clone()
                };
                ws.press_file_picker(&partial, w, cx);
                ensure!(selected(ws) == Some(root.join(format!("file-{row:02}.txt"))));
                ws.key_down(&key("end")?, w, cx);
                ws.scroll_file_picker(x, y, 5, w, cx);
                ensure!(selected(ws) == Some(root.join("file-79.txt")));
                ws.scroll_file_picker(x, y, -4, w, cx);
                ensure!(selected(ws) == Some(root.join("file-75.txt")));
                ws.key_down(&key("home")?, w, cx);
                ws.key_down(&key("k")?, w, cx);
                ensure!(selected(ws) == Some(root.join("file-00.txt")));
                ws.execute_command(
                    "picker.filter",
                    json!({"text":"missing"}),
                    call.clone(),
                    w,
                    cx,
                )
                .into_ready()
                .unwrap()?;
                ws.key_down(&key("end")?, w, cx);
                ws.key_down(&key("j")?, w, cx);
                ws.scroll_file_picker(x, y, -4, w, cx);
                ws.press_file_picker(&click, w, cx);
                ensure!(selected(ws).is_none());
                ensure!(
                    ws.execute_command("picker.select", json!({"row":0}), call, w, cx)
                        .status()
                        == Status::Unavailable
                );
                ensure!(ws.projects.active().editor.buffer().scroll.y().target() == editor_top);
                Ok(())
            })?
        },
    )
}

#[test]
#[ignore = "uses an isolated native Windows workspace"]
fn native_picker_mutations_wait_for_answers_and_protect_every_marked_file() -> Result<()> {
    use gpui::{EntityInputHandler, Keystroke};
    use nanobug::commands::{Call, Source, Status};
    use serde_json::json;
    let temp = tempfile::tempdir()?;
    let root = temp.path().join("project");
    fs::create_dir(&root)?;
    let root = root.canonicalize()?;
    let a = root.join("a.txt");
    let b = root.join("b.txt");
    let dst = root.join("dst");
    fs::create_dir(&dst)?;
    fs::write(&a, "one")?;
    fs::write(&b, "two")?;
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
            native_test::prepare_project_layout(handle, app).await?;
            let invoke = |ws: &mut Workspace,
                          w: &mut Window,
                          cx: &mut Context<Workspace>,
                          id: &str,
                          args| {
                ws.execute_command(id, args, Call::user(Source::Menu), w, cx)
            };
            let enter =
                |ws: &mut Workspace, w: &mut Window, cx: &mut Context<Workspace>| -> Result<()> {
                    ws.key_down(
                        &KeyDownEvent {
                            keystroke: Keystroke::parse("enter")?,
                            is_held: false,
                            prefer_character_input: false,
                        },
                        w,
                        cx,
                    );
                    Ok(())
                };
            handle
                .update(app, |ws, w, cx| {
                    invoke(ws, w, cx, "picker.open", json!({"path":root}))
                })?
                .wait()
                .await?;
            let pending = handle.update(app, |ws, w, cx| -> Result<_> {
                for name in ["a.txt", "b.txt"] {
                    invoke(ws, w, cx, "picker.filter", json!({"text":name}))
                        .into_ready()
                        .unwrap()?;
                    invoke(ws, w, cx, "picker.mark", json!({}))
                        .into_ready()
                        .unwrap()?;
                }
                invoke(ws, w, cx, "files.copy", json!({}))
                    .into_ready()
                    .unwrap()?;
                Ok(invoke(ws, w, cx, "picker.jump", json!({"path":dst})))
            })??;
            pending.wait().await?;
            handle
                .update(app, |ws, w, cx| invoke(ws, w, cx, "files.paste", json!({})))?
                .wait()
                .await?;
            ensure!(
                fs::read_to_string(dst.join("a.txt"))? == "one"
                    && fs::read_to_string(dst.join("b.txt"))? == "two"
            );
            handle
                .update(app, |ws, w, cx| {
                    invoke(ws, w, cx, "files.undo_transfer", json!({}))
                })?
                .wait()
                .await?;
            ensure!(!dst.join("a.txt").exists() && !dst.join("b.txt").exists());
            handle
                .update(app, |ws, w, cx| {
                    invoke(ws, w, cx, "files.redo_transfer", json!({}))
                })?
                .wait()
                .await?;
            let pending = handle.update(app, |ws, w, cx| -> Result<_> {
                invoke(ws, w, cx, "picker.clear_marks", json!({}))
                    .into_ready()
                    .unwrap()?;
                for name in ["a.txt", "b.txt"] {
                    invoke(ws, w, cx, "picker.filter", json!({"text":name}))
                        .into_ready()
                        .unwrap()?;
                    invoke(ws, w, cx, "picker.mark", json!({}))
                        .into_ready()
                        .unwrap()?;
                }
                let pending = invoke(ws, w, cx, "files.delete", json!({}));
                ensure!(
                    pending.status() == Status::Running && ws.shortcut_context().mode == "confirm"
                );
                ensure!(
                    invoke(ws, w, cx, "picker.down", json!({})).status() == Status::Unavailable
                );
                fs::write(dst.join("b.txt"), "changed")?;
                enter(ws, w, cx)?;
                Ok(pending)
            })??;
            ensure!(
                pending.wait().await.is_err()
                    && dst.join("a.txt").exists()
                    && fs::read_to_string(dst.join("b.txt"))? == "changed"
            );
            #[cfg(windows)]
            {
                let path = dst.join("b.txt");
                let original = fs::metadata(&path)?.permissions();
                let mut locked = original.clone();
                locked.set_readonly(true);
                fs::set_permissions(&path, locked)?;
                let pending = handle.update(app, |ws, w, cx| -> Result<_> {
                    let pending = invoke(ws, w, cx, "files.delete", json!({}));
                    ensure!(pending.status() == Status::Running);
                    enter(ws, w, cx)?;
                    Ok(pending)
                })??;
                let result = pending.wait().await;
                fs::set_permissions(&path, original)?;
                ensure!(
                    result.is_err()
                        && dst.join("a.txt").exists()
                        && fs::read_to_string(&path)? == "changed"
                );
                use std::os::windows::fs::OpenOptionsExt;
                use windows_sys::Win32::Storage::FileSystem::{FILE_SHARE_READ, FILE_SHARE_WRITE};
                let locked = fs::OpenOptions::new()
                    .read(true)
                    .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
                    .open(&path)?;
                let pending = handle.update(app, |ws, w, cx| -> Result<_> {
                    let pending = invoke(ws, w, cx, "files.delete", json!({}));
                    ensure!(pending.status() == Status::Running);
                    enter(ws, w, cx)?;
                    Ok(pending)
                })??;
                let result = pending.wait().await;
                drop(locked);
                ensure!(
                    result.is_err()
                        && dst.join("a.txt").exists()
                        && fs::read_to_string(&path)? == "changed",
                    "a late locked file must not leave earlier files deleted"
                );
            }
            let pending = handle.update(app, |ws, w, cx| -> Result<_> {
                let job = invoke(ws, w, cx, "files.delete", json!({}));
                ensure!(job.status() == Status::Running && ws.shortcut_context().mode == "confirm");
                enter(ws, w, cx)?;
                Ok(job)
            })??;
            pending.wait().await?;
            ensure!(
                !dst.join("a.txt").exists()
                    && !dst.join("b.txt").exists()
                    && a.exists()
                    && b.exists()
            );
            let pending = handle.update(app, |ws, w, cx| -> Result<_> {
                let job = invoke(ws, w, cx, "files.create", json!({}));
                ensure!(job.status() == Status::Running && ws.accepts_text_input(w, cx));
                ws.replace_text_in_range(None, "测试", w, cx);
                enter(ws, w, cx)?;
                Ok(job)
            })??;
            pending.wait().await?;
            ensure!(dst.join("测试").is_file());
            let pending = handle.update(app, |ws, w, cx| -> Result<_> {
                invoke(ws, w, cx, "picker.filter", json!({"text":"测试"}))
                    .into_ready()
                    .unwrap()?;
                let job = invoke(ws, w, cx, "files.delete", json!({}));
                ensure!(
                    job.status() == Status::Running && ws.shortcut_context().mode == "confirm",
                    "a new deletion requires a fresh review, got {:?}",
                    job.status()
                );
                job.cancel();
                Ok(job)
            })??;
            ensure!(pending.wait().await.unwrap_err().status == Status::Cancelled);
            ensure!(dst.join("测试").exists());
            Ok(())
        },
    )
}

#[test]
#[ignore = "uses an isolated native Windows workspace"]
fn native_picker_cancellation_dismisses_the_actual_text_prompt() -> Result<()> {
    use nanobug::commands::{Call, Source, Status};
    use serde_json::json;
    let temp = tempfile::tempdir()?;
    let root = temp.path().join("project");
    fs::create_dir(&root)?;
    fs::write(root.join("test.txt"), "live")?;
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
            native_test::prepare_project_layout(handle, app).await?;
            let call = Call::user(Source::Menu);
            handle
                .update(app, |ws, w, cx| {
                    ws.execute_command("picker.open", json!({"path":root}), call.clone(), w, cx)
                })?
                .wait()
                .await?;
            let pending = handle.update(app, |ws, w, cx| {
                ws.execute_command("picker.filter", json!({}), Call::user(Source::Menu), w, cx)
            })?;
            ensure!(pending.status() == Status::Running && pending.cancel());
            for _ in 0..50 {
                if handle.update(app, |ws, _, _| !ws.accepts_native_text())? {
                    break;
                }
                app.background_executor()
                    .timer(Duration::from_millis(10))
                    .await;
            }
            handle.update(app, |ws, w, cx| -> Result<()> {
                ensure!(
                    !ws.accepts_native_text()
                        && ws.file_picker.as_ref().unwrap().state.prompt.is_none(),
                    "cancelled filter still owns the text field"
                );
                ensure!(
                    ws.execute_command("picker.confirm", json!({}), call, w, cx)
                        .status()
                        == Status::Unavailable
                );
                Ok(())
            })??;
            ensure!(pending.wait().await.is_err());
            Ok(())
        },
    )
}

#[test]
#[ignore = "uses an isolated native Windows workspace"]
fn native_picker_external_requires_a_live_identity_and_local_confirmation() -> Result<()> {
    use gpui::Keystroke;
    use nanobug::commands::{Call, Source, Status};
    use serde_json::json;
    let temp = tempfile::tempdir()?;
    let root = temp.path().join("project");
    fs::create_dir(&root)?;
    let path = root.join("unsupported.bin");
    fs::write(&path, [0, 1, 2])?;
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
            native_test::prepare_project_layout(handle, app).await?;
            handle
                .update(app, |ws, w, cx| {
                    ws.execute_command(
                        "picker.open",
                        json!({"path":root}),
                        Call::user(Source::Direct),
                        w,
                        cx,
                    )
                })?
                .wait()
                .await?;
            for _ in 0..100 {
                if handle.update(app, |ws, _, _| {
                    matches!(
                        ws.file_picker.as_ref().unwrap().state.preview,
                        Preview::Unavailable
                    )
                })? {
                    break;
                }
                app.background_executor()
                    .timer(Duration::from_millis(10))
                    .await;
            }
            let pending = handle.update(app, |ws, w, cx| -> Result<_> {
                ensure!(matches!(
                    ws.file_picker.as_ref().unwrap().state.preview,
                    Preview::Unavailable
                ));
                ensure!(
                    ws.execute_command(
                        "picker.external",
                        json!({}),
                        Call::user(Source::Direct),
                        w,
                        cx
                    )
                    .status()
                        == Status::Denied
                );
                let press = |ws: &mut Workspace,
                             key: &'static str,
                             w: &mut Window,
                             cx: &mut Context<Workspace>|
                 -> Result<()> {
                    ws.key_down(
                        &KeyDownEvent {
                            keystroke: Keystroke::parse(key)?,
                            is_held: false,
                            prefer_character_input: false,
                        },
                        w,
                        cx,
                    );
                    Ok(())
                };
                press(ws, "shift-o", w, cx)?;
                ensure!(
                    ws.command_prompt.is_some(),
                    "O should request a local decision over the picker"
                );
                press(ws, "escape", w, cx)?;
                ensure!(ws.command_prompt.is_none() && ws.file_picker.is_some());
                let job = ws.execute_command(
                    "picker.external",
                    json!({}),
                    Call::user(Source::Menu),
                    w,
                    cx,
                );
                ensure!(job.status() == Status::Running && ws.command_prompt.is_some());
                fs::remove_file(&path)?;
                press(ws, "y", w, cx)?;
                ensure!(ws.command_prompt.is_none() && !ws.picker_operation_pending());
                Ok(job)
            })??;
            ensure!(pending.wait().await.unwrap_err().code == "stale_path");
            Ok(())
        },
    )
}

#[test]
#[ignore = "uses an isolated native Windows workspace"]
fn native_picker_mutations_protect_unlabelled_drafts_and_wait_for_a_real_macro_answer() -> Result<()>
{
    use nanobug::commands::{Call, Origin, Source, Status};
    use serde_json::json;
    let temp = tempfile::tempdir()?;
    let root = temp.path().join("project");
    fs::create_dir(&root)?;
    let root = root.canonicalize()?;
    let first = root.join("a.txt");
    let hidden = root.join("z.txt");
    fs::write(&first, b"first")?;
    fs::write(&hidden, b"last")?;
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
            native_test::prepare_project_layout(handle, app).await?;
            let call = Call::user(Source::Menu);
            let (mut draft, open) = handle.update(app, |ws, w, cx| -> Result<_> {
                let mut draft = ws.projects.active_mut().comparison_document(&hidden)?;
                draft.replace(0..1, "L", true);
                ws.sync(w, cx);
                ensure!(ws.projects.dirty_paths().any(|path| path == hidden));
                Ok((
                    draft,
                    ws.execute_command("picker.open", json!({"path":root}), call.clone(), w, cx),
                ))
            })??;
            open.wait().await?;
            let job = handle.update(app, |ws, w, cx| -> Result<_> {
                for query in ["a.txt", "z.txt"] {
                    ws.execute_command("picker.filter", json!({"text":query}), call.clone(), w, cx)
                        .into_ready()
                        .unwrap()?;
                    ws.execute_command("picker.mark", json!({}), call.clone(), w, cx)
                        .into_ready()
                        .unwrap()?;
                }
                let restricted = Call::restricted(Origin::User(Source::Menu), ["files.copy"]);
                ensure!(
                    ws.execute_command("files.delete", json!({}), restricted, w, cx)
                        .status()
                        == Status::Denied
                );
                ensure!(
                    ws.execute_command(
                        "files.delete",
                        json!({}),
                        Call::user(Source::Direct),
                        w,
                        cx
                    )
                    .status()
                        == Status::Denied
                );
                ensure!(
                    ws.execute_command(
                        "files.delete",
                        json!({"confirmed":true}),
                        call.clone(),
                        w,
                        cx
                    )
                    .status()
                        == Status::Failed
                );
                let job =
                    ws.execute_command("files.delete", json!({}), call.macro_playback(), w, cx);
                ensure!(job.status() == Status::Running);
                ensure!(
                    ws.execute_command("files.confirm", json!({}), call.macro_playback(), w, cx)
                        .status()
                        == Status::Denied
                );
                ensure!(
                    first.exists() && hidden.exists() && ws.shortcut_context().mode == "confirm"
                );
                ws.execute_command("files.confirm", json!({}), call.clone(), w, cx);
                Ok(job)
            })??;
            ensure!(job.wait().await.is_err());
            ensure!(fs::read(&first)? == b"first" && fs::read(&hidden)? == b"last");
            let job = handle.update(app, |ws, w, cx| {
                ws.execute_command("files.rename", json!({"name":"else.txt"}), call, w, cx)
            })?;
            ensure!(
                job.wait().await.is_err() && !root.join("else.txt").exists() && hidden.exists()
            );
            draft.refresh_shared();
            ensure!(draft.file_bytes() == b"Last" && draft.modified());
            Ok(())
        },
    )
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_picker_cancellation_during_history_preparation_stops_the_deletion() -> Result<()> {
    hold_delete_backup(false)
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_picker_rechecks_the_file_after_a_blocked_history_backup() -> Result<()> {
    hold_delete_backup(true)
}

fn hold_delete_backup(replace: bool) -> Result<()> {
    use nanobug::{
        commands::{Call, Source, Status},
        file_history::HistoryStore,
    };
    use serde_json::json;
    let temp = tempfile::tempdir()?;
    let root = temp.path().join("project");
    fs::create_dir(&root)?;
    let root = root.canonicalize()?;
    let path = root.join("target.txt");
    fs::write(&path, b"must remain")?;
    let history = temp.path().join("history");
    let store = std::sync::Arc::new(HistoryStore::open(&history)?);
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
            native_test::prepare_project_layout(handle, app).await?;
            handle
                .update(app, |ws, w, cx| {
                    ws.file_history.store = Some(store.clone());
                    ws.execute_command(
                        "picker.open",
                        json!({"path":root}),
                        Call::user(Source::Menu),
                        w,
                        cx,
                    )
                })?
                .wait()
                .await?;
            let _ = store.list_file(&root, &path)?;
            let lock = fs::OpenOptions::new()
                .read(true)
                .write(true)
                .open(history.join("history.lock"))
                .context("hold a real operation history lock")?;
            lock.lock()?;
            let (send, recv) = std::sync::mpsc::channel();
            std::thread::spawn(move || {
                let _ = recv.recv_timeout(Duration::from_millis(1500));
                drop(lock);
            });
            let (pending, answer) = handle.update(app, |ws, w, cx| -> Result<_> {
                ws.execute_command(
                    "picker.filter",
                    json!({"text":"target.txt"}),
                    Call::user(Source::Menu),
                    w,
                    cx,
                )
                .into_ready()
                .unwrap()?;
                let pending =
                    ws.execute_command("files.delete", json!({}), Call::user(Source::Menu), w, cx);
                ensure!(pending.status() == Status::Running);
                let answer = ws.execute_command(
                    "files.confirm",
                    json!({}),
                    Call::user(Source::Keyboard),
                    w,
                    cx,
                );
                ensure!(answer.status() == Status::Running && ws.picker_operation_pending());
                Ok((pending, answer))
            })??;
            app.background_executor()
                .timer(Duration::from_millis(90))
                .await;
            if replace {
                fs::rename(&path, root.join("original.txt"))?;
                fs::write(&path, b"replacement")?;
            } else {
                ensure!(pending.cancel());
            }
            send.send(())?;
            let request = pending.wait().await;
            let confirmation = answer.wait().await;
            if replace {
                ensure!(
                    request.is_err() && confirmation.is_err(),
                    "a replacement must invalidate the approval"
                );
                ensure!(
                    fs::read(&path)? == b"replacement"
                        && fs::read(root.join("original.txt"))? == b"must remain"
                );
            } else {
                ensure!(request.unwrap_err().status == Status::Cancelled);
                ensure!(confirmation.unwrap_err().status == Status::Cancelled);
                ensure!(
                    fs::read(&path).is_ok_and(|bytes| bytes == b"must remain"),
                    "cancelled during the backup but deleted after the lock was released"
                );
            }
            ensure!(
                store
                    .list_file(&root, &path)?
                    .iter()
                    .all(|e| e.kind != nanobug::file_history::ChangeKind::Deleted)
            );
            Ok(())
        },
    )
}
