//! Drive fullscreen through native keyboard dispatch, including terminal and comparison owners.

use super::super::native_test;
use super::*;
use anyhow::{Result, ensure};
use gpui::{AppContext, KeyDownEvent, Keystroke, px, size};
use nanobug::plugins::session::Options;
use std::{fs, time::Duration};

/// Send a distinct physical `key` through the workspace's public native input route.
fn press(
    workspace: &mut Workspace,
    key: &'static str,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> Result<()> {
    workspace.key_down(
        &KeyDownEvent {
            keystroke: Keystroke::parse(key)?,
            is_held: false,
            prefer_character_input: false,
        },
        window,
        cx,
    );
    Ok(())
}

/// Wait for the asynchronous platform toggle and its resulting viewport update.
async fn wait_screen(
    handle: gpui::WindowHandle<Workspace>,
    app: &mut gpui::AsyncApp,
    enabled: bool,
) -> Result<()> {
    let deadline = std::time::Instant::now() + Duration::from_secs(4);
    loop {
        if app.update_window(handle.into(), |_, window, _| window.is_fullscreen())? == enabled {
            break;
        }
        ensure!(
            std::time::Instant::now() < deadline,
            "native fullscreen toggle did not settle"
        );
        app.background_executor()
            .timer(Duration::from_millis(20))
            .await;
    }
    app.background_executor()
        .timer(Duration::from_millis(100))
        .await;
    Ok(())
}

/// Both shortcuts preserve buffers/splits, work in insert mode and restore native dimensions.
#[test]
#[ignore = "requires Windows DirectWrite and DirectX"]
fn native_editor_and_terminal_fullscreen_restore_layout() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let project = temp.path().join("project");
    fs::create_dir(&project)?;
    fs::write(project.join("source.txt"), "original text\n")?;
    let options = Options::take(&mut vec!["--no-plugins".into()], temp.path())?;
    native_test::run_async_visible(
        project,
        options,
        |_| {},
        async move |handle, app| {
            let _keep_temp = temp;
            app.update_window(handle.into(), |_, window, _| {
                window.resize(size(px(920.), px(580.)))
            })?;
            app.background_executor()
                .timer(Duration::from_millis(100))
                .await;
            let (before, client) = handle.update(app, |workspace, window, cx| -> Result<_> {
                workspace.sync(window, cx);
                press(workspace, "ctrl-w", window, cx)?;
                press(workspace, "v", window, cx)?;
                let before = (workspace.layout.tree, workspace.editor_rects());
                ensure!(before.1.len() == 2);
                press(workspace, "i", window, cx)?;
                use nanobug::commands::{Call, Source};
                let direct = workspace.execute_command(
                    "workspace.toggle_fullscreen",
                    serde_json::json!({}),
                    Call::user(Source::Palette),
                    window,
                    cx,
                );
                ensure!(direct.into_ready().unwrap()? == true);
                ensure!(workspace.fullscreen_editor().is_some() && !workspace.screen_fullscreen());
                workspace.key_down(
                    &KeyDownEvent {
                        keystroke: Keystroke::parse("alt-f")?,
                        is_held: true,
                        prefer_character_input: false,
                    },
                    window,
                    cx,
                );
                ensure!(
                    workspace.fullscreen_editor().is_some(),
                    "held assignment toggled twice"
                );
                press(workspace, "alt-f", window, cx)?;
                ensure!(workspace.fullscreen_editor().is_none());
                press(workspace, "alt-f", window, cx)?;
                ensure!(workspace.fullscreen_editor().is_some());
                ensure!(workspace.layout.tree.w == 0 && workspace.editor_rects().len() == 1);
                ensure!(
                    workspace.active_editor_area()
                        == workspace
                            .layout
                            .visible_region(workspace.layout.pane_area())
                );
                ensure!(!workspace.screen_fullscreen() && !window.is_fullscreen());
                ensure!(workspace.projects.active().editor.vim().mode.is_insert());
                press(workspace, "alt-f", window, cx)?;
                ensure!(workspace.layout.tree == before.0 && workspace.editor_rects() == before.1);
                let client = window.viewport_size();
                press(workspace, "alt-shift-f", window, cx)?;
                ensure!(workspace.screen_fullscreen() && !workspace.show_workspace_footer());
                Ok((before, client))
            })??;
            wait_screen(handle, app, true).await?;
            handle.update(app, |workspace, window, cx| -> Result<()> {
                workspace.sync(window, cx);
                ensure!(workspace.layout.pane_area().y == 0);
                ensure!(workspace.layout.pane_area().h == workspace.layout.rows);
                ensure!(workspace.native_caption_height() == px(0.));
                press(workspace, "alt-shift-f", window, cx)
            })??;
            wait_screen(handle, app, false).await?;
            handle.update(app, |workspace, window, cx| -> Result<()> {
                workspace.sync(window, cx);
                ensure!(
                    window.viewport_size() == client,
                    "native window bounds were not restored"
                );
                ensure!(workspace.layout.tree == before.0 && workspace.editor_rects() == before.1);
                press(workspace, "escape", window, cx)?;
                press(workspace, "ctrl-/", window, cx)?;
                ensure!(
                    workspace.projects.active().editor.terminal().is_some(),
                    "terminal panel not opened"
                );
                let panes = workspace.editor_rects();
                press(workspace, "alt-f", window, cx)?;
                ensure!(
                    workspace.fullscreen_editor().is_some() && workspace.editor_rects().len() == 1
                );
                ensure!(workspace.projects.active().editor.terminal().is_some());
                let editor = &workspace.projects.active().editor;
                let terminal = editor.terminal().unwrap();
                let body = editor.text_area(workspace.active_editor_area());
                ensure!(
                    terminal.accepts_text(),
                    "fullscreen left terminal input mode"
                );
                ensure!(
                    !terminal.resize(body.w, body.h),
                    "PTY dimensions did not follow fullscreen"
                );
                press(workspace, "alt-f", window, cx)?;
                ensure!(
                    workspace.editor_rects() == panes,
                    "terminal split proportions changed"
                );
                // Exercise pending OS requests without allowing the event loop to settle between keys.
                for key in [
                    "alt-f",
                    "alt-shift-f",
                    "alt-f",
                    "alt-shift-f",
                    "alt-shift-f",
                ] {
                    press(workspace, key, window, cx)?;
                }
                ensure!(workspace.fullscreen.is_none());
                Ok(())
            })??;
            wait_screen(handle, app, false).await?;
            handle.update(app, |workspace, window, cx| {
                press(workspace, "alt-shift-f", window, cx)
            })??;
            wait_screen(handle, app, true).await?;
            handle.update(app, |workspace, window, cx| -> Result<()> {
                workspace.sync(window, cx);
                ensure!(workspace.screen_fullscreen());
                ensure!(
                    workspace
                        .projects
                        .active()
                        .editor
                        .terminal()
                        .unwrap()
                        .accepts_text()
                );
                press(workspace, "alt-shift-f", window, cx)
            })??;
            wait_screen(handle, app, false).await?;
            Ok(())
        },
    )
}
