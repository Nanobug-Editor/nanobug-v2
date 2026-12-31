//! Fullscreen comparisons through the plugin-owned native publication and keyboard paths.

use super::*;
use crate::grid::workspace::native_test;
use anyhow::{Result, ensure};
use gpui::{AppContext, Keystroke, px, size};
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

/// Publish a comparison through the same retained native surface used by plugins.
fn attach_comparison(
    workspace: &mut Workspace,
    columns: usize,
    focus: &str,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) {
    use nanobug::plugins::session;
    use nanobug_plugin_sdk::{
        GridSurface, Instance,
        comparison::{ComparisonFooter, ComparisonPane, three_way, two_way},
        panel::{Axis, Content, Layout, LayoutItem, Pane, Panel, Size, TextDocument},
    };
    use std::{collections::BTreeMap, sync::Arc};
    let pane = |id: &str, text: &str| {
        ComparisonPane::new(
            id,
            id,
            TextDocument {
                id: id.into(),
                text: text.into(),
                ..Default::default()
            },
        )
    };
    let old = "first line\nold value\nlast line\n";
    let new = "first line\nnew value\nlast line\n";
    let view = if columns == 2 {
        two_way(
            pane("left", new),
            pane("right", old),
            &nanobug_comparison::compare(old, new).rows,
            "comparison",
        )
    } else {
        let mut result = pane("result", new);
        result.footer = Some(ComparisonFooter {
            id: "actions".into(),
            rows: 1,
            items: vec![nanobug_plugin_sdk::panel::MenuItem {
                label: "Keep result".into(),
                action: "keep".into(),
                argument: serde_json::Value::Null,
                disabled: false,
            }],
            bindings: Vec::new(),
        });
        three_way(pane("left", new), result, pane("right", old), "comparison")
    };
    let mut panes = view.panes;
    panes.push(Pane {
        id: "sidebar".into(),
        title: "Other window".into(),
        content: Content::Text {
            document: TextDocument {
                id: "sidebar".into(),
                text: "unrelated content".into(),
                ..Default::default()
            }
            .into(),
        },
        on_focus: None,
        bindings: Vec::new(),
    });
    let frame = Panel {
        id: format!("comparison-{columns}"),
        focus: Some(focus.into()),
        panes,
        layout: Layout::Split {
            axis: Axis::Horizontal,
            children: vec![
                LayoutItem {
                    size: Size::Fixed(18),
                    node: Layout::Pane {
                        id: "sidebar".into(),
                    },
                },
                LayoutItem {
                    size: Size::Flex(1),
                    node: view.layout,
                },
            ],
        },
        ..Default::default()
    };
    let project = workspace.projects.active().plugin_scope;
    let key = session::Key {
        namespace: "fullscreen-test".into(),
        instance: Instance {
            project,
            module: "panel".into(),
        },
    };
    let surface = session::Surface {
        publication: None,
        generation: 1,
        revision: columns as u64,
        frame: Arc::new(GridSurface {
            panel: Some(frame),
            ..Default::default()
        }),
        drawing: None,
        draft: String::new(),
    };
    workspace.plugins.view = Arc::new(session::View {
        surfaces: BTreeMap::from([(key.clone(), surface.clone())]),
        ..Default::default()
    });
    workspace.plugins.active = Some(project);
    workspace.plugins.surface.attach(key, &surface, true);
    workspace.sync(window, cx);
}

#[test]
#[ignore = "uses native offscreen Windows workspace"]
fn native_comparison_without_a_session_refuses_focus_and_edits() -> Result<()> {
    use gpui::EntityInputHandler;
    use nanobug::commands::{Call, Source};
    let temp = tempfile::tempdir()?;
    let project = temp.path().join("project");
    fs::create_dir(&project)?;
    fs::write(project.join("README.md"), "source")?;
    let options = Options::take(
        &mut vec![
            "--no-plugins".into(),
            "--plugin-profile".into(),
            temp.path().join("profile").into_os_string(),
        ],
        temp.path(),
    )?;
    native_test::run_async(
        project,
        options,
        |ws| ws.plugins.options = None,
        async move |handle, app| {
            native_test::prepare_project_layout(handle, app).await?;
            handle.update(app, |ws, window, cx| -> Result<()> {
                attach_comparison(ws, 3, "result", window, cx);
                let text = |ws: &Workspace| {
                    ws.native_overlay()
                        .unwrap()
                        .editor()
                        .unwrap()
                        .vim()
                        .doc
                        .text
                        .clone()
                };
                ensure!(ws.native_overlay().unwrap().focus() == "result");
                let focus = ws.execute_command(
                    "panel.focus_right",
                    serde_json::json!({}),
                    Call::user(Source::Keyboard),
                    window,
                    cx,
                );
                ensure!(focus.into_ready().unwrap().is_err());
                ensure!(ws.native_overlay().unwrap().focus() == "result");
                ws.execute_command(
                    "keymap.set_vim",
                    serde_json::json!({"enabled":false}),
                    Call::user(Source::Menu),
                    window,
                    cx,
                )
                .into_ready()
                .unwrap()?;
                let original = text(ws);
                press(ws, "ctrl-a", window, cx)?;
                press(ws, "delete", window, cx)?;
                ws.replace_text_in_range(None, "stale", window, cx);
                ensure!(text(ws) == original);
                ensure!(ws.projects.active().editor.vim().doc.text == "source");
                Ok(())
            })?
        },
    )
}

