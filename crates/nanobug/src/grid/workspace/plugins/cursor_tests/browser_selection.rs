//! Exercise selection against the rows published for the native manager.
use super::{Result, click_manager, ensure, manager_list_view, press, run_workspace};
use nanobug::commands::{Call, Source};
use serde_json::json;
use std::sync::Arc;

#[test]
#[ignore = "uses an isolated native Windows workspace"]
fn native_browser_selection_prefers_the_clicked_row_after_reordering() -> Result<()> {
    run_workspace(async |handle, app| {
        handle.update(app, |ws, window, cx| -> Result<()> {
            let mut view = manager_list_view()?;
            let first = view.installed[0].release.manifest.identity().namespace();
            let next = view.installed[1].release.manifest.identity().namespace();
            ws.plugins.view = Arc::new(view.clone());
            ws.plugins.open = true;
            ws.sync(window, cx);
            let selected = |ws: &super::Workspace| ws.plugin_manager_view().browser_namespace();
            ensure!(selected(ws).as_ref() == Some(&first));

            // A new publication keeps the previous package until an explicit click supersedes it.
            Arc::make_mut(&mut view.installed).swap(0, 1);
            ws.plugins.view = Arc::new(view);
            let manager = ws.plugin_manager_view();
            let entries = manager.plugin_list_layout(ws.plugin_manager_area()).entries;
            ensure!(manager.source_rows()[0].label == "Vue");
            ensure!(selected(ws).as_ref() == Some(&first));
            click_manager(ws, (entries.x, entries.y), 1, window, cx)?;
            ensure!(
                selected(ws).as_ref() == Some(&next),
                "the previous selection overrode the click on the new first row"
            );
            click_manager(ws, (entries.x, entries.y), 2, window, cx)?;
            ensure!(ws.plugins.manager.detail.as_ref() == Some(&next));
            press(ws, "q", window, cx)?;
            ensure!(ws.plugins.manager.detail.is_none() && selected(ws).as_ref() == Some(&next));
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses an isolated native Windows workspace"]
fn native_browser_selection_tracks_last_filtered_row_and_rejects_empty_results() -> Result<()> {
    run_workspace(async |handle, app| {
        handle.update(app, |ws, window, cx| -> Result<()> {
            let view = manager_list_view()?;
            let last = view.installed[29].release.manifest.identity().namespace();
            ws.plugins.view = Arc::new(view);
            ws.plugins.open = true;
            ws.sync(window, cx);
            press(ws, "/", window, cx)?;
            ensure!(ws.plugin_commit("Plugin", window, cx));
            press(ws, "enter", window, cx)?;
            press(ws, "end", window, cx)?;
            let manager = ws.plugin_manager_view();
            ensure!(manager.source_rows().len() == 27);
            ensure!(manager.browser_namespace().as_ref() == Some(&last));
            let entries = manager.plugin_list_layout(ws.plugin_manager_area()).entries;
            click_manager(ws, (entries.x, entries.y + entries.h - 1), 2, window, cx)?;
            ensure!(ws.plugins.manager.detail.as_ref() == Some(&last));
            press(ws, "q", window, cx)?;
            press(ws, "/", window, cx)?;
            ensure!(ws.plugin_commit("no-such-name", window, cx));
            press(ws, "enter", window, cx)?;
            ensure!(ws.plugin_manager_view().source_rows().is_empty());
            let unavailable = ws.execute_command(
                "plugins.select",
                json!({"pane":"source","index":0}),
                Call::user(Source::Pointer),
                window,
                cx,
            );
            ensure!(unavailable.into_ready().unwrap().is_err());
            click_manager(ws, (entries.x, entries.y), 2, window, cx)?;
            ensure!(ws.plugins.manager.detail.is_none());
            ensure!(ws.plugin_manager_view().browser_namespace().is_none());
            press(ws, "escape", window, cx)?;
            ensure!(ws.plugins.open && ws.plugin_manager_view().source_rows().len() == 30);
            Ok(())
        })?
    })
}
