//! Exercise image input through the native workspace, including split ownership and IME modes.

use super::*;
use crate::grid::workspace::native_test;
use anyhow::{Context as _, Result, ensure};
use gpui::{
    AppContext, EntityInputHandler, Keystroke, MouseButton, MouseDownEvent, MouseUpEvent,
    ScrollDelta, point, size,
};

/// The small SVG from the reported screenshot must supply display-resolution pixels.
#[test]
#[ignore = "requires the Windows DirectWrite and DirectX renderer"]
fn native_svg_preview_raster_matches_enlarged_display() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let root = directory.path().to_owned();
    let options = super::open_tests::declared_preview_options(&root)?;
    native_test::run_async(
        root,
        options,
        |workspace| workspace.plugins.options = None,
        async move |handle, app| {
            let _keep = directory;
            let mut preview = crate::grid::windows::editor::image::ImagePreview::new(
                std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                    .join("assets/icons/pane-close.svg"),
            );
            preview.configure(Some(240.));
            for _ in 0..100 {
                app.update(|app| {
                    handle.update(app, |_, _, cx| {
                        preview.prepare(
                            gpui::Bounds::new(point(px(0.), px(0.)), size(px(800.), px(600.))),
                            0.,
                            1.,
                            cx,
                        );
                    })
                })?;
                if preview
                    .raster()
                    .is_some_and(|image| image.size(0).width.0 >= 240)
                {
                    break;
                }
                app.background_executor()
                    .timer(std::time::Duration::from_millis(20))
                    .await;
            }
            let raster = preview.raster().context("SVG loaded")?;
            ensure!(
                raster.size(0).width.0 >= 240,
                "SVG displayed at 240px still uses {:?} texture",
                raster.size(0)
            );
            let mut split = preview.shared_view();
            preview.wheel(240. * 2_f32.ln(), 0.);
            // The original pane grows to 480 logical pixels on a 2x display; the split stays at 240.
            for _ in 0..100 {
                app.update(|app| {
                    handle.update(app, |_, _, cx| {
                        let bounds =
                            gpui::Bounds::new(point(px(0.), px(0.)), size(px(800.), px(600.)));
                        preview.prepare(bounds, 2., 2., cx);
                        split.prepare(bounds, 2., 1., cx);
                    })
                })?;
                if preview
                    .raster()
                    .is_some_and(|image| image.size(0).width.0 >= 960)
                    && split.raster().is_some()
                {
                    break;
                }
                app.background_executor()
                    .timer(std::time::Duration::from_millis(20))
                    .await;
            }
            ensure!(preview.raster().context("zoomed SVG")?.size(0).width.0 >= 960);
            ensure!(split.raster().context("split SVG")?.size(0) == raster.size(0));
            // Panning reuses the texture instead of launching another vector render.
            let zoomed = preview.raster().unwrap();
            preview.key("d", 2.);
            app.update(|app| {
                handle.update(app, |_, _, cx| {
                    preview.prepare(
                        gpui::Bounds::new(point(px(0.), px(0.)), size(px(800.), px(600.))),
                        4.,
                        2.,
                        cx,
                    );
                })
            })?;
            ensure!(Arc::ptr_eq(&zoomed, &preview.raster().unwrap()));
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
                    ensure!(editor.is_image() && editor.vim().is_read_only());
                    editor.image_mut().unwrap().configure(Some(240.));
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
                            .image()
                            .unwrap()
                            .animating()
                    );

                    let image_pane = workspace.projects.active().active_editor_id();
                    let image_number = workspace.projects.active().editor.vim().doc.buffer_number();
                    press(workspace, "ctrl-w", window, cx)?;
                    press(workspace, "v", window, cx)?;
                    ensure!(
                        workspace.editor_rects().len() == 2,
                        "Ctrl+w v must split image views"
                    );
                    ensure!(workspace.projects.active().editor.is_image());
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
                    let now = workspace.scroll_epoch.elapsed().as_secs_f64();
                    let image = workspace
                        .projects
                        .active_mut()
                        .editor_by_id_mut(image_pane)
                        .context("image split remains")?
                        .image_mut()
                        .context("image preview")?;
                    image.configure(Some(240.));
                    image.advance(now + 2.);
                    ensure!(!image.animating());
                    let area = workspace
                        .editor_rects()
                        .into_iter()
                        .find(|(id, _)| *id == image_pane)
                        .context("image pane has layout")?
                        .1;
                    let position = EditorWindow::image_area(area)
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
                            .image()
                            .unwrap()
                            .animating()
                    );

                    // The split geometry has not been painted in this event turn yet.
                    ensure!(!workspace.projects.active().editor_by_id(image_pane).unwrap().image().unwrap().matches_painted_bounds(EditorWindow::image_area(area).pixels(workspace.metrics)));
                    workspace.plugins.open = false;
                    workspace.plugins.options = None;
                    workspace.plugins.session = None;
                    workspace.sync(window, cx);
                    Ok((image_pane, position))
                })?
            })?;
            super::super::native_editing_tests::until(app, handle, "painted image geometry", |workspace| {
                let area=workspace.editor_rects().into_iter().find(|(pane,_)| *pane==image_pane).unwrap().1;
                Ok(workspace.projects.active().editor_by_id(image_pane).unwrap().image().unwrap().matches_painted_bounds(EditorWindow::image_area(area).pixels(workspace.metrics)))
            }).await?;
            app.update(|app| {
                handle.update(app, |workspace, window, cx| -> Result<()> {
                    workspace.projects.active_mut().editor_by_id_mut(image_pane).unwrap().image_mut().unwrap().configure(Some(240.));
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
