//! Native recent-project commands, pointer interactions and history timing.

use super::*;
use crate::grid::workspace::native_test;
use anyhow::{Result, ensure};
use gpui::{KeyDownEvent, Keystroke};
use nanobug::plugins::session::Options;
use sha2::{Digest, Sha256};
use std::{
    fs,
    time::{Duration, Instant},
};

mod prefix;

fn recent_test_options(root: &Path) -> Result<Options> {
    Options::take(
        &mut vec![
            "--no-plugins".into(),
            "--plugin-profile".into(),
            root.join("profile").into_os_string(),
        ],
        root,
    )
}

fn key(
    ws: &mut Workspace,
    key: &'static str,
    w: &mut Window,
    cx: &mut Context<Workspace>,
) -> Result<()> {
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
}

fn selected(ws: &Workspace) -> Option<&Path> {
    ws.projects.start()?.picker.as_ref()?.selected_root()
}

/// A lone x is pending until a pointer event resolves the sequence.
fn open_with_prefix(
    ws: &mut Workspace,
    recent: &[PathBuf],
    w: &mut Window,
    cx: &mut Context<Workspace>,
) -> Result<()> {
    let user = Call::user(Source::Palette);
    ws.recent_projects.roots = recent.to_vec();
    ws.execute_command("project.recent", json!({}), user.clone(), w, cx)
        .into_ready()
        .unwrap()?;
    ws.execute_command(
        "keymap.edit",
        json!({"scope":"session","binding":{
            "keys":"x x","command":"project.recent_clear","modal":"recent","mode":"input"
        }}),
        user,
        w,
        cx,
    )
    .into_ready()
    .unwrap()?;
    Ok(())
}

#[test]
#[ignore = "requires an isolated native Windows workspace"]
fn native_recent_pane_commands_close_only_visible_titles_and_restore_focus() -> Result<()> {
    use gpui::MouseButton;
    use nanobug::commands::{Call, Source, Status};
    use serde_json::json;

    let temp = tempfile::tempdir()?;
    let root = temp.path().canonicalize()?;
    let other = root.join("other");
    fs::create_dir(&other)?;
    let options = recent_test_options(&root)?;
    native_test::run_async(
        root.clone(),
        options,
        |_| {},
        async move |handle, app| {
            let _keep = temp;
            native_test::prepare_project_layout(handle, app).await?;
            handle.update(app, |ws, w, cx| -> Result<()> {
                let user = Call::user(Source::Palette);
                let close = "project.recent_close_pane";
                ws.recent_projects.roots = vec![other.clone()];
                ws.execute_command("project.recent", json!({}), user.clone(), w, cx)
                    .into_ready()
                    .unwrap()?;
                ws.execute_command("project.recent_filter", json!({}), user.clone(), w, cx)
                    .into_ready()
                    .unwrap()?;
                ws.commit_text("oth", w, cx);
                ensure!(ws.accepts_native_text());
                ws.execute_command(
                    "keymap.edit",
                    json!({"scope":"session","binding":{
                        "keys":"F9","command":close,"args":{"pane":"preview"},"modal":"recent"
                    }}),
                    user.clone(),
                    w,
                    cx,
                )
                .into_ready()
                .unwrap()?;
                let args = json!({"pane":"preview"});
                ensure!(
                    ws.execute_command(close, args.clone(), Call::background([close]), w, cx)
                        .status()
                        == Status::Denied
                );
                key(ws, "f9", w, cx)?;
                let picker = ws.projects.start().unwrap().picker.as_ref().unwrap();
                ensure!(picker.shows_list() && !picker.shows_preview() && ws.accepts_native_text());
                ensure!(picker.selected_root() == Some(other.as_path()));
                ensure!(
                    ws.execute_command(close, args, user.clone(), w, cx)
                        .status()
                        == Status::Unavailable
                );
                let middle = |ws: &mut Workspace,
                              fraction: f32,
                              w: &mut Window,
                              cx: &mut Context<Workspace>| {
                    let area = ws.start_layout().unwrap().frame_area();
                    let position = StartPage::content_metrics(ws.metrics).at(
                        area.x as f32 + area.w as f32 * fraction,
                        area.y as f32 + 0.5,
                    );
                    ws.middle_mouse_down(
                        &MouseDownEvent {
                            button: MouseButton::Middle,
                            position,
                            click_count: 1,
                            ..Default::default()
                        },
                        w,
                        cx,
                    );
                };
                middle(ws, 0.5, w, cx);
                ensure!(ws.projects.active_project().is_some_and(|p| p.root == root));
                ws.execute_command("project.recent", json!({}), user.clone(), w, cx)
                    .into_ready()
                    .unwrap()?;
                ws.execute_command("project.recent_filter", json!({}), user.clone(), w, cx)
                    .into_ready()
                    .unwrap()?;
                middle(ws, 0.25, w, cx);
                let picker = ws.projects.start().unwrap().picker.as_ref().unwrap();
                ensure!(
                    !picker.shows_list() && picker.shows_preview() && !ws.accepts_native_text()
                );
                ensure!(
                    ws.execute_command(close, json!({"pane":"list"}), user.clone(), w, cx)
                        .status()
                        == Status::Unavailable
                );
                ws.execute_command(close, json!({"pane":"preview"}), user, w, cx)
                    .into_ready()
                    .unwrap()?;
                ensure!(ws.projects.active_project().is_some_and(|p| p.root == root));
                Ok(())
            })?
        },
    )
}

