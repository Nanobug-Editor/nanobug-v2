//! Native coverage for warnings queued before callbacks and above ordinary or picker content.

use super::*;
use crate::grid::workspace::native_test;
use anyhow::{Context as _, Result, ensure};
use gpui::AppContext;
use nanobug::plugins::session::Options;

#[test]
#[ignore = "requires the Windows native renderer"]
fn native_toast_stack_keeps_five_newest_with_independent_deadlines() -> Result<()> {
    use gpui::{px, size};
    use std::time::Duration;
    let temp = tempfile::tempdir()?;
    let project = temp.path().join("project");
    std::fs::create_dir(&project)?;
    let options = Options::take(&mut vec!["--no-plugins".into()], temp.path())?;
    native_test::run_async_visible(
        project,
        options,
        |_| {},
        async |handle, app| {
            struct Restore(nanobug::i18n::Locale);
            impl Drop for Restore {
                fn drop(&mut self) {
                    i18n::set_locale(self.0);
                }
            }
            let _restore = Restore(i18n::locale());
            i18n::set_locale(i18n::Locale::SimplifiedChinese);
            app.update_window(handle.into(), |_, w, _| w.resize(size(px(920.), px(680.))))?;
            app.background_executor()
                .timer(Duration::from_millis(120))
                .await;
            let (focus, panes, second) = handle.update(app, |ws, w, cx| -> Result<_> {
                ws.sync(w, cx);
                let focus = ws.projects.active().focus;
                let panes = ws.editor_rects();
                ws.warn_file_open(Path::new("one.foo"));
                ws.warn_file_open(Path::new("two.bar"));
                ws.warn_file_open(Path::new("other.foo"));
                ensure!(ws.notifications.pending.len() == 2);
                ws.flush_notifications(w, cx);
                let layers = ws.notification_layers(cx);
                ensure!(layers.len() == 2);
                Ok((focus, panes, layers[0].0.panel.entity_id()))
            })??;
            app.update_window(handle.into(), |_, w, cx| w.draw(cx).clear(cx))?;
            app.background_executor()
                .timer(Duration::from_millis(900))
                .await;
            handle.update(app, |ws, w, cx| -> Result<()> {
                ws.show_notice(MessageLevel::Info, "文件已保存".into(), w, cx);
                let changed = "文件已在外部修改。重新加载前，请先保存当前编辑器中的更改，以免丢失尚未保存的内容。";
                ws.show_notice(MessageLevel::Warning, changed.into(), w, cx);
                ws.show_notice(MessageLevel::Error, "无法打开文件".into(), w, cx);
                ws.show_notice(MessageLevel::Info, "已复制\n3 个文件".into(), w, cx);
                ws.show_notice(MessageLevel::Info, "已复制 3 个文件".into(), w, cx);
                ws.warn_file_open(Path::new("repeat.bar"));
                ws.flush_notifications(w, cx);
                let items = &ws.notifications.visible;
                ensure!(items.len() == 5 && items[4].panel.entity_id() == second);
                ensure!(
                    items[0]
                        .toast
                        .matches_message(MessageLevel::Info, "已复制 3 个文件")
                );
                ensure!(
                    items[1]
                        .toast
                        .matches_message(MessageLevel::Error, "无法打开文件")
                );
                ensure!(
                    items[2]
                        .toast
                        .matches_message(MessageLevel::Warning, changed)
                );
                ensure!(
                    items[3]
                        .toast
                        .matches_message(MessageLevel::Info, "文件已保存")
                );
                // Long text used to consume the last column before the margin was applied.
                for columns in [12, 18, 30, 58, 61, 80] {
                    let viewport = Rect { x: 3, y: 5, w: columns, h: 12 };
                    let (area, lines) = items[2].toast.layout(viewport, columns, &ws.spacing);
                    ensure!(area.x > viewport.x && area.x + area.w < viewport.x + viewport.w);
                    ensure!(!lines.is_empty() && lines.len() <= 3);
                    let pane = crate::grid::render::OutlineStyle::Solid
                        .interior(viewport.pixels(ws.metrics), ws.metrics);
                    let grid = area.pixels(ws.metrics);
                    ensure!(grid.right() < pane.right() && grid.top() > pane.top());
                }
                let layers = ws.notification_layers(cx);
                ensure!(layers.len() == 5);
                ensure!(layers[2].0.bounds.size.height > layers[1].0.bounds.size.height);
                for pair in layers.windows(2) {
                    let (a, b) = (pair[0].0.bounds, pair[1].0.bounds);
                    ensure!(
                        a.bottom() <= b.top() + px(0.01)
                            && (a.right() - b.right()).abs() < px(0.01)
                    );
                }
                ensure!(ws.projects.active().focus == focus && ws.editor_rects() == panes);
                Ok(())
            })??;
            app.update_window(handle.into(), |_, w, cx| w.draw(cx).clear(cx))?;
            app.background_executor()
                .timer(Duration::from_millis(240))
                .await;
            let (frame, scale) = app.update_window(handle.into(), |_, w, cx| -> Result<_> {
                w.draw(cx).clear(cx);
                Ok((w.render_to_image()?, w.scale_factor()))
            })??;
            let rects = handle.update(app, |ws, _, _| {
                ws.notice_layout()
                    .into_iter()
                    .map(|(_, rect, _, _)| rect.pixels(ws.metrics))
                    .collect::<Vec<_>>()
            })?;
            ensure!(rects.len() == 5);
            let device = |p: gpui::Pixels| (f32::from(p) * scale).round() as u32;
            for rect in &rects {
                let bright = (device(rect.top())..device(rect.bottom()))
                    .flat_map(|y| (device(rect.left())..device(rect.right())).map(move |x| (x, y)))
                    .filter(|&(x, y)| frame.get_pixel(x, y)[0] > 160)
                    .count();
                ensure!(
                    bright > 50,
                    "notification missing from the native frame at {rect:?}"
                );
            }
            if let Some(dir) = std::env::var_os("NANOBUG_DIALOG_CAPTURE") {
                let left = rects
                    .iter()
                    .map(|r| device(r.left()))
                    .min()
                    .unwrap()
                    .saturating_sub(40);
                let bottom = (device(rects.last().unwrap().bottom()) + 40).min(frame.height());
                image::imageops::crop_imm(&frame, left, 0, frame.width() - left, bottom)
                    .to_image()
                    .save(std::path::PathBuf::from(dir).join("toast-stack.png"))?;
            }
            app.background_executor()
                .timer(Duration::from_millis(1050))
                .await;
            handle.update(app, |ws, _, _| -> Result<()> {
                ensure!(ws.notifications.visible.len() == 4);
                ensure!(
                    ws.notifications
                        .visible
                        .iter()
                        .all(|n| n.panel.entity_id() != second)
                );
                Ok(())
            })??;
            app.background_executor()
                .timer(Duration::from_millis(900))
                .await;
            ensure!(handle.update(app, |ws, _, _| ws.notifications.visible.is_empty())?);
            Ok(())
        },
    )
}

