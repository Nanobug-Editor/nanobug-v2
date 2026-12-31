//! User-visible filter warnings on an isolated, offscreen Windows renderer.
use super::*;

#[test]
#[ignore = "uses an isolated native Windows workspace"]
fn native_explorer_filter_shows_unmatched_confirmation_without_moving_the_input() -> Result<()> {
    use crate::grid::render::MessageLevel;
    let (_temp, root, options) = project()?;
    for index in 0..36 {
        fs::write(root.join(format!("file-{index:02}.rs")), "")?;
    }
    native_test::run_async(
        root,
        options,
        |ws| ws.projects.active_mut().focus_pane(Focus::Manager),
        async move |handle, app| {
            native_test::prepare_project_layout(handle, app).await?;
            let snapshot = |ws: &Workspace| {
                ws.projects
                    .active()
                    .manager
                    .as_ref()
                    .unwrap()
                    .project_snapshot()
            };
            let layout = |ws: &Workspace| {
                let area = ws.manager_dialog_area().unwrap();
                (area, ws.tree_filter().unwrap().body(area), ws.caret())
            };
            let (tree, before, panel) = handle.update(app, |ws, w, cx| -> Result<_> {
                press(ws, "end", w, cx)?;
                press(ws, "s", w, cx)?;
                let tree = snapshot(ws);
                press(ws, "/", w, cx)?;
                ws.replace_text_in_range(None, "无匹配", w, cx);
                ensure!(ws.tree_filter().context("filter")?.len() == 0);
                let before = layout(ws);
                press(ws, "enter", w, cx)?;
                ensure!(ws.accepts_text_input(w, cx) && layout(ws) == before);
                ensure!(
                    ws.notifications
                        .latest()
                        .is_some_and(|toast| toast.level == MessageLevel::Warning)
                );
                let layer = ws
                    .notification_layer(cx)
                    .context("missing confirmation warning")?;
                let viewport = ws
                    .layout
                    .visible_region(ws.layout.pane_area())
                    .pixels(ws.metrics);
                ensure!(
                    layer.bounds.top() > viewport.top() && layer.bounds.right() < viewport.right()
                );
                ensure!(layer.bounds.top() <= viewport.top() + px(ws.metrics.lh + 0.1));
                ensure!(layer.bounds.right() >= viewport.right() - px(3. * ws.metrics.cw + 0.1));
                Ok((tree, before, layer.panel))
            })??;
            app.update_window(handle.into(), |_, w, cx| w.draw(cx).clear(cx))?;
            app.background_executor()
                .timer(Duration::from_millis(240))
                .await;
            app.update_window(handle.into(), |_, w, cx| w.draw(cx).clear(cx))?;
            handle.update(app, |ws, w, cx| -> Result<()> {
                ensure!(
                    panel.read(cx).presented_at().is_some(),
                    "filter hid its confirmation warning"
                );
                ensure!(ws.accepts_text_input(w, cx) && layout(ws) == before);
                ensure!(snapshot(ws) == tree);
                Ok(())
            })??;
            capture_filter(handle, app, "notice").await?;
            app.background_executor()
                .timer(Duration::from_millis(2010))
                .await;
            handle.update(app, |ws, w, cx| -> Result<()> {
                ensure!(
                    ws.notification_layers(cx).is_empty(),
                    "filter warning outlived its timer"
                );
                ensure!(ws.accepts_text_input(w, cx) && layout(ws) == before);
                press(ws, "ctrl-a", w, cx)?;
                ws.replace_text_in_range(None, "file-01", w, cx);
                ensure!(ws.tree_filter().unwrap().len() == 1);
                press(ws, "escape", w, cx)?;
                ensure!(snapshot(ws) == tree && !ws.accepts_native_text());
                Ok(())
            })?
        },
    )
}

