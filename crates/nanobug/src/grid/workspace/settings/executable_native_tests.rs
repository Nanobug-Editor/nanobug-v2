//! 原生设置与内置文件浏览器对接真实 Git，覆盖草稿、应用和取消。

use super::{
    super::{Workspace, native_test},
    native_tests::{browse_to, keys},
};
use anyhow::{Context as _, Result, ensure};
use gpui::{AsyncApp, EntityInputHandler, WindowHandle};
use nanobug::commands::{Call, Source, Status};
use nanobug::plugins::{
    package::InstallStore,
    session::{ConfigScope, Options, Session},
};
use serde_json::json;
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

/// 测试默认安装具备真实设置契约的最小 WASM 包；集成验收可指定最终 Git 插件 ZIP。
fn archive(root: &Path) -> Result<PathBuf> {
    if let Some(path) = std::env::var_os("NANOBUG_GIT_PLUGIN_ZIP") {
        return Ok(path.into());
    }
    let path = root.join("git.zip");
    let manifest = r#"name = "Git"
id = "git"
version = "1.0.0"
permissions = ["run_tool"]
[engines]
nanobug = "^0.1.0"
[settings.git-path]
title = "Git program"
default = ""
executable = { name = "git", version_args = ["--version"], version_prefix = "git version " }
[tools.git]
path_setting = "git-path"
[[modules]]
id = "workspace"
wasm = "main.wasm"
"#;
    let wasm = wat::parse_str(
        r#"(module
        (memory (export "memory") 1) (data (i32.const 16) "{}")
        (func (export "nb_alloc") (param i32) (result i32) i32.const 1024)
        (func (export "nb_free") (param i32 i32))
        (func (export "nb_run") (param i32 i32) (result i64) i64.const 68719476738))"#,
    )?;
    let mut zip = zip::ZipWriter::new(fs::File::create(&path)?);
    for (name, bytes) in [
        ("nanobug-plugin.toml", manifest.as_bytes()),
        ("main.wasm", wasm.as_slice()),
    ] {
        zip.start_file(name, zip::write::SimpleFileOptions::default())?;
        zip.write_all(bytes)?;
    }
    zip.finish()?;
    Ok(path)
}

/// 等待原生事件循环中的观察结果，过程中不改写被测状态。
async fn until(
    app: &mut AsyncApp,
    handle: WindowHandle<Workspace>,
    predicate: impl Fn(&Workspace) -> bool,
) -> Result<()> {
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        if handle.update(app, |ws, _, _| predicate(ws))? {
            return Ok(());
        }
        ensure!(
            Instant::now() < deadline,
            "native executable settings did not reach the expected state: {:?}",
            handle.update(app, |ws, _, _| (
                ws.settings.as_ref().map(|s| (
                    s.selected_page_id().to_owned(),
                    s.plan(crate::grid::windows::settings::Action::Apply)
                )),
                ws.file_picker
                    .as_ref()
                    .map(|p| (p.state.busy, p.state.entry().map(|e| e.path.clone()))),
                ws.settings_writing,
            ))?
        );
        app.background_executor()
            .timer(Duration::from_millis(25))
            .await;
    }
}