fn wheel(
    ws: &mut Workspace,
    fraction: f32,
    rows: f32,
    w: &mut Window,
    cx: &mut Context<Workspace>,
) {
    use gpui::{ScrollDelta, ScrollEvent, point, px};
    let area = ws.start_layout().unwrap().frame_area();
    ws.scroll(
        &ScrollEvent {
            position: StartPage::content_metrics(ws.metrics)
                .at(area.x as f32 + area.w as f32 * fraction, area.y as f32 + 5.),
            delta: ScrollDelta::Pixels(point(px(0.), px(-rows * ws.metrics.lh))),
            ..Default::default()
        },
        w,
        cx,
    );
}

#[test]
#[ignore = "requires an isolated native Windows workspace"]
fn native_recent_wheel_commits_filter_before_selecting_and_scrolls_only_its_pane() -> Result<()> {
    use nanobug::commands::{Call, Source, Status};

    let temp = tempfile::tempdir()?;
    let root = temp.path().canonicalize()?;
    let recent = ["base", "x-blue", "x-red"].map(|name| root.join(name));
    for dir in &recent {
        fs::create_dir(dir)?;
    }
    for i in 0..80 {
        fs::write(recent[2].join(format!("file-{i:02}.txt")), "")?;
    }
    let options = recent_test_options(&root)?;
    native_test::run_async(
        root,
        options,
        |_| {},
        async move |handle, app| {
            let _keep = temp;
            native_test::prepare_project_layout(handle, app).await?;
            let user = Call::user(Source::Palette);
            handle.update(app, |ws, w, cx| -> Result<()> {
                open_with_prefix(ws, &recent, w, cx)?;
                key(ws, "/", w, cx)?;
                key(ws, "x", w, cx)?;
                ensure!(ws.accepts_native_text() && selected(ws) == Some(recent[0].as_path()));
                wheel(ws, 0.25, 1., w, cx);
                ensure!(
                    selected(ws) == Some(recent[2].as_path()),
                    "the filter must apply before one row down"
                );
                wheel(ws, 0.25, 3., w, cx);
                ensure!(selected(ws) == Some(recent[2].as_path()));
                wheel(ws, 0.25, -4., w, cx);
                ensure!(selected(ws) == Some(recent[1].as_path()));
                wheel(ws, 0.25, 1., w, cx);
                ensure!(ws.accepts_native_text() && selected(ws) == Some(recent[2].as_path()));
                Ok(())
            })??;
            let wait_for_preview = async |app: &mut gpui::AsyncApp, name: &str| -> Result<()> {
                let until = Instant::now() + Duration::from_secs(5);
                loop {
                    let (top, moving) = handle.update(app, |ws, w, cx| {
                        ws.sync(w, cx);
                        (
                            ws.start_bodies[1].read(cx).row_labels(0),
                            ws.projects
                                .start()
                                .unwrap()
                                .picker
                                .as_ref()
                                .unwrap()
                                .scrolling(),
                        )
                    })?;
                    if !moving && top.iter().any(|label| label == name) {
                        return Ok(());
                    }
                    ensure!(
                        Instant::now() < until,
                        "preview {top:?} did not settle at {name}"
                    );
                    app.background_executor()
                        .timer(Duration::from_millis(10))
                        .await;
                }
            };
            wait_for_preview(app, "file-00.txt").await?;
            let scroll = "project.recent_scroll_preview";
            handle.update(app, |ws, w, cx| -> Result<()> {
                ws.execute_command(
                    "keymap.edit",
                    json!({"scope":"session","binding":{
                        "keys":"F8","command":scroll,"args":{"rows":-3},"modal":"recent"
                    }}),
                    user.clone(),
                    w,
                    cx,
                )
                .into_ready()
                .unwrap()?;
                wheel(ws, 0.75, 2., w, cx);
                wheel(ws, 0.75, 3., w, cx);
                ensure!(ws.accepts_native_text() && selected(ws) == Some(recent[2].as_path()));
                Ok(())
            })??;
            wait_for_preview(app, "file-05.txt").await?;
            handle.update(app, |ws, w, cx| key(ws, "f8", w, cx))??;
            wait_for_preview(app, "file-02.txt").await?;
            handle.update(app, |ws, w, cx| -> Result<()> {
                ws.execute_command(
                    "project.recent_close_pane",
                    json!({"pane":"preview"}),
                    user.clone(),
                    w,
                    cx,
                )
                .into_ready()
                .unwrap()?;
                ensure!(
                    ws.execute_command(scroll, json!({"rows":1}), user, w, cx)
                        .status()
                        == Status::Unavailable
                );
                key(ws, "enter", w, cx)?;
                ensure!(ws.projects.active().root == recent[2]);
                Ok(())
            })?
        },
    )
}