/// Native comparison keys expand both/all three panes, preserve controls and restore the surrounding view.
#[test]
#[ignore = "requires Windows DirectWrite and DirectX"]
fn native_comparison_group_fullscreen_preserves_columns_and_input() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let project = temp.path().join("project");
    fs::create_dir(&project)?;
    let options = Options::take(&mut vec!["--no-plugins".into()], temp.path())?;
    native_test::run_async_visible(
        project,
        options,
        |workspace| workspace.plugins.options = None,
        async move |handle, app| {
            let _keep_temp = temp;
            app.update_window(handle.into(), |_, window, _| {
                window.resize(size(px(1100.), px(650.)))
            })?;
            app.background_executor()
                .timer(Duration::from_millis(100))
                .await;
            for columns in [2, 3] {
                handle.update(app, |workspace, window, cx| {
                    attach_comparison(workspace, columns, "left", window, cx);
                })?;
                app.update_window(handle.into(), |_, window, cx| {
                    window.draw(cx).clear(cx);
                })?;
                handle.update(app, |workspace, window, cx| -> Result<()> {
                    ensure!(
                        workspace
                            .native_overlay()
                            .unwrap()
                            .pane_area("sidebar")
                            .is_some()
                    );
                    press(workspace, "alt-f", window, cx)?;
                    Ok(())
                })??;
                app.update_window(handle.into(), |_, window, cx| {
                    window.draw(cx).clear(cx);
                })?;
                handle.update(app, |workspace, window, cx| -> Result<()> {
                    let panel = workspace.native_overlay().unwrap();
                    ensure!(
                        panel.pane_area("sidebar").is_none(),
                        "sidebar was included in comparison fullscreen"
                    );
                    ensure!(
                        panel.pane_area("left").is_some() && panel.pane_area("right").is_some()
                    );
                    if columns == 3 {
                        ensure!(
                            panel.pane_area("result").is_some()
                                && panel.pane_area("actions").is_some()
                        );
                    }
                    press(workspace, "ctrl-l", window, cx)?;
                    ensure!(
                        workspace.fullscreen.is_some(),
                        "moving inside the comparison left fullscreen"
                    );
                    press(workspace, "alt-shift-f", window, cx)
                })??;
                wait_screen(handle, app, true).await?;
                handle.update(app, |workspace, window, cx| -> Result<()> {
                    workspace.sync(window, cx);
                    ensure!(workspace.screen_fullscreen());
                    let panel = workspace.native_overlay().unwrap();
                    let full = workspace.layout.pane_area();
                    ensure!(
                        panel.pane_area("left").unwrap().y == 0
                            && panel.pane_area("left").unwrap().h == full.h
                    );
                    ensure!(panel.fullscreen_target().unwrap().len() == columns);
                    press(workspace, "/", window, cx)?;
                    ensure!(
                        workspace.show_workspace_footer(),
                        "fullscreen hid native search input"
                    );
                    press(workspace, "escape", window, cx)?;
                    ensure!(!workspace.show_workspace_footer());
                    Ok(())
                })??;
                app.background_executor()
                    .timer(Duration::from_millis(800))
                    .await;
                app.update_window(handle.into(), |_, window, cx| -> Result<()> {
                    window.draw(cx).clear(cx);
                    let output =
                        std::path::Path::new(env!("NANOBUG_WORKSPACE_DIR")).join("test-output");
                    fs::create_dir_all(&output)?;
                    window
                        .render_to_image()?
                        .save(output.join(format!("fullscreen-comparison-{columns}.png")))?;
                    Ok(())
                })??;
                handle.update(app, |workspace, window, cx| {
                    press(workspace, "alt-shift-f", window, cx)
                })??;
                wait_screen(handle, app, false).await?;
                handle.update(app, |workspace, window, cx| -> Result<()> {
                    workspace.sync(window, cx);
                    ensure!(workspace.fullscreen.is_none());
                    ensure!(
                        workspace
                            .native_overlay()
                            .unwrap()
                            .pane_area("sidebar")
                            .is_some()
                    );
                    Ok(())
                })??;
            }
            handle.update(app, |workspace, window, cx| {
                press(workspace, "alt-shift-f", window, cx)
            })??;
            wait_screen(handle, app, true).await?;
            handle.update(app, |workspace, window, cx| {
                workspace.close_plugin_surface();
                workspace.sync(window, cx);
            })?;
            wait_screen(handle, app, false).await?;
            handle.update(app, |workspace, _, _| -> Result<()> {
                ensure!(
                    workspace.fullscreen.is_none(),
                    "closing the native view kept fullscreen active"
                );
                Ok(())
            })??;
            Ok(())
        },
    )
}