/// 浏览选择与自动识别只改变草稿；应用可持久化，取消恢复打开时的设置。
#[test]
#[ignore = "requires the Windows native renderer and installed Git"]
fn native_executable_settings_browse_detect_apply_cancel() -> Result<()> {
    let sandbox = tempfile::tempdir()?;
    let project = sandbox.path().join("工作 目录");
    fs::create_dir(&project)?;
    let declaration = nanobug::plugins::executable_setting::ExecutableSetting {
        name: "git".into(),
        version_args: vec!["--version".into()],
        version_prefix: "git version ".into(),
        windows_search: None,
    };
    let (git, _) = declaration.detect()?;
    let git = git.canonicalize()?;
    ensure!(
        std::process::Command::new(&git)
            .args(["init", "--quiet"])
            .current_dir(&project)
            .status()?
            .success()
    );
    let profile = sandbox.path().join("profile");
    let store = InstallStore::new(profile.clone());
    let prepared = store.prepare(&archive(sandbox.path())?)?;
    let namespace = prepared.release.manifest.identity().namespace();
    let grants = prepared.release.manifest.permissions.clone();
    store.install(prepared, &grants)?;
    let options = Options::take(
        &mut vec!["--plugin-profile".into(), profile.into_os_string()],
        sandbox.path(),
    )?;
    let session = Session::start(Options::take(
        &mut vec!["--plugin-profile".into(), store.root().as_os_str().into()],
        sandbox.path(),
    )?)
    .0;
    native_test::run_async(
        project,
        options,
        move |ws| {
            ws.plugins.session = Some(session);
            ws.sync_plugin_projects();
        },
        async move |handle, app| {
            let _sandbox = sandbox;
            handle.update(app, |ws, win, cx| keys(ws, &["space", ","], win, cx))??;
            let page = format!("plugin.{namespace}.global");
            until(app, handle, |ws| {
                ws.settings
                    .as_ref()
                    .is_some_and(|s| s.pages().any(|p| p.id == page))
            })
            .await?;
            handle.update(app, |ws, win, cx| -> Result<()> {
                browse_to(ws, &page, win, cx)?;
                keys(ws, &["tab"], win, cx)?;
                let browse = ws.execute_command(
                    "settings.browse_executable",
                    json!({}),
                    Call::user(Source::Keyboard),
                    win,
                    cx,
                );
                ensure!(browse.status() == Status::Running);
                let nested = ws.execute_command(
                    "settings.open",
                    json!({}),
                    Call::user(Source::Menu),
                    win,
                    cx,
                );
                ensure!(
                    nested.status() == Status::Unavailable && ws.settings.is_none(),
                    "settings.open cannot replace the suspended executable field"
                );
                keys(ws, &["escape"], win, cx)?;
                ensure!(
                    browse.status() == Status::Cancelled
                        && ws.settings.is_some()
                        && ws.file_picker.is_none()
                );
                keys(ws, &["b"], win, cx)?;
                ensure!(
                    ws.file_picker.is_some() && ws.settings.is_none(),
                    "Browse must open the built-in picker"
                );
                Ok(())
            })??;
            until(app, handle, |ws| {
                ws.file_picker.as_ref().is_some_and(|p| !p.state.busy)
            })
            .await?;
            handle.update(app, |ws, win, cx| -> Result<()> {
                keys(ws, &["g", "space"], win, cx)?;
                ws.replace_text_in_range(None, &git.to_string_lossy(), win, cx);
                keys(ws, &["enter"], win, cx)
            })??;
            until(app, handle, |ws| {
                ws.file_picker.as_ref().is_some_and(|p| {
                    !p.state.busy && p.state.entry().is_some_and(|entry| entry.path == git)
                })
            })
            .await?;
            handle.update(app, |ws, win, cx| keys(ws, &["enter"], win, cx))??;
            until(app, handle, |ws| {
                ws.settings.as_ref().is_some_and(|s| {
                    !s.plan(crate::grid::windows::settings::Action::Apply)
                        .is_empty()
                }) && !ws.settings_writing
            })
            .await?;
            let apply = handle.update(app, |ws, win, cx| {
                ws.execute_command(
                    "settings.apply",
                    json!({}),
                    Call::user(Source::Keyboard),
                    win,
                    cx,
                )
            })?;
            ensure!(
                apply.status() == Status::Running,
                "apply must await the supervisor response"
            );
            until(app, handle, |ws| !ws.settings_writing).await?;
            ensure!(apply.status() == Status::Success);
            handle.update(app, |ws, win, cx| -> Result<()> {
                let view = ws.plugins.session.as_ref().context("session")?.view();
                ensure!(
                    view.configurations[&ConfigScope::AllProjects]
                        .applied
                        .plugin(&namespace)
                        .context("applied plugin")?
                        .settings["git-path"]
                        == git.to_string_lossy().as_ref()
                );
                keys(ws, &["f"], win, cx)
            })??;
            until(app, handle, |ws| !ws.settings_writing).await?;
            let cancel = handle.update(app, |ws, win, cx| {
                ws.execute_command(
                    "settings.cancel",
                    json!({}),
                    Call::user(Source::Keyboard),
                    win,
                    cx,
                )
            })?;
            ensure!(
                cancel.status() == Status::Running,
                "cancel must await rollback"
            );
            until(app, handle, |ws| ws.settings.is_none()).await?;
            ensure!(cancel.status() == Status::Success);
            handle.update(app, |ws, _, _| -> Result<()> {
                let view = ws.plugins.session.as_ref().context("session")?.view();
                ensure!(
                    view.configurations[&ConfigScope::AllProjects]
                        .applied
                        .plugin(&namespace)
                        .is_none_or(|p| !p.settings.contains_key("git-path")),
                    "Cancel must restore the opening snapshot"
                );
                Ok(())
            })??;
            Ok(())
        },
    )
}
