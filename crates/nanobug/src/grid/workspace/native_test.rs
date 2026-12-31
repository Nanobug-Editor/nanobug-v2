//! Open an offscreen native Workspace for tests using Windows DirectWrite and DirectX.

pub(super) mod examples;

use super::{Workspace, plugins::TrustPrompt, projects::WorkspaceTabs, viewport::CursorSpace};
use crate::ui::icons::IconCache;
use anyhow::{Context as _, Result, ensure};
use gpui::{
    AppContext, Application, AsyncApp, Bounds, WindowBounds, WindowHandle, WindowOptions, px, size,
};
use nanobug::plugins::session::Options;
use std::{borrow::Cow, cell::RefCell, path::PathBuf, rc::Rc};

/// Click the painted element, including GPUI hit testing and mouse capture.
pub(super) fn click(
    handle: gpui::WindowHandle<Workspace>,
    app: &mut gpui::AsyncApp,
    position: gpui::Point<gpui::Pixels>,
) -> Result<()> {
    click_count(handle, app, position, 1)
}

/// Deliver one complete press, including the click count reported by the platform.
pub(super) fn click_count(
    handle: gpui::WindowHandle<Workspace>,
    app: &mut gpui::AsyncApp,
    position: gpui::Point<gpui::Pixels>,
    click_count: usize,
) -> Result<()> {
    app.update_window(handle.into(), |_, w, cx| {
        w.draw(cx).clear(cx);
        mouse_down(w, cx, position, click_count);
        mouse_up(w, cx, position, click_count);
    })?;
    Ok(())
}

/// Hold a painted target while the test changes the window between input events.
pub(super) fn press(
    handle: WindowHandle<Workspace>,
    app: &mut AsyncApp,
    position: gpui::Point<gpui::Pixels>,
) -> Result<()> {
    app.update_window(handle.into(), |_, w, cx| {
        w.draw(cx).clear(cx);
        mouse_down(w, cx, position, 1);
    })?;
    Ok(())
}

/// Redraw before releasing, so GPUI resolves the new hit targets.
pub(super) fn release(
    handle: WindowHandle<Workspace>,
    app: &mut AsyncApp,
    position: gpui::Point<gpui::Pixels>,
) -> Result<()> {
    app.update_window(handle.into(), |_, w, cx| {
        w.draw(cx).clear(cx);
        mouse_up(w, cx, position, 1);
    })?;
    Ok(())
}

fn mouse_down(
    w: &mut gpui::Window,
    cx: &mut gpui::App,
    position: gpui::Point<gpui::Pixels>,
    click_count: usize,
) {
    use gpui::{MouseButton, MouseDownEvent, MouseMoveEvent, PlatformInput};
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
            click_count,
            button: MouseButton::Left,
            ..Default::default()
        }),
        cx,
    );
}

fn mouse_up(
    w: &mut gpui::Window,
    cx: &mut gpui::App,
    position: gpui::Point<gpui::Pixels>,
    click_count: usize,
) {
    use gpui::{MouseButton, MouseUpEvent, PlatformInput};
    w.dispatch_event(
        PlatformInput::MouseUp(MouseUpEvent {
            position,
            click_count,
            button: MouseButton::Left,
            ..Default::default()
        }),
        cx,
    );
}

/// Wait for the scheduled UI callback to publish the hint, including during a native resize.
pub(super) async fn wait_for_hint(
    handle: gpui::WindowHandle<Workspace>,
    app: &mut gpui::AsyncApp,
) -> Result<()> {
    use std::time::Duration;
    let deadline = std::time::Instant::now() + Duration::from_secs(4);
    loop {
        let visible = app.update(|app| {
            handle
                .read(app)
                .map(|workspace| workspace.sequence_hint_area().is_some())
        })?;
        if visible {
            return Ok(());
        }
        ensure!(
            std::time::Instant::now() < deadline,
            "native workspace did not publish the delayed hint"
        );
        app.background_executor()
            .timer(Duration::from_millis(12))
            .await;
    }
}

/// Select an actual row in the visible sequence panel, including mouse capture.
pub(super) async fn click_hint_row(
    handle: WindowHandle<Workspace>,
    app: &mut AsyncApp,
    label: &str,
    group: bool,
) -> Result<()> {
    let position = hint_row_position(handle, app, label, group).await?;
    click(handle, app, position)
}

