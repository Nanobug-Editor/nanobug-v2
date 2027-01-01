//! Process startup: resolve the initial project, register assets and open the native workspace.

mod headless;
mod plugin_install;
mod plugin_pack;
mod startup;

#[cfg(test)]
pub(crate) use startup::prepare as prepare_startup_for_test;

use crate::{
    grid::{PluginStartup, Workspace},
    ui::{
        icons::IconCache,
        theme::{AppearanceSettings, GridFont},
        window_geometry,
    },
};
use gpui::{App, AppContext, TitlebarOptions, WindowBackgroundAppearance, WindowOptions, px, size};
use nanobug::app_data::settings;
use std::{ffi::OsString, path::PathBuf, sync::Mutex};

/// Exit status requested by an approved Ex close.
static EXIT_CODE: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(0);

/// A tab to reopen in its original role, even if its path has changed on disk.
pub(crate) enum RestartTab {
    Start,
    Project(PathBuf),
    File(PathBuf),
}

/// The tabs, selection and optional Ex input passed to the next native process.
pub(crate) struct Restart {
    pub(crate) tabs: Vec<RestartTab>,
    pub(crate) selected: usize,
    pub(crate) command: String,
}

type PendingRestart = (Restart, Option<crate::software_update::Prepared>);
static RESTART: Mutex<Option<PendingRestart>> = Mutex::new(None);

/// Queue an approved restart to launch when the native event loop exits.
pub(crate) fn schedule_restart(restart: Restart, update: Option<crate::software_update::Prepared>) {
    *RESTART.lock().expect("restart request") = Some((restart, update));
}

/// Publish `code` after closing the native workspace has been approved.
pub(crate) fn set_exit_code(code: i32) {
    EXIT_CODE.store(code, std::sync::atomic::Ordering::Relaxed);
}

/// Open the supplied directories or files, or show the start page without arguments.
pub(crate) fn run() {
    let cwd = std::env::current_dir().unwrap_or_else(|_| env!("NANOBUG_WORKSPACE_DIR").into());
    let mut args: Vec<_> = std::env::args_os().skip(1).collect();
    #[cfg(windows)]
    if crate::software_update::run_helper(&args) {
        return;
    }
    if args.first().is_some_and(|arg| arg == "--pack-plugin") {
        std::process::exit(plugin_pack::run(&args[1..], &cwd));
    }
    if let Some(code) = plugin_install::run_if_requested(&args, &cwd) {
        std::process::exit(code);
    }
    let restart = take_restart(&mut args);
    let mut plugins = match nanobug::plugins::session::Options::take(&mut args, &cwd) {
        Ok(options) => options,
        Err(error) => {
            eprintln!("{error:#}");
            return;
        }
    };
    let plugin_trace = plugins.start_trace();
    if let Some(trace) = &plugin_trace {
        trace.mark("process_enter", serde_json::Value::Null);
    }
    #[cfg(feature = "plugin-probe")]
    let mut probe = {
        match crate::plugin_probe::Options::take(&mut args) {
            Ok(probe) => probe,
            Err(error) => {
                eprintln!("{error:#}");
                return;
            }
        }
    };
    let restore_sessions = !plugins.isolated();
    #[cfg(feature = "plugin-probe")]
    let restore_sessions = restore_sessions && probe.is_none();
    let startup_plugins = plugins.clone();
    // The initial documents and Explorer rows use no native window state.
    let projects = std::thread::spawn(move || {
        crate::ui::theme::load_for_editor();
        let paths = args.into_iter().map(|path| cwd.join(path)).collect();
        startup::prepare(paths, restart, restore_sessions, &startup_plugins)
    });
    #[cfg(windows)]
    let platform: std::rc::Rc<dyn gpui::Platform> = std::rc::Rc::new(
        gpui_windows::WindowsPlatform::new_with_parallel_graphics()
            .expect("failed to initialize Windows platform")
            .with_modal_escape(),
    );
    #[cfg(not(windows))]
    let platform = gpui_platform::current_platform(false);
    let glyphs = platform.text_system();
    if let Some(trace) = &plugin_trace {
        trace.mark("platform_ready", serde_json::Value::Null);
    }
    #[cfg(feature = "plugin-probe")]
    if let Some(probe) = &mut probe {
        probe.milestone("platform_ready");
    }
    // Register the bundled text and box-drawing faces before GPUI measures the grid.
    let font_system = glyphs.clone();
    let font_trace = plugin_trace.clone();
    let fonts = std::thread::spawn(move || {
        let mut appearance = settings::path()
            .and_then(|path| AppearanceSettings::load(&path))
            .unwrap_or_default();
        font_system
            .add_fonts(vec![
                std::borrow::Cow::Borrowed(include_bytes!(concat!(
                    env!("NANOBUG_WORKSPACE_DIR"),
                    "/assets/fonts/RecMonoCasual-Regular-1.085.ttf"
                ))),
                std::borrow::Cow::Borrowed(include_bytes!(concat!(
                    env!("NANOBUG_WORKSPACE_DIR"),
                    "/assets/fonts/AlibabaPuHuiTi-3-55-Regular.ttf"
                ))),
                std::borrow::Cow::Borrowed(include_bytes!(concat!(
                    env!("NANOBUG_WORKSPACE_DIR"),
                    "/assets/fonts/NanobugGrid-Regular.ttf"
                ))),
            ])
            .expect("register bundled grid fonts");
        if appearance.font == GridFont::MapleMono
            && let Err(error) = GridFont::ensure_maple(font_system.as_ref())
        {
            eprintln!("{error:#}");
            appearance.font = GridFont::default();
        }
        if let Some(trace) = font_trace {
            trace.mark("fonts_registered", serde_json::Value::Null);
        }
        appearance
    });
    #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
    let (platform, native_atlases) = crate::ui::native_atlas::NativeAtlases::wrap(platform);
    gpui::Application::with_platform(platform).run(move |cx: &mut App| {
        if let Some(trace) = &plugin_trace {
            trace.mark("graphics_ready", serde_json::Value::Null);
        }
        #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
        native_atlases.install(cx);
        cx.set_global(IconCache::default());
        let geometry_path = restore_sessions.then(|| settings::path().ok()).flatten();
        let (bounds, display_id) = window_geometry::startup(geometry_path.as_deref(), cx);
        let (projects, startup, blocked_files) =
            projects.join().expect("startup project preparation");
        let workspace = cx.open_window(
            WindowOptions {
                window_bounds: Some(bounds),
                display_id,
                window_min_size: Some(size(px(800.), px(480.))),
                window_background: WindowBackgroundAppearance::Blurred,
                titlebar: Some(TitlebarOptions {
                    title: Some("Nanobug V2".into()),
                    appears_transparent: cfg!(windows),
                    ..Default::default()
                }),
                ..Default::default()
            },
            move |window, cx| {
                let appearance = fonts.join().expect("bundled font preparation");
                #[cfg(feature = "plugin-probe")]
                if let Some(probe) = &mut probe {
                    probe.milestone("fonts_registered");
                }
                cx.new(|cx| {
                    let mut workspace = Workspace::new(
                        projects,
                        glyphs,
                        appearance,
                        window,
                        cx,
                        PluginStartup {
                            options: plugins,
                            trace: plugin_trace.clone(),
                            #[cfg(feature = "plugin-probe")]
                            probe,
                        },
                    )
                    .with_window_geometry_path(geometry_path);
                    for path in blocked_files {
                        workspace.warn_file_open(&path);
                    }
                    if let Some(trace) = &plugin_trace {
                        trace.mark("workspace_ready", serde_json::Value::Null);
                    }
                    workspace
                })
            },
        );
        // Dropping a pending GPUI open task cancels creation of the native window.
        cx.spawn(async move |cx| {
            let opened = workspace.await;
            cx.update(|cx| {
                let workspace = match opened {
                    Ok(workspace) => workspace,
                    Err(error) => {
                        eprintln!("Could not open Nanobug: {error:#}");
                        cx.quit();
                        return;
                    }
                };
                cx.on_window_closed(|cx, _| cx.quit()).detach();
                cx.activate(true);
                #[cfg(windows)]
                crate::software_update::ready();
                if let Some(command) = startup {
                    let _ = workspace.update(cx, |workspace, window, cx| {
                        workspace.run_restart_command(&command, window, cx);
                    });
                }
            });
        })
        .detach();
    });
    if let Some((restart, update)) = RESTART.lock().expect("restart request").take()
        && let Err(error) = launch_restart(restart, update)
    {
        eprintln!("Could not restart Nanobug: {error}");
    }
    let code = EXIT_CODE.load(std::sync::atomic::Ordering::Relaxed);
    if code != 0 {
        std::process::exit(code);
    }
}