#[test]
#[ignore = "requires an isolated native Windows workspace"]
fn native_recent_click_commits_a_prefix_and_never_opens_a_replaced_row() -> Result<()> {
    use gpui::{EntityInputHandler, MouseButton};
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
            handle.update(app, |ws, w, cx| -> Result<()> {
                open_with_prefix(ws, &recent, w, cx)?;
                let area = ws.start_layout().unwrap().frame_area();
                let click = |ws: &mut Workspace,
                             row: usize,
                             click_count,
                             w: &mut Window,
                             cx: &mut Context<Workspace>| {
                    let position = StartPage::content_metrics(ws.metrics)
                        .at((area.x + 12) as f32, (area.y + row) as f32 + 0.5);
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
                };
                click(ws, 1, 1, w, cx);
                ensure!(ws.accepts_native_text());
                key(ws, "x", w, cx)?;
                click(ws, 1, 1, w, cx);
                ensure!(
                    selected(ws) == Some(recent[1].as_path()),
                    "a pending filter character was lost on click"
                );
                ws.replace_and_mark_text_in_range(None, "xiang", Some(5..5), w, cx);
                click(ws, 4, 1, w, cx);
                ensure!(!ws.accepts_native_text() && !ws.has_active_composition());
                ensure!(selected(ws) == Some(recent[2].as_path()));
                ws.projects
                    .refresh_project_pickers(&[recent[1].clone(), recent[3].clone()]);
                ws.sync(w, cx);
                ensure!(selected(ws) == Some(recent[3].as_path()));
                click(ws, 4, 2, w, cx);
                ensure!(
                    selected(ws) == Some(recent[3].as_path()),
                    "the second click opened a replacement"
                );
                click(ws, 3, 1, w, cx);
                click(ws, 3, 2, w, cx);
                ensure!(
                    ws.projects
                        .active_project()
                        .is_some_and(|p| p.root == recent[1])
                );
                Ok(())
            })?
        },
    )
}