/// Locate a painted group or leaf, even when the two share a label.
pub(super) async fn hint_row_position(
    handle: WindowHandle<Workspace>,
    app: &mut AsyncApp,
    label: &str,
    group: bool,
) -> Result<gpui::Point<gpui::Pixels>> {
    wait_for_hint(handle, app).await?;
    handle.update(app, |ws, _, cx| -> Result<_> {
        let area = ws.sequence_hint_area().unwrap();
        let panel = ws.popup_panel.read(cx);
        let rows: Vec<_> = (0..area.h).map(|y| panel.row_labels(y)).collect();
        let row = rows.iter().position(|row| {
            row.first().is_some_and(|s| s == label) && row.iter().any(|s| s == "+") == group
        });
        ensure!(row.is_some(), "missing {label:?} in {rows:?}");
        Ok(ws
            .metrics
            .at(area.x as f32 + 3.5, (area.y + row.unwrap()) as f32 + 0.5))
    })?
}

/// Inspect the response hint after a native draw, separately from the dialog body.
pub(super) async fn response_hint_rows(
    handle: WindowHandle<Workspace>,
    app: &mut AsyncApp,
) -> Result<Vec<String>> {
    wait_for_hint(handle, app).await?;
    app.update_window(handle.into(), |_, w, cx| w.draw(cx).clear(cx))?;
    app.background_executor()
        .timer(std::time::Duration::from_millis(180))
        .await;
    app.update_window(handle.into(), |_, w, cx| w.draw(cx).clear(cx))?;
    handle.update(app, |ws, _, cx| {
        let area = ws
            .sequence_hint_area()
            .context("response hint disappeared")?;
        let panel = ws.response_hint_panel.read(cx);
        ensure!(
            panel.presented_at().is_some(),
            "response hint was not painted"
        );
        Ok((0..area.h)
            .map(|row| panel.row_labels(row).concat())
            .collect())
    })?
}

/// Cargo runs each test from its package directory. Keep captures in the shared output tree.
pub(super) fn unified_ui_output() -> Result<PathBuf> {
    let directory = PathBuf::from(env!("NANOBUG_WORKSPACE_DIR")).join("test-output/unified-ui");
    std::fs::create_dir_all(&directory)?;
    Ok(directory)
}

/// Validate the live preset and the visible default keys in each supported language.
pub(super) fn check_cursor_notice(
    ws: &Workspace,
    effect: nanobug::animation::cursor::Effect,
) -> Result<()> {
    use crate::grid::render::MessageLevel;
    use nanobug::i18n::{self, Locale};
    let message = match i18n::locale() {
        Locale::English => format!("Cursor: {} · Next: F6 | Previous: Shift+F6", effect.label()),
        Locale::SimplifiedChinese => format!(
            "光标动效：{} · 下一种: F6 | 上一种: Shift+F6",
            effect.label()
        ),
    };
    ensure!(
        ws.notifications
            .latest()
            .is_some_and(|toast| toast.matches_message(MessageLevel::Info, &message)),
        "missing current preset notification: {message}"
    );
    Ok(())
}

/// Use the visible border and native middle-button path for modal title dismissal.
pub(super) fn middle_popup_title(
    ws: &mut Workspace,
    area: crate::grid::render::Rect,
    window: &mut gpui::Window,
    cx: &mut gpui::Context<Workspace>,
) -> Result<()> {
    let position = (area.x..area.x + area.w)
        .map(|x| ws.metrics.at(x as f32 + 0.5, area.y as f32 + 0.5))
        .find(|&point| ws.popup_panel.read(cx).title_at(area, point, ws.metrics))
        .context("visible popup title")?;
    ws.middle_mouse_down(
        &gpui::MouseDownEvent {
            button: gpui::MouseButton::Middle,
            position,
            click_count: 1,
            ..Default::default()
        },
        window,
        cx,
    );
    Ok(())
}

