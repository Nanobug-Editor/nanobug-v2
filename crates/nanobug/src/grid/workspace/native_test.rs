//! Open an offscreen native Workspace for tests using Windows DirectWrite and DirectX.

use super::{Workspace, plugins::TrustPrompt, projects::WorkspaceTabs, viewport::CursorSpace};
use crate::ui::icons::IconCache;
use anyhow::{Context as _, Result, ensure};
use gpui::{
    AppContext, Application, AsyncApp, Bounds, WindowBounds, WindowHandle, WindowOptions, px, size,
};
use nanobug::plugins::session::Options;
use std::{borrow::Cow, cell::RefCell, path::PathBuf, rc::Rc};

/// Cargo runs each test from its package directory. Keep captures in the shared output tree.
pub(super) fn unified_ui_output() -> Result<PathBuf> {
    let directory = PathBuf::from(env!("NANOBUG_WORKSPACE_DIR")).join("test-output/unified-ui");
    std::fs::create_dir_all(&directory)?;
    Ok(directory)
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
    ensure!(ws.cursor.read(cx).bound_to(owner.panel), "cursor bound to wrong menu level");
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
    app.update_window(handle.into(), |_, window, _| {
        window.resize(gpui::size(px(1000.), px(650.)));
    })?;
    for _ in 0..50 {
        app.background_executor()
            .timer(std::time::Duration::from_millis(10))
            .await;
        if handle.update(app, |ws, window, cx| {
            ws.update_layout(window, cx);
            window.viewport_size().width > px(800.) && ws.activity_bounds().is_some()
        })? {
            return Ok(());
        }
    }
    anyhow::bail!("project window did not receive its native size")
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