/// History maintenance must not delay Enter or consume another navigation key while opening.
#[test]
#[ignore = "requires Windows DirectWrite and DirectX"]
fn native_recent_project_enter_does_not_wait_for_history_lock() -> Result<()> {
    use crate::grid::workspace::projects::WorkspaceTabs;
    use nanobug::file_history::HistoryStore;
    use std::sync::{Arc, mpsc};

    let temp = tempfile::tempdir()?;
    let root = temp.path().join("project");
    fs::create_dir(&root)?;
    let root = root.canonicalize()?;
    let path = root.join("README.md");
    fs::write(&path, "# Original\r\n")?;
    let sessions = temp.path().join("sessions");
    fs::create_dir(&sessions)?;
    let saved = WorkspaceTabs::new(vec![root.clone()]);
    let snapshot: serde_json::Value = serde_json::from_str(&saved.active().ex_session_snapshot()?)?;
    let name = format!(
        "{:x}.json",
        Sha256::digest(root.as_os_str().as_encoded_bytes())
    );
    fs::write(
        sessions.join(name),
        serde_json::to_vec(&snapshot["layout"])?,
    )?;
    let history_root = temp.path().join("history");
    let store = Arc::new(HistoryStore::open(&history_root)?);
    let retained = store.clone();
    let options = Options::take(
        &mut vec![
            "--no-plugins".into(),
            "--plugin-profile".into(),
            temp.path().join("plugins").into_os_string(),
        ],
        temp.path(),
    )?;
    native_test::run_async_visible(
        temp.path().into(),
        options,
        move |ws| ws.file_history.store = Some(retained),
        async move |handle, app| {
            let _keep_temp = temp;
            app.update(|app| {
                handle.update(app, |ws, window, cx| {
                    ws.projects.use_project_session_store(sessions);
                    ws.open_start_tab(window, cx);
                    ws.recent_projects.roots = vec![nanobug::filesystem::normalized_path(&root)];
                    ws.open_recent_projects(window, cx);
                })
            })?;
            let (locked, ready) = mpsc::sync_channel(1);
            let maintenance = std::thread::spawn(move || -> Result<()> {
                let lock = fs::OpenOptions::new()
                    .read(true)
                    .write(true)
                    .create(true)
                    .truncate(false)
                    .open(history_root.join("history.lock"))?;
                lock.lock()?;
                locked.send(())?;
                std::thread::sleep(Duration::from_millis(800));
                Ok(())
            });
            ready.recv_timeout(Duration::from_secs(2))?;
            let elapsed = app.update(|app| {
                handle.update(app, |ws, window, cx| -> Result<_> {
                    let started = Instant::now();
                    ws.key_down(
                        &KeyDownEvent {
                            keystroke: Keystroke::parse("enter")?,
                            is_held: false,
                            prefer_character_input: false,
                        },
                        window,
                        cx,
                    );
                    ensure!(ws.projects.active().root == root);
                    ensure!(ws.recent_projects.roots == std::slice::from_ref(&root));
                    ws.key_down(
                        &KeyDownEvent {
                            keystroke: Keystroke::parse("j")?,
                            is_held: false,
                            prefer_character_input: false,
                        },
                        window,
                        cx,
                    );
                    Ok(started.elapsed())
                })
            })??;
            // Joining after the measurement also releases the lock before any assertion exits.
            maintenance.join().unwrap()?;
            ensure!(
                elapsed < Duration::from_millis(250),
                "Enter/navigation waited for history: {elapsed:?}"
            );
            let deadline = Instant::now() + Duration::from_secs(5);
            loop {
                if let Some(entry) = store.list_file(&root, &path)?.first() {
                    ensure!(store.read(entry)? == b"# Original\r\n");
                    break;
                }
                ensure!(
                    Instant::now() < deadline,
                    "opening baseline was not archived"
                );
                app.background_executor()
                    .timer(Duration::from_millis(20))
                    .await;
            }
            Ok(())
        },
    )
}

