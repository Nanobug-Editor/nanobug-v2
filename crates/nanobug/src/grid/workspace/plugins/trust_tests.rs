//! Native keyboard and pointer coverage for the shared project trust confirmation.
use super::*;
use crate::grid::workspace::{editor_close::CloseTarget, native_test, projects::WorkspaceTabs};
use anyhow::{Context as _, Result, ensure};
use gpui::{
    AppContext, AsyncApp, EntityInputHandler, Keystroke, Modifiers, MouseButton, MouseDownEvent,
    WindowHandle, point, px,
};
use nanobug::i18n::{self, Locale};
use std::time::Duration;

/// Pump native updates until `ready` observes the expected window state, with a bounded timeout.
async fn until(
    handle: WindowHandle<Workspace>,
    app: &mut AsyncApp,
    ready: impl Fn(&Workspace) -> bool,
) -> Result<()> {
    let start = std::time::Instant::now();
    loop {
        if handle.update(app, |workspace, _, _| ready(workspace))? {
            return Ok(());
        }
        ensure!(
            start.elapsed() < Duration::from_secs(8),
            "trust UI did not settle"
        );
        app.background_executor()
            .timer(Duration::from_millis(15))
            .await;
    }
}

/// Send `key` through the same workspace entry used by real native key events.
fn press(
    workspace: &mut Workspace,
    key: &'static str,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) {
    workspace.key_down(
        &KeyDownEvent {
            keystroke: Keystroke::parse(key).unwrap(),
            is_held: false,
            prefer_character_input: false,
        },
        window,
        cx,
    );
}

/// Capture the actual renderer for manual review when an artifact directory was requested.
fn capture(handle: WindowHandle<Workspace>, app: &mut AsyncApp, name: &str) -> Result<()> {
    if let Some(directory) = std::env::var_os("NANOBUG_TRUST_SCREENSHOTS") {
        let directory = std::path::PathBuf::from(directory);
        std::fs::create_dir_all(&directory)?;
        let image = app.update_window(handle.into(), |_, window, cx| {
            window.draw(cx).clear(cx);
            window.render_to_image()
        })??;
        image.save(directory.join(format!("{name}.png")))?;
    }
    Ok(())
}