/// Check the shared cursor's actual pixel target against the menu's scrolled selection.
pub(super) fn check_menu_cursor(
    ws: &Workspace,
    cx: &gpui::App,
    expected: usize,
) -> Result<Bounds<gpui::Pixels>> {
    let metrics = ws.vim_menu_metrics();
    let menu = ws.cursor_menu().context("cursor menu")?;
    let owner = menu.cursor_viewport().context("active menu panel")?;
    ensure!(
        ws.cursor.read(cx).bound_to(owner.panel),
        "cursor bound to wrong menu level"
    );
    let (body, row, offset) = menu
        .row_position(ws.vim_menu_viewport(), &ws.spacing)
        .context("selection")?;
    ensure!(row == expected && ws.last_cursor_space == Some(CursorSpace::Menu));
    let body = body.pixels(metrics);
    let cursor = ws.cursor.read(cx).destination();
    ensure!((cursor.origin.x - f32::from(body.left())).abs() < 0.01);
    ensure!(
        (cursor.origin.y - f32::from(body.top()) - (row as f32 - offset) * metrics.lh).abs() < 0.01
    );
    ensure!((cursor.size.x - metrics.cw / 2.).abs() < 0.01);
    ensure!(ws.caret().4 && !ws.accepts_native_text());
    Ok(body)
}

/// Install the actual externally built guest into this test's isolated ordinary profile.
pub(super) fn preview_profile(root: &std::path::Path) -> Result<Options> {
    let options = Options::take(
        &mut vec![
            "--plugin-profile".into(),
            root.join("profile").into_os_string(),
        ],
        root,
    )?;
    let store = options.clone().store()?;
    let archive = std::env::var_os("NANOBUG_IMAGE_PLUGIN_ZIP")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            PathBuf::from(env!("NANOBUG_WORKSPACE_DIR"))
                .join("../nanobug-image-plugin/dist/nanobug-image-plugin.zip")
        });
    let package = store.prepare(&archive)?;
    let grants = package.release.manifest.permissions.clone();
    store.install(package, &grants)?;
    Ok(options)
}

/// Hidden windows need a native size event before the activity bar and docked panels have visible cells.
pub(super) async fn prepare_project_layout(
    handle: WindowHandle<Workspace>,
    app: &mut AsyncApp,
) -> Result<()> {
    use std::time::{Duration, Instant};
    prepare_project_layout_until(handle, app, Instant::now() + Duration::from_millis(500)).await
}

async fn prepare_project_layout_until(
    handle: WindowHandle<Workspace>,
    app: &mut AsyncApp,
    deadline: std::time::Instant,
) -> Result<()> {
    use std::time::{Duration, Instant};

    let target = size(px(1000.), px(650.));
    // Allow fractional DPI rounding, but never accept the old client size.
    let at_target = |client: gpui::Size<gpui::Pixels>| {
        (client.width - target.width).abs() <= px(1.)
            && (client.height - target.height).abs() <= px(1.)
    };
    let requested = handle.update(app, |_, window, _| {
        if at_target(window.bounds().size) {
            return false;
        }
        window.resize(target);
        true
    })?;
    if requested {
        // SetWindowPos runs on this queue. A zero-duration GPUI timer doesn't yield.
        // Give the first request one turn before deciding whether any retries remain.
        app.foreground_executor().spawn(async {}).await;
    }
    loop {
        let ready = handle.update(app, |ws, window, cx| {
            let client = window.bounds().size;
            let viewport = window.viewport_size();
            // A late startup resize can supersede our asynchronous SetWindowPos.
            let sized = at_target(client);
            ws.update_layout(window, cx);
            let activity = ws.activity_bounds();
            if sized && viewport == client && activity.is_some() {
                return Ok(true);
            }
            ensure!(
                Instant::now() < deadline,
                "project layout timed out: target={target:?}, client={client:?}, \
                 viewport={viewport:?}, activity={activity:?}, manager={}, active={}, fullscreen={}",
                ws.projects.manager_available(),
                window.is_window_active(),
                ws.screen_fullscreen() || ws.fullscreen_editor().is_some(),
            );
            if !sized {
                window.resize(target);
            }
            Ok(false)
        })??;
        if ready {
            return Ok(());
        }
        let remaining = deadline.saturating_duration_since(Instant::now());
        app.background_executor()
            .timer(remaining.min(Duration::from_millis(10)))
            .await;
    }
}

