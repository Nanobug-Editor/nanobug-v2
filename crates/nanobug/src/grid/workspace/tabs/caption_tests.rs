//! Dispatch real mouse events through the title bar and inspect the retained menu.
use super::*;
use crate::grid::{
    windows::vim_menu::CaptionAction,
    workspace::{native_test, recent_projects::RecentProjects},
};
use anyhow::{Context as _, Result, ensure};
use gpui::{
    KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, PlatformInput,
};
use nanobug::plugins::session::Options;

fn check_menu_alignment(ws: &Workspace) -> Bounds<Pixels> {
    let menu = ws.caption_menu_bounds();
    let border = ws.layout.tree.pixels(ws.metrics).left() + px(ws.metrics.cw / 2.);
    assert!((menu.center().x - border).abs() < px(0.01));
    assert_eq!(ws.tab_metrics().origin.x, menu.right());
    assert!((ws.tab_metrics().origin.y - px(ws.metrics.cw / 2.)).abs() < px(0.001));
    assert_eq!(ws.tab_metrics().at(0., 0.5).y, menu.center().y);
    menu
}

fn check_recent_cursor(ws: &Workspace, cx: &App, expected: usize) -> Result<Bounds<Pixels>> {
    let metrics = ws.vim_menu_metrics();
    ws.recent_project_menu().context("recent projects")?;
    let frame = ws
        .vim_menu_area()
        .context("dropdown frame")?
        .pixels(metrics);
    let text_start = ws.caption_menu_bounds().right()
        + px(TAB_PADDING as f32 * metrics.cw / UNITS_PER_COLUMN as f32);
    ensure!((frame.left() + px(metrics.cw / 2.) - text_start).abs() < px(0.01));
    ensure!(frame.right() <= ws.layout.viewport_size.width);
    native_test::check_menu_cursor(ws, cx, expected)
}

// Ask Windows which native non-client action owns each painted button. No desktop input.
fn check_system_controls(
    handle: gpui::WindowHandle<Workspace>,
    app: &mut gpui::AsyncApp,
) -> Result<()> {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows_sys::Win32::{
        Foundation::{HWND, POINT},
        Graphics::Gdi::ClientToScreen,
        UI::WindowsAndMessaging::{
            HTCAPTION, HTCLOSE, HTMAXBUTTON, HTMINBUTTON, SendMessageW, WM_NCHITTEST,
        },
    };
    let (width, right, logo) = app.update(|app| {
        handle.update(app, |ws, w, _| {
            (
                ws.control_width(),
                w.viewport_size().width,
                ws.caption_menu_bounds().left() / 2.,
            )
        })
    })?;
    for (x, expected) in [
        (logo, HTCAPTION),
        (right - width * 5.5, HTCAPTION),
        (right - width * 2.5, HTMINBUTTON),
        (right - width * 1.5, HTMAXBUTTON),
        (right - width * 0.5, HTCLOSE),
    ] {
        let (hwnd, point) = app.update_window(handle.into(), |_, w, cx| {
            w.draw(cx).clear(cx);
            let position = point(x, px(16.));
            w.dispatch_event(
                PlatformInput::MouseMove(MouseMoveEvent {
                    position,
                    ..Default::default()
                }),
                cx,
            );
            let RawWindowHandle::Win32(raw) = HasWindowHandle::window_handle(w).unwrap().as_raw()
            else {
                unreachable!()
            };
            let hwnd = raw.hwnd.get() as HWND;
            let mut at = POINT {
                x: (f32::from(position.x) * w.scale_factor()) as i32,
                y: (f32::from(position.y) * w.scale_factor()) as i32,
            };
            // SAFETY: this is the fixture's live HWND and the point is writable.
            assert_ne!(unsafe { ClientToScreen(hwnd, &mut at) }, 0);
            (
                hwnd,
                (at.x as u16 as u32 | (at.y as u16 as u32) << 16) as isize,
            )
        })?;
        // SAFETY: WM_NCHITTEST receives packed coordinates, with no pointer payload.
        let hit = unsafe { SendMessageW(hwnd, WM_NCHITTEST, 0, point) };
        ensure!(
            hit == expected as isize,
            "title bar hit {hit}, expected {expected}"
        );
    }
    Ok(())
}