#[test]
#[ignore = "requires the Windows native renderer"]
fn native_file_sync_warning_stays_in_its_manager_and_hides_on_project_switch() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let first = temp.path().join("first");
    let second = temp.path().join("second");
    std::fs::create_dir(&first)?;
    std::fs::create_dir(&second)?;
    let options = Options::take(&mut vec!["--no-plugins".into()], temp.path())?;
    native_test::run_async_visible(
        first,
        options,
        |_| {},
        async move |handle, app| {
            app.update(|app| {
                handle.update(app, |workspace, window, cx| -> Result<()> {
                    let scope = workspace.projects.active().plugin_scope;
                    let owner = FileWarningOwner::Manager(scope);
                    let focus = workspace.projects.active().focus;
                    workspace.warn_owned_file_change(
                        owner,
                        "directory read failed".into(),
                        window,
                        cx,
                    );
                    let expected = workspace
                        .projects
                        .active()
                        .pane_regions_for_tabpage(
                            workspace.projects.active().active_page(),
                            workspace.layout,
                        )
                        .0;
                    let (area, _) = workspace
                        .notice_viewport(&Owner::File(owner))
                        .context("manager viewport")?;
                    ensure!(area == workspace.layout.visible_region(expected));
                    ensure!(workspace.notification_layer(cx).is_some());
                    ensure!(workspace.projects.active().focus == focus);
                    let (index, _) = workspace.projects.add(second, None);
                    workspace.projects.select(index);
                    ensure!(
                        workspace.notification_layer(cx).is_none(),
                        "another project's manager warning leaked into this window"
                    );
                    Ok(())
                })
            })??;
            Ok(())
        },
    )
}

/// Opening failures remain passive and use the same upper-right placement in both host surfaces.
#[test]
#[ignore = "requires the Windows native renderer"]
fn native_file_open_warning_is_passive_and_upper_right() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let project = temp.path().join("project");
    std::fs::create_dir(&project)?;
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
        |workspace| workspace.warn_file_open(Path::new("startup.PNG")),
        async |handle, app| {
            app.background_executor()
                .timer(std::time::Duration::from_millis(40))
                .await;
            let (focus, panes) = handle.update(app, |workspace, _, _| {
                (workspace.projects.active().focus, workspace.editor_rects())
            })?;
            // The toast requests animation frames, so render inside GPUI's actual draw pass.
            app.update_window(handle.into(), |_, window, cx| window.draw(cx).clear(cx))?;
            app.update(|app| {
                handle.update(app, |workspace, window, cx| -> Result<()> {
                    ensure!(workspace.notifications.pending.is_empty());
                    assert_warning(workspace, cx, ".png")?;
                    ensure!(workspace.projects.active().focus == focus);
                    ensure!(workspace.editor_rects() == panes);
                    ensure!(workspace.file_picker.is_none());

                    workspace.open_file_picker(window, cx);
                    let focus = workspace.projects.active().focus;
                    workspace.warn_file_open(Path::new("unsupported.BIN"));
                    workspace.sync(window, cx);
                    assert_warning(workspace, cx, ".bin")?;
                    ensure!(workspace.file_picker.is_some());
                    ensure!(!workspace.file_picker.as_ref().unwrap().previewing_file());
                    ensure!(workspace.projects.active().focus == focus);
                    ensure!(workspace.editor_rects() == panes);
                    Ok(())
                })
            })??;
            Ok(())
        },
    )
}

/// Check the warning `extension`, severity, and painted layer against its current viewport.
fn assert_warning(
    workspace: &Workspace,
    cx: &mut Context<Workspace>,
    extension: &str,
) -> Result<()> {
    let item = workspace
        .notifications
        .visible
        .front()
        .context("queued warning")?;
    let toast = &item.toast;
    ensure!(toast.level == MessageLevel::Warning);
    let (viewport, available) = workspace
        .notice_viewport(&item.owner)
        .context("warning viewport")?;
    ensure!(viewport.w > 2 && viewport.h > 3);
    let (area, lines) = toast.layout(viewport, available, &workspace.spacing);
    ensure!(
        lines.iter().any(|line| line.contains(extension)),
        "warning body lost {extension}: {lines:?}"
    );
    ensure!(area.x + area.w == viewport.x + viewport.w - 3);
    ensure!(area.y == viewport.y + 1);
    let layer = workspace.notification_layer(cx).context("warning layer")?;
    ensure!(layer.bounds == area.pixels(workspace.metrics));
    Ok(())
}