#[test]
#[ignore = "requires Windows DirectWrite and DirectX"]
fn native_project_trust_keyboard_mouse_and_saved_refusal() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let project = temp.path().join("development/project");
    std::fs::create_dir_all(&project)?;
    let options = Options::take(
        &mut vec![
            "--no-plugins".into(),
            "--plugin-profile".into(),
            temp.path().join("profile").into_os_string(),
        ],
        temp.path(),
    )?;
    native_test::run_async_with_tabs(
        WorkspaceTabs::new(vec![project]),
        options,
        true,
        |_| {},
        async move |handle, app| {
            let _temp = temp;
            until(handle, app, |workspace| {
                workspace.project_trust_area().is_some()
            })
            .await
            .context("opening an empty directory prompts before any plugin request")?;
            capture(handle, app, "trust-first-open")?;
            handle.update(app, |workspace, window, cx| {
                assert!(workspace.plugins.view.trust_requests.is_empty());
                assert!(!workspace.accepts_native_text());
                press(workspace, "escape", window, cx);
            })?;
            until(handle, app, |workspace| {
                workspace.project_trust_area().is_none()
                    && workspace
                        .plugins
                        .view
                        .project_execution
                        .get(&workspace.projects.active().plugin_scope)
                        == Some(&false)
            })
            .await?;
            handle.update(app, |workspace, _, _| {
                workspace.plugins.send(Action::RequestProjectTrust(
                    workspace.projects.active().plugin_scope,
                ))
            })?;
            app.background_executor()
                .timer(Duration::from_millis(120))
                .await;
            assert!(handle.update(app, |workspace, _, _| {
                workspace.project_trust_area().is_none()
            })?);

            for locale in [Locale::English, Locale::SimplifiedChinese] {
                i18n::set_locale(locale);
                handle.update(app, |ws, window, cx| {
                    ws.sync(window, cx);
                    let range = ws.restricted_badge().expect("clickable restricted badge");
                    let origin = ws.footer_bounds().origin;
                    let at = point(
                        origin.x + px(ws.metrics.cw * (range.start as f32 + 0.5)),
                        origin.y + px(ws.metrics.lh * 0.5),
                    );
                    ws.mouse_down(&click(at, MouseButton::Left), window, cx);
                    assert!(ws.project_trust_area().is_some());
                    assert!(!ws.accepts_native_text());
                })?;
                capture(
                    handle,
                    app,
                    if locale == Locale::English {
                        "trust-en"
                    } else {
                        "trust-zh"
                    },
                )?;
                handle.update(app, |ws, window, cx| {
                    let origin = ws.project_trust_area().unwrap().pixels(ws.metrics).origin;
                    let at = point(
                        origin.x + px(ws.metrics.cw * 4.5),
                        origin.y + px(ws.metrics.lh * 9.5),
                    );
                    ws.mouse_down(&click(at, MouseButton::Left), window, cx);
                })?;
                until(handle, app, |ws| {
                    ws.project_trust_area().is_some() && ws.restricted_badge().is_none()
                })
                .await
                .context("project trust button switches to trusted in place")?;
                app.background_executor()
                    .timer(Duration::from_millis(70))
                    .await;
                handle.update(app, |ws, window, cx| {
                    press(ws, "escape", window, cx);
                    assert!(ws.project_trust_area().is_none());
                    let (_, bounds) = ws
                        .tabs
                        .click_targets(ws.tab_metrics())
                        .find(|(target, _)| {
                            matches!(
                                target,
                                crate::grid::workspace::tabs::CaptionTarget::Project(_)
                            )
                        })
                        .expect("project tab");
                    if locale == Locale::English {
                        ws.right_mouse_down(
                            &click(bounds.center(), MouseButton::Right),
                            window,
                            cx,
                        );
                    } else {
                        post_caption_click(window, bounds.center());
                    }
                })?;
                until(handle, app, |ws| ws.vim_menu.is_some())
                    .await
                    .context("project caption context menu")?;
                capture(handle, app, "trust-menu")?;
                handle.update(app, |ws, window, cx| {
                    press(ws, "enter", window, cx);
                    assert!(ws.project_trust_area().is_some());
                    press(ws, "r", window, cx);
                })?;
                until(handle, app, |ws| {
                    ws.project_trust_area().is_some() && ws.restricted_badge().is_some()
                })
                .await
                .context("project menu restricts the same project")?;
                app.background_executor()
                    .timer(Duration::from_millis(70))
                    .await;
                handle.update(app, |ws, window, cx| {
                    press(ws, "c", window, cx);
                    assert!(ws.project_trust_area().is_none());
                    ws.projects
                        .active_mut()
                        .focus_pane(crate::grid::workspace::layout::Focus::Editor);
                    press(ws, "shift-;", window, cx);
                    ws.replace_text_in_range(None, "trust", window, cx);
                    press(ws, "enter", window, cx);
                    assert!(
                        ws.project_trust_area().is_some(),
                        "the Ex command opens management"
                    );
                    press(ws, "escape", window, cx);
                    assert!(ws.restricted_badge().is_some());
                    ws.warn_restricted(ws.projects.active().plugin_scope, window, cx);
                    // Both locale passes can run within one toast lifetime.
                    let saved = if locale == Locale::English { "Saved" } else { "已保存" };
                    ws.show_notice(crate::grid::render::MessageLevel::Info, saved.into(), window, cx);
                })?;
                app.update_window(handle.into(), |_, window, cx| window.draw(cx).clear(cx))?;
                app.background_executor().timer(std::time::Duration::from_millis(240)).await;
                app.update_window(handle.into(), |_, window, cx| window.draw(cx).clear(cx))?;
                capture(handle, app, "trust-blocked")?;
                handle.update(app, |ws, window, cx| {
                    let area = ws
                        .layout
                        .visible_region(ws.layout.pane_area())
                        .pixels(ws.metrics);
                    let at = point(
                        area.right() - px(ws.metrics.cw * 3.),
                        area.top() + px(ws.metrics.lh * 1.5),
                    );
                    assert!(!ws.hit_restricted_notice(at));
                    let layers = ws.notification_layers(cx);
                    let at = layers[1].0.bounds.center();
                    assert!(ws.hit_restricted_notice(at));
                    ws.mouse_down(&click(at, MouseButton::Left), window, cx);
                    assert!(ws.project_trust_area().is_some() && !ws.hit_restricted_notice(at));
                    press(ws, "escape", window, cx);
                })?;
            }
            Ok(())
        },
    )
}

