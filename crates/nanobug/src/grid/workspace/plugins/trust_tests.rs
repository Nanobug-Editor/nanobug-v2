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
                use nanobug::{
                    commands::{Call, Source},
                    shortcuts::bindings::{Binding, Keymap, Layer},
                };
                use serde_json::json;
                let mut keys = crate::grid::workspace::keymap::defaults();
                keys.extend([
                    Binding::unbind(Layer::User, "Escape")
                        .unwrap()
                        .modal("trust"),
                    Binding::new(Layer::User, "F10", "trust.respond")
                        .unwrap()
                        .modal("trust")
                        .args(json!({"choice":"close"})),
                ]);
                workspace.replace_keymap(Keymap::new(keys), cx);
                for choice in ["project", "confirm", "review_parent"] {
                    let result = workspace.execute_command(
                        "trust.respond",
                        json!({"choice":choice}),
                        Call::user(Source::Direct),
                        window,
                        cx,
                    );
                    assert!(result.into_ready().unwrap().is_err());
                }
                assert_eq!(
                    workspace
                        .command_hints()
                        .primary_for("trust.respond", &json!({"choice":"close"}))
                        .as_deref(),
                    Some("F10")
                );
                press(workspace, "f10", window, cx);
                workspace
                    .replace_keymap(Keymap::new(crate::grid::workspace::keymap::defaults()), cx);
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
                    let area = ws.project_trust_area().unwrap();
                    let rejected = ws.execute_command(
                        "trust.respond",
                        serde_json::json!({"choice":"close"}),
                        nanobug::commands::Call::background(["trust.respond"]),
                        window,
                        cx,
                    );
                    assert!(rejected.into_ready().is_some_and(|r| r.is_err()));
                    assert!(ws.project_trust_area().is_some());
                    native_test::middle_popup_title(ws, area, window, cx).unwrap();
                    assert!(ws.project_trust_area().is_none() && ws.restricted_badge().is_some());
                    press(ws, "shift-;", window, cx);
                    ws.replace_text_in_range(None, "trust", window, cx);
                    press(ws, "enter", window, cx);
                    assert!(ws.project_trust_area().is_some());
                    press(ws, "escape", window, cx);
                    assert!(ws.restricted_badge().is_some());
                    ws.warn_restricted(ws.projects.active().plugin_scope, window, cx);
                    // Both locale passes can run within one toast lifetime.
                    let saved = if locale == Locale::English {
                        "Saved"
                    } else {
                        "已保存"
                    };
                    ws.show_notice(
                        crate::grid::render::MessageLevel::Info,
                        saved.into(),
                        window,
                        cx,
                    );
                })?;
                app.update_window(handle.into(), |_, window, cx| window.draw(cx).clear(cx))?;
                app.background_executor()
                    .timer(std::time::Duration::from_millis(240))
                    .await;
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

fn caption_point(
    window: &Window,
    position: gpui::Point<gpui::Pixels>,
) -> (windows_sys::Win32::Foundation::HWND, isize) {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows_sys::Win32::{
        Foundation::{HWND, POINT},
        Graphics::Gdi::ClientToScreen,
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
    (hwnd, data)
}

/// Windows sends caption clicks outside GPUI's ordinary right-button route.
fn post_caption_click(window: &Window, position: gpui::Point<gpui::Pixels>) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        HTCAPTION, PostMessageW, WM_NCRBUTTONDOWN, WM_NCRBUTTONUP,
    };
    let (hwnd, data) = caption_point(window, position);
    for message in [WM_NCRBUTTONDOWN, WM_NCRBUTTONUP] {
        assert_ne!(
            unsafe { PostMessageW(hwnd, message, HTCAPTION as usize, data) },
            0
        );
    }
}

fn with_project_tabs(
    test: impl AsyncFnOnce(WindowHandle<Workspace>, &mut AsyncApp) -> Result<()> + 'static,
) -> Result<()> {
    let temp = tempfile::tempdir()?;
    let files = ["first", "second"].map(|name| temp.path().join(name).join("file.txt"));
    for file in &files {
        std::fs::create_dir_all(file.parent().unwrap())?;
        std::fs::write(file, "unchanged")?;
    }
    let options = Options::take(
        &mut vec![
            "--no-plugins".into(),
            "--plugin-profile".into(),
            temp.path().join("profile").into_os_string(),
        ],
        temp.path(),
    )?;
    native_test::run_async_with_tabs(
        WorkspaceTabs::new(files.to_vec()),
        options,
        true,
        |_| {},
        async move |handle, app| {
            let _keep = temp;
            native_test::prepare_project_layout(handle, app).await?;
            until(handle, app, |ws| ws.plugins.view.project_trust.len() == 2)
                .await
                .with_context(|| {
                    handle
                        .update(app, |ws, _, _| {
                            format!(
                                "tabs {}, started {}, trust entries {}",
                                ws.projects.len(),
                                ws.plugins.session.is_some(),
                                ws.plugins.view.project_trust.len()
                            )
                        })
                        .unwrap_or_default()
                })?;
            test(handle, app).await
        },
    )
}

