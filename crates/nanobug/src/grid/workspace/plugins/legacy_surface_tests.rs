//! Original, unrecompiled archives exercise publication, native pixels and actual event routing.

use super::{
    Workspace,
    native_editing_tests::{step, until},
};
use crate::grid::workspace::native_test;
use anyhow::{Context as _, Result, ensure};
use gpui::{AppContext, EntityInputHandler, MouseDownEvent, point, px, size};
use nanobug::plugins::{
    package::{HostCompatibility, InstallStore},
    session::Options,
};
use std::{fs, path::PathBuf, time::Duration};

#[test]
#[ignore = "requires Windows and NANOBUG_PLUGIN_TEST_ARCHIVE pointing to an original UI archive"]
fn original_legacy_surface_paints_inputs_hits_and_resize() -> Result<()> {
    let archive =
        PathBuf::from(std::env::var_os("NANOBUG_PLUGIN_TEST_ARCHIVE").context("old UI archive")?);
    let label = archive.file_stem().unwrap().to_string_lossy().into_owned();
    let temp = tempfile::tempdir()?;
    let project = temp.path().join("project");
    fs::create_dir(&project)?;
    fs::write(project.join("README.md"), "fixture project\n")?;
    let profile = temp.path().join("profile");
    let store = InstallStore::with_compatibility(profile.clone(), HostCompatibility::current(true));
    let package = store.prepare(&archive)?;
    let grants = package.release.manifest.permissions.clone();
    let installed = store.install(package, &grants)?;
    let namespace = installed.release.manifest.identity().namespace();
    let options = || {
        Options::take(
            &mut vec![
                "--plugin-dev-profile".into(),
                profile.clone().into_os_string(),
            ],
            temp.path(),
        )
    };
    native_test::run_async_visible(
        project,
        options()?,
        |_| {},
        async move |handle, app| {
            let _keep = temp;
            until(app, handle, "original guest surface", |workspace| {
                Ok(workspace
                    .plugins
                    .view
                    .surfaces
                    .keys()
                    .any(|key| key.namespace == namespace))
            })
            .await?;
            let key = step(app, handle, |workspace, window, cx| {
                let (key, surface) = workspace
                    .plugins
                    .view
                    .surfaces
                    .iter()
                    .find(|(key, _)| key.namespace == namespace)
                    .unwrap();
                let key = key.clone();
                workspace.plugins.surface.attach(key.clone(), surface, true);
                workspace.plugins.open = false;
                workspace.sync(window, cx);
                Ok(key)
            })?;
            until(app, handle, "first actual legacy paint", |workspace| {
                Ok(painted_current(workspace))
            })
            .await?;
            let before =
                app.update_window(handle.into(), |_, window, _| window.render_to_image())??;
            let output = native_test::unified_ui_output()?;
            before.save(output.join(format!("05-{label}-original.png")))?;
            step(app, handle, |workspace, window, cx| {
                workspace.replace_text_in_range(None, "Unicode 中文👩‍💻", window, cx);
                Ok(())
            })?;
            until(
                app,
                handle,
                "draft acknowledgement and pixels",
                |workspace| {
                    Ok(workspace.plugins.view.surfaces[&key]
                        .draft
                        .contains("Unicode 中文👩‍💻")
                        && painted_current(workspace))
                },
            )
            .await?;
            app.background_executor()
                .timer(Duration::from_millis(80))
                .await;
            let after =
                app.update_window(handle.into(), |_, window, _| window.render_to_image())??;
            let changed = before
                .pixels()
                .zip(after.pixels())
                .filter(|(a, b)| a != b)
                .count();
            ensure!(
                changed > 100,
                "confirmed text did not alter the native pixels"
            );
            after.save(output.join(format!("05-{label}-input.png")))?;
            let clicked = step(app, handle, |workspace, window, cx| {
                let painted = workspace
                    .plugins
                    .surface
                    .painted_legacy()
                    .context("painted surface")?;
                let hit = painted
                    .surface
                    .frame
                    .canvas
                    .as_ref()
                    .and_then(|scene| scene.hits.first());
                if let Some(hit) = hit {
                    let [x, y, w, h] = hit.bounds;
                    let position = painted.bounds.origin + point(px(x + w / 2.), px(y + h / 2.));
                    ensure!(workspace.plugin_click(
                        &MouseDownEvent {
                            position,
                            ..Default::default()
                        },
                        window,
                        cx
                    ));
                    Ok(Some(painted.surface.revision))
                } else {
                    let input = painted.input.context("painted input")?;
                    workspace.plugins.surface.focused = false;
                    let position = input.origin + point(px(4.), px(4.));
                    ensure!(workspace.plugin_click(
                        &MouseDownEvent {
                            position,
                            ..Default::default()
                        },
                        window,
                        cx
                    ));
                    ensure!(
                        workspace.plugins.surface.focused,
                        "click failed to focus the original input"
                    );
                    Ok(None)
                }
            })?;
            if let Some(revision) = clicked {
                until(app, handle, "original Canvas click callback", |workspace| {
                    Ok(workspace.plugins.view.surfaces[&key].revision > revision
                        && painted_current(workspace))
                })
                .await?;
            }
            for (width, height) in [(780., 480.), (1200., 720.)] {
                let old = step(app, handle, |workspace, window, _| {
                    let old = workspace.plugins.surface.painted_legacy().unwrap().bounds;
                    window.resize(size(px(width), px(height)));
                    Ok(old)
                })?;
                until(app, handle, "resized paint and hit geometry", |workspace| {
                    Ok(painted_current(workspace)
                        && workspace
                            .plugins
                            .surface
                            .painted_legacy()
                            .is_some_and(|painted| painted.bounds != old))
                })
                .await?;
                let image =
                    app.update_window(handle.into(), |_, window, _| window.render_to_image())??;
                image.save(output.join(format!("05-{label}-{width:.0}.png")))?;
            }
            Ok(())
        },
    )
}

