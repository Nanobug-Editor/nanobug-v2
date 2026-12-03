//! Native coverage for animated pane geometry and its logical input/terminal targets.

use super::super::{layout::Focus, native_test};
use super::*;
use anyhow::{Context as _, ensure};
use gpui::{AppContext, KeyDownEvent, Keystroke, MouseButton, MouseDownEvent, MouseUpEvent, size};
use nanobug::{animation::scroll::ScrollInput, plugins::session::Options};
use std::time::Duration;

/// Reopening the last editor must restore the rendered gap beside Explorer.
#[test]
#[ignore = "requires Windows DirectWrite and DirectX"]
fn native_reopened_editor_restores_explorer_gap() -> anyhow::Result<()> {
    let temporary = tempfile::tempdir()?;
    let project = temporary.path().join("project");
    std::fs::create_dir(&project)?;
    let source = project.join("next.txt");
    std::fs::write(&source, "next file")?;
    let source = source.canonicalize()?;
    let options = Options::take(
        &mut vec![
            "--plugin-profile".into(),
            temporary.path().join("profile").into_os_string(),
            "--no-plugins".into(),
        ],
        temporary.path(),
    )?;
    native_test::run_async(
        project,
        options,
        |workspace| {
            let project = workspace.projects.active_mut();
            project.sidebar = 24;
            project.stacked = false;
            project.editor_first = false;
        },
        async move |handle, app| {
            let _keep_project = temporary;
            app.update_window(handle.into(), |_, window, _| {
                window.resize(size(px(1100.), px(700.)));
            })?;
            app.background_executor()
                .timer(Duration::from_millis(40))
                .await;
            let mut baseline = None;
            for phase in [
                "before",
                "closed-mouse",
                "reopened-mouse",
                "closed-keyboard",
                "reopened-keyboard",
            ] {
                let seam = app.update(|app| {
                    handle.update(app, |workspace, window, cx| -> anyhow::Result<_> {
                        if phase == "before" {
                            workspace.sync(window, cx);
                        }
                        if phase.starts_with("closed") {
                            let project = workspace.projects.active();
                            workspace.close_editor_title(
                                project.active_editor_id(),
                                project.editor.buffer().id,
                                window,
                                cx,
                            );
                            ensure!(workspace.projects.active().hidden_pane == Some(Focus::Editor));
                        } else if phase == "before" {
                            workspace.open(source.clone(), window, cx);
                            ensure!(
                                workspace
                                    .projects
                                    .active_mut()
                                    .manager
                                    .as_mut()
                                    .unwrap()
                                    .select_path(&source)
                            );
                            workspace.sync(window, cx);
                            // Finish only the initial native resize; reopening uses real input frames.
                            workspace
                                .layout_motion
                                .advance(workspace.scroll_epoch.elapsed().as_secs_f64() + 1.);
                            workspace.repaint([ScrollInput::Advance; 3], window, cx);
                        } else if phase == "reopened-keyboard" {
                            workspace.key_down(
                                &KeyDownEvent {
                                    keystroke: Keystroke::parse("enter")?,
                                    is_held: false,
                                    prefer_character_input: false,
                                },
                                window,
                                cx,
                            );
                            ensure!(workspace.projects.active().hidden_pane.is_none());
                        } else {
                            for click_count in [1, 2] {
                                workspace.mouse_down(
                                    &MouseDownEvent {
                                        button: MouseButton::Left,
                                        position: workspace.metrics.at(4., 3.5),
                                        click_count,
                                        ..Default::default()
                                    },
                                    window,
                                    cx,
                                );
                            }
                            ensure!(workspace.projects.active().hidden_pane.is_none());
                        }
                        let tree = workspace.layout.tree.pixels(workspace.metrics);
                        let editor = workspace.active_editor_area().pixels(workspace.metrics);
                        let scale = window.scale_factor();
                        Ok((
                            ((f32::from(tree.right()) - 2. * workspace.metrics.cw) * scale) as u32,
                            ((f32::from(tree.top()) + 2. * workspace.metrics.lh) * scale) as u32,
                            ((f32::from(editor.left() - tree.right()) + 2.5 * workspace.metrics.cw)
                                * scale) as u32,
                            ((f32::from(tree.size.height) - 3. * workspace.metrics.lh) * scale)
                                as u32,
                        ))
                    })?
                })?;
                let frame = app.update_window(handle.into(), |_, window, cx| {
                    window.draw(cx).clear(cx);
                    window.render_to_image()
                })??;
                let output = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                    .join("test-output/reopened-editor-gap");
                std::fs::create_dir_all(&output)?;
                frame.save(output.join(format!("{phase}.png")))?;
                if !phase.starts_with("closed") {
                    let (x, y, width, height) = seam;
                    let crop = image::imageops::crop_imm(&frame, x, y, width, height).to_image();
                    if let Some((bounds, expected)) = baseline.as_ref() {
                        ensure!(
                            seam == *bounds,
                            "reopening must restore the original pane geometry: {bounds:?} -> {seam:?}"
                        );
                        ensure!(
                            crop == *expected,
                            "{phase} must restore the rendered Explorer/editor gap"
                        );
                    } else {
                        baseline = Some((seam, crop));
                    }
                }
            }
            Ok(())
        },
    )
}

