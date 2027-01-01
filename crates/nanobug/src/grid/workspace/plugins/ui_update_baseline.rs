//! Repeatable native update measurements through real input/publication and captured pixels.

use super::super::{Workspace, layout::Focus, native_test};
use anyhow::{Context as _, Result, ensure};
use gpui::{AppContext, KeyDownEvent, Keystroke};
use nanobug::plugins::session::{Key, Options, Surface, View};
use nanobug_plugin_sdk::{
    GridSurface, Instance,
    panel::{CheckState, Content, Panel},
};
use std::{
    collections::BTreeMap,
    sync::Arc,
    time::{Duration, Instant},
};

/// Warmups precede forty observations; readback polling measures an upper bound, not GPU timing.
const OBSERVATIONS: usize = 44;

/// Ignore the animated caret so its blink or motion cannot satisfy a content-refresh assertion.
fn caret_box(workspace: &Workspace, scale: f32) -> (i32, i32, i32, i32) {
    let (x, y, width, _, _) = workspace.caret();
    let origin = workspace.metrics.at(x, y);
    let left = (f32::from(origin.x) * scale) as i32 - 3;
    let top = (f32::from(origin.y) * scale) as i32 - 3;
    (
        left,
        top,
        left + (workspace.metrics.cw * width.max(1.) * scale) as i32 + 6,
        top + (workspace.metrics.lh * scale) as i32 + 6,
    )
}

