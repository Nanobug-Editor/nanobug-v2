//! Configuration keys belong to the manager. Preview text belongs to the user.

use super::super::{Detail, rows::Target};
use super::*;
use crate::grid::windows::plugin_manager::layout::secondary_description;
use nanobug::commands::{Call, Source};
use serde_json::json;

fn description(ws: &Workspace, cx: &mut Context<Workspace>) -> String {
    let area = ws.plugin_manager_area();
    let (frame, _) = ws.plugin_manager_view().manager_frame(area);
    ws.plugins
        .panel
        .update(cx, |panel, cx| panel.set(frame, cx));
    let row = secondary_description(area).y + 1;
    let panel = ws.plugins.panel.read(cx);
    [row, row + 1]
        .map(|y| panel.row_labels(y).concat())
        .concat()
}

#[test]
#[ignore = "requires the offscreen Windows native renderer"]
fn native_plugin_scope_and_comparison_descriptions_track_activation() -> Result<()> {
    run_workspace(async |handle, app| {
        native_test::prepare_project_layout(handle, app).await?;
        handle.update(app, |ws, w, cx| -> Result<()> {
            let mut view = manager_list_view()?;
            let owner = view.installed[0].release.manifest.identity();
            let project = ws.projects.active().plugin_scope;
            let mut local = session::Config::default();
            local.plugin_mut(owner.clone()).settings.insert(
                "title".into(),
                json!("literal Enter and F8 in a user setting"),
            );
            view.configurations = Arc::new(BTreeMap::from([(
                session::ConfigScope::Project(project),
                session::ConfigView {
                    draft: Some(local),
                    external: Some(session::Config::default()),
                    ..Default::default()
                },
            )]));
            ws.plugins.view = Arc::new(view);
            ws.plugins.active = Some(project);
            ws.plugins.open = true;
            ws.plugins.manager.detail = Some(owner.namespace());
            ws.plugins.manager.detail_page = Detail::Settings;
            ws.plugins.manager.all_projects = false;
            ws.plugin_refresh(w, cx);
            ensure!(matches!(
                ws.plugin_manager_view().rows()[0].target,
                Target::Scope
            ));
            ensure!(description(ws, cx).contains("Enter"));
            let edit = |ws: &mut Workspace,
                        bindings,
                        w: &mut Window,
                        cx: &mut Context<Workspace>|
             -> Result<()> {
                ws.execute_command(
                    "keymap.edit",
                    json!({"scope":"session", "bindings":bindings}),
                    Call::user(Source::Menu),
                    w,
                    cx,
                )
                .into_ready()
                .unwrap()?;
                Ok(())
            };
            edit(
                ws,
                json!([
                    {"modal":"plugins","mode":"browse","keys":"Enter","unbind":true}
                ]),
                w,
                cx,
            )?;
            let unbound = description(ws, cx);
            edit(
                ws,
                json!([
                    {"modal":"plugins","mode":"browse","keys":"Enter","unbind":true},
                    {"modal":"plugins","mode":"browse","keys":"F8","command":"plugins.activate"}
                ]),
                w,
                cx,
            )?;
            let scope = description(ws, cx);
            let compare = ws
                .plugins
                .rows()
                .iter()
                .position(|row| matches!(row.target, Target::Detail(Detail::Compare)))
                .context("comparison row")?;
            ws.plugins.manager.selection = compare;
            press(ws, "enter", w, cx)?;
            ensure!(ws.plugins.manager.detail_page == Detail::Settings);
            press(ws, "f8", w, cx)?;
            ensure!(ws.plugins.manager.detail_page == Detail::Compare);
            let label = description(ws, cx);
            ensure!(
                !unbound.is_empty()
                    && !unbound.contains("Enter")
                    && scope.contains("F8")
                    && !scope.contains("Enter")
                    && label.contains("F8")
                    && !label.contains("Enter"),
                "unbound scope: {unbound}, rebound scope: {scope}, comparison: {label}"
            );
            press(ws, "f8", w, cx)?;
            let view = ws.plugin_manager_view();
            let preview = view
                .comparison_preview()
                .context("local settings preview")?;
            let text = preview
                .lines(28, &ws.spacing)
                .iter()
                .map(|range| preview.line(range.clone()))
                .collect::<String>();
            ensure!(text.contains("literal Enter and F8 in a user setting"));
            Ok(())
        })?
    })
}
