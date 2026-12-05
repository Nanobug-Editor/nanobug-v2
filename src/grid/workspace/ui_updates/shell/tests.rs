//! Native coordination: one presented shell and no stale caption action after an owner change.
use super::*;
use crate::grid::workspace::{native_test, tabs::CaptionTarget};
use anyhow::{Context as _, Result, ensure};
use gpui::{AppContext, KeyDownEvent, Keystroke, px, size};
use nanobug::plugins::session::Options;
use std::{fs, time::Duration};

#[test]
#[ignore = "requires Windows DirectWrite and DirectX"]
fn native_shell_publication_keeps_projects_focus_footer_and_actions_together() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let first = temp.path().join("甲");
    let other = temp.path().join("乙");
    fs::create_dir(&first)?;
    fs::create_dir(&other)?;
    fs::write(first.join("README.md"), "first\n")?;
    fs::write(other.join("README.md"), "second\n")?;
    let options = Options::take(
        &mut vec![
            "--no-plugins".into(),
            "--plugin-profile".into(),
            temp.path().join("profile").into_os_string(),
        ],
        temp.path(),
    )?;
    native_test::run_async(
        first,
        options,
        move |ws| {
            ws.projects.add(other, None);
        },
        async move |handle, app| {
            let _keep = temp;
            app.update_window(handle.into(), |_, window, _| {
                window.resize(size(px(1100.), px(700.)))
            })?;
            app.background_executor()
                .timer(Duration::from_millis(50))
                .await;
            app.update(|app| handle.update(app, |ws, window, cx| ws.sync(window, cx)))?;
            app.update_window(handle.into(), |_, window, cx| window.draw(cx).clear(cx))?;
            let original = app.update(|app| {
                handle.update(app, |ws, window, cx| -> Result<_> {
                    let shown = ws
                        .shell_publication
                        .view
                        .displayed()
                        .context("first shell was never painted")?;
                    ensure!(shown.stamp == ws.shell_stamp());
                    ensure!(shown.matches_layers(cx));
                    let original = shown.stamp;
                    let point = ws
                        .tabs
                        .click_targets(ws.tab_metrics())
                        .find(|(t, _)| *t == CaptionTarget::Project(1))
                        .context("second tab target")?
                        .1
                        .center();
                    let pressed = ws.caption_tab_press(point).context("caption press")?;
                    // A focus move invalidates a delayed pointer action, even though tab order is unchanged.
                    ws.projects.active_mut().focus_pane(Focus::Editor);
                    if original.focus == Some(Focus::Editor) {
                        ws.projects.active_mut().focus_pane(Focus::Manager);
                    }
                    ensure!(!ws.shell_action_is_current(&original));
                    ws.finish_caption_tab_click(pressed, point, window, cx);
                    ensure!(
                        ws.projects.selected == 0,
                        "stale caption action switched the project"
                    );
                    ws.activate_project_tab(1, window, cx);
                    ensure!(!ws.shell_action_is_current(&original));
                    Ok(original)
                })
            })??;
            app.update_window(handle.into(), |_, window, cx| window.draw(cx).clear(cx))?;
            app.update(|app| {
                handle.update(app, |ws, window, cx| -> Result<()> {
                    let shown = ws
                        .shell_publication
                        .view
                        .displayed()
                        .context("second shell")?;
                    ensure!(
                        shown.stamp == ws.shell_stamp() && shown.stamp.project != original.project
                    );
                    ensure!(shown.matches_layers(cx));
                    let before = ws.projects.active().sidebar;
                    ws.key_down(
                        &KeyDownEvent {
                            keystroke: Keystroke::parse("ctrl-right")?,
                            is_held: false,
                            prefer_character_input: false,
                        },
                        window,
                        cx,
                    );
                    let width = ws.projects.active().sidebar;
                    ensure!(width != before, "resize must change preference");
                    ws.sync(window, cx);
                    ensure!(ws.projects.active().sidebar == width);
                    ws.activate_project_tab(0, window, cx);
                    ws.activate_project_tab(1, window, cx);
                    ensure!(
                        ws.projects.active().sidebar == width,
                        "returning to a project lost width"
                    );
                    ensure!(
                        !ws.shell_action_is_current(&original),
                        "ABA activation reused a stale action"
                    );
                    Ok(())
                })
            })??;
            app.update_window(handle.into(), |_, window, cx| {
                window.draw(cx).clear(cx);
                window.render_to_image()
            })??;
            Ok(())
        },
    )
}
