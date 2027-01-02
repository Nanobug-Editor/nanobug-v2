//! Native integration checks for title-close routing and picker shortcuts.

use super::*;
use crate::grid::render::Rect;
use anyhow::{Context as _, ensure};
use gpui::{AppContext, KeyDownEvent, Keystroke};
use nanobug::plugins::session::Options;
use std::time::Duration;

/// Finish layout presentation before checking the stationary six-pixel hit bands.
fn settle_layout(workspace: &mut Workspace) {
    workspace
        .layout_motion
        .advance(workspace.scroll_epoch.elapsed().as_secs_f64() + 1.);
}

/// Press the left button at window-local `position` through the real workspace routing.
fn press_left(
    workspace: &mut Workspace,
    position: Point<Pixels>,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) {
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
}

/// Shift-wheel browses a pane's buffer titles without switching its buffer or moving document text.
#[test]
#[ignore = "requires Windows DirectWrite and DirectX"]
fn native_shift_wheel_browses_buffer_titles_without_changing_selection() -> anyhow::Result<()> {
    let project = tempfile::tempdir()?;
    let options = Options::take(
        &mut vec![
            "--plugin-profile".into(),
            project.path().join("profile").into_os_string(),
            "--no-plugins".into(),
        ],
        project.path(),
    )?;
    super::super::native_test::run_async(
        project.path().into(),
        options,
        |_| {},
        async move |handle, app| {
            let _keep_project = project;
            app.update_window(handle.into(), |_, window, _| {
                window.resize(gpui::size(px(1100.), px(700.)))
            })?;
            app.background_executor()
                .timer(Duration::from_millis(40))
                .await;
            let (before, selected) = handle.update(
                app,
                |workspace, window, cx| -> anyhow::Result<(Vec<u64>, u64)> {
                    let editor = &mut workspace.projects.active_mut().editor;
                    for index in 0..18 {
                        let mut doc = nanobug::document::Document::new(&"line\n".repeat(100));
                        let path = _keep_project.path().join(format!("buffer-{index:02}.rs"));
                        std::fs::write(&path, "line\n".repeat(100))?;
                        doc.path = Some(path);
                        editor.retain_document(doc);
                    }
                    let selected = editor.buffer().id;
                    workspace.sync(window, cx);
                    settle_layout(workspace);
                    let visible = |workspace: &Workspace| {
                        let area = workspace.active_editor_area();
                        let editor = &workspace.projects.active().editor;
                        let header =
                            editor.header(area, &workspace.spacing, workspace.layout.visible_cols);
                        let mut ids = Vec::new();
                        for x in area.x..area.x + area.w {
                            if let Some(HeaderTarget::Overflow(id)) = header.target_at(x, area.y)
                                && ids.last() != Some(&id)
                            {
                                ids.push(id);
                            }
                        }
                        ids
                    };
                    let before = visible(workspace);
                    let area = workspace.active_editor_area();
                    let top = pane_border_offsets(
                        area,
                        &workspace.workspace_pane_areas(),
                        workspace.metrics,
                    )
                    .0;
                    let position = workspace
                        .metrics
                        .at((area.x + area.w - 8) as f32, area.y as f32 + 0.5)
                        + gpui::point(px(0.), top);
                    workspace.scroll(
                        &gpui::ScrollEvent {
                            position,
                            delta: gpui::ScrollDelta::Pixels(gpui::point(
                                px(-3. * workspace.metrics.cw),
                                px(0.),
                            )),
                            modifiers: gpui::Modifiers {
                                shift: true,
                                ..Default::default()
                            },
                            ..Default::default()
                        },
                        window,
                        cx,
                    );
                    // Let the native frame path publish the final title range before observing it.
                    Ok((before, selected))
                },
            )??;
            app.background_executor()
                .timer(Duration::from_millis(400))
                .await;
            handle.update(app, |workspace, _, _| -> anyhow::Result<()> {
                let editor = &workspace.projects.active().editor;
                let area = workspace.active_editor_area();
                let header = editor.header(area, &workspace.spacing, workspace.layout.visible_cols);
                let last = (area.x..area.x + area.w)
                    .filter_map(|x| match header.target_at(x, area.y) {
                        Some(HeaderTarget::Overflow(id)) => Some(id),
                        _ => None,
                    })
                    .next_back();
                let next = editor.buffer_index(*before.last().unwrap()).unwrap() + 1;
                ensure!(
                    last == Some(editor.buffers()[next].id),
                    "Shift-wheel did not reveal exactly one hidden title"
                );
                ensure!(editor.buffer().id == selected);
                ensure!(
                    editor.buffer().scroll.y().target() == 0
                        && editor.buffer().scroll.x().target() == 0
                );
                Ok(())
            })??;
            if let Some(directory) = std::env::var_os("NANOBUG_HEADER_CAPTURE_DIR") {
                let directory = std::path::PathBuf::from(directory);
                std::fs::create_dir_all(&directory)?;
                let image = app.update_window(handle.into(), |_, window, cx| {
                    window.draw(cx).clear(cx);
                    window.render_to_image()
                })??;
                image.save(directory.join("buffer-titles.png"))?;
            }
            handle.update(app, |workspace, window, cx| -> anyhow::Result<()> {
                let area = workspace.active_editor_area();
                let editor = &workspace.projects.active().editor;
                let header = editor.header(area, &workspace.spacing, workspace.layout.visible_cols);
                let partial = (area.x..area.x + area.w)
                    .filter_map(|x| match header.target_at(x, area.y) {
                        Some(HeaderTarget::Overflow(id)) => Some(id),
                        _ => None,
                    })
                    .next_back()
                    .context("right overflow target")?;
                let column = (area.x..area.x + area.w)
                    .find(|&x| header.target_at(x, area.y) == Some(HeaderTarget::Buffer(partial)))
                    .context("the adjacent hidden title must expose a clickable slice")?;
                let top =
                    pane_border_offsets(area, &workspace.workspace_pane_areas(), workspace.metrics)
                        .0;
                let position = workspace.metrics.at(column as f32, area.y as f32 + 0.5)
                    + gpui::point(px(0.), top);
                press_left(workspace, position, window, cx);
                ensure!(
                    workspace.projects.active().editor.buffer().id == partial,
                    "clicking the exposed icon must select its own buffer"
                );
                workspace
                    .projects
                    .active_mut()
                    .editor
                    .select_buffer(selected, 0.);
                workspace.sync(window, cx);
                Ok(())
            })??;
            let (pane, focused, expected) =
                handle.update(app, |workspace, window, cx| -> anyhow::Result<_> {
                    let pane = workspace.projects.active().active_editor_id();
                    workspace.open_editor_split(false, None, window, cx);
                    workspace.sync(window, cx);
                    settle_layout(workspace);
                    let focused = workspace.projects.active().active_editor_id();
                    ensure!(pane != focused);
                    let area = workspace
                        .editor_rects()
                        .into_iter()
                        .find(|(id, _)| *id == pane)
                        .unwrap()
                        .1;
                    let editor = workspace.projects.active().editor_by_id(pane).unwrap();
                    let header =
                        editor.header(area, &workspace.spacing, workspace.layout.visible_cols);
                    let last = (area.x..area.x + area.w)
                        .filter_map(|x| match header.target_at(x, area.y) {
                            Some(HeaderTarget::Overflow(id)) => Some(id),
                            _ => None,
                        })
                        .next_back()
                        .unwrap();
                    let expected = editor.buffers()[editor.buffer_index(last).unwrap() + 1].id;
                    let top = pane_border_offsets(
                        area,
                        &workspace.workspace_pane_areas(),
                        workspace.metrics,
                    )
                    .0;
                    let position = workspace
                        .metrics
                        .at((area.x + 7) as f32, area.y as f32 + 0.5)
                        + gpui::point(px(0.), top);
                    workspace.scroll(
                        &gpui::ScrollEvent {
                            position,
                            delta: gpui::ScrollDelta::Lines(gpui::point(
                                -super::header::wheel_characters_per_notch(),
                                0.,
                            )),
                            modifiers: gpui::Modifiers {
                                shift: true,
                                ..Default::default()
                            },
                            ..Default::default()
                        },
                        window,
                        cx,
                    );
                    ensure!(workspace.projects.active().active_editor_id() == focused);
                    Ok((pane, focused, expected))
                })??;
            app.background_executor()
                .timer(Duration::from_millis(400))
                .await;
            handle.update(app, |workspace, _, _| -> anyhow::Result<()> {
                ensure!(workspace.projects.active().active_editor_id() == focused);
                let editor = workspace.projects.active().editor_by_id(pane).unwrap();
                ensure!(editor.buffer().id == selected);
                let area = workspace
                    .editor_rects()
                    .into_iter()
                    .find(|(id, _)| *id == pane)
                    .unwrap()
                    .1;
                let header = editor.header(area, &workspace.spacing, workspace.layout.visible_cols);
                let last = (area.x..area.x + area.w)
                    .filter_map(|x| match header.target_at(x, area.y) {
                        Some(HeaderTarget::Overflow(id)) => Some(id),
                        _ => None,
                    })
                    .next_back();
                ensure!(
                    last == Some(expected),
                    "one Windows wheel notch must browse one title in the hovered split"
                );
                ensure!(
                    editor.buffer().scroll.y().target() == 0
                        && editor.buffer().scroll.x().target() == 0
                );
                Ok(())
            })??;
            Ok(())
        },
    )
}