/// Keep visual pane edges, pointer routing and PTY sizing on their respective coordinates.
#[test]
#[ignore = "requires Windows DirectWrite and DirectX"]
fn native_pane_resize_transition_keeps_input_and_terminal_targets() -> anyhow::Result<()> {
    let project = tempfile::tempdir()?;
    let options = Options::take(
        &mut vec![
            "--plugin-profile".into(),
            project.path().join("profile").into_os_string(),
            "--no-plugins".into(),
        ],
        project.path(),
    )?;
    native_test::run_async(
        project.path().to_owned(),
        options,
        |workspace| {
            let project = workspace.projects.active_mut();
            project.sidebar = 20;
            project.stacked = false;
            project.editor_first = false;
        },
        async move |handle, app| {
            let _keep_project = project;
            // Hidden windows need an explicit native client-size notification.
            app.update_window(handle.into(), |_, window, _| {
                window.resize(size(px(1100.), px(700.)));
            })?;
            app.background_executor()
                .timer(Duration::from_millis(40))
                .await;
            app.update(|app| {
                handle.update(app, |workspace, window, cx| -> anyhow::Result<()> {
                    ensure!(
                        window.viewport_size().width > px(1000.),
                        "native size is ready"
                    );
                    ensure!(
                        !cx.reduce_motion(),
                        "this transition test needs motion enabled"
                    );
                    workspace.sync(window, cx);
                    workspace.open_terminal(Some("cmd.exe /d /q".into()), window, cx);
                    ensure!(
                        workspace.projects.active().editor.terminal().is_some(),
                        "test terminal must open"
                    );
                    let key = PaneKey::Editor(workspace.projects.active().active_editor_id());
                    let now = workspace.scroll_epoch.elapsed().as_secs_f64();
                    workspace.layout_motion.advance(now + 1.);
                    let old_manager = workspace
                        .layout_motion
                        .pane(PaneKey::Manager)
                        .context("initial Explorer geometry")?;
                    let old_editor = workspace
                        .layout_motion
                        .pane(key)
                        .context("initial editor geometry")?;

                    workspace.projects.active_mut().sidebar = 60;
                    let now = workspace.scroll_epoch.elapsed().as_secs_f64();
                    workspace.sync(window, cx);
                    let target_manager = workspace.layout.tree.pixels(workspace.metrics);
                    let target_editor = workspace.active_editor_area().pixels(workspace.metrics);
                    ensure!(
                        target_manager.right() - old_manager.right()
                            > px(20. * workspace.metrics.cw),
                        "Explorer must expand enough to expose pointer-routing mistakes"
                    );
                    ensure!(
                        workspace.layout_motion.is_active(),
                        "sync must start the transition"
                    );
                    ensure!(
                        workspace.layout_motion.pane(PaneKey::Manager) == Some(old_manager)
                            && workspace.layout_motion.pane(key) == Some(old_editor),
                        "logical layout must update before the displayed geometry moves"
                    );
                    let target_layout = workspace.layout;
                    let target_rects = workspace.editor_rects();
                    let target_body = workspace.layout.visible_region(
                        workspace
                            .projects
                            .active()
                            .editor
                            .text_area(workspace.active_editor_area()),
                    );

                    ensure!(workspace.layout_motion.advance(now + 0.060));
                    workspace.sync_pane_translations(cx);
                    let visual_manager = workspace.layout_motion.pane(PaneKey::Manager).unwrap();
                    let visual_editor = workspace.layout_motion.pane(key).unwrap();
                    ensure!(
                        old_manager.right() < visual_manager.right()
                            && visual_manager.right() < target_manager.right(),
                        "half-time geometry must be between the old and target edges"
                    );
                    let (axis, seam) = workspace.explorer_divider().context("Explorer divider")?;
                    let band = workspace.animated_divider_bounds(
                        workspace.editor_dividers().len(),
                        axis,
                        seam,
                    );
                    ensure!(
                        band.size.width == px(6.),
                        "the animated resize band stays six pixels wide"
                    );
                    let middle = (visual_manager.right() + visual_editor.left()) / 2.;
                    ensure!(
                        f32::from(band.center().x - middle).abs() < 0.01,
                        "the resize band must follow the displayed pane edges"
                    );

                    // Repainting a sampled frame must retain authoritative grid/PTY dimensions.
                    workspace.repaint([ScrollInput::Advance; 3], window, cx);
                    ensure!(
                        workspace.layout == target_layout
                            && workspace.editor_rects() == target_rects
                            && workspace.projects.active().sidebar == 60,
                        "presentation frames must not write intermediate geometry into the model"
                    );
                    let terminal = workspace.projects.active().editor.terminal().unwrap();
                    ensure!(!terminal.exited(), "test shell must still own a live PTY");
                    ensure!(
                        !terminal.resize(target_body.w, target_body.h),
                        "the PTY must already have its logical target dimensions"
                    );

                    let position = point(
                        visual_editor.left() + px(1.5 * workspace.metrics.cw),
                        visual_editor.top() + px(3.5 * workspace.metrics.lh),
                    );
                    ensure!(
                        target_manager.contains(&position),
                        "the physical click must lie in the neighboring target pane"
                    );
                    let mapped = workspace.pane_pointer_position(position);
                    ensure!(
                        target_editor.contains(&mapped)
                            && f32::from(
                                mapped.x
                                    - (position.x + target_editor.left() - visual_editor.left())
                            )
                            .abs()
                                < 0.01,
                        "visible editor coordinates must map back to its logical frame"
                    );
                    workspace.projects.active_mut().focus_pane(Focus::Manager);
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
                    ensure!(
                        workspace.projects.active().focus == Focus::Editor
                            && workspace.pane_resize.is_none(),
                        "a visible editor body click must not focus Explorer or capture its divider"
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
                    workspace.layout_motion.advance(now + 1.);
                    ensure!(
                        !workspace.layout_motion.is_active()
                            && workspace.layout_motion.pane(PaneKey::Manager)
                                == Some(target_manager)
                            && workspace.layout_motion.pane(key) == Some(target_editor),
                        "the transition must settle on the exact logical rectangles"
                    );
                    workspace
                        .projects
                        .active_mut()
                        .editor
                        .terminal_mut()
                        .unwrap()
                        .commit("exit\r", false);
                    Ok(())
                })?
            })?;
            Ok(())
        },
    )
}

/// Save native before/during/after frames with unchanged font metrics for visual review.
#[test]
#[ignore = "requires Windows DirectWrite and DirectX"]
fn native_pane_resize_transition_captures_rendered_frames() -> anyhow::Result<()> {
    let temporary = tempfile::tempdir()?;
    let project = temporary.path().join("project");
    std::fs::create_dir(&project)?;
    let source = project.join("layout.rs");
    std::fs::write(
        &source,
        concat!(
            "// Resize keeps text at its native size.\n",
            "pub struct Pane {\n",
            "    pub width: usize,\n",
            "    pub height: usize,\n",
            "}\n\n",
            "fn resize(pane: &mut Pane) {\n",
            "    pane.width = 48;\n",
            "    pane.height = 20;\n",
            "}\n",
        ),
    )?;
    for name in ["README.md", "settings.toml", "main.rs"] {
        std::fs::write(project.join(name), "")?;
    }
    let output = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("test-output");
    std::fs::create_dir_all(&output)?;
    let options = Options::take(
        &mut vec![
            "--plugin-profile".into(),
            temporary.path().join("profile").into_os_string(),
            "--no-plugins".into(),
        ],
        temporary.path(),
    )?;
    native_test::run_async(
        project,
        options,
        |workspace| {
            let project = workspace.projects.active_mut();
            project.sidebar = 24;
            project.stacked = false;
            project.editor_first = false;
        },
        async move |handle, app| {
            let _keep_project = temporary;
            app.update_window(handle.into(), |_, window, _| {
                window.resize(size(px(1100.), px(700.)));
            })?;
            app.background_executor()
                .timer(Duration::from_millis(40))
                .await;
            app.update(|app| {
                handle.update(app, |workspace, window, cx| {
                    workspace.open(source, window, cx);
                    workspace.sync(window, cx);
                    workspace
                        .layout_motion
                        .advance(workspace.scroll_epoch.elapsed().as_secs_f64() + 1.);
                })
            })?;

            let mut edges = Vec::new();
            for phase in ["before", "during", "after"] {
                let edge = app.update(|app| {
                    handle.update(app, |workspace, window, cx| -> anyhow::Result<_> {
                        if phase == "during" {
                            workspace.projects.active_mut().sidebar = 52;
                            let now = workspace.scroll_epoch.elapsed().as_secs_f64();
                            workspace.sync(window, cx);
                            ensure!(
                                workspace.layout_motion.is_active(),
                                "capture needs an active transition"
                            );
                            workspace.layout_motion.advance(now + 0.040);
                        } else if phase == "after" {
                            workspace.sync(window, cx);
                            workspace
                                .layout_motion
                                .advance(workspace.scroll_epoch.elapsed().as_secs_f64() + 1.);
                        }
                        let edge = workspace
                            .layout_motion
                            .pane(PaneKey::Manager)
                            .context("captured Explorer bounds")?
                            .right();
                        let panes = std::iter::once(PaneKey::Manager)
                            .chain(
                                workspace
                                    .editor_rects()
                                    .into_iter()
                                    .map(|(id, _)| PaneKey::Editor(id)),
                            )
                            .filter_map(|key| {
                                workspace
                                    .layout_motion
                                    .pane(key)
                                    .map(|bounds| (key, bounds))
                            })
                            .collect();
                        let count = workspace.editor_dividers().len()
                            + usize::from(workspace.explorer_divider().is_some());
                        let dividers = (0..count)
                            .filter_map(|index| workspace.layout_motion.divider(index))
                            .collect();
                        // Freeze only the test sample so queued native frames cannot skip its image.
                        workspace.layout_motion.retarget(
                            panes,
                            dividers,
                            workspace.scroll_epoch.elapsed().as_secs_f64(),
                            true,
                        );
                        workspace.repaint([ScrollInput::Advance; 3], window, cx);
                        Ok(edge)
                    })?
                })?;
                edges.push(edge);
                let frame = app.update_window(handle.into(), |_, window, cx| {
                    window.draw(cx).clear(cx);
                    window.render_to_image()
                })??;
                ensure!(
                    frame.width() > 1000 && frame.height() > 600,
                    "capture has a usable viewport"
                );
                frame.save(output.join(format!("pane-transition-{phase}.png")))?;
            }
            ensure!(
                edges[0] < edges[1] && edges[1] < edges[2],
                "captures must show three distinct transition positions"
            );
            Ok(())
        },
    )
}