#[test]
#[ignore = "uses an isolated native Windows workspace"]
fn native_explorer_filter_paste_warning_leaves_on_escape_without_dismissing_other_notices()
-> Result<()> {
    use crate::grid::render::MessageLevel;
    use crate::ui::theme::{ACCENT, WARNING_TEXT, style};
    let (_temp, root, options) = project()?;
    let target = root.join("one.rs");
    fs::write(&target, "")?;
    native_test::run_async(
        root,
        options,
        |ws| ws.projects.active_mut().focus_pane(Focus::Manager),
        async move |handle, app| {
            native_test::prepare_project_layout(handle, app).await?;
            app.update_window(handle.into(), |_, w, _| w.resize(size(px(440.), px(330.))))?;
            app.background_executor()
                .timer(Duration::from_millis(60))
                .await;
            let (background, warning, body) = handle.update(app, |ws, w, cx| -> Result<_> {
                ws.sync(w, cx);
                ws.execute_command(
                    "notification.show",
                    json!({"message":"background task"}),
                    Call::user(Source::Direct),
                    w,
                    cx,
                )
                .into_ready()
                .context("notification")??;
                let background = ws
                    .notification_layer(cx)
                    .context("background notice")?
                    .panel;
                press(ws, "/", w, cx)?;
                ws.replace_text_in_range(None, "one", w, cx);
                // NativePlatform initializes this app's private clipboard to None.
                press(ws, "ctrl-v", w, cx)?;
                ensure!(
                    ws.manager_dialog.as_ref().unwrap().value == "one" && ws.accepts_native_text()
                );
                ensure!(
                    ws.notifications
                        .latest()
                        .is_some_and(|toast| toast.level == MessageLevel::Warning)
                );
                let warning = ws.notification_layer(cx).context("paste warning")?;
                let body = warning.bounds.dilate(-px(ws.metrics.lh));
                Ok((background, warning, body))
            })??;
            app.update_window(handle.into(), |_, w, cx| w.draw(cx).clear(cx))?;
            app.background_executor()
                .timer(Duration::from_millis(200))
                .await;
            let (frame, scale, theme) =
                app.update_window(handle.into(), |_, w, cx| -> Result<_> {
                    w.draw(cx).clear(cx);
                    Ok((w.render_to_image()?, w.scale_factor(), style(cx)))
                })??;
            capture_filter(handle, app, "narrow-paste").await?;
            // In the fixture theme, the amber toast crosses the teal filter title in this viewport.
            let device = |p: gpui::Pixels| (f32::from(p) * scale).round() as u32;
            let has_ink = |image: &image::RgbaImage, role| {
                let rgb = theme.foreground(role).to_be_bytes();
                (device(body.top())..device(body.bottom())).any(|y| {
                    (device(body.left())..device(body.right()))
                        .any(|x| image.get_pixel(x, y).0[..3] == rgb[1..])
                })
            };
            ensure!(has_ink(&frame, WARNING_TEXT), "missing warning ink");
            ensure!(!has_ink(&frame, ACCENT), "filter title crossed the warning");
            handle.update(app, |ws, w, cx| -> Result<()> {
                ensure!(
                    warning.panel.read(cx).presented_at().is_some(),
                    "filter hid its paste warning"
                );
                ensure!(
                    ws.notification_layers(cx).len() == 1,
                    "unrelated notification painted above the filter"
                );
                press(ws, "escape", w, cx)?;
                ensure!(ws.tree_filter().is_none() && !ws.accepts_native_text());
                let remaining = ws.notification_layers(cx);
                ensure!(
                    remaining.len() == 1 && remaining[0].0.panel == background,
                    "paste warning followed the user back to Explorer"
                );
                press(ws, "/", w, cx)?;
                ensure!(
                    ws.notification_layers(cx).is_empty(),
                    "reopened filter showed the previous warning"
                );
                press(ws, "ctrl-v", w, cx)?;
                ensure!(
                    ws.notification_layer(cx)
                        .context("new paste warning")?
                        .panel
                        != warning.panel
                );
                Ok(())
            })??;
            app.update_window(handle.into(), |_, w, cx| w.draw(cx).clear(cx))?;
            app.background_executor()
                .timer(Duration::from_millis(2100))
                .await;
            app.update_window(handle.into(), |_, w, cx| w.draw(cx).clear(cx))?;
            app.background_executor()
                .timer(Duration::from_millis(240))
                .await;
            let restored = app.update_window(handle.into(), |_, w, cx| {
                w.draw(cx).clear(cx);
                w.render_to_image()
            })??;
            ensure!(
                has_ink(&restored, ACCENT) && !has_ink(&restored, WARNING_TEXT),
                "filter title did not return after timeout"
            );
            let locate = handle.update(app, |ws, w, cx| -> Result<_> {
                ensure!(ws.accepts_text_input(w, cx) && ws.notification_layers(cx).is_empty());
                // Native character input follows the physical key through the committed text channel.
                for key in ["o", "n", "e", "x"] {
                    press(ws, key, w, cx)?;
                    ws.replace_text_in_range(None, key, w, cx);
                }
                ensure!(ws.tree_filter().context("editable filter")?.len() == 0);
                press(ws, "backspace", w, cx)?;
                ensure!(ws.manager_dialog.as_ref().unwrap().value == "one");
                ensure!(ws.tree_filter().unwrap().len() == 1);
                filter_button(ws, true)
            })??;
            capture_filter(handle, app, "narrow-restored").await?;
            native_test::click(handle, app, locate)?;
            handle.update(app, |ws, _, _| -> Result<()> {
                let project = ws.projects.active();
                let tree = project.manager.as_ref().unwrap().tree();
                ensure!(ws.tree_filter().is_none() && project.focus == Focus::Manager);
                ensure!(
                    tree.entries[tree.selected].path == target
                        && project.editor.vim().doc.path.is_none()
                );
                Ok(())
            })?
        },
    )
}