#[test]
#[ignore = "requires Windows DirectWrite and DirectX"]
fn native_recent_remove_covers_complete_preview_rows() -> Result<()> {
    use gpui::{AppContext, px, size};
    let temp = tempfile::tempdir()?;
    let root = temp.path().join("project");
    fs::create_dir(&root)?;
    for i in 0..64 {
        fs::write(root.join(format!("underlay_{i:02}_WWWWWWWWWWW.txt")), "")?;
    }
    let options = native_test::preview_profile(temp.path())?;
    native_test::run_async_visible(
        root.clone(),
        options,
        |_| {},
        async move |handle, app| {
            let _temp = temp;
            app.update_window(handle.into(), |_, window, _| {
                window.resize(size(px(1200.), px(900.)));
            })?;
            app.background_executor()
                .timer(Duration::from_millis(160))
                .await;
            handle.update(app, |ws, window, cx| {
                ws.open_start_tab(window, cx);
                ws.projects.start_mut().unwrap().picker =
                    Some(Box::new(ProjectPicker::new(std::slice::from_ref(&root))));
                ws.remove_recent_project = Some(RemoveProject { root });
                ws.sync(window, cx);
            })?;
            app.update_window(handle.into(), |_, w, cx| w.draw(cx).clear(cx))?;
            app.background_executor()
                .timer(Duration::from_millis(450))
                .await;
            let (left, right, top, bottom, row) = handle.update(app, |ws, w, cx| {
                let area = ws.remove_recent_project_area().unwrap().pixels(ws.metrics);
                let mask = ws.popup_panel.read(cx).popup_mask(area, w, cx);
                let layers = ws.start_layers(ws.start_layout());
                let preview = layers.last().unwrap();
                let height = preview.panel.read(cx).metrics().lh;
                let origin = preview.bounds.top();
                let device = |v: Pixels| (f32::from(v) * w.scale_factor()).round() as u32;
                let line = |edge: Pixels| f32::from(edge - origin) / height;
                (
                    device(preview.bounds.left()),
                    device(mask.bounds.right() - px(8.)),
                    device(origin + px(line(mask.bounds.top()).floor() * height)),
                    device(origin + px(line(mask.bounds.bottom()).ceil() * height)),
                    device(px(height)),
                )
            })?;
            let capture = |w: &mut Window, cx: &mut gpui::App| -> Result<_> {
                w.draw(cx).clear(cx);
                w.render_to_image()
            };
            let full = app.update_window(handle.into(), |_, w, cx| capture(w, cx))??;
            if let Some(dir) = std::env::var_os("NANOBUG_DIALOG_CAPTURE") {
                full.save(PathBuf::from(dir).join("recent-remove.png"))?;
            }
            handle.update(app, |ws, _, cx| {
                ws.start_preview.as_mut().unwrap().rows = Some(Ok(Vec::new()));
                ws.refresh_start_page(cx);
                cx.notify();
            })?;
            let blank = app.update_window(handle.into(), |_, w, cx| capture(w, cx))??;
            let changed = |y| {
                (left..right)
                    .filter(|&x| {
                        full.get_pixel(x, y)
                            .0
                            .iter()
                            .zip(blank.get_pixel(x, y).0)
                            .any(|(a, b)| a.abs_diff(b) > 12)
                    })
                    .count()
            };
            ensure!((top - row..top).map(changed).sum::<usize>() > 30);
            ensure!((bottom..bottom + row).map(changed).sum::<usize>() > 30);
            let leaks = (top..bottom).map(changed).sum::<usize>();
            ensure!(
                leaks == 0,
                "{leaks} preview pixels visible between rows {top}..{bottom}"
            );
            Ok(())
        },
    )
}

