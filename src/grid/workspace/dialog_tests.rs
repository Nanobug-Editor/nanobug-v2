//! Native coverage for non-grid content sampled behind an independent dialog.

use super::{Workspace, native_test};
use crate::grid::windows::editor::EditorWindow;
use anyhow::{Result, ensure};
use gpui::{AppContext, AsyncApp, KeyDownEvent, Keystroke, WindowHandle, px, size};
use std::{fs, path::PathBuf, time::Duration};

/// Capture the real renderer after the current layout and cursor animations settle.
async fn snapshot(handle: WindowHandle<Workspace>, app: &mut AsyncApp) -> Result<image::RgbaImage> {
    app.background_executor()
        .timer(Duration::from_millis(260))
        .await;
    app.update_window(handle.into(), |_, window, cx| {
        window.draw(cx).clear(cx);
        window.render_to_image()
    })?
}

/// Measure local RGB detail without treating a blank or omitted placeholder as successful blur.
fn edge_energy(image: &image::RgbaImage) -> u64 {
    let mut sum = 0;
    for (x, y, pixel) in image.enumerate_pixels() {
        for (next_x, next_y) in [(x + 1, y), (x, y + 1)] {
            if next_x < image.width() && next_y < image.height() {
                let next = image.get_pixel(next_x, next_y);
                for channel in 0..3 {
                    sum += (i64::from(pixel[channel]) - i64::from(next[channel])).pow(2) as u64;
                }
            }
        }
    }
    sum
}

/// Presenting a guest texture during Workspace::render must safely survive a dialog cycle.
#[test]
#[ignore = "requires the Windows DirectWrite and DirectX renderer"]
fn native_image_texture_survives_language_dialog_backdrop() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let project = directory.path().join("project");
    fs::create_dir(&project)?;
    let image_path = project.join("image.png");
    image::RgbaImage::from_fn(240, 240, |x, _| {
        if x % 8 < 4 {
            image::Rgba([250, 220, 180, 255])
        } else {
            image::Rgba([10, 30, 50, 255])
        }
    })
    .save(&image_path)?;
    let options = native_test::preview_profile(directory.path())?;
    let output = std::env::var_os("NANOBUG_DIALOG_CAPTURE").map(PathBuf::from);
    native_test::run_async_visible(
        project,
        options,
        |_| {},
        async move |handle, app| {
            let _directory = directory;
            app.update_window(handle.into(), |_, window, _| {
                window.resize(size(px(1440.), px(1000.)));
            })?;
            app.background_executor()
                .timer(Duration::from_millis(160))
                .await;
            let (sample, crop) = handle.update(app, |workspace, window, cx| -> Result<_> {
                workspace
                    .projects
                    .active_mut()
                    .open_editor_file(image_path, 0.)?;
                workspace.sync(window, cx);
                ensure!(workspace.projects.active().editor.is_file_surface());
                let image = EditorWindow::surface_area(workspace.active_editor_area())
                    .pixels(workspace.metrics);
                let mut sample = image;
                sample.origin.x += px(workspace.metrics.cw);
                sample.origin.y = image.center().y - px(workspace.metrics.lh * 2.);
                sample.size.width -= px(workspace.metrics.cw * 2.);
                sample.size.height = px(workspace.metrics.lh * 4.);
                let scale = window.scale_factor();
                let crop = (
                    (f32::from(sample.left()) * scale).ceil() as u32,
                    (f32::from(sample.top()) * scale).ceil() as u32,
                    (f32::from(sample.size.width) * scale).floor() as u32,
                    (f32::from(sample.size.height) * scale).floor() as u32,
                );
                Ok((sample, crop))
            })??;
            for _ in 0..200 {
                if handle.update(app, |workspace, _, _| {
                    workspace
                        .projects
                        .active()
                        .editor
                        .file_surface()
                        .and_then(|p| p.raster())
                        .is_some()
                })? {
                    break;
                }
                app.background_executor()
                    .timer(Duration::from_millis(50))
                    .await;
            }
            let before = snapshot(handle, app).await?;
            handle.update(app, |workspace, window, cx| -> Result<()> {
                workspace.open_language_picker(window, cx);
                let dialog = workspace
                    .language_picker_area()
                    .unwrap()
                    .pixels(workspace.metrics);
                ensure!(
                    sample.intersect(&dialog).is_empty(),
                    "placeholder sample overlaps language dialog"
                );
                Ok(())
            })??;
            let dialog = snapshot(handle, app).await?;
            handle.update(app, |workspace, window, cx| -> Result<()> {
                workspace.key_down(
                    &KeyDownEvent {
                        keystroke: Keystroke::parse("escape")?,
                        is_held: false,
                        prefer_character_input: false,
                    },
                    window,
                    cx,
                );
                ensure!(workspace.language_picker_area().is_none());
                Ok(())
            })??;
            let closed = snapshot(handle, app).await?;
            if let Some(output) = output {
                fs::create_dir_all(&output)?;
                before.save(output.join("image-dialog-before.png"))?;
                dialog.save(output.join("image-dialog-open.png"))?;
                closed.save(output.join("image-dialog-closed.png"))?;
            }
            let (x, y, width, height) = crop;
            let crop = |image: &image::RgbaImage| {
                image::imageops::crop_imm(image, x, y, width, height).to_image()
            };
            let sharp = crop(&before);
            let blurred = crop(&dialog);
            let background = before[(before.width() - 3, 2)];
            ensure!(
                blurred.pixels().any(|pixel| *pixel != background),
                "guest texture disappeared behind dialog"
            );
            let original_energy = edge_energy(&sharp);
            let blurred_energy = edge_energy(&blurred);
            ensure!(
                blurred_energy > 0 && blurred_energy * 2 < original_energy,
                "guest texture must remain visible and blur: {original_energy} -> {blurred_energy}"
            );
            ensure!(
                crop(&closed) == sharp,
                "closing dialog must restore the original texture"
            );
            Ok(())
        },
    )
}