#[test]
#[ignore = "uses an isolated native Windows workspace"]
fn native_explorer_filter_owns_background_interrupt_warnings() -> Result<()> {
    let (_temp, root, options) = project()?;
    fs::write(root.join("example.txt"), "")?;
    native_test::run_async(
        root,
        options,
        |ws| ws.projects.active_mut().focus_pane(Focus::Manager),
        async move |handle, app| {
            native_test::prepare_project_layout(handle, app).await?;
            let job = handle.update(app, |ws, w, cx| -> Result<_> {
                let token = Call::user(Source::Keyboard).cancellation().clone();
                ws.running_shells.push(token.clone());
                bind(
                    ws,
                    json!({
                        "keys":"F8 F9", "command":"execution.cancel",
                        "modal":"explorer_filter", "timeout_ms":90
                    }),
                    w,
                    cx,
                )?;
                Ok(token)
            })??;
            for reason in ["shortcut_feedback.invalid", "shortcut_feedback.expired"] {
                let caret = handle.update(app, |ws, w, cx| -> Result<_> {
                    press(ws, "/", w, cx)?;
                    ws.replace_text_in_range(None, "ex", w, cx);
                    let caret = ws.caret();
                    press(ws, "f8", w, cx)?;
                    if reason == "shortcut_feedback.invalid" {
                        press(ws, "f10", w, cx)?;
                    }
                    Ok(caret)
                })??;
                let until = std::time::Instant::now() + Duration::from_secs(2);
                while !handle.update(app, |ws, _, _| {
                    ws.notifications
                        .latest()
                        .is_some_and(|toast| toast.message() == nanobug::i18n::text(reason))
                })? {
                    ensure!(std::time::Instant::now() < until, "missing {reason}");
                    app.background_executor()
                        .timer(Duration::from_millis(10))
                        .await;
                }
                let panel = handle
                    .update(app, |ws, _, cx| {
                        ws.notification_layer(cx).map(|layer| layer.panel)
                    })?
                    .with_context(|| format!("{reason} was hidden by the filter"))?;
                app.update_window(handle.into(), |_, w, cx| w.draw(cx).clear(cx))?;
                app.background_executor()
                    .timer(Duration::from_millis(190))
                    .await;
                app.update_window(handle.into(), |_, w, cx| w.draw(cx).clear(cx))?;
                handle.update(app, |ws, w, cx| -> Result<()> {
                    ensure!(panel.read(cx).presented_at().is_some() && !job.is_cancelled());
                    ensure!(
                        ws.accepts_text_input(w, cx)
                            && ws.caret() == caret
                            && ws.tree_filter().unwrap().len() == 1
                    );
                    press(ws, "escape", w, cx)?;
                    ensure!(
                        ws.notification_layers(cx).is_empty(),
                        "{reason} escaped the filter"
                    );
                    Ok(())
                })??;
            }
            Ok(())
        },
    )
}

#[test]
#[ignore = "uses an isolated native Windows workspace"]
fn native_explorer_filter_prefix_warnings_stay_with_the_field() -> Result<()> {
    let (_temp, root, options) = project()?;
    fs::write(root.join("example.txt"), "")?;
    native_test::run_async(
        root,
        options,
        |ws| ws.projects.active_mut().focus_pane(Focus::Manager),
        async move |handle, app| {
            native_test::prepare_project_layout(handle, app).await?;
            handle.update(app, |ws, w, cx| -> Result<()> {
                bind(
                    ws,
                    json!({
                        "keys":"F8 F9",
                        "modal":"explorer_filter",
                        "command":"explorer.filter_accept"
                    }),
                    w,
                    cx,
                )?;
                for timeout in [false, true] {
                    press(ws, "/", w, cx)?;
                    press(ws, "f8", w, cx)?;
                    let due = ws
                        .registered_hint()
                        .context("waiting for F9")?
                        .deadline
                        .context("filter shortcut timeout")?;
                    let reason = if timeout {
                        ws.expire_registered_prefix(due, w, cx);
                        "shortcut_feedback.expired"
                    } else {
                        press(ws, "f10", w, cx)?;
                        "shortcut_feedback.invalid"
                    };
                    ensure!(ws.accepts_text_input(w, cx) && ws.registered_hint().is_none());
                    ensure!(
                        ws.notifications.latest().is_some_and(|toast| {
                            toast.message() == nanobug::i18n::text(reason)
                        })
                    );
                    ensure!(
                        ws.notification_layer(cx).is_some(),
                        "{reason} was hidden by the filter"
                    );
                    press(ws, "escape", w, cx)?;
                    ensure!(
                        ws.notification_layers(cx).is_empty(),
                        "{reason} escaped the filter"
                    );
                }
                Ok(())
            })?
        },
    )
}
