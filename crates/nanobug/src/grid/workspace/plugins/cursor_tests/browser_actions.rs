//! Verify the live package buttons against the labels retained for the same row.
use super::{Context, Result, Workspace, ensure, manager_list_view, press, run_workspace};
use crate::grid::windows::plugin_manager::{BrowserAction, BrowserHit, Detail};
use nanobug::commands::{Call, Source};
use serde_json::json;
use std::sync::Arc;

#[test]
#[ignore = "uses an isolated native Windows workspace"]
fn native_browser_actions_keep_rebound_keys_on_full_and_compact_buttons() -> Result<()> {
    run_workspace(async |handle, app| {
        handle.update(app, |ws, window, cx| -> Result<()> {
            ws.plugins.view = Arc::new(manager_list_view()?);
            ws.plugins.open = true;
            ws.sync(window, cx);
            let bindings = [
                ("plugins.choose_zip", "F1"),
                ("plugins.commands", "F2"),
                ("plugins.settings", "F3"),
                ("plugins.enable", "F4"),
                ("plugins.disable", "F5"),
                ("plugins.retry", "F6"),
                ("plugins.uninstall", "F7"),
                ("plugins.install", "F8"),
                ("plugins.update", "F9"),
            ]
            .map(|(command, keys)| {
                json!({"keys":keys,"command":command,"modal":"plugins","primary":true})
            });
            ws.execute_command(
                "keymap.edit",
                json!({"scope":"session", "bindings": bindings}),
                Call::user(Source::Menu),
                window,
                cx,
            )
            .into_ready()
            .unwrap()?;
            check_actions(ws, cx, &["F3", "F5", "F6", "F7"])?;
            press(ws, "f3", window, cx)?;
            ensure!(ws.plugins.manager.detail_page == Detail::Settings);
            press(ws, "q", window, cx)?;
            ensure!(ws.plugins.manager.detail_page == Detail::Overview);
            press(ws, "q", window, cx)?;
            ensure!(ws.plugins.manager.detail.is_none() && ws.plugins.open);
            press(ws, "j", window, cx)?;
            check_actions(ws, cx, &["F3", "F4", "F6", "F7"])?;
            press(ws, "2", window, cx)?;
            check_actions(ws, cx, &["F9"])?;
            let mut catalog = manager_list_view()?;
            catalog.installed = Default::default();
            ws.plugins.view = Arc::new(catalog);
            ws.sync(window, cx);
            check_actions(ws, cx, &["F8"])?;
            Ok(())
        })?
    })
}

fn check_actions(ws: &Workspace, cx: &mut Context<Workspace>, expected: &[&str]) -> Result<()> {
    for width in [66, 260] {
        let mut area = ws.plugin_manager_area();
        area.w = width;
        let view = ws.plugin_manager_view();
        let layout = view.plugin_list_layout(area);
        let (frame, _) = view.manager_frame(area);
        ws.plugins
            .panel
            .update(cx, |panel, cx| panel.set(frame, cx));
        for (y, keys) in [
            (layout.action_area().y, &["F2", "F1"][..]),
            (layout.summary.y + 1, expected),
        ] {
            let labels = ws.plugins.panel.read(cx).row_labels(y);
            let actual = labels
                .iter()
                .filter(|label| label.starts_with('F') && label.len() == 2)
                .collect::<Vec<_>>();
            ensure!(
                actual == keys,
                "width {width}, expected {keys:?} at row {y}, got {labels:?}"
            );
        }
        let row = layout.action_area();
        let mut hits = (row.x..row.x + row.w)
            .filter_map(|x| match view.browser_hit(area, x, row.y, row.y as f32) {
                Some(BrowserHit::Action(action)) => Some(action),
                _ => None,
            })
            .collect::<Vec<_>>();
        hits.dedup();
        ensure!(hits == [BrowserAction::Commands, BrowserAction::Zip]);
    }
    Ok(())
}