fn click(position: gpui::Point<gpui::Pixels>, button: MouseButton) -> MouseDownEvent {
    MouseDownEvent {
        button,
        position,
        modifiers: Modifiers::default(),
        click_count: 1,
        first_mouse: false,
    }
}

/// Windows sends caption clicks outside GPUI's ordinary right-button route.
fn post_caption_click(window: &Window, position: gpui::Point<gpui::Pixels>) {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows_sys::Win32::{
        Foundation::{HWND, POINT},
        Graphics::Gdi::ClientToScreen,
        UI::WindowsAndMessaging::{HTCAPTION, PostMessageW, WM_NCRBUTTONDOWN, WM_NCRBUTTONUP},
    };
    let RawWindowHandle::Win32(handle) = HasWindowHandle::window_handle(window).unwrap().as_raw()
    else {
        unreachable!()
    };
    let hwnd = handle.hwnd.get() as HWND;
    let mut at = POINT {
        x: (f32::from(position.x) * window.scale_factor()).round() as i32,
        y: (f32::from(position.y) * window.scale_factor()).round() as i32,
    };
    assert_ne!(unsafe { ClientToScreen(hwnd, &mut at) }, 0);
    let data = ((at.x as u16 as u32) | ((at.y as u16 as u32) << 16)) as isize;
    for message in [WM_NCRBUTTONDOWN, WM_NCRBUTTONUP] {
        assert_ne!(
            unsafe { PostMessageW(hwnd, message, HTCAPTION as usize, data) },
            0
        );
    }
}

