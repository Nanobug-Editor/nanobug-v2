//! Passive native-panel warnings share the host toast geometry and attachment lifetime.

use super::*;
use crate::grid::workspace::native_test;
use anyhow::{Context as _, Result, ensure};
use nanobug::plugins::session;
use nanobug_plugin_sdk::{GridSurface, Instance};

/// Install one native `frame` as `key`, then route its pending warning through the normal sync.
fn publish(
    workspace: &mut Workspace,
    key: &session::Key,
    frame: nanobug_plugin_sdk::panel::Panel,
    window: &Window,
    cx: &mut Context<Workspace>,
) {
    let surface = session::Surface {
        publication: None,
        generation: 1,
        revision: frame.revision,
        frame: Arc::new(GridSurface {
            panel: Some(frame),
            ..Default::default()
        }),
        drawing: None,
        draft: String::new(),
    };
    workspace.plugins.view = Arc::new(session::View {
        surfaces: BTreeMap::from([(key.clone(), surface.clone())]),
        ..Default::default()
    });
    workspace.plugins.active = Some(key.instance.project);
    if workspace.plugins.surface.key.as_ref() != Some(key) {
        workspace
            .plugins
            .surface
            .attach(key.clone(), &surface, true);
    }
    workspace.sync_native_plugin_panel();
    workspace.flush_notifications(window, cx);
}

/// A plugin only publishes a menu. The host owns both the motion and its passive exit.
#[test]
#[ignore = "requires the Windows native renderer"]
fn native_motion_plugin_menu_inherits_transition_without_guest_updates() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let project = temp.path().join("project");
    std::fs::create_dir(&project)?;
    let options = session::Options::take(&mut vec!["--no-plugins".into()], temp.path())?;
    native_test::run_async(
        project,
        options,
        |ws| ws.plugins.options = None,
        async move |handle, app| {
            let _temp = temp;
            let key = handle.update(app, |ws, _, _| session::Key {
                namespace: "menu-test".into(),
                instance: Instance {
                    project: ws.projects.active().plugin_scope,
                    module: "panel".into(),
                },
            })?;
            let mut frame: nanobug_plugin_sdk::panel::Panel =
                serde_json::from_value(serde_json::json!({
                    "id":"motion", "revision":1, "focus":"items", "hints":"Return: Esc",
                    "layout":{"type":"pane","id":"items"},
                    "panes":[{"id":"items","title":"Items","content":{"type":"list",
                        "rows":[{"id":"one","text":"One"}],"selected":"one"}}],
                    "menu":{"title":"Choose","items":[{"label":"One","action":"choose"}]}
                }))?;
            handle.update(app, |ws, window, cx| {
                publish(ws, &key, frame.clone(), window, cx);
                ws.sync(window, cx);
            })?;
            app.update_window(handle.into(), |_, w, cx| w.draw(cx).clear(cx))?;
            app.background_executor()
                .timer(std::time::Duration::from_millis(180))
                .await;
            app.update_window(handle.into(), |_, w, cx| w.draw(cx).clear(cx))?;
            handle.update(app, |ws, window, cx| -> Result<()> {
                ensure!(ws.native_overlay().is_some_and(|p| p.menu_open()));
                ensure!(ws.motion.native_menu.pose().opacity == 1.);
                frame.menu = None;
                frame.revision += 1;
                publish(ws, &key, frame.clone(), window, cx);
                ws.sync(window, cx);
                Ok(())
            })??;
            app.update_window(handle.into(), |_, w, cx| w.draw(cx).clear(cx))?;
            handle.update(app, |ws, _, cx| -> Result<()> {
                let panel = ws.native_overlay().context("missing panel")?;
                ensure!(!panel.menu_open() && panel.frame().revision == 2);
                ensure!(cx.reduce_motion() || !ws.motion.cuts().is_empty());
                Ok(())
            })??;
            app.background_executor()
                .timer(std::time::Duration::from_millis(130))
                .await;
            app.update_window(handle.into(), |_, w, cx| w.draw(cx).clear(cx))?;
            handle.update(app, |ws, _, _| -> Result<()> {
                ensure!(ws.motion.exits().is_empty() && ws.motion.cuts().is_empty());
                ensure!(ws.native_overlay().context("lost panel")?.frame().revision == 2);
                Ok(())
            })?
        },
    )
}

