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
        publication: None, generation: 1,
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
                    ensure!((f32::from(layer.bounds.right() - viewport.right()) + workspace.metrics.cw).abs() < 0.1);
                    ensure!((f32::from(layer.bounds.top() - viewport.top()) - workspace.metrics.lh).abs() < 0.1);
                    let device = |value: gpui::Pixels| (f32::from(value) * window.scale_factor()).round() as u32;
                    let bounds = (device(layer.bounds.left()), device(layer.bounds.top()), device(layer.bounds.right()), device(layer.bounds.bottom()));
                    Ok((key, frame, bounds))
                })
            })??;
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
            let (left, top, right, bottom) = toast_bounds;
            for y in top..bottom {
                for x in left..right {
                    ensure!(
                        with_underlay.get_pixel(x, y) == without_underlay.get_pixel(x, y),
                        "native text leaked over warning at {x},{y}"
                    );
                }
            }
            // A background producer may issue a fresh notice ID for the same failure. It must
            // not keep the original warning alive indefinitely while data continues to arrive.
            app.background_executor().timer(std::time::Duration::from_millis(1200)).await;
            app.update(|app| {
                handle.update(app, |workspace, window, cx| {
                    frame.revision += 1;
                    frame.notice.as_mut().unwrap().id = 2;
                    publish(workspace, &key, frame.clone(), window, cx);
                })
            })?;
            app.background_executor().timer(std::time::Duration::from_millis(1100)).await;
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
    let options = session::Options::take(&mut vec!["--no-plugins".into(),
        "--plugin-profile".into(), temp.path().join("profile").into_os_string()], temp.path())?;
    native_test::run_async_visible(project, options, |workspace| workspace.plugins.options = None,
        async move |handle, app| {
            let _keep_project = temp;
            let key = app.update(|app| handle.update(app, |workspace, window, cx| -> Result<_> {
                let key = session::Key { namespace: "failed-test".into(),
                    instance: Instance { project: workspace.projects.active().plugin_scope, module:"panel".into() } };
                let frame = serde_json::from_value(serde_json::json!({
                    "id":"failed", "revision":1, "focus":"files",
                    "metadata_actions":["close"],
                    "layout":{"type":"pane","id":"files"},
                    "panes":[{"id":"files","title":"Files","content":{"type":"list","rows":[]},
                        "bindings":[{"key":"q","action":"close"}]}]
                }))?;
                publish(workspace, &key, frame, window, cx);
                ensure!(workspace.notification_layer(cx).is_none());
                Arc::make_mut(&mut workspace.plugins.view).modules.insert(key.clone(),
                    session::State::Failed("guest execution exhausted its fuel".into()));
                workspace.sync_native_plugin_panel();
                workspace.flush_notifications(window, cx);
                ensure!(workspace.notification_layer(cx).is_some(), "runtime failure must reach the host toast");
                ensure!(workspace.plugins.surface.native().unwrap().focus() == "files");
                Ok(key)
            }))??;
            app.background_executor().timer(std::time::Duration::from_millis(2200)).await;
            app.update(|app| handle.update(app, |workspace, window, cx| -> Result<()> {
                workspace.sync_native_plugin_panel();
                workspace.flush_notifications(window, cx);
                ensure!(workspace.notification_layer(cx).is_none(), "redraw must not restart the warning timer");
                Arc::make_mut(&mut workspace.plugins.view).modules.insert(key.clone(), session::State::Ready);
                workspace.sync_native_plugin_panel();
                Arc::make_mut(&mut workspace.plugins.view).modules.insert(key.clone(),
                    session::State::Failed("guest execution exhausted its fuel".into()));
                workspace.sync_native_plugin_panel();
                workspace.flush_notifications(window, cx);
                ensure!(workspace.notification_layer(cx).is_some(), "a later failure must warn again");
                workspace.key_down(&KeyDownEvent { keystroke: gpui::Keystroke::parse("q")?,
                    is_held:false, prefer_character_input:false }, window, cx);
                ensure!(workspace.plugins.surface.native().is_none(), "a failed guest must not trap its close key");
                ensure!(workspace.notification_layer(cx).is_none());
                Ok(())
            }))??;
            Ok(())
        })
}
