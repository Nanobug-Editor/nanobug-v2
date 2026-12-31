//! Focus commands only enter project history when they change pane visibility.
use super::*;

fn invoke(
    ws: &mut Workspace,
    id: &str,
    args: serde_json::Value,
    w: &mut Window,
    cx: &mut Context<Workspace>,
) -> nanobug::commands::CommandResult<()> {
    ws.execute_command(id, args, Call::user(Source::Direct), w, cx)
        .into_ready()
        .expect("synchronous workspace command")
        .map(drop)
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_activity_reveals_the_tree_once_per_layout_change() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            for stroke in ["ctrl-w", "v", "space", "e"] {
                key(ws, stroke, false, w, cx)?;
            }
            ensure!(ws.projects.active().split_count() == 2);
            ensure!(ws.projects.active().hidden_pane == Some(Focus::Manager));
            for click in [false, true] {
                if click {
                    ws.click_activity_for_test(0, w, cx)?;
                } else {
                    key(ws, "alt-e", false, w, cx)?;
                }
                ensure!(ws.projects.active().hidden_pane.is_none());
                ensure!(ws.projects.active().focus == Focus::Manager);
                ws.click_activity_for_test(0, w, cx)?;
                invoke(ws, "workspace.undo_layout", json!({}), w, cx)?;
                ensure!(ws.projects.active().hidden_pane == Some(Focus::Manager));
                ensure!(ws.projects.active().focus == Focus::Editor);
            }
            invoke(ws, "workspace.undo_layout", json!({}), w, cx)?;
            ensure!(ws.projects.active().hidden_pane.is_none());
            invoke(ws, "workspace.undo_layout", json!({}), w, cx)?;
            ensure!(ws.projects.active().split_count() == 1);
            key(ws, "alt-e", false, w, cx)?;
            ensure!(ws.projects.active().focus == Focus::Manager);
            invoke(ws, "workspace.redo_layout", json!({}), w, cx)?;
            ensure!(ws.projects.active().split_count() == 2);
            invoke(ws, "workspace.redo_layout", json!({}), w, cx)?;
            ensure!(ws.projects.active().hidden_pane == Some(Focus::Manager));
            invoke(ws, "workspace.redo_layout", json!({}), w, cx)?;
            ensure!(ws.projects.active().hidden_pane.is_none());
            ensure!(ws.projects.active().focus == Focus::Manager);
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_workspace_focus_restores_hidden_panes_in_their_own_project() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            let first = ws.projects.active().root.clone();
            let other = first.with_file_name("other");
            fs::create_dir(&other)?;
            for stroke in ["ctrl-w", "v", "space", "e"] {
                key(ws, stroke, false, w, cx)?;
            }
            ensure!(ws.projects.active().hidden_pane == Some(Focus::Manager));
            invoke(
                ws,
                "workspace.focus",
                json!({"direction":"explorer"}),
                w,
                cx,
            )?;
            ensure!(ws.projects.active().focus == Focus::Manager);
            ensure!(ws.projects.active().hidden_pane.is_none());
            key(ws, "/", false, w, cx)?;
            ensure!(ws.shortcut_modal() == Some("explorer_filter"));
            ws.click_activity_for_test(0, w, cx)?;
            key(ws, "alt-e", false, w, cx)?;
            ensure!(ws.shortcut_modal() == Some("explorer_filter"));
            ensure!(
                invoke(ws, "explorer.toggle", json!({}), w, cx)
                    .is_err_and(|e| e.code == "activity_unavailable")
            );
            ensure!(
                invoke(ws, "workspace.undo_layout", json!({}), w, cx)
                    .is_err_and(|e| e.code == "inactive_focus")
            );
            key(ws, "escape", false, w, cx)?;
            ensure!(ws.shortcut_modal().is_none());
            invoke(ws, "workspace.undo_layout", json!({}), w, cx)?;
            ensure!(ws.projects.active().hidden_pane == Some(Focus::Manager));

            invoke(ws, "project.open", json!({"path":other}), w, cx)?;
            ensure!(ws.projects.active().root == other);
            ensure!(
                invoke(ws, "workspace.redo_layout", json!({}), w, cx)
                    .is_err_and(|e| e.code == "empty_history")
            );
            invoke(
                ws,
                "workspace.close_window",
                json!({"target":"editor"}),
                w,
                cx,
            )?;
            ensure!(ws.projects.active().hidden_pane == Some(Focus::Editor));
            key(ws, "ctrl-l", false, w, cx)?;
            ensure!(ws.projects.active().focus == Focus::Editor);
            ensure!(ws.projects.active().hidden_pane.is_none());

            invoke(ws, "project.select", json!({"index":0}), w, cx)?;
            ensure!(ws.projects.active().root == first);
            ensure!(ws.projects.active().hidden_pane == Some(Focus::Manager));
            invoke(ws, "workspace.redo_layout", json!({}), w, cx)?;
            ensure!(ws.projects.active().hidden_pane.is_none());
            ensure!(ws.projects.active().focus == Focus::Manager);
            ensure!(ws.projects.active().split_count() == 2);
            invoke(ws, "project.select", json!({"index":1}), w, cx)?;
            ensure!(ws.projects.active().root == other);
            invoke(ws, "workspace.undo_layout", json!({}), w, cx)?;
            ensure!(ws.projects.active().hidden_pane == Some(Focus::Editor));
            invoke(ws, "workspace.redo_layout", json!({}), w, cx)?;
            ensure!(ws.projects.active().hidden_pane.is_none());
            ensure!(ws.projects.active().focus == Focus::Editor);
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_focus_changes_that_end_zoom_are_undoable() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            let source = ws.projects.active().active_editor_id();
            fs::write(ws.projects.active().root.join("preview.txt"), "preview")?;
            invoke(ws, "preview.open", json!({"path":"preview.txt"}), w, cx)?;
            let preview = ws.projects.active().preview_pane().unwrap();
            invoke(ws, "workspace.zoom", json!({}), w, cx)?;
            ensure!(ws.projects.active().editor_zoomed());
            for (id, args) in [
                ("preview.focus", json!({})),
                ("workspace.focus", json!({"pane":preview})),
                ("explorer.focus", json!({})),
            ] {
                invoke(ws, id, args, w, cx)?;
                ensure!(!ws.projects.active().editor_zoomed(), "{id}");
                invoke(ws, "workspace.undo_layout", json!({}), w, cx)?;
                let project = ws.projects.active();
                ensure!(
                    project.editor_zoomed() && project.focus == Focus::Editor,
                    "{id}"
                );
                ensure!(project.active_editor_id() == source, "{id}");
            }
            invoke(ws, "workspace.focus", json!({"pane":source}), w, cx)?;
            invoke(ws, "workspace.redo_layout", json!({}), w, cx)?;
            ensure!(!ws.projects.active().editor_zoomed());
            ensure!(ws.projects.active().focus == Focus::Manager);
            Ok(())
        })?
    })
}