#[test]
#[ignore = "requires an isolated native Windows workspace"]
fn native_project_menu_rejects_caption_release_after_reordering_or_switching_tabs() -> Result<()> {
    use crate::grid::workspace::tabs::CaptionTarget;
    use nanobug::commands::{Call, Source};
    use serde_json::json;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        HTCAPTION, SendMessageW, WM_NCRBUTTONDOWN, WM_NCRBUTTONUP,
    };
    with_project_tabs(async move |handle, app| {
        let user = Call::user(Source::Palette);
        for command in ["project.move", "project.select"] {
            let (hwnd, at) = handle.update(app, |ws, w, _| -> Result<_> {
                let (_, bounds) = ws
                    .tabs
                    .click_targets(ws.tab_metrics())
                    .find(|(target, _)| *target == CaptionTarget::Project(1))
                    .context("second project tab")?;
                Ok(caption_point(w, bounds.center()))
            })??;
            // SAFETY: both messages are sent synchronously to this fixture's live HWND.
            unsafe { SendMessageW(hwnd, WM_NCRBUTTONDOWN, HTCAPTION as usize, at) };
            handle.update(app, |ws, w, cx| {
                ws.execute_command(command, json!({"index":1}), user.clone(), w, cx)
                    .into_ready()
                    .unwrap()
            })??;
            unsafe { SendMessageW(hwnd, WM_NCRBUTTONUP, HTCAPTION as usize, at) };
            handle.update(app, |ws, w, cx| -> Result<()> {
                ensure!(
                    ws.vim_menu.is_none(),
                    "stale caption press survived {command}"
                );
                ensure!(ws.projects.selected == 1 && ws.project_trust_area().is_none());
                if command == "project.move" {
                    ws.execute_command("workspace.undo_layout", json!({}), user.clone(), w, cx)
                        .into_ready()
                        .unwrap()?;
                    ensure!(ws.projects.selected == 0);
                }
                Ok(())
            })??;
        }
        Ok(())
    })
}

#[test]
#[ignore = "requires an isolated native Windows workspace"]
fn native_project_menu_rejects_missing_trust_authority_before_navigation_or_activation()
-> Result<()> {
    use nanobug::commands::{Call, Origin, Source, Status};
    use serde_json::json;
    with_project_tabs(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            let args = json!({"kind":"project", "project":ws.projects.project(1).plugin_scope});
            let blocked = Call::restricted(
                Origin::User(Source::Menu),
                ["menu.control", "project.select"],
            );
            ensure!(
                ws.execute_command("menu.open", args.clone(), blocked.clone(), w, cx)
                    .status()
                    == Status::Denied
            );
            ensure!(
                ws.projects.selected == 0 && ws.vim_menu.is_none(),
                "rejected menu switched projects"
            );
            ws.execute_command("menu.open", args, Call::user(Source::Menu), w, cx)
                .into_ready()
                .unwrap()?;
            ensure!(ws.projects.selected == 1 && ws.vim_menu.is_some());
            ensure!(
                ws.execute_command("menu.activate", json!({}), blocked, w, cx)
                    .status()
                    == Status::Denied
            );
            ensure!(ws.project_trust_area().is_none() && ws.vim_menu.is_some());
            press(ws, "enter", w, cx);
            ensure!(ws.project_trust_area().is_some() && ws.vim_menu.is_none());
            Ok(())
        })?
    })
}