/// The project name scrolls with its children and retains tree navigation when scrolled back.
#[test]
#[ignore = "requires Windows DirectWrite and DirectX"]
fn native_project_root_participates_in_tree_navigation() -> anyhow::Result<()> {
    let temporary = tempfile::tempdir()?;
    let project = temporary.path().join("project-root");
    std::fs::create_dir_all(project.join("src"))?;
    std::fs::create_dir(project.join("assets"))?;
    std::fs::write(project.join("src/main.rs"), "fn main() {}")?;
    for index in 0..40 {
        std::fs::write(project.join(format!("file-{index:02}.txt")), "")?;
    }
    let options = Options::take(
        &mut vec![
            "--plugin-profile".into(),
            temporary.path().join("profile").into_os_string(),
            "--no-plugins".into(),
        ],
        temporary.path(),
    )?;
    super::super::native_test::run_async_visible(
        project,
        options,
        |workspace| {
            workspace.projects.active_mut().focus_pane(Focus::Manager);
        },
        async move |handle, app| {
            let _keep_project = temporary;
            app.update_window(handle.into(), |_, window, _| {
                window.resize(gpui::size(px(1000.), px(650.)));
            })?;
            app.background_executor()
                .timer(Duration::from_millis(40))
                .await;
            app.update(|app| {
                handle.update(app, |workspace, window, cx| -> anyhow::Result<()> {
                    workspace.sync(window, cx);
                    settle_layout(workspace);
                    let area =
                        crate::grid::windows::manager::ManagerWindow::body(workspace.layout.tree);
                    ensure!(
                        workspace
                            .projects
                            .active()
                            .manager
                            .as_ref()
                            .unwrap()
                            .viewport(workspace.layout.tree)
                            .pinned_count()
                            == 0
                    );
                    ensure!(workspace.manager_body.read(cx).row_labels(0) == ["project-root"]);
                    ensure!(!workspace.accepts_native_text());
                    let (_, y, _, _, visible) = workspace.caret();
                    ensure!(visible && y == area.y as f32);
                    let position = workspace
                        .metrics
                        .at(area.x as f32 + 2., area.y as f32 + 0.5);
                    for click_count in [1, 2] {
                        workspace.mouse_down(
                            &MouseDownEvent {
                                button: MouseButton::Left,
                                position,
                                click_count,
                                ..Default::default()
                            },
                            window,
                            cx,
                        );
                    }
                    ensure!(
                        workspace
                            .projects
                            .active()
                            .manager
                            .as_ref()
                            .unwrap()
                            .tree()
                            .entries
                            .len()
                            == 1
                    );
                    workspace.key_down(
                        &KeyDownEvent {
                            keystroke: Keystroke::parse("enter")?,
                            is_held: false,
                            prefer_character_input: false,
                        },
                        window,
                        cx,
                    );
                    ensure!(
                        workspace
                            .projects
                            .active()
                            .manager
                            .as_ref()
                            .unwrap()
                            .tree()
                            .entries
                            .len()
                            == 43
                    );
                    ensure!(workspace.projects.active().focus == Focus::Manager);
                    Ok(())
                })?
            })?;
            let output = std::path::Path::new(env!("NANOBUG_WORKSPACE_DIR"))
                .join("test-output/explorer-root");
            std::fs::create_dir_all(&output)?;
            let frame = app.update_window(handle.into(), |_, window, cx| {
                window.draw(cx).clear(cx);
                window.render_to_image()
            })??;
            frame.save(output.join("expanded.png"))?;
            app.update(|app| {
                handle.update(app, |workspace, window, cx| -> anyhow::Result<()> {
                    let rows =
                        crate::grid::windows::manager::ManagerWindow::body(workspace.layout.tree).h;
                    let now = workspace.scroll_epoch.elapsed().as_secs_f64();
                    let manager = workspace.projects.active_mut().manager.as_mut().unwrap();
                    manager.track_view(ScrollInput::Wheel(3), rows, now);
                    manager.track_view(ScrollInput::Advance, rows, now + 1.);
                    workspace.repaint([ScrollInput::Advance; 3], window, cx);
                    ensure!(
                        workspace
                            .projects
                            .active()
                            .manager
                            .as_ref()
                            .unwrap()
                            .scroll()
                            .first_cell()
                            == 3
                    );
                    ensure!(
                        !workspace
                            .manager_body
                            .read(cx)
                            .row_labels(0)
                            .iter()
                            .any(|text| text == "project-root")
                    );
                    ensure!(
                        workspace
                            .projects
                            .active()
                            .manager
                            .as_ref()
                            .unwrap()
                            .viewport(workspace.layout.tree)
                            .pinned_count()
                            == 0
                    );
                    let area =
                        crate::grid::windows::manager::ManagerWindow::body(workspace.layout.tree);
                    let (_, y, _, _, visible) = workspace.caret();
                    ensure!(visible && y >= area.y as f32 && y < (area.y + area.h) as f32);
                    Ok(())
                })?
            })?;
            // Pointer routing deliberately uses the last painted rows, not a not-yet-visible scroll target.
            app.background_executor()
                .timer(Duration::from_millis(60))
                .await;
            app.update(|app| {
                handle.update(app, |workspace, window, cx| -> anyhow::Result<()> {
                    let area =
                        crate::grid::windows::manager::ManagerWindow::body(workspace.layout.tree);
                    let first_row_position = workspace
                        .metrics
                        .at(area.x as f32 + 2., area.y as f32 + 0.5);
                    press_left(workspace, first_row_position, window, cx);
                    ensure!(
                        workspace
                            .projects
                            .active()
                            .manager
                            .as_ref()
                            .unwrap()
                            .tree()
                            .selected
                            == 3
                    );
                    ensure!(
                        workspace
                            .projects
                            .active()
                            .manager
                            .as_ref()
                            .unwrap()
                            .scroll()
                            .target()
                            == 3,
                        "clicking the first visible file must retain its scroll position"
                    );
                    ensure!(
                        !workspace
                            .manager_chrome
                            .read(cx)
                            .row_labels(1)
                            .iter()
                            .any(|text| text == "project-root")
                    );
                    Ok(())
                })?
            })?;
            let frame = app.update_window(handle.into(), |_, window, cx| {
                window.draw(cx).clear(cx);
                window.render_to_image()
            })??;
            frame.save(output.join("scrolled.png"))?;
            app.update(|app| {
                handle.update(app, |workspace, window, cx| -> anyhow::Result<()> {
                    let area =
                        crate::grid::windows::manager::ManagerWindow::body(workspace.layout.tree);
                    let child = workspace
                        .metrics
                        .at(area.x as f32 + 5., area.y as f32 + 1.5);
                    for click_count in [1, 2] {
                        workspace.mouse_down(
                            &MouseDownEvent {
                                button: MouseButton::Left,
                                position: child,
                                click_count,
                                ..Default::default()
                            },
                            window,
                            cx,
                        );
                    }
                    ensure!(
                        workspace
                            .projects
                            .active()
                            .editor
                            .vim()
                            .doc
                            .path
                            .as_ref()
                            .and_then(|path| path.file_name())
                            .is_some_and(|name| name == "file-01.txt"),
                        "a scrolled row must open its displayed file"
                    );
                    let now = workspace.scroll_epoch.elapsed().as_secs_f64();
                    let manager = workspace.projects.active_mut().manager.as_mut().unwrap();
                    manager.track_view(ScrollInput::Position(0), area.h, now);
                    manager.track_view(ScrollInput::Advance, area.h, now + 1.);
                    workspace.repaint([ScrollInput::Advance; 3], window, cx);
                    ensure!(workspace.manager_body.read(cx).row_labels(0) == ["project-root"]);
                    Ok(())
                })?
            })?;
            app.background_executor()
                .timer(Duration::from_millis(60))
                .await;
            app.update(|app| {
                handle.update(app, |workspace, window, cx| -> anyhow::Result<()> {
                    let area =
                        crate::grid::windows::manager::ManagerWindow::body(workspace.layout.tree);
                    let root = workspace
                        .metrics
                        .at(area.x as f32 + 2., area.y as f32 + 0.5);
                    for click_count in [1, 2] {
                        workspace.mouse_down(
                            &MouseDownEvent {
                                button: MouseButton::Left,
                                position: root,
                                click_count,
                                ..Default::default()
                            },
                            window,
                            cx,
                        );
                    }
                    let manager = workspace.projects.active().manager.as_ref().unwrap();
                    ensure!(manager.tree().entries.len() == 1 && manager.scroll().target() == 0);
                    ensure!(manager.viewport(workspace.layout.tree).pinned_count() == 0);
                    ensure!(workspace.manager_body.read(cx).row_labels(0) == ["project-root"]);
                    Ok(())
                })?
            })?;
            Ok(())
        },
    )
}