/// Even if startup exhausted the polling budget, the queued Win32 resize needs a UI turn.
#[test]
#[ignore = "posts the first key to an isolated Windows test window"]
fn native_project_layout_dispatches_the_initial_resize_after_a_slow_start() -> Result<()> {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use std::time::{Duration, Instant};
    use windows_sys::Win32::{
        Foundation::RECT,
        UI::{
            Input::KeyboardAndMouse::{GetActiveWindow, GetFocus, VK_RIGHT},
            WindowsAndMessaging::{GetClientRect, PostMessageW, WM_KEYDOWN, WM_KEYUP},
        },
    };
    let temp = tempfile::tempdir()?;
    let root = temp.path().join("project");
    std::fs::create_dir(&root)?;
    std::fs::write(root.join("README.md"), "abcd")?;
    let options = Options::take(
        &mut vec![
            "--no-plugins".into(),
            "--plugin-profile".into(),
            temp.path().join("profile").into_os_string(),
        ],
        temp.path(),
    )?;
    run_async(
        root,
        options,
        |ws| {
            ws.projects
                .active_mut()
                .focus_pane(super::layout::Focus::Editor)
        },
        async move |handle, app| {
            // Model an already elapsed deadline without putting the UI thread to sleep.
            prepare_project_layout_until(handle, app, Instant::now()).await?;
            let hwnd = handle.update(app, |ws, window, _| -> Result<_> {
                let RawWindowHandle::Win32(raw) =
                    window.window_handle().ok().context("test HWND")?.as_raw()
                else {
                    anyhow::bail!("missing Win32 test window")
                };
                let mut rect = RECT::default();
                ensure!(unsafe { GetClientRect(raw.hwnd.get() as _, &mut rect) } != 0);
                let scale = window.scale_factor();
                let viewport = window.viewport_size();
                ensure!((rect.right as f32 / scale - 1000.).abs() <= 1.);
                ensure!((rect.bottom as f32 / scale - 650.).abs() <= 1.);
                ensure!(window.bounds().size == viewport && ws.layout.viewport_size == viewport);
                let activity = ws.activity_bounds().context("visible activity bar")?;
                ensure!(activity.size.width > px(0.) && activity.size.height > px(0.));
                ensure!(ws.projects.active().editor.vim().doc.cursor == 0);
                Ok(raw.hwnd.get())
            })??;
            app.update_window(handle.into(), |_, window, cx| window.draw(cx).clear(cx))?;
            for (message, flags) in [(WM_KEYDOWN, 1isize), (WM_KEYUP, 0xc0000001u32 as isize)] {
                ensure!(unsafe { PostMessageW(hwnd as _, message, VK_RIGHT as usize, flags) } != 0);
            }
            let deadline = Instant::now() + Duration::from_secs(2);
            while !handle.update(app, |ws, _, _| {
                ws.projects.active().editor.vim().doc.cursor == 1
            })? {
                ensure!(
                    Instant::now() < deadline,
                    "first Right did not reach the editor"
                );
                app.background_executor()
                    .timer(Duration::from_millis(10))
                    .await;
            }
            // A size-only SetWindowPos must respect the original focus: false.
            ensure!(
                !handle.update(app, |_, window, _| window.is_window_active())?
                    && unsafe { GetActiveWindow() } != hwnd as _
                    && unsafe { GetFocus() } != hwnd as _,
                "resizing activated the hidden workspace"
            );
            Ok(())
        },
    )
}

/// A late startup resize must not let a previous, still usable layout pass as the requested one.
#[test]
#[ignore = "requires a native Windows window"]
fn native_project_layout_waits_for_requested_client_geometry() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path().join("project");
    std::fs::create_dir(&root)?;
    let options = Options::take(
        &mut vec![
            "--no-plugins".into(),
            "--plugin-profile".into(),
            temp.path().join("profile").into_os_string(),
        ],
        temp.path(),
    )?;
    run_async(
        root,
        options,
        |_| {},
        async move |handle, app| {
            let _keep = temp;
            let observer = handle.update(app, |_, window, cx| {
                let mut resized = false;
                cx.observe_window_bounds(window, move |_, window, _| {
                    if !resized {
                        resized = true;
                        window.resize(size(px(760.), px(420.)));
                    }
                })
            })?;
            prepare_project_layout(handle, app).await?;
            drop(observer);
            handle.update(app, |ws, window, _| {
                let viewport = window.viewport_size();
                ensure!(
                    (viewport.width - px(1000.)).abs() <= px(1.)
                        && (viewport.height - px(650.)).abs() <= px(1.),
                    "unexpected project viewport {viewport:?}, client {:?}",
                    window.bounds().size
                );
                ensure!(ws.layout.viewport_size == viewport && ws.activity_bounds().is_some());
                Ok(())
            })?
        },
    )
}

