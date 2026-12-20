//! Checkbox publications must reach retained pixels while the pointer and caret stay still.

use super::*;
use crate::grid::workspace::native_test;
use anyhow::{Context as _, Result, ensure};
use nanobug::plugins::session::{Key, Surface};
use nanobug_plugin_sdk::{
    GridSurface, Instance,
    panel::{CheckState, Content},
};
use std::time::Duration;

/// Exercise the asynchronous surface-to-paint boundary without a second key or forced draw.
#[test]
#[ignore = "requires Windows DirectWrite and DirectX"]
fn checkbox_publication_paints_without_followup_input() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let project = temp.path().join("project");
    std::fs::create_dir(&project)?;
    let options = Options::take(
        &mut vec![
            "--plugin-profile".into(),
            temp.path().join("profile").into_os_string(),
            "--no-plugins".into(),
        ],
        temp.path(),
    )?;
    let mut frame: nanobug_plugin_sdk::panel::Panel = serde_json::from_value(serde_json::json!({
        "id":"checkbox-repaint", "revision":1, "focus":"files", "layout":{"type":"pane","id":"files"},
        "panes":[{"id":"files","title":"Pending changes","content":{"type":"list","selected":"file","rows":[
            {"id":"root","text":"src","depth":0,"expanded":true,"checkbox":"unchecked"},
            {"id":"dir","text":"nested","depth":1,"expanded":true,"checkbox":"unchecked"},
            {"id":"file","text":"file.rs","depth":2,"checkbox":"unchecked"}
        ]}}]
    }))?;
    frame.validate().map_err(anyhow::Error::msg)?;
    native_test::run_async_visible(
        project,
        options,
        |workspace| workspace.plugins.options = None,
        async move |handle, app| {
            let _keep_project = temp;
            let (key, region) = app.update(|app| {
                handle.update(app, |workspace, window, cx| -> Result<_> {
                    let project = workspace.projects.active().plugin_scope;
                    let key = Key {
                        namespace: "checkbox-repaint-test".into(),
                        instance: Instance {
                            project,
                            module: "panel".into(),
                        },
                    };
                    let surface = Surface {
                        publication: None,
                        generation: 1,
                        revision: 1,
                        frame: Arc::new(GridSurface {
                            panel: Some(frame.clone()),
                            ..Default::default()
                        }),
                        drawing: None,
                        draft: String::new(),
                    };
                    workspace.plugins.view = Arc::new(View {
                        surfaces: BTreeMap::from([(key.clone(), surface.clone())]),
                        ..Default::default()
                    });
                    workspace.plugins.active = Some(project);
                    workspace
                        .plugins
                        .surface
                        .attach(key.clone(), &surface, true);
                    workspace.sync(window, cx);
                    let area = workspace.plugin_surface_area().context("native area")?;
                    // Only the two ancestor rows change here; the selected leaf/caret is outside this crop.
                    let bounds = Rect {
                        x: area.x + 1,
                        y: area.y + 1,
                        w: 16,
                        h: 2,
                    }
                    .pixels(workspace.metrics);
                    let pixel = |value: gpui::Pixels| {
                        (f32::from(value) * window.scale_factor()).round() as u32
                    };
                    Ok((
                        key,
                        (
                            pixel(bounds.left()),
                            pixel(bounds.top()),
                            pixel(bounds.right()),
                            // The animated leaf caret can cover the shared bottom scanline.
                            pixel(bounds.bottom()).saturating_sub(1),
                        ),
                    ))
                })
            })??;
            app.background_executor()
                .timer(Duration::from_millis(350))
                .await;
            let mut before =
                app.update_window(handle.into(), |_, window, _| window.render_to_image())??;
            let unchecked = before.clone();
            let trace = gpui_windows::presentation_trace::start();
            let mut latency = Vec::new();
            for step in 0..40 {
                frame.revision += 1;
                let Content::List { rows, .. } = &mut frame.panes[0].content else {
                    unreachable!()
                };
                for row in rows {
                    row.checkbox = Some(if step % 2 == 0 {
                        if row.id == "file" {
                            CheckState::Checked
                        } else {
                            CheckState::Mixed
                        }
                    } else {
                        CheckState::Unchecked
                    });
                }
                let started = std::time::Instant::now();
                app.update(|app| {
                    handle.update(app, |workspace, window, cx| {
                        let mut view = workspace.plugins.view.as_ref().clone();
                        let surface = view.surfaces.get_mut(&key).unwrap();
                        surface.revision += 1;
                        surface.frame = Arc::new(GridSurface {
                            panel: Some(frame.clone()),
                            ..Default::default()
                        });
                        workspace.plugins.view = Arc::new(view);
                        workspace.publish_plugin_ui(window, cx);
                    })
                })?;
                // Let the production render loop settle. No key, sync, force draw or resize follows.
                app.background_executor()
                    .timer(Duration::from_millis(150))
                    .await;
                let painted = app
                    .update(|app| {
                        handle.update(app, |workspace, _, _| {
                            workspace.plugins.surface.native_presented_at()
                        })
                    })?
                    .context("no new native content paint")?;
                ensure!(painted >= started, "only an old source was painted");
                let presented = trace
                    .samples()
                    .into_iter()
                    .find(|sample| sample.at >= painted)
                    .context("no successful swap-chain Present")?;
                latency.push(presented.at.duration_since(started).as_secs_f64() * 1000.);
                let after =
                    app.update_window(handle.into(), |_, window, _| window.render_to_image())??;
                ensure!(
                    app.update(|app| handle.update(app, |workspace, _, _| workspace
                        .plugins
                        .surface
                        .publication_settled()))?,
                    "publication {step} has no real paint completion"
                );
                let (left, top, right, bottom) = region;
                if step < 2
                    && let Some(output) = std::env::var_os("NANOBUG_CHECKBOX_CAPTURE")
                {
                    let output = std::path::PathBuf::from(output);
                    std::fs::create_dir_all(&output)?;
                    let crop = |image: &::image::RgbaImage| {
                        ::image::imageops::crop_imm(image, left, top, right - left, bottom - top)
                            .to_image()
                    };
                    crop(&unchecked).save(output.join("unchecked.png"))?;
                    crop(&after).save(output.join(format!("after-{step}.png")))?;
                }
                let middle = (top + bottom).div_ceil(2);
                for row in [top..middle, middle..bottom] {
                    ensure!(
                        row.clone().any(|y| (left..right)
                            .any(|x| before.get_pixel(x, y) != after.get_pixel(x, y))),
                        "checkbox publication {step} kept stale ancestor pixels in {row:?}"
                    );
                }
                if step % 2 == 1 {
                    ensure!(
                        (top..bottom).all(|y| (left..right)
                            .all(|x| unchecked.get_pixel(x, y) == after.get_pixel(x, y))),
                        "checkbox publication {step} did not restore the unchecked pixels"
                    );
                }
                before = after;
            }
            latency.sort_by(f64::total_cmp);
            eprintln!(
                "CHECKBOX publish_to_present n=40 p95_ms={} p99_ms={}",
                latency[37], latency[39]
            );
            if !cfg!(debug_assertions) {
                ensure!(
                    latency[37] < 33.334,
                    "checkbox publication exceeded two 60Hz periods"
                );
            }
            Ok(())
        },
    )
}
