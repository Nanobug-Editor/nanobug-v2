//! Exercise the file manager's delayed view hints through native keyboard input.

use super::*;
use crate::grid::{render::MessageLevel, windows::manager::ManagerWindow};

/// A paused manager `z` sequence stays visible until its continuation or Escape.
#[test]
#[ignore = "requires the Windows DirectWrite and DirectX renderer"]
fn native_manager_z_hint_waits_for_the_next_key() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let project = temp.path().join("project");
    fs::create_dir(&project)?;
    for index in 0..80 {
        fs::write(
            project.join(format!("file-{index:02}.txt")),
            "manager hint\n",
        )?;
    }
    let options = Options::take(&mut vec!["--no-plugins".into()], temp.path())?;
    native_test::run_async(
        project,
        options,
        |workspace| workspace.projects.active_mut().focus_pane(Focus::Manager),
        async move |handle, app| {
            let _keep_temp = temp;
            app.update_window(handle.into(), |_, window, _| {
                window.resize(size(px(920.), px(580.)))
            })?;
            app.background_executor()
                .timer(Duration::from_millis(60))
                .await;
            handle.update(app, |workspace, window, cx| -> Result<()> {
                workspace.sync(window, cx);
                for key in ["4", "0", "j"] {
                    press(workspace, key, window, cx)?;
                }
                press_hidden(workspace, "z", window, cx)
            })??;
            wait_for_hint(handle, app).await?;
            app.background_executor()
                .timer(Duration::from_secs(1))
                .await;
            handle.update(app, |workspace, window, cx| -> Result<()> {
                ensure!(
                    workspace.sequence_hint_area().is_some(),
                    "manager z hint disappeared without another key"
                );
                ensure!(workspace.projects.active().focus == Focus::Manager);
                press(workspace, "t", window, cx)?;
                ensure!(
                    workspace.active_sequence_hint().is_none(),
                    "zt stayed pending"
                );
                ensure!(
                    workspace.sequence_hint_area().is_none(),
                    "zt hint stayed open"
                );
                let manager = workspace.projects.active().manager.as_ref().unwrap();
                ensure!(
                    manager.scroll().target() == manager.tree().selected,
                    "zt missed the top"
                );
                press_hidden(workspace, "z", window, cx)
            })??;
            wait_for_hint(handle, app).await?;
            handle.update(app, |workspace, window, cx| -> Result<()> {
                press(workspace, "b", window, cx)?;
                let height = ManagerWindow::body(workspace.layout.tree).h;
                let manager = workspace.projects.active().manager.as_ref().unwrap();
                ensure!(
                    manager.scroll().target() == manager.tree().selected - (height - 1),
                    "zb missed the bottom"
                );
                ensure!(
                    workspace.sequence_hint_area().is_none(),
                    "zb hint stayed open"
                );
                press_hidden(workspace, "z", window, cx)?;
                press(workspace, "z", window, cx)?;
                let manager = workspace.projects.active().manager.as_ref().unwrap();
                ensure!(
                    manager.scroll().target() == manager.tree().selected - (height - 1) / 2,
                    "zz missed the center"
                );
                Ok(())
            })??;
            app.background_executor().timer(HINT_SETTLE).await;
            handle.update(app, |workspace, window, cx| -> Result<()> {
                ensure!(
                    workspace.sequence_hint_area().is_none(),
                    "a quick zz reopened the hint"
                );
                press_hidden(workspace, "z", window, cx)
            })??;
            wait_for_hint(handle, app).await?;
            handle.update(app, |workspace, window, cx| -> Result<()> {
                press(workspace, "escape", window, cx)?;
                ensure!(
                    workspace.active_sequence_hint().is_none(),
                    "Escape kept z pending"
                );
                ensure!(
                    workspace.sequence_hint_area().is_none(),
                    "Escape kept the hint open"
                );
                Ok(())
            })??;
            Ok(())
        },
    )
}