/// Only the foreground directory asks. Inherited and explicit answers survive tab changes.
#[test]
#[ignore = "requires Windows DirectWrite and DirectX"]
fn native_project_trust_start_page_switch_inheritance_and_reopen() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let first = temp.path().join("dev/first");
    let sibling = temp.path().join("dev/second");
    let outside = temp.path().join("other");
    let file = temp.path().join("notes.txt");
    for path in [&first, &sibling, &outside] {
        std::fs::create_dir_all(path)?;
    }
    std::fs::write(&file, "notes")?;
    let options = Options::take(
        &mut vec![
            "--no-plugins".into(),
            "--plugin-profile".into(),
            temp.path().join("profile").into_os_string(),
        ],
        temp.path(),
    )?;
    native_test::run_async_with_tabs(
        WorkspaceTabs::new(Vec::new()),
        options,
        true,
        |_| {},
        async move |handle, app| {
            let _temp = temp;
            until(handle, app, |ws| ws.plugins.session.is_some()).await?;
            handle.update(app, |ws, window, cx| -> Result<()> {
                assert!(ws.projects.start().is_some() && ws.project_trust_area().is_none());
                ws.open_standalone_file(file.canonicalize()?, window, cx)?;
                ws.sync(window, cx);
                Ok(())
            })??;
            until(handle, app, |ws| {
                ws.plugins
                    .view
                    .project_trust
                    .contains_key(&ws.projects.active().plugin_scope)
            })
            .await?;
            let (second, third) = handle.update(app, |ws, window, cx| -> Result<_> {
                assert!(ws.project_trust_area().is_none());
                ws.open_start_tab(window, cx);
                ws.open_project(&first, window, cx);
                let second = ws.projects.add(sibling.canonicalize()?, None).0;
                let third = ws.projects.add(outside.canonicalize()?, None).0;
                ws.sync(window, cx);
                Ok((second, third))
            })??;
            until(handle, app, |ws| {
                ws.project_trust_area().is_some() && ws.plugins.view.project_trust.len() == 4
            })
            .await
            .context("opening a directory from the start page")?;
            handle.update(app, |ws, window, cx| {
                press(ws, "d", window, cx);
                press(ws, "enter", window, cx);
            })?;
            until(handle, app, |ws| {
                ws.project_trust_area().is_none() && ws.restricted_badge().is_some()
            })
            .await?;
            handle.update(app, |ws, window, cx| {
                ws.manage_project_trust(window, cx);
                press(ws, "d", window, cx);
                press(ws, "enter", window, cx);
                assert!(ws.project_trust_area().is_some());
                press(ws, "d", window, cx);
            })?;
            capture(handle, app, "trust-scope")?;
            handle.update(app, |ws, window, cx| press(ws, "y", window, cx))?;
            until(handle, app, |ws| {
                let execution = &ws.plugins.view.project_execution;
                ws.project_trust_area().is_some()
                    && execution.get(&ws.projects.active().plugin_scope) == Some(&false)
                    && execution.get(&ws.projects.project(second).plugin_scope) == Some(&true)
            })
            .await
            .context("preserve explicit restriction when trusting the parent")?;
            app.background_executor()
                .timer(Duration::from_millis(60))
                .await;
            capture(handle, app, "trust-override")?;
            handle.update(app, |ws, window, cx| {
                press(ws, "i", window, cx);
                press(ws, "y", window, cx);
            })?;
            until(handle, app, |ws| {
                let execution = &ws.plugins.view.project_execution;
                ws.project_trust_area().is_some()
                    && execution.get(&ws.projects.active().plugin_scope) == Some(&true)
                    && execution.get(&ws.projects.project(second).plugin_scope) == Some(&true)
                    && !execution.contains_key(&ws.projects.project(third).plugin_scope)
            })
            .await
            .context("directory choice applies only to the two sibling projects")?;
            app.background_executor()
                .timer(Duration::from_millis(60))
                .await;
            capture(handle, app, "trust-inherited")?;
            handle.update(app, |ws, window, cx| {
                press(ws, "escape", window, cx);
                assert!(ws.select_tab(second, window, cx));
                ws.sync(window, cx);
            })?;
            app.update_window(handle.into(), |_, window, cx| window.draw(cx).clear(cx))?;
            handle.update(app, |ws, window, cx| {
                assert!(ws.project_trust_area().is_none());
                assert!(ws.select_tab(third, window, cx));
                ws.sync(window, cx);
                ws.open_plugin_manager(window, cx);
            })?;
            app.update_window(handle.into(), |_, window, cx| window.draw(cx).clear(cx))?;
            handle.update(app, |ws, window, cx| {
                assert!(ws.plugins.open && ws.project_trust_area().is_none());
                press(ws, "escape", window, cx);
            })?;
            until(handle, app, |ws| ws.project_trust_area().is_some())
                .await
                .context("the other project's pending prompt follows the existing modal")?;
            handle.update(app, |ws, window, cx| press(ws, "r", window, cx))?;
            let restricted = |ws: &Workspace| {
                ws.plugins
                    .view
                    .project_execution
                    .get(&ws.projects.active().plugin_scope)
                    == Some(&false)
            };
            until(handle, app, |ws| {
                restricted(ws) && ws.project_trust_area().is_none()
            })
            .await?;
            handle.update(app, |ws, window, cx| {
                let old = ws.projects.active().plugin_scope;
                ws.finish_close(CloseTarget::Tab, window, cx);
                ws.open_project(&outside, window, cx);
                assert_ne!(old, ws.projects.active().plugin_scope);
                ws.sync(window, cx);
            })?;
            until(handle, app, restricted).await?;
            assert!(handle.update(app, |ws, _, _| ws.project_trust_area().is_none())?);
            handle.update(app, |ws, window, cx| {
                assert!(ws.select_tab(second, window, cx));
                ws.sync(window, cx);
                ws.manage_project_trust(window, cx);
                press(ws, "u", window, cx);
            })?;
            capture(handle, app, "trust-revoke")?;
            handle.update(app, |ws, window, cx| press(ws, "y", window, cx))?;
            until(handle, app, |ws| {
                ws.restricted_badge().is_some() && ws.project_trust_area().is_some()
            })
            .await
            .context("revoking a directory updates the inherited project in place")?;
            Ok(())
        },
    )
}

