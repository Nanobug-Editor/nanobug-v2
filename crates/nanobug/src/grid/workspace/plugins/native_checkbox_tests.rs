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

/// Local cursor reports are scoped to one keyboard turn, one row and a live input owner.
#[test]
#[ignore = "requires Windows GPUI, matching runtime and NANOBUG_COMMAND_BRIDGE_WASM"]
fn native_checkbox_cursor_follows_only_the_last_visible_keyboard_row() -> Result<()> {
    use super::command_tests::{fixture, install, run, wait};
    use crate::ui::components::grid_checkbox::CheckState as Painted;
    use nanobug::plugins::package::command_id;
    use serde_json::json;

    let (folder, options) = fixture()?;
    let ns = install(
        &folder.path().join("plugins"),
        "Choices",
        &format!(
            "experiments.commands='commands-1'\nexperiments.native_panel='{}'",
            nanobug_plugin_sdk::panel::CONTRACT
        ),
        r#"
interactive = true
[[commands]]
id = "panel-checkbox"
title = "Show choices"
module = "main"
api = { access = "user" }
[[commands]]
id = "notices"
title = "Read choice events"
module = "main"
api = { access = "user", result = "json" }
"#,
    )?;
    native_test::run_async_visible(
        folder.path().join("project"),
        options,
        |_| {},
        async move |handle, app| {
            native_test::prepare_project_layout(handle, app).await?;
            let open = command_id(&ns, "panel-checkbox");
            let notices = command_id(&ns, "notices");
            wait(handle, app, |ws| {
                ws.command_registry().definition(&open).is_some()
            })
            .await?;
            run(handle, app, &open, json!({})).await??;
            let painted = |ws: &Workspace, revision| {
                let surface = &ws.plugins.surface;
                surface
                    .native()
                    .is_some_and(|p| p.frame().revision == revision)
                    && surface.native_presented_at().is_some()
                    && surface.publication_settled()
            };
            let key = |ws: &mut Workspace,
                       name: &'static str,
                       w: &mut Window,
                       cx: &mut Context<Workspace>|
             -> Result<()> {
                ws.key_down(
                    &KeyDownEvent {
                        keystroke: gpui::Keystroke::parse(name)?,
                        is_held: false,
                        prefer_character_input: false,
                    },
                    w,
                    cx,
                );
                Ok(())
            };
            let row = |id: &str, revision: u64| {
                json!({
                    "pane":"rows", "focus":"rows", "focus_revision":2,
                    "id":id, "selected":id, "rows_revision":revision
                })
            };
            let delivered = |id: &str, revision, panel: u64| {
                let mut argument = row(id, revision);
                argument["panel_revision"] = panel.into();
                argument
            };
            wait(handle, app, |ws| painted(ws, 1)).await?;
            handle.update(app, |ws, w, cx| -> Result<()> {
                let (_, initial, _, _, visible) = ws.plugin_caret().context("initial caret")?;
                ensure!(visible);
                for (name, id, offset) in [("home", "a", -1.), ("j", "b", 0.), ("j", "c", 1.)] {
                    key(ws, name, w, cx)?;
                    ensure!(ws.plugins.pending_selection.is_some());
                    let panel = ws.plugins.surface.native().context("choices")?;
                    ensure!(panel.selection_context() == row(id, 3));
                    let (_, y, _, insert, shown) = ws.plugin_caret().context("list caret")?;
                    ensure!(shown && !insert && y == initial + offset);
                }
                Ok(())
            })??;
            // End the actual keyboard turn. The guest sees only the last queued request.
            let events = run(handle, app, &notices, json!({})).await??;
            ensure!(
                events == json!([["select", delivered("c", 3, 1)]]),
                "{events}"
            );
            handle.update(app, |ws, w, cx| -> Result<()> {
                ensure!(ws.plugins.take_selection().is_none());
                key(ws, "k", w, cx)?;
                ensure!(ws.plugins.pending_selection.is_some());
                key(ws, "s", w, cx)?;
                ensure!(
                    ws.plugins.take_selection().is_none(),
                    "gesture replayed cursor"
                );
                Ok(())
            })??;
            wait(handle, app, |ws| painted(ws, 2)).await?;
            let events = run(handle, app, &notices, json!({})).await??;
            ensure!(
                events
                    == json!([
                        ["select", delivered("b", 3, 1)],
                        ["mark", delivered("b", 3, 1)]
                    ]),
                "{events}"
            );
            handle.update(app, |ws, w, cx| -> Result<()> {
                let panel = ws.plugins.surface.native().context("updated choices")?;
                let list = panel.rendered_list("rows", cx).context("painted choices")?;
                ensure!(list.row_checkbox(1).context("checked B")?.state == Painted::Checked);
                ensure!(panel.selection_context() == row("b", 4));
                let area = ws.plugin_surface_area().context("panel area")?;
                ensure!(ws.plugins.surface.native_hits_current(area, ws.metrics, cx));
                let (x, y, _, insert, visible) = ws.plugin_caret().context("B caret")?;
                ensure!(visible && !insert);
                // The top-level checkbox follows the single gutter column.
                ws.mouse_down(
                    &MouseDownEvent {
                        button: gpui::MouseButton::Left,
                        position: ws.metrics.at(x + 1.5, y + 0.5),
                        click_count: 1,
                        ..Default::default()
                    },
                    w,
                    cx,
                );
                Ok(())
            })??;
            wait(handle, app, |ws| painted(ws, 3)).await?;
            let events = run(handle, app, &notices, json!({})).await??;
            ensure!(
                events == json!([["mark", delivered("b", 4, 2)]]),
                "{events}"
            );
            handle.update(app, |ws, w, cx| -> Result<()> {
                let project = ws.projects.active().plugin_scope;
                let panel = ws.plugins.surface.native().context("updated choices")?;
                let list = panel.rendered_list("rows", cx).context("painted choices")?;
                ensure!(list.row_checkbox(1).context("unchecked B")?.state == Painted::Unchecked);
                ensure!(panel.selection_context() == row("b", 5));
                key(ws, "k", w, cx)?;
                ensure!(ws.plugins.pending_selection.is_some());
                ws.plugins.surface.focused = false;
                ensure!(ws.plugins.take_selection().is_none(), "lost input focus");
                ws.plugins.surface.focused = true;
                key(ws, "j", w, cx)?;
                ensure!(ws.plugins.pending_selection.is_some());
                ws.plugins.active = Some(project + 1);
                ensure!(ws.plugins.take_selection().is_none(), "changed project");
                ws.plugins.active = Some(project);
                key(ws, "j", w, cx)?;
                ensure!(ws.plugins.pending_selection.is_some());
                ws.close_plugin_surface();
                ensure!(ws.plugins.pending_selection.is_none(), "closed panel");
                Ok(())
            })??;
            ensure!(run(handle, app, &notices, json!({})).await?? == json!([]));
            Ok(())
        },
    )
}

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