/// Measure Enter on an existing project without changing its saved Session or plugin profile.
#[test]
#[ignore = "requires Windows renderer and NANOBUG_RECENT_PROJECT_ROOT with a saved Session"]
fn native_recent_project_enter_latency() -> Result<()> {
    let root = fs::canonicalize(
        std::env::var_os("NANOBUG_RECENT_PROJECT_ROOT").expect("NANOBUG_RECENT_PROJECT_ROOT"),
    )?;
    let source = PathBuf::from(
        std::env::var_os("NANOBUG_RECENT_PROJECT_SESSIONS")
            .expect("NANOBUG_RECENT_PROJECT_SESSIONS"),
    );
    let temp = tempfile::tempdir()?;
    let sessions = temp.path().join("sessions");
    fs::create_dir(&sessions)?;
    let name = format!(
        "{:x}.json",
        Sha256::digest(root.as_os_str().as_encoded_bytes())
    );
    fs::copy(source.join(&name), sessions.join(&name))?;
    let options = Options::take(
        &mut vec![
            "--no-plugins".into(),
            "--plugin-profile".into(),
            temp.path().join("plugins").into_os_string(),
        ],
        temp.path(),
    )?;
    let history = std::env::var_os("NANOBUG_RECENT_PROJECT_HISTORY")
        .map(|_| {
            nanobug::file_history::HistoryStore::open(temp.path().join("history"))
                .map(std::sync::Arc::new)
        })
        .transpose()?;
    native_test::run_async_visible(
        temp.path().into(),
        options,
        move |ws| ws.file_history.store = history,
        async move |handle, app| {
            let _keep_temp = temp;
            app.update(|app| {
                handle.update(app, |ws, window, cx| {
                    ws.projects.use_project_session_store(sessions);
                    ws.open_start_tab(window, cx);
                    ws.projects.start_mut().unwrap().picker =
                        Some(Box::new(ProjectPicker::new(std::slice::from_ref(&root))));
                    ws.sync(window, cx);
                })
            })?;
            app.background_executor()
                .timer(Duration::from_millis(150))
                .await;
            let dispatch = app.update(|app| {
                handle.update(app, |ws, window, cx| -> Result<_> {
                    let started = Instant::now();
                    ws.key_down(
                        &KeyDownEvent {
                            keystroke: Keystroke::parse("enter")?,
                            is_held: false,
                            prefer_character_input: false,
                        },
                        window,
                        cx,
                    );
                    let elapsed = started.elapsed();
                    ensure!(
                        ws.projects
                            .active_project()
                            .is_some_and(|project| project.root == root)
                    );
                    eprintln!(
                        "RECENT_PROJECT_ENTER dispatch_ms={:.2}",
                        elapsed.as_secs_f64() * 1000.
                    );
                    Ok(elapsed)
                })
            })??;
            app.background_executor()
                .timer(Duration::from_millis(100))
                .await;
            app.update(|app| {
                handle.update(app, |ws, window, _| -> Result<()> {
                    let started = Instant::now();
                    let _ = window.render_to_image()?;
                    eprintln!(
                        "RECENT_PROJECT_ENTER render_ms={:.2} editors={}",
                        started.elapsed().as_secs_f64() * 1000.,
                        ws.projects.active().editors().count()
                    );
                    Ok(())
                })
            })??;
            ensure!(
                dispatch < Duration::from_millis(250),
                "Recent-project Enter blocked for {dispatch:?}"
            );
            Ok(())
        },
    )
}

#[test]
#[ignore = "requires an isolated native Windows workspace"]
fn native_recent_commands_rebind_filter_and_navigate_projects() -> Result<()> {
    use nanobug::commands::{Call, Source, Status};
    use serde_json::json;
    let temp = tempfile::tempdir()?;
    let root = temp.path().canonicalize()?;
    let recent = ["apple", "berry", "cider"].map(|name| root.join(name));
    for dir in &recent {
        fs::create_dir(dir)?;
    }
    let options = native_test::preview_profile(temp.path())?;
    native_test::run_async(
        root,
        options,
        |_| {},
        async move |handle, app| {
            let _temp = temp;
            handle.update(app, |ws, w, cx| -> Result<()> {
            let call = Call::user(Source::Palette);
            let press = |ws:&mut Workspace, key:&'static str,w:&mut Window,cx:&mut Context<Workspace>| -> Result<()> {
                ws.key_down(&KeyDownEvent { keystroke:Keystroke::parse(key)?, is_held:false, prefer_character_input:false },w,cx);
                Ok(())
            };
            ws.recent_projects.roots = recent.to_vec();
            ws.execute_command("project.recent",json!({}),call.clone(),w,cx).into_ready().unwrap()?;
            let selected=|ws:&Workspace|ws.projects.start().unwrap().picker.as_ref().unwrap().selected();
            ensure!(selected(ws)==Some(0));
            for binding in [
                json!({"keys":"j","unbind":true,"modal":"recent"}),
                json!({"keys":"F8","command":"project.recent_down","modal":"recent","primary":true}),
                json!({"keys":"Enter","unbind":true,"modal":"recent"}),
                json!({"keys":"F9","command":"project.open","modal":"recent","primary":true}),
            ] {
                ws.execute_command("keymap.edit",json!({"scope":"session","binding":binding}),call.clone(),w,cx).into_ready().unwrap()?;
            }
            press(ws,"j",w,cx)?;
            ensure!(selected(ws)==Some(0));
            for key in ["2","f8","enter"] { press(ws,key,w,cx)?; }
            ensure!(selected(ws)==Some(2));
            press(ws,"/",w,cx)?;
            ws.commit_text("berry",w,cx);
            ensure!(ws.accepts_native_text() && selected(ws)==Some(0));
            press(ws,"escape",w,cx)?;
            ensure!(!ws.accepts_native_text() && ws.command_hints().primary("project.open").as_deref()==Some("F9"));
            press(ws,"f9",w,cx)?;
            ensure!(ws.projects.active().root==recent[1]);
            ensure!(ws.execute_command("project.recent_down",json!({}),call.clone(),w,cx).status()==Status::Unavailable);
            press(ws,"alt-k",w,cx)?;
            ensure!(ws.projects.selected==0);
            ws.execute_command("project.select",json!({"index":1}),call,w,cx).into_ready().unwrap()?;
            ensure!(ws.projects.active().root==recent[1]);
            Ok(())
        })?
        },
    )
}