/// Warnings float in the content corner, expire without being revived by redraw, and follow owners.
#[test]
#[ignore = "requires the Windows native renderer"]
fn native_panel_warning_is_passive_deduplicated_and_owner_scoped() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let project = temp.path().join("project");
    std::fs::create_dir(&project)?;
    let options = session::Options::take(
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
        |workspace| workspace.plugins.options = None,
        async move |handle, app| {
            let _keep_project = temp;
            let (key, mut frame, toast_bounds) = app.update(|app| {
                handle.update(app, |workspace, window, cx| -> Result<_> {
                    let key = session::Key {
                        namespace: "warning-test".into(),
                        instance: Instance { project: workspace.projects.active().plugin_scope, module: "panel".into() },
                    };
                    let frame: nanobug_plugin_sdk::panel::Panel = serde_json::from_value(serde_json::json!({
                        "id":"notice", "revision":1, "focus":"text", "hints":"Return: Esc",
                        "notice":{"id":1,"message":"File cannot show text differences"},
                        "layout":{"type":"pane","id":"text"},
                        "panes":[{"id":"text","title":"Content","content":{"type":"text","document":{"id":"text","text":("UNDERLAY ".repeat(100) + "\n").repeat(12),"read_only":true}}}]
                    }))?;
                    let panes = workspace.editor_rects();
                    publish(workspace, &key, frame.clone(), window, cx);
                    let native = workspace.plugins.surface.native().context("native panel")?;
                    ensure!(native.focus() == "text");
                    ensure!(native.hints() == "Return: Esc");
                    ensure!(workspace.editor_rects() == panes);
                    let area = workspace.layout.visible_region(workspace.plugin_surface_area().context("native content")?);
                    let layer = workspace.notification_layer(cx).context("native warning")?;
                    let viewport = area.pixels(workspace.metrics);
                    ensure!((f32::from(layer.bounds.right() - viewport.right()) + workspace.metrics.cw * 3.).abs() < 0.1);
                    ensure!((f32::from(layer.bounds.top() - viewport.top()) - workspace.metrics.lh).abs() < 0.1);
                    let scale = window.scale_factor();
                    let device = |value: gpui::Pixels| (f32::from(value) * scale).round() as u32;
                    let mask = layer.panel.read(cx).popup_mask(layer.bounds, window, cx);
                    ensure!(mask.bounds.top() > layer.bounds.top()
                        && mask.bounds.top() < layer.bounds.top() + gpui::px(workspace.metrics.lh * 0.5),
                        "the top of the envelope must follow the measured warning title");
                    let layers = workspace.native_panel_layers(area, window, cx)
                        .context("missing native pane")?;
                    let fitted = crate::grid::workspace::view::fit_toast(
                        mask.with_feather(workspace.appearance.feathers.toast),
                        &layers, gpui::Bounds::default(), cx,
                    );
                    let pane = crate::grid::render::OutlineStyle::Solid
                        .interior(viewport, workspace.metrics);
                    let right = f32::from(mask.bounds.right());
                    let top = f32::from(mask.bounds.top());
                    let cw = workspace.metrics.cw;
                    ensure!(mask.bounds.right() < pane.right() && mask.bounds.top() > pane.top());
                    let center = mask.bounds.center().map(f32::from);
                    for p in [gpui::point(center.x, (top + f32::from(layer.bounds.top())) * 0.5), gpui::point(right + cw * 0.4, center.y)] {
                        ensure!(fitted.coverage(p) == 0., "ink in the clean border gap at {p:?}");
                    }
                    for p in [gpui::point(center.x, f32::from(pane.top())), gpui::point(f32::from(pane.right()), center.y)] {
                        ensure!(fitted.coverage(p) == 1., "toast crosses the live pane at {p:?}");
                    }
                    let bounds = (device(layer.bounds.left()), device(layer.bounds.top()), device(layer.bounds.right()), device(layer.bounds.bottom()), mask, scale, cw);
                    Ok((key, frame, bounds))
                })
            })??;
            // Capture both backgrounds at the same, fully presented toast position.
            app.update_window(handle.into(), |_, window, cx| window.draw(cx).clear(cx))?;
            app.background_executor()
                .timer(std::time::Duration::from_millis(240))
                .await;
            let with_underlay = app.update_window(handle.into(), |_, window, cx| {
                window.draw(cx).clear(cx);
                window.render_to_image()
            })??;
            app.update(|app| {
                handle.update(app, |workspace, window, cx| {
                    frame.revision += 1;
                    if let nanobug_plugin_sdk::panel::Content::Text { document } =
                        &mut frame.panes[0].content
                    {
                        document.revision += 1;
                        document.text.clear();
                    }
                    publish(workspace, &key, frame.clone(), window, cx);
                })
            })?;
            let without_underlay = app.update_window(handle.into(), |_, window, cx| {
                window.draw(cx).clear(cx);
                window.render_to_image()
            })??;
            let (left, top, right, bottom, mask, scale, cw) = toast_bounds;
            if let Some(dir) = std::env::var_os("NANOBUG_DIALOG_CAPTURE") {
                let dir = std::path::PathBuf::from(dir);
                std::fs::create_dir_all(&dir)?;
                let x = left.saturating_sub(90);
                let y = top.saturating_sub(90);
                let w = (right + 90).min(with_underlay.width()) - x;
                let h = (bottom + 65).min(with_underlay.height()) - y;
                image::imageops::crop_imm(&with_underlay, x, y, w, h)
                    .to_image()
                    .save(dir.join("notice.png"))?;
                image::imageops::crop_imm(&without_underlay, x, y, w, h)
                    .to_image()
                    .save(dir.join("notice-empty.png"))?;
            }
            // Compare the same screenshot with and without actual editor glyphs.
            // The full-width title and straight sides must have an empty gutter.
            let edge = (f32::from(mask.bounds.left()) * scale).round() as u32;
            let gutter = (cw * scale * 0.5).floor() as u32;
            let start = (f32::from(mask.bounds.top() + gpui::px(8.)) * scale).ceil() as u32;
            let end = (f32::from(mask.bounds.bottom() - gpui::px(8.)) * scale).floor() as u32;
            let mut exposed_ink = 0;
            for y in start..end {
                for x in edge.saturating_sub((cw * scale * 2.6) as u32)..edge {
                    if with_underlay.get_pixel(x, y) != without_underlay.get_pixel(x, y) {
                        ensure!(x + gutter < edge, "underlay in the clean gutter at {x},{y}");
                        exposed_ink += 1;
                    }
                }
            }
            ensure!(exposed_ink > 0, "no background glyphs outside the gutter");
            for y in top..bottom {
                for x in left..right {
                    if with_underlay.get_pixel(x, y) != without_underlay.get_pixel(x, y) {
                        // Check the entire width, including empty space to both sides of the heading.
                        let p = gpui::point(
                            gpui::px((x as f32 + 0.5) / scale),
                            gpui::px((y as f32 + 0.5) / scale),
                        );
                        ensure!(
                            p.x < mask.bounds.left() || p.x > mask.bounds.right(),
                            "native text leaked into the warning rectangle at {x},{y}"
                        );
                    }
                }
            }
            // A background producer may issue a fresh notice ID for the same failure. It must
            // not keep the original warning alive indefinitely while data continues to arrive.
            app.background_executor()
                .timer(std::time::Duration::from_millis(1200))
                .await;
            app.update(|app| {
                handle.update(app, |workspace, window, cx| {
                    frame.revision += 1;
                    frame.notice.as_mut().unwrap().id = 2;
                    publish(workspace, &key, frame.clone(), window, cx);
                })
            })?;
            app.background_executor()
                .timer(std::time::Duration::from_millis(1100))
                .await;
            app.update(|app| {
                handle.update(app, |workspace, window, cx| -> Result<()> {
                    frame.revision += 1;
                    publish(workspace, &key, frame.clone(), window, cx);
                    ensure!(
                        workspace.notification_layer(cx).is_none(),
                        "repeated identical feedback must not extend the original dismissal timer"
                    );
                    frame.revision += 1;
                    frame.notice.as_mut().unwrap().id = 3;
                    publish(workspace, &key, frame.clone(), window, cx);
                    ensure!(
                        workspace.notification_layer(cx).is_some(),
                        "a new event with identical text must show"
                    );
                    workspace.close_plugin_surface();
                    ensure!(
                        workspace.notification_layer(cx).is_none(),
                        "closing must clear the warning immediately"
                    );
                    publish(workspace, &key, frame.clone(), window, cx);
                    ensure!(
                        workspace.notification_layer(cx).is_none(),
                        "reopening must not replay consumed notices"
                    );
                    frame.revision += 1;
                    frame.notice.as_mut().unwrap().id = 4;
                    publish(workspace, &key, frame.clone(), window, cx);
                    ensure!(workspace.notification_layer(cx).is_some());
                    workspace.plugins.surface.clear_attachment();
                    workspace.flush_notifications(window, cx);
                    ensure!(
                        workspace.notification_layer(cx).is_none(),
                        "leaving an attachment must clear its warning"
                    );
                    let other = session::Key {
                        namespace: "another-warning-test".into(),
                        ..key.clone()
                    };
                    publish(workspace, &other, frame.clone(), window, cx);
                    ensure!(
                        workspace.notification_layer(cx).is_some(),
                        "a different owner has independent notice IDs"
                    );
                    Ok(())
                })
            })??;
            Ok(())
        },
    )
}