const RESTART_OPTION: &str = "--nanobug-restart-command";

/// Consume the restart arguments before parsing ordinary options or filenames.
fn take_restart(args: &mut Vec<OsString>) -> Option<Restart> {
    if args.first()? != RESTART_OPTION {
        return None;
    }
    let selected = args.get(1)?.to_str()?.parse::<usize>().ok()?;
    let command = args.get(2)?.to_str()?.to_owned();
    let tab_count = args.get(3)?.to_str()?.parse::<usize>().ok()?;
    let end = tab_count.checked_mul(2)?.checked_add(4)?;
    let tabs = args
        .get(4..end)?
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| match pair[0].to_str()? {
            "start" => Some(RestartTab::Start),
            "project" => Some(RestartTab::Project(PathBuf::from(&pair[1]))),
            "file" => Some(RestartTab::File(PathBuf::from(&pair[1]))),
            _ => None,
        })
        .collect::<Option<Vec<_>>>()?;
    args.drain(..end);
    Some(Restart {
        tabs,
        selected,
        command,
    })
}

/// Pass the restart state and preserve plugin options without shell interpretation.
fn launch_restart(
    restart: Restart,
    update: Option<crate::software_update::Prepared>,
) -> std::io::Result<()> {
    let mut original = std::env::args_os().skip(1).collect::<Vec<_>>();
    take_restart(&mut original);
    let mut options = Vec::<OsString>::new();
    let mut rest = original.into_iter();
    while let Some(arg) = rest.next() {
        match arg.to_str() {
            Some("--no-plugins") => options.push(arg),
            Some("--plugin-profile" | "--plugin-dev-profile" | "--plugin-trace") => {
                options.push(arg);
                options.extend(rest.next());
            }
            Some("--") => break,
            _ => {}
        }
    }
    let mut child = std::process::Command::new(std::env::current_exe()?);
    child
        .arg(RESTART_OPTION)
        .arg(restart.selected.to_string())
        .arg(restart.command)
        .arg(restart.tabs.len().to_string());
    for tab in restart.tabs {
        match tab {
            RestartTab::Start => child.args(["start", ""]),
            RestartTab::Project(path) => child.arg("project").arg(path),
            RestartTab::File(path) => child.arg("file").arg(path),
        };
    }
    child.args(options);
    #[cfg(windows)]
    if let Some(update) = update {
        match update.launch(&child) {
            Ok(()) => return Ok(()),
            Err(error) => crate::software_update::report(&error),
        }
    }
    #[cfg(not(windows))]
    let _ = update;
    child.spawn()?;
    Ok(())
}