/// Waiting on `z` cannot undo a paste; only explicit Vim-style keys replay filesystem history.
#[test]
#[ignore = "requires the Windows DirectWrite and DirectX renderer"]
fn native_manager_undo_redo_use_vim_keys() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let project = temp.path().join("project");
    fs::create_dir(&project)?;
    let project = fs::canonicalize(project)?;
    let source = project.join("source.txt");
    let destination = project.join("destination");
    let pasted = destination.join("source.txt");
    fs::create_dir_all(&destination)?;
    fs::write(&source, "paste fixture\n")?;
    let options = Options::take(&mut vec!["--no-plugins".into()], temp.path())?;
    native_test::run_async(
        project,
        options,
        |workspace| workspace.projects.active_mut().focus_pane(Focus::Manager),
        async move |handle, app| {
            let _keep_temp = temp;
            app.update_window(handle.into(), |_, window, _| {
                window.resize(size(px(920.), px(580.)))
            })?;
            app.background_executor()
                .timer(Duration::from_millis(60))
                .await;
            handle.update(app, |workspace, window, cx| -> Result<()> {
                workspace.sync(window, cx);
                ensure!(
                    workspace
                        .projects
                        .active_mut()
                        .manager
                        .as_mut()
                        .unwrap()
                        .select_path(&source)
                );
                press(workspace, "s", window, cx)?;
                press(workspace, "c", window, cx)?;
                ensure!(
                    workspace
                        .projects
                        .active_mut()
                        .manager
                        .as_mut()
                        .unwrap()
                        .select_path(&destination)
                );
                press(workspace, "v", window, cx)?;
                ensure!(fs::read_to_string(&pasted)? == "paste fixture\n");
                press_hidden(workspace, "z", window, cx)
            })??;
            wait_for_hint(handle, app).await?;
            app.background_executor()
                .timer(Duration::from_secs(1))
                .await;
            handle.update(app, |workspace, window, cx| -> Result<()> {
                ensure!(pasted.exists(), "waiting on z unexpectedly undid the paste");
                ensure!(workspace.sequence_hint_area().is_some());
                press(workspace, "e", window, cx)?;
                ensure!(workspace.active_sequence_hint().is_none());
                ensure!(pasted.exists(), "an unknown z continuation undid the paste");
                workspace.key_down(
                    &KeyDownEvent {
                        keystroke: Keystroke::parse("u")?,
                        is_held: true,
                        prefer_character_input: false,
                    },
                    window,
                    cx,
                );
                ensure!(pasted.exists(), "a held u repeated a filesystem action");
                press(workspace, "u", window, cx)?;
                ensure!(!pasted.exists(), "u did not undo the paste");
                ensure!(workspace.notifications.latest().is_some_and(|toast| {
                    toast.matches_message(
                        MessageLevel::Info,
                        nanobug::i18n::text("manager.paste_undone"),
                    )
                }));
                for key in ["r", "shift-z", "ctrl-shift-r"] {
                    press(workspace, key, window, cx)?;
                    ensure!(!pasted.exists(), "{key} unexpectedly redid the paste");
                }
                workspace.key_down(
                    &KeyDownEvent {
                        keystroke: Keystroke::parse("ctrl-r")?,
                        is_held: true,
                        prefer_character_input: false,
                    },
                    window,
                    cx,
                );
                ensure!(
                    !pasted.exists(),
                    "a held Ctrl+r repeated a filesystem action"
                );
                press(workspace, "ctrl-r", window, cx)?;
                ensure!(
                    fs::read_to_string(&pasted)? == "paste fixture\n",
                    "Ctrl+r did not redo the paste"
                );
                ensure!(workspace.notifications.latest().is_some_and(|toast| {
                    toast.matches_message(
                        MessageLevel::Info,
                        nanobug::i18n::text("manager.paste_redone"),
                    )
                }));
                ensure!(fs::read_to_string(&source)? == "paste fixture\n");
                ensure!(workspace.sequence_hint_area().is_none());
                Ok(())
            })??;
            Ok(())
        },
    )
}
