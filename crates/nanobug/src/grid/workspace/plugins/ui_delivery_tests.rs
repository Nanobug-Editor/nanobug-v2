//! Native delivery checks for huge forms and clicks between acceptance and actual paint.
use super::*;
use crate::grid::workspace::native_test;
use anyhow::{Result, ensure};
use nanobug::plugins::session::{Key, Surface};
use nanobug_plugin_sdk::{GridSurface, Instance};
use std::time::Duration;

#[test]
#[ignore = "requires Windows native renderer"]
fn native_ui_delivery_rejects_unpainted_actions_and_bounds_large_settings() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let project = temp.path().join("workspace");
    std::fs::create_dir(&project)?;
    let options = Options::take(&mut vec!["--no-plugins".into()], temp.path())?;
    native_test::run_async_visible(
        project,
        options,
        |ws| ws.plugins.options = None,
        async move |handle, app| {
            let _keep = temp;
            let key = app.update(|app| handle.update(app, |ws, window, cx| -> Result<_> {
                let project = ws.projects.active().plugin_scope;
                let key = Key { namespace:"delivery".into(), instance:Instance { project, module:"ui".into() } };
                let panel = serde_json::from_value(serde_json::json!({
                    "id":"delivery", "revision":1, "layout":{"type":"pane","id":"button"},
                    "panes":[{"id":"button","title":"Action","content":{"type":"buttons", "items":[{"label":"Old action", "action":"old"}]}}]
                }))?;
                let surface = Surface { generation:1, revision:1, publication:None, drawing:None, draft:String::new(), frame:Arc::new(GridSurface {panel:Some(panel),..Default::default()}) };
                ws.plugins.view=Arc::new(View { surfaces:BTreeMap::from([(key.clone(),surface.clone())]),..Default::default() });
                ws.plugins.active=Some(project);
                ws.plugins.surface.attach(key.clone(), &surface, true);
                ws.sync(window,cx);
                Ok(key)
            }))??;
            app.background_executor()
                .timer(Duration::from_millis(160))
                .await;
            app.update(|app| {
                handle.update(app, |ws, window, cx| -> Result<()> {
                    let area = ws.plugin_surface_area().unwrap();
                    ensure!(
                        ws.plugins.surface.native_hits_current(area, ws.metrics, cx),
                        "initial native paint must own its actions"
                    );
                    let mut source = ws.plugins.view.surfaces[&key].clone();
                    source.revision += 1;
                    let panel = Arc::make_mut(&mut source.frame).panel.as_mut().unwrap();
                    panel.revision += 1;
                    let nanobug_plugin_sdk::panel::Content::Buttons { items } =
                        &mut panel.panes[0].content
                    else {
                        unreachable!()
                    };
                    items[0].action = "new".into();
                    items[0].label = "New action".into();
                    Arc::make_mut(&mut ws.plugins.view)
                        .surfaces
                        .insert(key.clone(), source);
                    ws.publish_plugin_ui(window, cx);
                    ensure!(!ws.plugins.surface.native_hits_current(area, ws.metrics, cx));
                    ws.plugins.surface.focused = false;
                    ensure!(ws.native_plugin_click(
                        &MouseDownEvent {
                            button: gpui::MouseButton::Left,
                            position: ws.metrics.at((area.x + 3) as f32, (area.y + 2) as f32),
                            click_count: 1,
                            ..Default::default()
                        },
                        window,
                        cx
                    ));
                    ensure!(
                        !ws.plugins.surface.focused,
                        "an old visible button must not dispatch the replacement action"
                    );
                    Ok(())
                })
            })??;
            app.background_executor()
                .timer(Duration::from_millis(160))
                .await;
            app.update(|app| {
                handle.update(app, |ws, window, cx| -> Result<()> {
                    let area = ws.plugin_surface_area().unwrap();
                    ensure!(
                        ws.plugins.surface.native_hits_current(area, ws.metrics, cx),
                        "new painted actions must become usable"
                    );
                    ws.native_plugin_click(
                        &MouseDownEvent {
                            button: gpui::MouseButton::Left,
                            position: ws.metrics.at((area.x + 3) as f32, (area.y + 2) as f32),
                            click_count: 1,
                            ..Default::default()
                        },
                        window,
                        cx,
                    );
                    ensure!(ws.plugins.surface.focused);
                    ws.close_plugin_surface();
                    use crate::grid::windows::settings::{Field, Kind, Page, Settings};
                    let page = Page {
                        id: "huge".into(),
                        path: vec!["Huge plugin settings".into()],
                        fields: (0..5000)
                            .map(|index| Field {
                                id: format!("field{index}"),
                                label: format!("Field {index}"),
                                kind: Kind::Toggle,
                                value: false.into(),
                                default: false.into(),
                            })
                            .collect(),
                    };
                    ws.settings = Some(Settings::new(vec![page], ws.metrics, cx));
                    ws.sync(window, cx);
                    ensure!(
                        ws.settings
                            .as_ref()
                            .unwrap()
                            .pages()
                            .next()
                            .unwrap()
                            .fields
                            .len()
                            == 5000
                    );
                    Ok(())
                })
            })??;
            app.background_executor()
                .timer(Duration::from_millis(160))
                .await;
            app.update_window(handle.into(), |_, window, _| window.render_to_image())??
                .save(native_test::unified_ui_output()?.join("20-large-settings.png"))?;
            Ok(())
        },
    )
}