/// The visible left edge of a file icon switches tabs and shares the middle-click close target.
#[test]
#[ignore = "requires Windows DirectWrite and DirectX"]
fn native_file_tab_icon_left_edge_switches_and_closes() -> anyhow::Result<()> {
    let project = tempfile::tempdir()?;
    let first = project.path().join("需求总结.md");
    let second = project.path().join("keys.rs");
    std::fs::write(&first, "first\nsecond\n")?;
    std::fs::write(&second, "fn main() {}\n")?;
    let options = Options::take(
        &mut vec![
            "--plugin-profile".into(),
            project.path().join("profile").into_os_string(),
            "--no-plugins".into(),
        ],
        project.path(),
    )?;
    super::super::native_test::run_async(
        project.path().to_owned(),
        options,
        |_| {},
        async move |handle, app| {
            let _keep_project = project;
            app.update_window(handle.into(), |_, window, _| {
                window.resize(gpui::size(px(960.), px(640.)))
            })?;
            app.background_executor()
                .timer(Duration::from_millis(40))
                .await;
            handle.update(app, |workspace, window, cx| -> anyhow::Result<()> {
                workspace
                    .projects
                    .active_mut()
                    .open_editor_file(first, 0.)?;
                let first_id = workspace.projects.active().editor.buffer().id;
                workspace
                    .projects
                    .active_mut()
                    .open_editor_file(second, 0.)?;
                let second_id = workspace.projects.active().editor.buffer().id;
                let mut icon_left = Point::default();
                for zoom in [1., 1.35] {
                    let mut appearance = workspace.appearance;
                    appearance.zoom = zoom;
                    workspace.apply_appearance(appearance, window, cx);
                    workspace
                        .projects
                        .active_mut()
                        .editor
                        .select_buffer(first_id, 0.);
                    workspace.sync(window, cx);
                    settle_layout(workspace);
                    let area = workspace.active_editor_area();
                    let header = workspace.projects.active().editor.header(
                        area,
                        &workspace.spacing,
                        workspace.layout.visible_cols,
                    );
                    let start = (area.x..area.x + area.w)
                        .find(|&x| {
                            header.target_at(x, area.y) == Some(HeaderTarget::Buffer(second_id))
                        })
                        .context("second tab must be visible")?;
                    let top = pane_border_offsets(
                        area,
                        &workspace.workspace_pane_areas(),
                        workspace.metrics,
                    )
                    .0;
                    // Standard titles paint half a column left of their logical slots.
                    icon_left = workspace
                        .metrics
                        .at(start as f32 - 0.4, area.y as f32 + 0.5)
                        + gpui::point(px(0.), top);
                    press_left(workspace, icon_left, window, cx);
                    ensure!(
                        workspace.projects.active().editor.buffer().id == second_id,
                        "icon left edge failed to switch at zoom {zoom}"
                    );
                    let cursor = workspace.projects.active().editor.vim().doc.cursor;
                    let separator = workspace
                        .metrics
                        .at(start as f32 - 1.5, area.y as f32 + 0.5)
                        + gpui::point(px(0.), top);
                    press_left(workspace, separator, window, cx);
                    ensure!(
                        workspace.projects.active().editor.buffer().id == second_id
                            && workspace.projects.active().editor.vim().doc.cursor == cursor,
                        "separator click must preserve the active buffer and text cursor"
                    );
                    for (offset, expected) in [(-0.5, first_id), (0.5, second_id)] {
                        let blank = separator + gpui::point(px(offset * workspace.metrics.cw), px(0.));
                        press_left(workspace, blank, window, cx);
                        ensure!(workspace.projects.active().editor.buffer().id == expected,
                            "separator whitespace at offset {offset} must select its neighboring tab");
                    }
                }
                workspace.middle_mouse_down(
                    &MouseDownEvent {
                        button: MouseButton::Middle,
                        position: icon_left,
                        click_count: 1,
                        ..Default::default()
                    },
                    window,
                    cx,
                );
                ensure!(workspace.editor_close.is_none());
                ensure!(workspace.projects.active().editor.buffer().id == first_id);
                ensure!(
                    workspace
                        .projects
                        .active()
                        .editor
                        .visible_buffers()
                        .all(|buffer| buffer.id != second_id)
                );
                Ok(())
            })??;
            Ok(())
        },
    )
}