/// Attach a fixture through the same published Surface consumed by the workspace adapter.
fn attach(workspace: &mut Workspace, frame: Panel) {
    let project = workspace.projects.active().plugin_scope;
    let key = Key {
        namespace: "ui-update-baseline".into(),
        instance: Instance {
            project,
            module: "panel".into(),
        },
    };
    let surface = Surface {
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
    workspace.plugins.view = Arc::new(View {
        surfaces: BTreeMap::from([(key.clone(), surface.clone())]),
        ..Default::default()
    });
    workspace.plugins.active = Some(project);
    workspace.plugins.surface.attach(key, &surface, true);
}

/// A fixed native window measures four representative paths without synthetic redraws.
#[test]
#[ignore = "requires Windows DirectWrite/DirectX; reports native readback upper-bound latency"]
fn ui_update_native_baseline() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let project = temp.path().join("project");
    std::fs::create_dir(&project)?;
    for number in 0..100 {
        std::fs::write(
            project.join(format!("sample-{number:03}.rs")),
            "fn main() {}\n",
        )?;
    }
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
        |workspace| workspace.plugins.options = None,
        async move |handle, app| {
            let _keep_project = temp;
            let mut report = Vec::new();
            for scenario in ["explorer", "settings", "comparison", "checkbox_publication"] {
                let mut checkbox: Panel = serde_json::from_value(serde_json::json!({
                    "id":"ui-baseline", "revision":1, "focus":"files", "layout":{"type":"pane","id":"files"},
                    "panes":[{"id":"files","title":"Pending changes","content":{"type":"list","selected":"leaf","rows":[
                        {"id":"root","text":"src","expanded":true,"checkbox":"unchecked"},
                        {"id":"leaf","text":"file.rs","depth":1,"checkbox":"unchecked"}
                    ]}}]
                }))?;
                app.update(|app| {
                    handle.update(app, |workspace, window, cx| -> Result<()> {
                        match scenario {
                            "explorer" => {
                                workspace.projects.active_mut().focus = Focus::Manager;
                                workspace.projects.active_mut().hidden_pane = None;
                            }
                            "settings" => workspace.open_settings(window, cx),
                            "comparison" => {
                                workspace.settings = None;
                                let old = (0..500)
                                    .map(|line| format!("source line {line:03}"))
                                    .collect::<Vec<_>>()
                                    .join("\n");
                                let new = old.replace("source line 080", "changed line 080");
                                let diff = nanobug_comparison::compare(&old, &new);
                                let pane = |id: &str, text| {
                                    nanobug_plugin_sdk::comparison::ComparisonPane::new(
                                        id,
                                        id,
                                        nanobug_plugin_sdk::panel::TextDocument {
                                            id: id.into(),
                                            text,
                                            ..Default::default()
                                        },
                                    )
                                };
                                let view = nanobug_plugin_sdk::comparison::two_way(
                                    pane("new", new),
                                    pane("old", old),
                                    &diff.rows,
                                    "diff",
                                )
                                .with_unchanged_folding("Alt+z", 3);
                                attach(
                                    workspace,
                                    Panel {
                                        id: "baseline-comparison".into(),
                                        revision: 1,
                                        focus: Some("new".into()),
                                        layout: view.layout,
                                        panes: view.panes,
                                        ..Default::default()
                                    },
                                );
                            }
                            _ => attach(workspace, checkbox.clone()),
                        }
                        workspace.sync(window, cx);
                        Ok(())
                    })
                })??;
                app.background_executor()
                    .timer(Duration::from_millis(350))
                    .await;
                let mut samples = Vec::new();
                let mut work = Vec::new();
                let mut readbacks = Vec::new();
                let mut comparisons = Vec::new();
                let mut first_sample = None;
                let mut stalled = None;
                'observations: for sample in 0..OBSERVATIONS {
                    let before =
                        app.update_window(handle.into(), |_, window, _| window.render_to_image())??;
                    let before_caret = app.update(|app| {
                        handle.update(app, |workspace, window, _| {
                            caret_box(workspace, window.scale_factor())
                        })
                    })?;
                    let started = Instant::now();
                    let mut readback_ms = 0.;
                    let mut comparison_ms = 0.;
                    let (work_ms, after_caret) = app.update(|app| handle.update(app, |workspace, window, cx| -> Result<_> {
                        let local = Instant::now();
                        if scenario == "checkbox_publication" {
                            checkbox.revision += 1;
                            let Content::List { rows, .. } = &mut checkbox.panes[0].content else { unreachable!() };
                            for row in rows { row.checkbox = Some(if sample % 2 == 0 { CheckState::Checked } else { CheckState::Unchecked }); }
                            let key = workspace.plugins.surface.key.clone().context("active baseline surface")?;
                            let mut view = workspace.plugins.view.as_ref().clone();
                            let surface = view.surfaces.get_mut(&key).context("baseline publication")?;
                            surface.revision += 1;
                            surface.frame = Arc::new(GridSurface { panel: Some(checkbox.clone()), ..Default::default() });
                            workspace.plugins.view = Arc::new(view);
                            workspace.publish_plugin_ui(window, cx);
                        } else {
                            let key = if scenario == "comparison" { "alt-z" } else if sample % 2 == 0 { "j" } else { "k" };
                            let previous_row = workspace.projects.active().manager.as_ref().map(|manager| manager.tree().selected);
                            workspace.key_down(&KeyDownEvent { keystroke: Keystroke::parse(key)?, is_held: false, prefer_character_input: false }, window, cx);
                            if scenario == "explorer" {
                                let next_row = workspace.projects.active().manager.as_ref().map(|manager| manager.tree().selected);
                                ensure!(previous_row != next_row, "Explorer input did not move selection: {previous_row:?}, focus={:?}, project={}", workspace.projects.active().focus, workspace.projects.active_project().is_some());
                            }
                        }
                        Ok((local.elapsed().as_secs_f64() * 1000., caret_box(workspace, window.scale_factor())))
                    }))??;
                    loop {
                        app.background_executor()
                            .timer(Duration::from_millis(2))
                            .await;
                        let readback_started = Instant::now();
                        let after = app.update_window(handle.into(), |_, window, _| {
                            window.render_to_image()
                        })??;
                        readback_ms += readback_started.elapsed().as_secs_f64() * 1000.;
                        let comparison_started = Instant::now();
                        let inside =
                            |x: u32, y: u32, (left, top, right, bottom): (i32, i32, i32, i32)| {
                                x as i32 >= left
                                    && (x as i32) < right
                                    && y as i32 >= top
                                    && (y as i32) < bottom
                            };
                        let mut changed = 0;
                        // Exclude outer chrome/footer and both logical caret boxes.
                        for y in 40..after.height().saturating_sub(45) {
                            for x in 12..after.width().saturating_sub(12) {
                                if !inside(x, y, before_caret)
                                    && !inside(x, y, after_caret)
                                    && before.get_pixel(x, y) != after.get_pixel(x, y)
                                {
                                    changed += 1;
                                }
                            }
                        }
                        comparison_ms += comparison_started.elapsed().as_secs_f64() * 1000.;
                        if changed > 16 {
                            break;
                        }
                        if started.elapsed() >= Duration::from_secs(2) {
                            let output = native_test::unified_ui_output()?;
                            before.save(output.join(format!("{scenario}-before.png")))?;
                            after.save(output.join(format!("{scenario}-after.png")))?;
                            stalled = Some(format!(
                                "sample {sample}: no content repaint within 2000 ms"
                            ));
                            break 'observations;
                        }
                    }
                    if sample == 0 {
                        first_sample = Some(started.elapsed().as_secs_f64() * 1000.);
                    }
                    if sample >= 4 {
                        samples.push(started.elapsed().as_secs_f64() * 1000.);
                        work.push(work_ms);
                        readbacks.push(readback_ms);
                        comparisons.push(comparison_ms);
                    }
                    app.background_executor()
                        .timer(Duration::from_millis(110))
                        .await;
                }
                samples.sort_by(f64::total_cmp);
                work.sort_by(f64::total_cmp);
                readbacks.sort_by(f64::total_cmp);
                comparisons.sort_by(f64::total_cmp);
                let environment = app.update(|app| handle.update(app, |workspace, window, _| serde_json::json!({"scale":window.scale_factor(),"cell":[workspace.metrics.cw,workspace.metrics.lh],"viewport":[f32::from(window.viewport_size().width),f32::from(window.viewport_size().height)]})))?;
                // Attribute debug-image scanning separately; it is test overhead, not UI preparation.
                report.push(serde_json::json!({"scenario":scenario,"samples":samples.len(),"first_input_to_readback_ms":first_sample,"input_or_publish_to_readback_ms_p50":samples.get(19),"input_or_publish_to_readback_ms_p95":samples.get(37),"p99":samples.get(39),"dispatch_ms_p50":work.get(19),"dispatch_ms_p95":work.get(37),"readback_ms_p95":readbacks.get(37),"pixel_comparison_ms_p95":comparisons.get(37),"stalled":stalled,"environment":environment}));
            }
            eprintln!("UI_UPDATE_BASELINE {}", serde_json::to_string(&report)?);
            std::fs::write(
                native_test::unified_ui_output()?.join("native-timing.json"),
                serde_json::to_vec_pretty(&report)?,
            )?;
            Ok(())
        },
    )
}
