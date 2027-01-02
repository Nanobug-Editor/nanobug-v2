//! Exercise image input through the native workspace, including split ownership and IME modes.

use super::*;
mod commands;
use crate::grid::workspace::native_test;
use anyhow::{Context as _, Result, ensure};
use gpui::{
    AppContext, EntityInputHandler, Keystroke, MouseButton, MouseDownEvent, MouseUpEvent,
    ScrollDelta, point, size,
};

/// Leave session snapshots to the normal subscriber. Pulling a new view here
/// can hide a provider change from command registration and repaint.
async fn wait_for_preview(
    app: &gpui::AsyncApp,
    handle: gpui::WindowHandle<Workspace>,
    what: &str,
    ready: impl Fn(&Workspace) -> Result<bool>,
) -> Result<()> {
    use std::time::{Duration, Instant};
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        if app.update(|app| handle.update(app, |ws, _, _| ready(ws)))?? {
            return Ok(());
        }
        ensure!(Instant::now() < deadline, "Timed out waiting for {what}");
        app.background_executor()
            .timer(Duration::from_millis(5))
            .await;
    }
}

/// The small SVG from the reported screenshot must supply display-resolution pixels.
#[test]
#[ignore = "requires the Windows DirectWrite and DirectX renderer"]
fn native_svg_preview_raster_matches_enlarged_display() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let root = directory.path().canonicalize()?;
    let options = native_test::preview_profile(&root)?;
    let path = root.join("pane-close.svg");
    std::fs::write(
        &path,
        include_bytes!(concat!(
            env!("NANOBUG_WORKSPACE_DIR"),
            "/assets/icons/pane-close.svg"
        )),
    )?;
    native_test::run_async_visible(
        root,
        options,
        |workspace| workspace.projects.active_mut().focus_pane(Focus::Editor),
        async move |handle, app| {
            let _keep = directory;
            handle.update(app, |workspace, window, cx| -> Result<()> {
                workspace.open(path, window, cx);
                workspace.sync(window, cx);
                ensure!(workspace.projects.active().editor.is_file_surface());
                Ok(())
            })??;
            wait_for_preview(app, handle, "installed SVG surface", |workspace| {
                let editor = &workspace.projects.active().editor;
                Ok(editor.file_surface().is_some_and(|p| {
                    p.raster().is_some_and(|r| r.size(0).width.0 >= 240)
                        && (p.hint().contains("WASD") || p.hint().contains("w/a/s/d"))
                }))
            })
            .await?;
            handle.update(app, |workspace, window, cx| -> Result<()> {
                let area = EditorWindow::surface_area(workspace.active_editor_area())
                    .pixels(workspace.metrics);
                workspace.scroll(
                    &ScrollEvent {
                        position: area.center(),
                        delta: ScrollDelta::Pixels(point(px(0.), px(170.))),
                        ..Default::default()
                    },
                    window,
                    cx,
                );
                Ok(())
            })??;
            wait_for_preview(app, handle, "zoomed SVG pixels", |workspace| {
                Ok(workspace
                    .projects
                    .active()
                    .editor
                    .file_surface()
                    .and_then(|p| p.raster())
                    .is_some_and(|r| r.size(0).width.0 >= 480))
            })
            .await?;
            Ok(())
        },
    )
}