struct RestoreLocale(Locale);
impl Drop for RestoreLocale {
    fn drop(&mut self) {
        i18n::set_locale(self.0);
    }
}

#[test]
#[ignore = "needs Windows DirectWrite and DirectX"]
fn native_caption_menus_and_close_all() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path().join("项目 Alpha");
    let other = temp.path().join("Beta");
    std::fs::create_dir(&root)?;
    std::fs::create_dir(&other)?;
    let other = other.canonicalize()?;
    let options = Options::take(
        &mut vec![
            "--no-plugins".into(),
            "--plugin-profile".into(),
            temp.path().join("profile").into_os_string(),
        ],
        temp.path(),
    )?;
    native_test::run_async(
        root,
        options,
        |_| {},
        async move |handle, app| {
            let _keep = temp;
            let _locale = RestoreLocale(i18n::locale());
            i18n::set_locale(Locale::English);
            app.update_window(handle.into(), |_, w, _| {
                w.resize(gpui::size(px(1000.), px(620.)))
            })?;
            app.background_executor()
                .timer(std::time::Duration::from_millis(60))
                .await;
            app.update(|app| {
                handle.update(app, |ws, w, cx| {
                    ws.recent_projects = RecentProjects::in_memory();
                    ws.recent_projects.roots =
                        vec![other.clone(), other.with_file_name("项目 Alpha")];
                    ws.sync(w, cx);
                })
            })?;
            let click = |app: &mut gpui::AsyncApp, position| -> Result<()> {
                app.update_window(handle.into(), |_, w, cx| {
                    w.draw(cx).clear(cx);
                    w.dispatch_event(
                        PlatformInput::MouseMove(MouseMoveEvent {
                            position,
                            ..Default::default()
                        }),
                        cx,
                    );
                    w.dispatch_event(
                        PlatformInput::MouseDown(MouseDownEvent {
                            position,
                            click_count: 1,
                            button: MouseButton::Left,
                            ..Default::default()
                        }),
                        cx,
                    );
                    w.dispatch_event(
                        PlatformInput::MouseUp(MouseUpEvent {
                            position,
                            click_count: 1,
                            button: MouseButton::Left,
                            ..Default::default()
                        }),
                        cx,
                    );
                })?;
                Ok(())
            };
            let key = |app: &mut gpui::AsyncApp, key: &'static str| -> Result<()> {
                let event = KeyDownEvent {
                    keystroke: Keystroke::parse(key)?,
                    is_held: false,
                    prefer_character_input: false,
                };
                app.update(|app| handle.update(app, |ws, w, cx| ws.key_down(&event, w, cx)))?;
                Ok(())
            };
            let capture = |app: &mut gpui::AsyncApp, name: &str| -> Result<()> {
                if let Some(dir) = std::env::var_os("NANOBUG_CAPTION_SCREENSHOTS") {
                    let image = app.update_window(handle.into(), |_, w, cx| {
                        w.draw(cx).clear(cx);
                        w.render_to_image()
                    })??;
                    image.save(std::path::PathBuf::from(dir).join(format!("{name}.png")))?;
                }
                Ok(())
            };
            let (hamburger, arrow) = app.update(|app| {
                handle.update(app, |ws, _, _| {
                    let menu = check_menu_alignment(ws);
                    (
                        menu.center(),
                        point(
                            menu.right() + ws.tabs.current_width(ws.metrics) - px(9.),
                            menu.center().y,
                        ),
                    )
                })
            })?;
            ensure!(hamburger.x > px(0.) && arrow.x > hamburger.x);
            app.update_window(handle.into(), |_, w, cx| {
                w.draw(cx).clear(cx);
                let position = point(w.viewport_size().width - px(20.), px(16.));
                w.dispatch_event(
                    PlatformInput::MouseMove(MouseMoveEvent {
                        position,
                        ..Default::default()
                    }),
                    cx,
                );
            })?;
            capture(app, "close-hover")?;
            check_system_controls(handle, app)?;
            let previous = handle.update(app, |ws, _, _| ws.cursor_space())?;
            click(app, arrow)?;
            let body = handle.update(app, |ws, _, cx| check_recent_cursor(ws, cx, 0))??;
            key(app, "j")?;
            handle.update(app, |ws, _, cx| check_recent_cursor(ws, cx, 1))??;
            key(app, "k")?;
            handle.update(app, |ws, _, cx| check_recent_cursor(ws, cx, 0))??;
            // Hit the second row near the left edge, well before the old arrow anchor.
            app.update_window(handle.into(), |_, w, cx| {
                w.draw(cx).clear(cx);
                w.dispatch_event(
                    PlatformInput::MouseMove(MouseMoveEvent {
                        position: point(body.left() + px(3.), body.bottom() - px(6.)),
                        ..Default::default()
                    }),
                    cx,
                );
            })?;
            handle.update(app, |ws, _, cx| check_recent_cursor(ws, cx, 1))??;
            key(app, "escape")?;
            ensure!(handle.update(app, |ws, _, _| ws.last_cursor_space == Some(previous))?);
            click(app, arrow)?;
            app.update(|app| {
                handle.update(app, |ws, _, _| -> Result<()> {
                    ensure!(
                        ws.vim_menu
                            .as_ref()
                            .context("recent menu")?
                            .selected_caption()
                            == Some(&CaptionAction::Open(other.clone()))
                    );
                    Ok(())
                })
            })??;
            key(app, "enter")?;
            click(app, hamburger)?;
            capture(app, "project")?;
            app.update(|app| {
                handle.update(app, |ws, _, _| -> Result<()> {
                    ensure!(ws.projects.len() == 2 && ws.projects.active().name() == "Beta");
                    let menu = ws.vim_menu.as_ref().context("project menu")?;
                    ensure!(
                        menu.selected_caption()
                            == Some(&CaptionAction::Current(ws.projects.active().plugin_scope))
                    );
                    ensure!(ws.vim_menu_area().is_some());
                    Ok(())
                })
            })??;
            key(app, "c")?;
            app.update(|app| {
                handle.update(app, |ws, _, _| -> Result<()> {
                    ensure!(ws.projects.len() == 1 && ws.projects.active().name() == "项目 Alpha");
                    Ok(())
                })
            })??;
            i18n::set_locale(Locale::SimplifiedChinese);
            click(app, hamburger)?;
            capture(app, "project-cn")?;
            click(app, arrow)?;
            let body = handle.update(app, |ws, _, cx| check_recent_cursor(ws, cx, 0))??;
            if std::env::var_os("NANOBUG_CAPTION_SCREENSHOTS").is_some() {
                app.background_executor()
                    .timer(std::time::Duration::from_millis(650))
                    .await;
                // The hidden window does not receive normal display-link callbacks.
                handle.update(app, |ws, w, cx| {
                    ws.cursor.update(cx, |cursor, cx| cursor.activity(w, cx));
                })?;
                capture(app, "recent")?;
            }
            click(app, point(body.left() + px(3.), body.top() + px(6.)))?;
            click(app, hamburger)?;
            app.update(|app| {
                handle.update(app, |ws, _, _| -> Result<()> {
                    ensure!(ws.projects.len() == 2);
                    Ok(())
                })
            })??;
            key(app, "a")?;
            app.update(|app| {
                handle.update(app, |ws, _, _| -> Result<()> {
                    ensure!(
                        !ws.main_window_removing
                            && ws.projects.len() == 1
                            && ws.projects.start().is_some()
                    );
                    Ok(())
                })
            })??;
            capture(app, "start")?;
            check_system_controls(handle, app)?;
            click(app, hamburger)?;
            click(app, arrow)?;
            app.update(|app| {
                handle.update(app, |ws, w, cx| -> Result<()> {
                    ensure!(!ws.show_project_caption() && ws.vim_menu.is_none());
                    ensure!(ws.caption_tab_press(arrow).is_none());
                    ensure!(ws.context_project_tab(arrow).is_none());
                    ws.open_project(&other, w, cx);
                    ws.sync(w, cx);
                    ensure!(ws.show_project_caption());
                    Ok(())
                })
            })??;
            click(app, hamburger)?;
            app.update(|app| {
                handle.update(app, |ws, _, _| -> Result<()> {
                    ensure!(
                        ws.vim_menu
                            .as_ref()
                            .and_then(|menu| menu.selected_caption())
                            == Some(&CaptionAction::Current(ws.projects.active().plugin_scope))
                    );
                    Ok(())
                })
            })??;
            key(app, "escape")?;
            // A different whole-column remainder moves the pane and caption together.
            app.update_window(handle.into(), |_, w, _| {
                w.resize(gpui::size(px(837.), px(500.)))
            })?;
            app.background_executor()
                .timer(std::time::Duration::from_millis(60))
                .await;
            app.update(|app| {
                handle.update(app, |ws, w, cx| {
                    ws.sync(w, cx);
                    ws.layout_motion
                        .advance(ws.scroll_epoch.elapsed().as_secs_f64() + 1.);
                    check_menu_alignment(ws);
                })
            })?;
            app.update_window(handle.into(), |_, w, cx| {
                w.dispatch_event(
                    PlatformInput::MouseMove(MouseMoveEvent {
                        position: point(w.viewport_size().width / 2., px(16.)),
                        ..Default::default()
                    }),
                    cx,
                );
            })?;
            if std::env::var_os("NANOBUG_CAPTION_SCREENSHOTS").is_some() {
                // Advance the same cursor clock used for the project menu capture above.
                app.background_executor()
                    .timer(std::time::Duration::from_millis(650))
                    .await;
                handle.update(app, |ws, w, cx| {
                    ws.cursor.update(cx, |cursor, cx| cursor.activity(w, cx));
                })?;
                capture(app, "workspace")?;
            }
            // A long path must shrink the menu rather than move it away from the project name.
            let name = handle.update(app, |ws, _, _| {
                ws.recent_projects.roots = (0..35)
                    .map(|n| {
                        std::path::PathBuf::from(format!("C:/{}/Project {n}", "x".repeat(120)))
                    })
                    .collect();
                ws.tab_metrics().at(1., 0.5)
            })?;
            click(app, name)?;
            handle.update(app, |ws, w, cx| -> Result<()> {
                let body = check_recent_cursor(ws, cx, 0)?;
                for (lines, target) in [(-3., 3), (-2., 5), (300., 0)] {
                    ws.scroll(
                        &gpui::ScrollEvent {
                            position: body.center(),
                            delta: gpui::ScrollDelta::Lines(point(0., lines)),
                            ..Default::default()
                        },
                        w,
                        cx,
                    );
                    let rows = ws
                        .recent_project_menu()
                        .and_then(|menu| menu.cursor_viewport())
                        .context("scrollable project rows")?;
                    ensure!(rows.scroll.target() == target);
                }
                Ok(())
            })??;
            key(app, "end")?;
            handle.update(app, |ws, _, cx| check_recent_cursor(ws, cx, 34))??;
            key(app, "home")?;
            handle.update(app, |ws, _, cx| check_recent_cursor(ws, cx, 0))??;
            key(app, "escape")?;
            handle.update(app, |ws, _, _| ws.recent_projects.roots.clear())?;
            click(app, name)?;
            ensure!(
                handle.update(app, |ws, _, _| ws.recent_project_menu().is_some()
                    && !ws.caret().4)?
            );
            key(app, "escape")?;
            Ok(())
        },
    )
}
