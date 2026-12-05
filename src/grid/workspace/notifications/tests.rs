//! Native coverage for warnings queued before callbacks and above ordinary or picker content.

use super::*;
use crate::grid::workspace::native_test;
use anyhow::{Context as _, Result, ensure};
use gpui::Render;
use nanobug::plugins::session::Options;

#[test]
#[ignore = "requires the Windows native renderer"]
fn native_file_sync_warning_stays_in_its_manager_and_hides_on_project_switch() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let first = temp.path().join("first"); let second = temp.path().join("second");
    std::fs::create_dir(&first)?; std::fs::create_dir(&second)?;
    let options = Options::take(&mut vec!["--no-plugins".into()], temp.path())?;
    native_test::run_async_visible(first, options, |_| {}, async move |handle, app| {
        app.update(|app| handle.update(app, |workspace, window, cx| -> Result<()> {
            let scope = workspace.projects.active().plugin_scope;
            let owner = FileWarningOwner::Manager(scope);
            let focus = workspace.projects.active().focus;
            workspace.warn_owned_file_change(owner, "directory read failed".into(), window, cx);
            let expected = workspace.projects.active().pane_regions_for_tabpage(workspace.projects.active().active_page(), workspace.layout).0;
            let (area, _) = workspace.notification_viewport();
            ensure!(area == workspace.layout.visible_region(expected));
            ensure!(workspace.notification_layer(cx).is_some());
            ensure!(workspace.projects.active().focus == focus);
            let (index, _) = workspace.projects.add(second, None);
            workspace.projects.select(index);
            ensure!(workspace.notification_layer(cx).is_none(), "another project's manager warning leaked into this window");
            Ok(())
        }))??;
        Ok(())
    })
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
            app.update(|app| {
                handle.update(app, |workspace, window, cx| -> Result<()> {
                    let focus = workspace.projects.active().focus;
                    let panes = workspace.editor_rects();
                    // Startup and jump callers can queue without native context; rendering flushes it.
                    let _ = workspace.render(window, cx);
                    ensure!(workspace.notifications.pending_file.is_none());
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
    let toast = workspace
        .notifications
        .toast
        .as_ref()
        .context("queued warning")?;
    ensure!(toast.level == MessageLevel::Warning);
    let (viewport, available) = workspace.notification_viewport();
    ensure!(viewport.w > 2 && viewport.h > 3);
    let (area, lines) = toast.layout(viewport, available, &workspace.spacing);
    ensure!(
        lines.iter().any(|line| line.contains(extension)),
        "warning body lost {extension}: {lines:?}"
    );
    ensure!(area.x + area.w == viewport.x + viewport.w - 1);
    ensure!(area.y == viewport.y + 1);
    let layer = workspace.notification_layer(cx).context("warning layer")?;
    ensure!(layer.bounds == area.pixels(workspace.metrics));
    Ok(())
}