/// Most fixtures start in an existing tab. Keep native tool requests and permissions intact.
fn existing_project(project: PathBuf) -> WorkspaceTabs {
    let mut tabs = WorkspaceTabs::new(vec![project]);
    tabs.active_mut().trust_prompt = TrustPrompt::OnRequest;
    tabs
}

/// Let real workspace callbacks run while a native assertion waits on the UI thread.
pub(super) fn run_async(
    project: PathBuf,
    options: Options,
    initialize: impl FnOnce(&mut Workspace) + 'static,
    test: impl AsyncFnOnce(WindowHandle<Workspace>, &mut AsyncApp) -> Result<()> + 'static,
) -> Result<()> {
    run_async_with_tabs(existing_project(project), options, false, initialize, test)
}

/// Let Windows deliver real client geometry for tests that assert painted positions.
pub(super) fn run_async_visible(
    project: PathBuf,
    options: Options,
    initialize: impl FnOnce(&mut Workspace) + 'static,
    test: impl AsyncFnOnce(WindowHandle<Workspace>, &mut AsyncApp) -> Result<()> + 'static,
) -> Result<()> {
    run_async_with_tabs(existing_project(project), options, true, initialize, test)
}

/// Exercise the actual startup path for a start page, fresh directory, or multiple tabs.
pub(super) fn run_async_with_tabs(
    tabs: WorkspaceTabs,
    options: Options,
    show: bool,
    initialize: impl FnOnce(&mut Workspace) + 'static,
    test: impl AsyncFnOnce(WindowHandle<Workspace>, &mut AsyncApp) -> Result<()> + 'static,
) -> Result<()> {
    use gpui::Platform;

    let settings_dir = tempfile::tempdir()?;
    let settings_path = settings_dir.path().join("settings.toml");
    let platform = Rc::new(gpui_windows::WindowsPlatform::new(false)?);
    let glyphs = platform.text_system();
    glyphs.add_fonts(vec![
        Cow::Borrowed(include_bytes!(concat!(
            env!("NANOBUG_WORKSPACE_DIR"),
            "/assets/fonts/RecMonoCasual-Regular-1.085.ttf"
        ))),
        Cow::Borrowed(include_bytes!(concat!(
            env!("NANOBUG_WORKSPACE_DIR"),
            "/assets/fonts/AlibabaPuHuiTi-3-55-Regular.ttf"
        ))),
        Cow::Borrowed(include_bytes!(concat!(
            env!("NANOBUG_WORKSPACE_DIR"),
            "/assets/fonts/NanobugGrid-Regular.ttf"
        ))),
    ])?;
    let result = Rc::new(RefCell::new(None));
    let saved = Rc::clone(&result);
    let (platform, atlases) = crate::ui::native_atlas::NativeAtlases::wrap(platform);
    Application::new_inaccessible(platform).run(move |cx| {
        atlases.install(cx);
        cx.set_global(IconCache::default());
        let bounds = Bounds::centered(None, size(px(920.), px(580.)), cx);
        let window = cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                focus: false,
                show,
                ..WindowOptions::default()
            },
            move |window, cx| {
                cx.new(|cx| {
                    let mut workspace = Workspace::new(
                        tabs,
                        glyphs,
                        Default::default(),
                        window,
                        cx,
                        crate::grid::PluginStartup {
                            options,
                            trace: None,
                            #[cfg(feature = "plugin-probe")]
                            probe: None,
                        },
                    );
                    workspace.appearance_settings_path = Some(settings_path);
                    initialize(&mut workspace);
                    workspace
                })
            },
        );
        cx.spawn(async move |cx| {
            let result = match window.await {
                Ok(window) => test(window, cx).await,
                Err(error) => Err(error),
            };
            *saved.borrow_mut() = Some(result);
            cx.update(|app| app.quit());
        })
        .detach();
    });
    result
        .borrow_mut()
        .take()
        .context("GPUI did not open the native test workspace")?
}