/// Send native `key` through `workspace`, using the real `window` and entity `cx`.
fn press(
    workspace: &mut Workspace,
    key: &'static str,
    window: &mut Window,
    cx: &mut Context<Workspace>,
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

/// Image commands and captured pointers stay local while Ex input still accepts Chinese text.
#[test]
#[ignore = "requires the Windows DirectWrite and DirectX renderer"]
fn native_image_input_routes_keys_wheel_drag_and_ime() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let root = directory.path().to_owned();
    let image_path = root.join("image.png");
    let text_path = root.join("notes.txt");
    image::RgbaImage::from_pixel(64, 32, image::Rgba([20, 80, 160, 255])).save(&image_path)?;
    std::fs::write(&text_path, "untouched text\n".repeat(200))?;
    let original_image = std::fs::read(&image_path)?;
    let options = super::open_tests::declared_preview_options(&root)?;
    let admission = options.clone();
    native_test::run_async_visible(
        root,
        options,
        |workspace| {
            workspace.plugins.options = None;
            workspace.projects.active_mut().focus_pane(Focus::Editor);
        },
        async move |handle, app| {
            let _keep_directory = directory;
            app.update_window(handle.into(), |_, window, _| {
                window.resize(size(px(960.), px(640.)));
            })?;
            app.background_executor()
                .timer(std::time::Duration::from_millis(40))
                .await;
            let (image_pane, position) = app.update(|app| {
                handle.update(app, |workspace, window, cx| -> Result<_> {
                    // Only the installed declaration is needed here; this test owns its image policy.
                    workspace.plugins.options = Some(admission.clone());
                    workspace
                        .projects
                        .active_mut()
                        .open_editor_file(image_path.clone(), 0.)?;
                    workspace.sync(window, cx);
                    let editor = &mut workspace.projects.active_mut().editor;
                    ensure!(editor.is_file_surface() && editor.vim().is_read_only());

                    ensure!(!workspace.accepts_text_input(window, cx));
                    let version = {
                        let doc = &workspace.projects.active().editor.vim().doc;
                        (doc.opening, doc.revision)
                    };
                    for key in ["w", "s", "a", "d", "-", "=", "r", "o", "c", "i"] {
                        press(workspace, key, window, cx)?;
                        ensure!(workspace.projects.active().editor.vim().mode == Mode::Normal);
                        ensure!(!workspace.accepts_text_input(window, cx));
                    }
                    let doc = &workspace.projects.active().editor.vim().doc;
                    ensure!((doc.opening, doc.revision) == version && doc.text.is_empty());

                    press(workspace, ":", window, cx)?;
                    ensure!(workspace.projects.active().editor.vim().mode == Mode::Command);
                    ensure!(workspace.accepts_text_input(window, cx));
                    workspace.replace_and_mark_text_in_range(None, "zhong", Some(5..5), window, cx);
                    ensure!(workspace.marked_text_range(window, cx).is_some());
                    workspace.replace_text_in_range(None, "echo '中文'", window, cx);
                    ensure!(
                        workspace
                            .projects
                            .active()
                            .editor
                            .vim()
                            .command
                            .contains("中文")
                    );
                    press(workspace, "escape", window, cx)?;
                    ensure!(!workspace.accepts_text_input(window, cx));
                    ensure!(workspace.marked_text_range(window, cx).is_none());
                    press(workspace, "w", window, cx)?;
                    ensure!(
                        workspace
                            .projects
                            .active()
                            .editor
                            .file_surface()
                            .unwrap()
                            .queued()
                            .iter()
                            .all(|event| !matches!(
                                event,
                                nanobug_plugin_sdk::preview::Event::Key(_)
                            )),
                        "a pending surface must not queue raw keys before provider authorization"
                    );

                    // The guest receives only unclaimed raw events. A user binding or
                    // explicit mask must win before the file-surface event channel.
                    let events = |ws: &Workspace| {
                        ws.projects
                            .active()
                            .editor
                            .file_surface()
                            .unwrap()
                            .queued()
                            .len()
                    };
                    let initial = events(workspace);
                    workspace
                        .execute_command(
                            "keymap.edit",
                            serde_json::json!({
                                "scope":"session","bindings":[
                                    {"keys":"w","when":"host.file_view","unbind":true},
                                    {"keys":":","when":"host.file_view","unbind":true},
                                    {"keys":"F8","when":"host.file_view","command":"vim.open_ex"}
                                ]
                            }),
                            nanobug::commands::Call::user(nanobug::commands::Source::Menu),
                            window,
                            cx,
                        )
                        .into_ready()
                        .unwrap()?;
                    press(workspace, "w", window, cx)?;
                    press(workspace, ":", window, cx)?;
                    ensure!(
                        events(workspace) == initial,
                        "a masked event reached the guest"
                    );
                    ensure!(!workspace.accepts_text_input(window, cx));
                    press(workspace, "f8", window, cx)?;
                    ensure!(workspace.accepts_text_input(window, cx));
                    press(workspace, "escape", window, cx)?;
                    ensure!(
                        events(workspace) == initial && !workspace.accepts_text_input(window, cx)
                    );
                    let image_pane = workspace.projects.active().active_editor_id();
                    let image_number = workspace.projects.active().editor.vim().doc.buffer_number();
                    press(workspace, "ctrl-w", window, cx)?;
                    press(workspace, "v", window, cx)?;
                    ensure!(
                        workspace.editor_rects().len() == 2,
                        "Ctrl+w v must split image views"
                    );
                    ensure!(workspace.projects.active().editor.is_file_surface());
                    ensure!(
                        workspace.projects.active().editor.vim().doc.buffer_number()
                            == image_number
                    );
                    workspace
                        .projects
                        .active_mut()
                        .open_editor_file(text_path.clone(), 0.)?;
                    workspace.sync(window, cx);
                    workspace
                        .layout_motion
                        .advance(workspace.scroll_epoch.elapsed().as_secs_f64() + 1.);
                    let text_pane = workspace.projects.active().active_editor_id();
                    ensure!(text_pane != image_pane);
                    let text_scroll = workspace
                        .projects
                        .active()
                        .editor
                        .buffer()
                        .scroll
                        .y()
                        .target();

                    let area = workspace
                        .editor_rects()
                        .into_iter()
                        .find(|(id, _)| *id == image_pane)
                        .context("image pane has layout")?
                        .1;
                    let position = EditorWindow::surface_area(area)
                        .pixels(workspace.metrics)
                        .center();
                    workspace.scroll(
                        &ScrollEvent {
                            position,
                            delta: ScrollDelta::Pixels(point(px(0.), px(120.))),
                            ..Default::default()
                        },
                        window,
                        cx,
                    );
                    ensure!(workspace.projects.active().active_editor_id() == text_pane);
                    ensure!(
                        workspace
                            .projects
                            .active()
                            .editor
                            .buffer()
                            .scroll
                            .y()
                            .target()
                            == text_scroll
                    );
                    ensure!(
                        workspace
                            .projects
                            .active()
                            .editor_by_id(image_pane)
                            .unwrap()
                            .file_surface()
                            .unwrap()
                            .queued()
                            .last()
                            .is_some_and(|event| matches!(
                                event,
                                nanobug_plugin_sdk::preview::Event::Wheel(_)
                            ))
                    );

                    // The split geometry has not been painted in this event turn yet.
                    ensure!(
                        !workspace
                            .projects
                            .active()
                            .editor_by_id(image_pane)
                            .unwrap()
                            .file_surface()
                            .unwrap()
                            .matches_painted_bounds(
                                EditorWindow::surface_area(area).pixels(workspace.metrics)
                            )
                    );
                    workspace.plugins.open = false;
                    workspace.plugins.options = None;
                    workspace.plugins.session = None;
                    workspace.sync(window, cx);
                    Ok((image_pane, position))
                })?
            })?;
            wait_for_preview(app, handle, "painted image geometry", |workspace| {
                let area = workspace
                    .editor_rects()
                    .into_iter()
                    .find(|(pane, _)| *pane == image_pane)
                    .unwrap()
                    .1;
                Ok(workspace
                    .projects
                    .active()
                    .editor_by_id(image_pane)
                    .unwrap()
                    .file_surface()
                    .unwrap()
                    .matches_painted_bounds(
                        EditorWindow::surface_area(area).pixels(workspace.metrics),
                    ))
            })
            .await?;
            app.update(|app| {
                handle.update(app, |workspace, window, cx| -> Result<()> {
                    workspace.mouse_down(
                        &MouseDownEvent {
                            button: MouseButton::Left,
                            position,
                            click_count: 1,
                            ..Default::default()
                        },
                        window,
                        cx,
                    );
                    ensure!(workspace.projects.active().active_editor_id() == image_pane);
                    ensure!(workspace.projects.active().editor.is_dragging());
                    let end = position + point(px(80.), px(40.));
                    workspace.mouse_move(
                        &MouseMoveEvent {
                            position: end,
                            pressed_button: Some(MouseButton::Left),
                            ..Default::default()
                        },
                        window,
                        cx,
                    );
                    ensure!(workspace.projects.active().editor.is_dragging());
                    workspace.mouse_up(
                        &MouseUpEvent {
                            button: MouseButton::Left,
                            position: end,
                            ..Default::default()
                        },
                        window,
                        cx,
                    );
                    ensure!(!workspace.projects.active().editor.is_dragging());
                    ensure!(!workspace.accepts_text_input(window, cx));
                    ensure!(std::fs::read(&image_path)? == original_image);
                    workspace.plugins.options = None;
                    Ok(())
                })?
            })
        },
    )
}