/// Drag at `position` by two cells on `axis`, checking the `editor` capture and stable initial size.
/// `window` and `cx` drive the same layout and release paths as native mouse events.
fn drag_divider(
    workspace: &mut Workspace,
    position: Point<Pixels>,
    axis: super::super::editor_splits::SplitAxis,
    editor: bool,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> anyhow::Result<()> {
    use super::super::editor_splits::SplitAxis;
    let before = (workspace.layout.tree, workspace.editor_rects());
    press_left(workspace, position, window, cx);
    ensure!(
        match workspace.pane_resize {
            Some(PaneResize::Editor(hit, _)) => editor && hit.axis == axis,
            Some(PaneResize::Explorer(_)) => !editor,
            Some(PaneResize::Settings { .. }) | None => false,
        },
        "the six-pixel band must capture its divider"
    );
    let move_to =
        |workspace: &mut Workspace, position, window: &mut Window, cx: &mut Context<Workspace>| {
            workspace.mouse_move(
                &MouseMoveEvent {
                    position,
                    pressed_button: Some(MouseButton::Left),
                    ..Default::default()
                },
                window,
                cx,
            );
        };
    move_to(workspace, position, window, cx);
    ensure!(
        (workspace.layout.tree, workspace.editor_rects()) == before,
        "grabbing must not jump"
    );
    let delta = match axis {
        SplitAxis::Columns => gpui::point(px(2. * workspace.metrics.cw), px(0.)),
        SplitAxis::Rows => gpui::point(px(0.), px(2. * workspace.metrics.lh)),
    };
    let end = position + delta;
    move_to(workspace, end, window, cx);
    let after = (workspace.layout.tree, workspace.editor_rects());
    ensure!(
        after != before,
        "dragging must resize: before={before:?}, after={after:?}, pointer={position:?}->{end:?}, viewport={:?}, grid={}x{}",
        window.viewport_size(),
        workspace.layout.visible_cols,
        workspace.layout.visible_rows
    );
    workspace.mouse_up(
        &MouseUpEvent {
            button: MouseButton::Left,
            position: end,
            ..Default::default()
        },
        window,
        cx,
    );
    ensure!(workspace.pane_resize.is_none());
    settle_layout(workspace);
    ensure!(
        workspace
            .editor_rects()
            .iter()
            .all(|(_, area)| area.w >= 12 && area.h >= 4)
    );
    Ok(())
}

/// Pixel bands share routing across Explorer, nested editor splits and a terminal buffer.
#[test]
#[ignore = "requires Windows DirectWrite and DirectX"]
fn native_six_pixel_dividers_capture_without_jumping() -> anyhow::Result<()> {
    use super::super::{editor_splits::SplitAxis, layout::divider_bounds};
    let project = tempfile::tempdir()?;
    let options = Options::take(
        &mut vec![
            "--plugin-profile".into(),
            project.path().join("profile").into_os_string(),
            "--no-plugins".into(),
        ],
        project.path(),
    )?;
    super::super::native_test::run_async(
        project.path().to_owned(),
        options,
        |_| {},
        async move |handle, app| {
            let _keep_project = project;
            // A hidden Windows window has not received its initial client-size notification.
            app.update_window(handle.into(), |_, window, _| {
                window.resize(gpui::size(px(960.), px(640.)));
            })?;
            app.background_executor()
                .timer(Duration::from_millis(40))
                .await;
            app.update(|app| {
                handle.update(app, |workspace, window, cx| -> anyhow::Result<()> {
                    ensure!(
                        window.viewport_size().width > px(800.)
                            && window.viewport_size().height > px(400.),
                        "native client geometry is ready"
                    );
                    for stacked in [false, true] {
                        let project = workspace.projects.active_mut();
                        project.stacked = stacked;
                        project.editor_first = false;
                        project.sidebar = 28;
                        project.manager_height = None;
                        workspace.sync(window, cx);
                        settle_layout(workspace);
                        let (axis, seam) =
                            workspace.explorer_divider().context("Explorer divider")?;
                        ensure!(
                            axis == if stacked {
                                SplitAxis::Rows
                            } else {
                                SplitAxis::Columns
                            }
                        );
                        let bounds = divider_bounds(axis, seam, workspace.metrics);
                        let outside = if stacked {
                            [
                                gpui::point(bounds.center().x, bounds.top() - px(0.1)),
                                gpui::point(bounds.center().x, bounds.bottom() + px(0.1)),
                            ]
                        } else {
                            [
                                gpui::point(bounds.left() - px(0.1), bounds.center().y),
                                gpui::point(bounds.right() + px(0.1), bounds.center().y),
                            ]
                        };
                        for position in outside {
                            press_left(workspace, position, window, cx);
                            ensure!(
                                workspace.pane_resize.is_none(),
                                "outside the band must not resize"
                            );
                            workspace.mouse_up(
                                &MouseUpEvent {
                                    button: MouseButton::Left,
                                    position,
                                    ..Default::default()
                                },
                                window,
                                cx,
                            );
                        }
                        drag_divider(workspace, bounds.center(), axis, false, window, cx)
                            .with_context(|| format!("Explorer drag, stacked={stacked}"))?;
                        ensure!(workspace.layout.tree.w >= 16 && workspace.layout.tree.h >= 4);
                    }

                    workspace.projects.active_mut().stacked = false;
                    workspace.projects.active_mut().focus_pane(Focus::Editor);
                    workspace.sync(window, cx);
                    settle_layout(workspace);
                    workspace.open_editor_split(false, None, window, cx);
                    workspace.open_editor_split(true, None, window, cx);
                    ensure!(workspace.editor_rects().len() == 3);
                    for axis in [SplitAxis::Columns, SplitAxis::Rows] {
                        let (_, seam) = workspace
                            .editor_dividers()
                            .into_iter()
                            .find(|(candidate, _)| *candidate == axis)
                            .context("nested divider")?;
                        let bounds = divider_bounds(axis, seam, workspace.metrics);
                        let position = match axis {
                            SplitAxis::Columns => gpui::point(
                                bounds.center().x,
                                bounds.top() + bounds.size.height * 0.25,
                            ),
                            SplitAxis::Rows => gpui::point(
                                bounds.left() + bounds.size.width * 0.25,
                                bounds.center().y,
                            ),
                        };
                        ensure!(workspace.editor_divider_at(position).is_some());
                        drag_divider(workspace, position, axis, true, window, cx).with_context(
                            || format!("nested editor drag, rows={}", axis == SplitAxis::Rows),
                        )?;
                    }

                    workspace.open_terminal(
                        Some("cmd.exe /d /c echo resize-check".into()),
                        window,
                        cx,
                    );
                    ensure!(workspace.projects.active().editor.terminal().is_some());
                    let (_, seam) = workspace
                        .editor_dividers()
                        .into_iter()
                        .find(|(axis, _)| *axis == SplitAxis::Rows)
                        .context("terminal shares row divider")?;
                    let position =
                        divider_bounds(SplitAxis::Rows, seam, workspace.metrics).center();
                    drag_divider(workspace, position, SplitAxis::Rows, true, window, cx)
                        .context("terminal row divider drag")?;

                    // A six-pixel band crosses both neighboring cells when columns are narrower.
                    workspace.metrics.cw = 4.5;
                    workspace.sync(window, cx);
                    settle_layout(workspace);
                    for editor in [false, true] {
                        let (axis, seam) = if editor {
                            workspace
                                .editor_dividers()
                                .into_iter()
                                .find(|(axis, _)| *axis == SplitAxis::Columns)
                        } else {
                            workspace.explorer_divider()
                        }
                        .context("narrow-column divider")?;
                        let bounds = divider_bounds(axis, seam, workspace.metrics);
                        let y = bounds.top() + bounds.size.height * 0.25;
                        for x in [bounds.left() + px(0.1), bounds.right() - px(0.1)] {
                            let position = gpui::point(x, y);
                            let before = (workspace.layout.tree, workspace.editor_rects());
                            press_left(workspace, position, window, cx);
                            ensure!(
                                match workspace.pane_resize {
                                    Some(PaneResize::Editor(_, _)) => editor,
                                    Some(PaneResize::Explorer(_)) => !editor,
                                    Some(PaneResize::Settings { .. }) | None => false,
                                },
                                "both edges of the narrow-column band must capture"
                            );
                            workspace.mouse_move(
                                &MouseMoveEvent {
                                    position,
                                    pressed_button: Some(MouseButton::Left),
                                    ..Default::default()
                                },
                                window,
                                cx,
                            );
                            ensure!(
                                (workspace.layout.tree, workspace.editor_rects()) == before,
                                "narrow-column grab moved at x={x:?}, editor={editor}"
                            );
                            workspace.mouse_up(
                                &MouseUpEvent {
                                    button: MouseButton::Left,
                                    position,
                                    ..Default::default()
                                },
                                window,
                                cx,
                            );
                            ensure!(workspace.pane_resize.is_none());
                            ensure!(
                                (workspace.layout.tree, workspace.editor_rects()) == before,
                                "narrow-column release moved at x={x:?}, editor={editor}"
                            );
                        }
                    }

                    let (axis, seam) = workspace
                        .explorer_divider()
                        .context("visible Explorer divider")?;
                    let position = divider_bounds(axis, seam, workspace.metrics).center();
                    workspace.help.open(true, true);
                    workspace.sync(window, cx);
                    ensure!(
                        workspace.editor_dividers().is_empty()
                            && workspace.explorer_divider().is_none()
                    );
                    press_left(workspace, position, window, cx);
                    ensure!(workspace.pane_resize.is_none(), "help must own the pointer");
                    Ok(())
                })?
            })?;
            Ok(())
        },
    )
}

/// Drive the picker, both help titles and Explorer through the workspace's input handlers.
#[test]
#[ignore = "requires Windows DirectWrite and DirectX"]
fn native_middle_click_closes_the_hit_grid_title() -> anyhow::Result<()> {
    let project = tempfile::tempdir()?;
    let options = Options::take(
        &mut vec![
            "--plugin-profile".into(),
            project.path().join("profile").into_os_string(),
            "--no-plugins".into(),
        ],
        project.path(),
    )?;
    super::super::native_test::run_async(
        project.path().to_owned(),
        options,
        |_| {},
        async move |handle, app| {
            let _keep_project = project;
            // A hidden Win32 window can retain the default placement sentinel
            // until the first resize. Hit-test against a real client rectangle.
            app.update_window(handle.into(), |_, window, _| {
                window.resize(gpui::size(px(960.), px(640.)))
            })?;
            app.background_executor()
                .timer(Duration::from_millis(40))
                .await;
            let key = |workspace: &mut Workspace,
                       key: &'static str,
                       window: &mut Window,
                       cx: &mut Context<Workspace>|
             -> anyhow::Result<()> {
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
            };
            let middle = |workspace: &mut Workspace,
                          position: Point<Pixels>,
                          window: &mut Window,
                          cx: &mut Context<Workspace>| {
                workspace.middle_mouse_down(
                    &MouseDownEvent {
                        button: MouseButton::Middle,
                        position,
                        click_count: 1,
                        ..Default::default()
                    },
                    window,
                    cx,
                );
            };
            app.update(|app| {
                handle.update(app, |workspace, window, cx| {
                    workspace.sync(window, cx);
                    ensure!(workspace.projects.active().manager.is_some());
                    key(workspace, "space", window, cx)?;
                    key(workspace, "shift-e", window, cx)?;
                    ensure!(workspace.file_picker.is_some());
                    Ok(())
                })?
            })?;
            let mut ready = false;
            for _ in 0..50 {
                ready = app.update(|app| {
                    handle.update(app, |workspace, _, _| {
                        workspace
                            .file_picker
                            .as_ref()
                            .is_some_and(|session| session.state.directory().is_some())
                    })
                })?;
                if ready {
                    break;
                }
                app.background_executor()
                    .timer(Duration::from_millis(20))
                    .await;
            }
            ensure!(ready, "the picker did not load its initial directory");
            app.update(|app| {
                handle.update(app, |workspace, window, cx| {
                    let picker = workspace.file_picker_layout().area;
                    let title_padding = |workspace: &Workspace, area: Rect| {
                        workspace.metrics.at(
                            area.x as f32 + area.border_title_columns(None).start as f32 - 0.5,
                            area.y as f32 + 0.5,
                        )
                    };
                    let right = workspace
                        .metrics
                        .at((picker.x + picker.w - 3) as f32, picker.y as f32 + 0.5);
                    ensure!(workspace.corner_controls_at(right).is_none());
                    middle(workspace, right, window, cx);
                    ensure!(workspace.file_picker.is_some());

                    key(workspace, "space", window, cx)?;
                    key(workspace, "shift-/", window, cx)?;
                    ensure!(workspace.help.is_open());
                    let help_titles = |workspace: &Workspace| {
                        workspace.help.list.as_ref().unwrap().tab_targets(
                            workspace.help_layout(),
                            workspace.metrics,
                            &workspace.spacing,
                            false,
                        )
                    };
                    let [_, (_, first), (_, last)] = help_titles(workspace);
                    ensure!(!first.is_empty() && !last.is_empty());
                    middle(workspace, first.center(), window, cx);
                    ensure!(workspace.help.is_open());
                    let [_, (_, first), (_, last)] = help_titles(workspace);
                    ensure!(!first.is_empty() && !last.is_empty());
                    middle(workspace, last.center(), window, cx);
                    ensure!(workspace.help.is_open());
                    key(workspace, "/", window, cx)?;
                    ensure!(workspace.help.is_filtering());
                    use gpui::EntityInputHandler;
                    workspace.replace_text_in_range(None, "测试筛选123", window, cx);
                    ensure!(workspace.help.list.as_ref().unwrap().len() == 0);
                    key(workspace, "escape", window, cx)?;
                    ensure!(workspace.help.list.as_ref().unwrap().len() > 1);
                    key(workspace, "j", window, cx)?;
                    ensure!(workspace.help.list.as_ref().unwrap().selected == 1);
                    ensure!(workspace.help.is_open() && !workspace.help.is_filtering());
                    key(workspace, "q", window, cx)?;
                    ensure!(!workspace.help.is_open() && workspace.file_picker.is_some());

                    middle(workspace, title_padding(workspace, picker), window, cx);
                    ensure!(workspace.file_picker.is_none());
                    settle_layout(workspace);
                    let explorer = workspace.layout.tree;
                    ensure!(explorer.pixels(workspace.metrics).left() >= px(0.));
                    middle(workspace, title_padding(workspace, explorer), window, cx);
                    ensure!(workspace.projects.active().hidden_pane == Some(Focus::Manager));
                    Ok(())
                })?
            })?;
            Ok(())
        },
    )
}