/// The project menu follows the clicked project and reflects changes to the active keymap.
#[test]
#[ignore = "requires an isolated native Windows workspace"]
fn native_project_menu_rebinds_and_checks_authority_before_switching_projects() -> Result<()> {
    use crate::grid::workspace::tabs::CaptionTarget;
    use nanobug::commands::{Call, Origin, Source, Status};
    use serde_json::json;

    with_project_tabs(async move |handle, app| {
        let user = Call::user(Source::Palette);
        let (args, close) = handle.update(app, |ws, w, cx| -> Result<_> {
            let target = ws.projects.project(1).plugin_scope;
            let args = json!({"kind":"project", "project":target});
            let edit = |ws: &mut Workspace,
                        binding: serde_json::Value,
                        w: &mut Window,
                        cx: &mut Context<Workspace>|
             -> Result<()> {
                ws.execute_command(
                    "keymap.edit",
                    json!({"scope":"session","bindings":[binding]}),
                    user.clone(),
                    w,
                    cx,
                )
                .into_ready()
                .unwrap()?;
                Ok(())
            };
            let shortcut = |ws: &Workspace| -> Result<Option<String>> {
                let item = ws
                    .vim_menu
                    .as_ref()
                    .context("project menu")?
                    .menu
                    .selected()
                    .context("trust action")?;
                ensure!(item.enabled);
                Ok(item.shortcut.clone())
            };
            edit(
                ws,
                json!({"keys":"F8","command":"trust.manage","primary":true}),
                w,
                cx,
            )?;
            let position = ws
                .tabs
                .click_targets(ws.tab_metrics())
                .find(|(tab, _)| *tab == CaptionTarget::Project(1))
                .context("second tab")?
                .1
                .center();
            ws.right_mouse_down(
                &MouseDownEvent {
                    button: MouseButton::Right,
                    position,
                    click_count: 1,
                    ..Default::default()
                },
                w,
                cx,
            );
            ensure!(ws.projects.active().plugin_scope == target);
            ensure!(
                shortcut(ws)?.as_deref() == Some("F8"),
                "trust shortcut {:?}",
                shortcut(ws)?
            );
            edit(ws, json!({"keys":"F8","unbind":true}), w, cx)?;
            ensure!(
                shortcut(ws)?.is_none(),
                "after unbinding F8: {:?}",
                shortcut(ws)?
            );
            edit(
                ws,
                json!({"keys":"F12","command":"trust.manage","primary":true}),
                w,
                cx,
            )?;
            ensure!(shortcut(ws)?.as_deref() == Some("F12"));
            press(ws, "enter", w, cx);
            ensure!(
                ws.project_trust_area().is_some() && ws.projects.active().plugin_scope == target
            );
            press(ws, "escape", w, cx);
            ws.execute_command("project.select", json!({"index":0}), user.clone(), w, cx)
                .into_ready()
                .unwrap()?;
            let restricted =
                Call::restricted(Origin::User(Source::Menu), ["menu.control", "trust.manage"]);
            ensure!(
                ws.execute_command("menu.open", args.clone(), restricted, w, cx)
                    .status()
                    == Status::Denied
            );
            ensure!(
                ws.execute_command("menu.open", args.clone(), user.macro_playback(), w, cx)
                    .status()
                    == Status::Denied
            );
            ensure!(ws.projects.selected == 0 && ws.vim_menu.is_none());
            ws.execute_command("menu.open", args.clone(), user.clone(), w, cx)
                .into_ready()
                .unwrap()?;
            ensure!(
                ws.projects.active().plugin_scope == target
                    && shortcut(ws)?.as_deref() == Some("F12")
            );
            press(ws, "escape", w, cx);
            ws.execute_command(
                "keymap.set_vim",
                json!({"scope":"project","enabled":false}),
                user.clone(),
                w,
                cx,
            )
            .into_ready()
            .unwrap()?;
            edit(ws, json!({"keys":"F12","unbind":true}), w, cx)?;
            edit(
                ws,
                json!({"keys":"F9","command":"menu.open","args":{"kind":"project"}}),
                w,
                cx,
            )?;
            press(ws, "f9", w, cx);
            ensure!(
                shortcut(ws)?.is_none(),
                "with Vim disabled: {:?}",
                shortcut(ws)?
            );
            press(ws, "escape", w, cx);
            Ok((
                args,
                ws.execute_command("project.close_tab", json!({}), user.clone(), w, cx),
            ))
        })??;
        close.wait().await?;
        handle.update(app, |ws, w, cx| -> Result<()> {
            ensure!(
                ws.execute_command("menu.open", args, user, w, cx).status() == Status::Unavailable
            );
            ensure!(
                ws.projects.selected == 0
                    && ws.vim_menu.is_none()
                    && ws.project_trust_area().is_none()
            );
            Ok(())
        })?
    })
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
                ws.run_user_command(
                    "trust.manage",
                    serde_json::json!({}),
                    nanobug::commands::Call::user(nanobug::commands::Source::Keyboard),
                    window,
                    cx,
                );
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
                ws.run_user_command(
                    "trust.manage",
                    serde_json::json!({}),
                    nanobug::commands::Call::user(nanobug::commands::Source::Keyboard),
                    window,
                    cx,
                );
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
                    workspace.plugins.view.message, workspace.notifications.latest().map(|toast| toast.message()), workspace.plugins.surface.native().and_then(|panel| panel.frame().notice.as_ref()));
            })?;
                capture(handle, app, "git-resume")?;
            }
            result?;
            Ok(())
        },
    )
}