/// Opening only a file keeps the first native Git command pending until the user grants trust.
#[test]
#[ignore = "requires Windows native renderer, matching runtime, and NANOBUG_GIT_PLUGIN_ZIP"]
fn native_project_trust_resumes_git_after_first_grant() -> Result<()> {
    use nanobug::plugins::{
        package::InstallStore,
        session::{ConfigScope, SettingPatch, SettingsWrite, State},
    };
    use std::os::windows::process::CommandExt;
    use std::process::Command;
    let temp = tempfile::tempdir()?;
    let project = temp.path().join("project");
    std::fs::create_dir(&project)?;
    std::fs::write(project.join("file.txt"), "base\n")?;
    for args in [
        vec!["init", "-b", "main"],
        vec!["config", "user.name", "Trust Test"],
        vec!["config", "user.email", "trust@example.test"],
        vec!["add", "file.txt"],
        vec!["commit", "-m", "initial"],
    ] {
        ensure!(
            Command::new("git")
                .args(args)
                .current_dir(&project)
                .creation_flags(0x08000000)
                .output()?
                .status
                .success()
        );
    }
    std::fs::write(project.join("file.txt"), "changed\n")?;
    let profile = temp.path().join("profile");
    let archive = std::env::var_os("NANOBUG_GIT_PLUGIN_ZIP")
        .ok_or_else(|| anyhow::anyhow!("Set NANOBUG_GIT_PLUGIN_ZIP"))?;
    let store = InstallStore::new(profile.clone());
    let prepared = store.prepare(std::path::Path::new(&archive))?;
    let grants = prepared.release.manifest.permissions.clone();
    let installed = store.install(prepared, &grants)?;
    let namespace = installed.release.manifest.identity().namespace();
    let digest = installed.release.digest.clone();
    let executable = std::env::split_paths(&std::env::var_os("PATH").context("PATH")?)
        .map(|directory| directory.join("git.exe"))
        .find(|path| path.is_file())
        .context("Git executable")?;
    let options = Options::take(
        &mut vec!["--plugin-profile".into(), profile.into_os_string()],
        temp.path(),
    )?;
    native_test::run_async_with_tabs(
        WorkspaceTabs::new(vec![project.join("file.txt")]),
        options,
        true,
        |_| {},
        async move |handle, app| {
            let _temp = temp;
            until(handle, app, |workspace| {
                workspace
                    .plugins
                    .view
                    .modules
                    .values()
                    .any(|state| *state == State::Ready)
            })
            .await
            .context("Git module ready")?;
            let (reply, applied) = async_channel::bounded(1);
            handle.update(app, |workspace, _, _| {
                workspace
                    .plugins
                    .session
                    .as_ref()
                    .unwrap()
                    .send(Action::WriteSettings(
                        SettingsWrite::Manifest {
                            namespace: namespace.clone(),
                            digest,
                            scope: ConfigScope::AllProjects,
                            owner_was_absent: true,
                            fields: vec![SettingPatch {
                                id: "git-path".into(),
                                before: BTreeMap::new(),
                                after: BTreeMap::from([(
                                    "git-path".into(),
                                    serde_json::json!(executable),
                                )]),
                                restore_snapshot: false,
                            }],
                        },
                        reply,
                    ))
            })??;
            applied.recv().await?.map_err(anyhow::Error::msg)?;
            until(handle, app, |workspace| {
                workspace
                    .plugins
                    .view
                    .runtime_status
                    .get(&namespace)
                    .is_some_and(|status| status.pending == 0)
            })
            .await?;
            handle.update(app, |workspace, window, cx| {
                assert!(workspace.project_trust_area().is_none());
                for key in ["space", "g", "g"] {
                    press(workspace, key, window, cx);
                }
            })?;
            until(handle, app, |workspace| {
                workspace.project_trust_area().is_some()
            })
            .await
            .context("first Git command requests trust")?;
            handle.update(app, |workspace, window, cx| {
                press(workspace, "t", window, cx)
            })?;
            let result = until(handle, app, |workspace| workspace.project_trust_area().is_none() && workspace.plugins.surface.native().is_some_and(|panel| {
            panel.frame().panes.iter().any(|pane| matches!(&pane.content, nanobug_plugin_sdk::panel::Content::List { rows, .. } if rows.iter().any(|row| row.id.contains("file.txt"))))
        })).await.context("Git command resumes after the grant");
            if result.is_err() {
                handle.update(app, |workspace, _, _| {
                eprintln!("execution={:?}; dialog={}; deferred={}; message={}; manager={:?}; notice={:?}",
                    workspace.plugins.view.project_execution, workspace.plugins.trust_dialog.is_some(), workspace.plugins.trust_command.is_some(),
                    workspace.plugins.view.message, workspace.plugins.manager.feedback, workspace.plugins.surface.native().and_then(|panel| panel.frame().notice.as_ref()));
            })?;
                capture(handle, app, "git-resume")?;
            }
            result?;
            Ok(())
        },
    )
}