/// Runtime failures reach the same host toast even when the guest can no longer publish a notice.
#[test]
#[ignore = "requires the Windows native renderer"]
fn native_runtime_failure_warns_once_without_changing_focus() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let project = temp.path().join("project");
    std::fs::create_dir(&project)?;
    let options = session::Options::take(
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
        |workspace| workspace.plugins.options = None,
        async move |handle, app| {
            let _keep_project = temp;
            let key = app.update(|app| {
                handle.update(app, |workspace, window, cx| -> Result<_> {
                    let key = session::Key {
                        namespace: "failed-test".into(),
                        instance: Instance {
                            project: workspace.projects.active().plugin_scope,
                            module: "panel".into(),
                        },
                    };
                    let frame = serde_json::from_value(serde_json::json!({
                        "id":"failed", "revision":1, "focus":"files",
                        "metadata_actions":["close"],
                        "layout":{"type":"pane","id":"files"},
                        "panes":[{"id":"files","title":"Files","content":{"type":"list","rows":[]},
                            "bindings":[{"key":"q","action":"close"}]}]
                    }))?;
                    publish(workspace, &key, frame, window, cx);
                    ensure!(workspace.notification_layer(cx).is_none());
                    Arc::make_mut(&mut workspace.plugins.view).modules.insert(
                        key.clone(),
                        session::State::Failed("guest execution exhausted its fuel".into()),
                    );
                    workspace.sync_native_plugin_panel();
                    workspace.flush_notifications(window, cx);
                    ensure!(
                        workspace.notification_layer(cx).is_some(),
                        "runtime failure must reach the host toast"
                    );
                    ensure!(workspace.plugins.surface.native().unwrap().focus() == "files");
                    Ok(key)
                })
            })??;
            app.background_executor()
                .timer(std::time::Duration::from_millis(2200))
                .await;
            app.update(|app| {
                handle.update(app, |workspace, window, cx| -> Result<()> {
                    workspace.sync_native_plugin_panel();
                    workspace.flush_notifications(window, cx);
                    ensure!(
                        workspace.notification_layer(cx).is_none(),
                        "redraw must not restart the warning timer"
                    );
                    Arc::make_mut(&mut workspace.plugins.view)
                        .modules
                        .insert(key.clone(), session::State::Ready);
                    workspace.sync_native_plugin_panel();
                    Arc::make_mut(&mut workspace.plugins.view).modules.insert(
                        key.clone(),
                        session::State::Failed("guest execution exhausted its fuel".into()),
                    );
                    workspace.sync_native_plugin_panel();
                    workspace.flush_notifications(window, cx);
                    ensure!(
                        workspace.notification_layer(cx).is_some(),
                        "a later failure must warn again"
                    );
                    workspace.key_down(
                        &KeyDownEvent {
                            keystroke: gpui::Keystroke::parse("q")?,
                            is_held: false,
                            prefer_character_input: false,
                        },
                        window,
                        cx,
                    );
                    ensure!(
                        workspace.plugins.surface.native().is_none(),
                        "a failed guest must not trap its close key"
                    );
                    ensure!(workspace.notification_layer(cx).is_none());
                    Ok(())
                })
            })??;
            Ok(())
        },
    )
}