#[test]
#[ignore = "requires an isolated native Windows workspace"]
fn native_project_commands_wait_for_removal_and_dirty_tab_confirmation() -> Result<()> {
    use nanobug::commands::{Call, Source, Status};
    use serde_json::json;
    let temp = tempfile::tempdir()?;
    let root = temp.path().canonicalize()?;
    let other = root.join("other");
    fs::create_dir(&other)?;
    fs::write(root.join("README.md"), "sentinel")?;
    let options = Options::take(
        &mut vec![
            "--no-plugins".into(),
            "--plugin-profile".into(),
            root.join("profile").into_os_string(),
        ],
        &root,
    )?;
    native_test::run_async(
        root,
        options,
        |_| {},
        async move |handle, app| {
            let _temp = temp;
            native_test::prepare_project_layout(handle, app).await?;
            handle.update(app,|ws,w,cx|->Result<()>{
            let press=|ws:&mut Workspace,key:&'static str,w:&mut Window,cx:&mut Context<Workspace>|->Result<()>{
                ws.key_down(&KeyDownEvent{keystroke:Keystroke::parse(key)?,is_held:false,prefer_character_input:false},w,cx);
                Ok(())
            };
            let call=Call::user(Source::Palette);
            ws.recent_projects.roots=vec![other.clone()];
            ws.execute_command("project.recent",json!({}),call.clone(),w,cx).into_ready().unwrap()?;
            let remove=ws.execute_command("project.remove_recent",json!({}),call.clone(),w,cx);
            ensure!(remove.status()==Status::Running && ws.remove_recent_project.is_some());
            ensure!(ws.execute_command("project.confirm_remove",json!({}),Call::user(Source::Direct),w,cx).status()==Status::Denied);
            press(ws,"escape",w,cx)?;
            ensure!(remove.status()==Status::Cancelled && ws.recent_projects.roots.len()==1);
            for binding in [json!({"keys":"y","unbind":true,"modal":"remove_recent"}),json!({"keys":"F9","command":"project.confirm_remove","modal":"remove_recent","primary":true})] {
                ws.execute_command("keymap.edit",json!({"scope":"session","binding":binding}),call.clone(),w,cx).into_ready().unwrap()?;
            }
            for key in ["d","y"]{press(ws,key,w,cx)?;}
            ensure!(ws.remove_recent_project.is_some());
            press(ws,"f9",w,cx)?;
            ensure!(ws.remove_recent_project.is_none() && ws.recent_projects.roots.is_empty() && other.is_dir());
            press(ws,"escape",w,cx)?;
            ensure!(ws.projects.active_project().is_some());
            press(ws,"x",w,cx)?;
            ensure!(ws.projects.active().editor.modified());
            let close=ws.execute_command("project.close_tab",json!({}), call.clone(),w,cx);
            ensure!(close.status()==Status::Running && ws.editor_close.is_some());
            press(ws,"escape",w,cx)?;
            ensure!(close.status()==Status::Cancelled && ws.projects.active().editor.modified());
            let close=ws.execute_command("project.close_all",json!({}),call,w,cx);
            ensure!(close.status()==Status::Running);
            press(ws,"n",w,cx)?;
            ensure!(ws.projects.start().is_some() && close.into_ready().unwrap().is_ok());
            Ok(())
        })?
        },
    )
}