/// Read-only polling observes the production event loop; it never forces a draw.
fn painted_current(workspace: &Workspace) -> bool {
    let Some(accepted) = workspace.plugins.surface.accepted_legacy() else {
        return false;
    };
    let Some(painted) = workspace.plugins.surface.painted_legacy() else {
        return false;
    };
    (accepted.generation, accepted.revision)
        == (painted.surface.generation, painted.surface.revision)
        && workspace
            .plugin_surface_area()
            .is_some_and(|area| area.pixels(workspace.metrics) == painted.bounds)
}

#[test]
#[ignore = "requires built SDK ui-canvas ZIP in NANOBUG_PLUGIN_TEST_ARCHIVE"]
fn negotiated_canvas_paints_and_hits_the_accepted_resource() -> Result<()> {
    let archive = PathBuf::from(
        std::env::var_os("NANOBUG_PLUGIN_TEST_ARCHIVE").context("negotiated Canvas archive")?,
    );
    let temp = tempfile::tempdir()?;
    let project = temp.path().join("project");
    fs::create_dir(&project)?;
    let profile = temp.path().join("profile");
    let store = InstallStore::with_compatibility(profile.clone(), HostCompatibility::current(true));
    let prepared = store.prepare(&archive)?;
    let grants = prepared.release.manifest.permissions.clone();
    let installed = store.install(prepared, &grants)?;
    let namespace = installed.release.manifest.identity().namespace();
    let options = Options::take(
        &mut vec!["--plugin-dev-profile".into(), profile.into_os_string()],
        temp.path(),
    )?;
    native_test::run_async_visible(
        project,
        options,
        |_| {},
        async move |handle, app| {
            let _keep = temp;
            until(app, handle, "prepared Canvas", |workspace| {
                Ok(workspace
                    .plugins
                    .view
                    .surfaces
                    .keys()
                    .any(|key| key.namespace == namespace))
            })
            .await?;
            let key = step(app, handle, |workspace, window, cx| {
                let (key, surface) = workspace
                    .plugins
                    .view
                    .surfaces
                    .iter()
                    .find(|(key, _)| key.namespace == namespace)
                    .unwrap();
                let key = key.clone();
                workspace.plugins.surface.attach(key.clone(), surface, true);
                workspace.plugins.open = false;
                workspace.sync(window, cx);
                Ok(key)
            })?;
            until(app, handle, "actual negotiated Canvas paint", |workspace| {
                Ok(painted_current(workspace)
                    && workspace.plugins.view.surfaces[&key]
                        .publication
                        .as_ref()
                        .is_some_and(|frame| frame.is_presented()))
            })
            .await?;
            let image =
                app.update_window(handle.into(), |_, window, _| window.render_to_image())??;
            image.save(native_test::unified_ui_output()?.join("18-negotiated-canvas.png"))?;
            let (revision, drawing) = step(app, handle, |workspace, window, cx| {
                let painted = workspace.plugins.surface.painted_legacy().unwrap();
                let drawing = painted.surface.drawing.clone().unwrap();
                let position = painted.bounds.origin + point(px(40.), px(40.));
                ensure!(workspace.plugin_click(
                    &MouseDownEvent {
                        position,
                        ..Default::default()
                    },
                    window,
                    cx
                ));
                Ok((painted.surface.revision, drawing))
            })?;
            until(
                app,
                handle,
                "Canvas action and retained image",
                |workspace| {
                    Ok(workspace.plugins.view.surfaces[&key].revision > revision
                        && painted_current(workspace))
                },
            )
            .await?;
            let old = step(app, handle, |workspace, window, _| {
                ensure!(std::sync::Arc::ptr_eq(
                    &drawing,
                    workspace.plugins.view.surfaces[&key]
                        .drawing
                        .as_ref()
                        .unwrap()
                ));
                let old = workspace.plugins.surface.painted_legacy().unwrap().bounds;
                window.resize(size(px(780.), px(520.)));
                Ok(old)
            })?;
            until(app, handle, "resized Canvas geometry", |workspace| {
                Ok(painted_current(workspace)
                    && workspace
                        .plugins
                        .surface
                        .painted_legacy()
                        .is_some_and(|shown| shown.bounds != old))
            })
            .await?;
            let resized =
                app.update_window(handle.into(), |_, window, _| window.render_to_image())??;
            ensure!(image.dimensions() != resized.dimensions());
            Ok(())
        },
    )
}
