//! Real native reference activation, deleted-file preview and local layout publication.

use super::*;

/// Reuse the installed guest in an isolated fixture, extending its history with a deletion.
pub(super) fn verify_reference_and_deleted_file(project: &std::path::Path, profile: &std::path::Path) -> Result<()> {
    let deleted = (0..2_000).map(|line| format!("fn deleted_{line}() {{}}\n")).collect::<String>();
    fs::write(project.join("deleted.rs"), &deleted)?;
    fixture_git(project, &["add", "deleted.rs"])?;
    fixture_git(project, &["commit", "-m", "add deletion fixture"])?;
    fixture_git(project, &["rm", "deleted.rs"])?;
    fixture_git(project, &["commit", "-m", "delete native fixture"])?;
    fixture_git(project, &["tag", "ui-publication-check"])?;
    fixture_git(project, &["update-ref", "refs/remotes/origin/main", "HEAD"])?;
    let deleted_commit = fs::read_to_string(project.join(".git/refs/heads/main"))?.trim().to_owned();
    run_native(project.to_path_buf(), options(project, profile)?, |_| {}, async move |window, app| {
        until(app, window, "navigation module ready", |workspace| Ok(workspace.plugins.view.modules.values().any(|state| *state == State::Ready))).await?;
        step(app, window, |workspace, native, cx| {
            workspace.plugins.session.as_ref().context("Session")?.send(Action::SetProjectExecution(workspace.projects.active().plugin_scope, true))?;
            for token in ["space", "g", "g"] { native_key(workspace, token, native, cx)?; }
            Ok(())
        })?;
        until(app, window, "updated cached reference rows", |workspace| Ok(workspace.plugins.surface.native().is_some_and(|panel|
            panel.frame().panes.iter().any(|pane| matches!(&pane.content, Content::List { rows, .. }
                if pane.id == "tags" && rows.iter().any(|row| row.id == "refs/tags/ui-publication-check")))))).await?;
        for (section, shortcut, selected, offset) in [
            ("tags", "1", "refs/tags/ui-publication-check", 0usize),
            ("remote", "3", "refs/remotes/origin/main", 1usize),
        ] {
            step(app, window, |workspace, native, cx| native_key(workspace, shortcut, native, cx))?;
            observe_publication(app, window, "reference region", |workspace| workspace.plugins.surface.native().is_some_and(|panel| panel.focus() == section && panel.frame().focus.as_deref() == Some(section))).await?;
            step(app, window, |workspace, native, cx| {
                native_key(workspace, "home", native, cx)?;
                for _ in 0..offset { native_key(workspace, "j", native, cx)?; }
                Ok(())
            })?;
            observe_list_selection(app, window, section, selected).await?;
            step(app, window, |workspace, native, cx| native_key(workspace, "enter", native, cx))?;
            observe_publication(app, window, "reference entered current history", |workspace| workspace.plugins.surface.native().is_some_and(|panel| panel.focus() == "history"
                // Retained rows intentionally remain visible during branch reconciliation,
                // whose temporary frame title differs until the new reference is accepted.
                && panel.frame_areas().iter().any(|(title, _)| title == "提交历史")
                && panel.frame().panes.iter().any(|pane| pane.id == "history" && matches!(&pane.content,
                    Content::List { rows, .. } if rows.first().is_some_and(|row| row.id == deleted_commit))))).await?;
            step(app, window, |workspace, native, cx| {
                native_key(workspace, "home", native, cx)?;
                native_key(workspace, "enter", native, cx)
            })?;
            observe_publication(app, window, "deleted file automatically previewed", |workspace| workspace.plugins.surface.native().is_some_and(|panel| {
                panel.focus() == "files" && panel.frame().panes.iter().any(|pane| matches!(&pane.content,
                    Content::Text { document } if pane.id == "old" && document.text == deleted))
                    && panel.frame().panes.iter().any(|pane| matches!(&pane.content,
                    Content::Text { document } if pane.id == "new" && document.path.as_deref() == Some("deleted.rs") && document.text.is_empty()))
            })).await?;
            step(app, window, |workspace, native, cx| native_key(workspace, "enter", native, cx))?;
            observe_publication(app, window, "deleted empty side entered", |workspace| workspace.plugins.surface.native().is_some_and(|panel| panel.focus() == "new")).await?;
            step(app, window, |workspace, native, cx| {
                let old_width = workspace.plugins.surface.native().unwrap().pane_area("new").unwrap().w;
                native_key(workspace, "ctrl-right", native, cx)?;
                ensure!(workspace.plugins.surface.native().unwrap().pane_area("new").unwrap().w != old_width, "Ctrl+Right must resize the focused diff");
                native_key(workspace, "alt-z", native, cx)?;
                native_key(workspace, "escape", native, cx)
            })?;
            observe_publication(app, window, "deleted diff returns to files", |workspace| workspace.plugins.surface.native().is_some_and(|panel| panel.focus() == "files")).await?;
            for expected in ["history", section] {
                step(app, window, |workspace, native, cx| native_key(workspace, "escape", native, cx))?;
                observe_publication(app, window, "reference return flow", |workspace| workspace.plugins.surface.native().is_some_and(|panel| panel.focus() == expected)).await?;
            }
            // Check and press in one app turn: a legacy reply can replace the accepted source
            // between two await points. Wait without sending input until that source is painted.
            for click_count in [1, 2] {
                let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
                loop {
                    let pressed = step(app, window, |workspace, native, cx| {
                        let surface_area = workspace.plugin_surface_area().context("surface bounds")?;
                        if !workspace.plugins.surface.native_hits_current(surface_area, workspace.metrics, cx) {
                            return Ok(false);
                        }
                        let area = workspace.plugins.surface.native().unwrap().pane_area(section).context("reference window")?;
                        let position = workspace.metrics.at(area.x as f32 + 5.5, area.y as f32 + offset as f32 + 1.5);
                        workspace.mouse_down(&MouseDownEvent { button:MouseButton::Left, position, click_count, ..Default::default() }, native, cx);
                        Ok(true)
                    })?;
                    if pressed { break; }
                    ensure!(std::time::Instant::now() < deadline, "reference {section} was not painted for click {click_count}");
                    app.background_executor().timer(std::time::Duration::from_millis(5)).await;
                }
            }
            observe_publication(app, window, "reference double click entered history", |workspace| workspace.plugins.surface.native().is_some_and(|panel| panel.focus() == "history")).await?;
            eprintln!("native navigation verified {section}: Enter/Esc, deleted file, fold, width, double click");
        }
        Ok(())
    })
}
