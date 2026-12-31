//! Stable native workspace workloads for a separate Windows process I/O sampler.
use super::{
    Workspace,
    command_tests::{start_session, wait},
    deadline,
    git_native_panel_test::{fixture_git, native_key},
};
use crate::grid::workspace::native_test;
use anyhow::{Context as _, Result, ensure};
use gpui::{AsyncApp, WindowHandle};
use nanobug::{
    app_data::StagedFile,
    commands::{Call, Source},
    filesystem::normalized_path,
    plugins::{
        package::command_id,
        session::{Action, ConfigScope, Options, SettingPatch, SettingsWrite, State, View},
    },
};
use nanobug_plugin_sdk::panel::Content;
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    env, fs,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

const TEXT: &str = "first\nsecond\n";

#[test]
#[ignore = "requires isolated Windows GPUI and Git"]
fn idle_disabled() -> Result<()> {
    run("idle_disabled", Load::Idle, false)
}

#[test]
#[ignore = "requires isolated Windows GPUI, Git, matching runtime and NANOBUG_GIT_PLUGIN_ZIP"]
fn idle_git() -> Result<()> {
    run("idle_git", Load::Idle, true)
}

#[test]
#[ignore = "requires isolated Windows GPUI and Git"]
fn keys_disabled() -> Result<()> {
    run("keys_disabled", Load::Keys, false)
}

#[test]
#[ignore = "requires isolated Windows GPUI, Git, matching runtime and NANOBUG_GIT_PLUGIN_ZIP"]
fn keys_git() -> Result<()> {
    run("keys_git", Load::Keys, true)
}

#[test]
#[ignore = "requires isolated Windows GPUI and Git"]
fn query_disabled() -> Result<()> {
    run("query_disabled", Load::Query, false)
}

#[test]
#[ignore = "requires isolated Windows GPUI, Git, matching runtime and NANOBUG_GIT_PLUGIN_ZIP"]
fn query_git() -> Result<()> {
    run("query_git", Load::Query, true)
}

enum Load {
    Idle,
    Keys,
    Query,
}

fn run(scenario: &'static str, load: Load, with_git: bool) -> Result<()> {
    let seconds = env::var("NANOBUG_TEST_SECONDS")
        .unwrap_or_else(|_| "1".into())
        .parse::<u64>()?;
    ensure!(seconds > 0);
    let ready = env::var_os("NANOBUG_TEST_READY_FILE").map(PathBuf::from);
    let done = ready.as_ref().map(|p| p.with_added_extension("done.json"));
    for path in ready.iter().chain(&done) {
        ensure!(
            path.is_absolute() && !path.try_exists()?,
            "expected a new absolute marker path: {path:?}"
        );
    }
    let duration = Duration::from_secs(seconds);
    Instant::now()
        .checked_add(duration)
        .context("invalid duration")?;
    let folder = tempfile::tempdir()?;
    let project = folder.path().join("project");
    let profile = folder.path().join("profile");
    fs::create_dir(&project)?;
    let file = project.join("moves.txt");
    fs::write(&file, TEXT)?;
    commit_file(&project)?;
    let mut args = vec!["--plugin-profile".into(), profile.clone().into_os_string()];
    if !with_git {
        args.push("--no-plugins".into());
    }
    let options = Options::take(&mut args, folder.path())?;
    let git = with_git
        .then(|| Git::install(&options, &project))
        .transpose()?;
    native_test::run_async(
        project,
        options,
        |_| {},
        async move |handle, app| {
            native_test::prepare_project_layout(handle, app).await?;
            let opening = handle.update(app, |ws, window, cx| {
                ws.open(file.clone(), window, cx);
                ws.sync(window, cx);
                ws.projects.active().editor.vim().doc.opening
            })?;
            start_session(handle, app).await?;
            if let Some(git) = &git {
                git.activate(handle, app).await?;
            }
            // All six runs pay for the same warm-up. Only the requested load runs between markers.
            move_cursor(handle, app, opening, "j", 1)?;
            move_cursor(handle, app, opening, "k", 0)?;
            handle.update(app, |ws, _, _| query(ws, git.as_ref()))??;
            app.background_executor()
                .timer(Duration::from_millis(250))
                .await;
            let capture = |app: &mut AsyncApp| {
                handle.update(app, |ws, window, _| {
                    ensure!(
                        !window.is_window_active(),
                        "hidden test window became active"
                    );
                    snapshot(ws, &file, &profile, git.as_ref(), scenario, seconds)
                })?
            };
            let before = capture(app)?;
            publish(ready.as_deref(), &before)?;
            let start = Instant::now();
            let (keys, queries) = load
                .drive(handle, app, opening, git.as_ref(), start + duration)
                .await?;
            let elapsed = start.elapsed();
            ensure!(elapsed >= duration);
            let mut after = capture(app)?;
            ensure!(
                before == after,
                "workspace changed during {scenario}: {before} -> {after}"
            );
            // Let deferred publications reach the workspace before accepting a quiet worker.
            app.background_executor()
                .timer(Duration::from_millis(250))
                .await;
            let drained = capture(app)?;
            ensure!(
                before == drained,
                "deferred work after {scenario}: {before} -> {drained}"
            );
            ensure!(fs::read_to_string(file)? == TEXT);
            after["elapsed_ms"] = json!(elapsed.as_millis());
            after["keys"] = json!(keys);
            after["queries"] = json!(queries);
            publish(done.as_deref(), &after)
        },
    )
}

fn commit_file(project: &Path) -> Result<()> {
    fixture_git(project, &["init", "-b", "main"])?;
    fixture_git(project, &["add", "moves.txt"])?;
    fixture_git(
        project,
        &[
            "-c",
            "user.name=Shortcut",
            "-c",
            "user.email=shortcut@example.invalid",
            "-c",
            "commit.gpgSign=false",
            "-c",
            "core.hooksPath=.git/no-hooks",
            "commit",
            "-m",
            "fixture",
        ],
    )?;
    Ok(())
}

impl Load {
    async fn drive(
        self,
        handle: WindowHandle<Workspace>,
        app: &mut AsyncApp,
        opening: u64,
        git: Option<&Git>,
        end: Instant,
    ) -> Result<(u64, u64)> {
        let executor = app.background_executor().clone();
        let pause = || {
            deadline::timeout(
                &executor,
                end.min(Instant::now() + Duration::from_millis(25)),
            )
        };
        let mut keys = 0;
        let mut queries = 0;
        match self {
            Load::Idle => deadline::timeout(&executor, end).await,
            Load::Keys => {
                while Instant::now() < end {
                    for (key, row) in [("j", 1), ("k", 0)] {
                        move_cursor(handle, app, opening, key, row)?;
                        keys += 1;
                        pause().await;
                    }
                }
                ensure!(keys > 0, "no checked key dispatches during workload");
            }
            Load::Query => {
                while Instant::now() < end {
                    handle.update(app, |ws, _, _| query(ws, git))??;
                    queries += 1;
                    pause().await;
                }
                ensure!(
                    queries > 0,
                    "no checked availability queries during workload"
                );
            }
        }
        Ok((keys, queries))
    }
}

fn query(ws: &Workspace, git: Option<&Git>) -> Result<()> {
    let context = ws.shortcut_context();
    ensure!(context.focus == "editor" && context.mode == "normal" && !ws.modal_open());
    let hints = ws.command_hints_for(&context);
    let args = json!({});
    let call = Call::user(Source::Keyboard);
    let check = |id: &str, key: &str| -> Result<()> {
        let keys = hints.keys(id, &args);
        ensure!(
            keys.iter().any(|label| label == key),
            "missing {key} for {id}: {keys:?}"
        );
        ws.command_registry().available(id, &args, &call, ws)?;
        Ok(())
    };
    check("file.save", "Ctrl+S")?;
    if let Some(git) = git {
        check(&git.command, "Space g g")?;
    }
    Ok(())
}

fn move_cursor(
    handle: WindowHandle<Workspace>,
    app: &mut AsyncApp,
    opening: u64,
    key: &'static str,
    row: usize,
) -> Result<()> {
    handle.update(app, |ws, window, cx| -> Result<()> {
        native_key(ws, key, window, cx)?;
        let doc = &ws.projects.active().editor.vim().doc;
        ensure!(
            doc.opening == opening && !doc.modified() && doc.location(doc.cursor) == (row, 0),
            "{key} missed row {row} of opening {opening}"
        );
        Ok(())
    })?
}

/// Read the supervisor publication itself. It can be newer than the most recent render.
fn snapshot(
    ws: &Workspace,
    file: &Path,
    profile: &Path,
    git: Option<&Git>,
    scenario: &str,
    seconds: u64,
) -> Result<Value> {
    check_document(ws, file)?;
    let project = ws.projects.active();
    ensure!(Some(normalized_path(&project.root)) == file.parent().map(normalized_path));
    ensure!(ws.plugins.active == Some(project.plugin_scope));
    let editor = &project.editor;
    let doc = &editor.vim().doc;
    let open_files = editor
        .buffers()
        .iter()
        .filter(|b| b.vim.doc.path.is_some())
        .count();
    ensure!(open_files == 1);
    let view = ws
        .plugins
        .session
        .as_ref()
        .context("session not started")?
        .view();
    ensure!(view.operation_root.as_deref().map(normalized_path) == Some(normalized_path(profile)));
    ensure!(view.installations_loaded && !view.startup_pending && view.repository_tools.is_empty());
    let mut counters = serde_json::Map::new();
    if let Some(git) = git {
        ensure!(
            view.installed.len() == 1 && view.workers.len() == 1 && view.runtime_status.len() == 1
        );
        ensure!(
            git.ready(&view, project.plugin_scope)
                && ws.command_registry().definition(&git.command).is_some()
        );
        ensure!(view.project_execution.get(&project.plugin_scope) == Some(&true));
        ensure!(
            view.workers
                .get(&git.namespace)
                .is_some_and(|&pid| pid != 0)
        );
        ensure!(
            view.installed
                .iter()
                .any(|r| r.release.digest == git.digest && r.enabled)
        );
        let stats = view
            .runtime_status
            .get(&git.namespace)
            .context("Git runtime")?;
        ensure!(
            stats.ready_modules > 0
                && stats.pending == 0
                && stats.errors == 0
                && stats.completed > 0
        );
        let status = json!({
            "generation": stats.generation, "ready_modules": stats.ready_modules,
            "pending": stats.pending, "completed": stats.completed,
            "errors": stats.errors, "service_requests": stats.service_requests,
        });
        counters.insert(git.namespace.clone(), status);
    } else {
        ensure!(view.workers.is_empty() && view.installed.is_empty() && view.modules.is_empty());
    }
    let plugins = view
        .installed
        .iter()
        .filter(|record| record.enabled)
        .map(|record| {
            let release = &record.release;
            json!({
                "namespace": release.manifest.identity().namespace(),
                "version": release.manifest.version,
                "digest": release.digest,
            })
        })
        .collect::<Vec<_>>();
    Ok(json!({
        "pid": std::process::id(), "version": env!("CARGO_PKG_VERSION"),
        "scenario": scenario, "seconds": seconds,
        "file": file, "opening": doc.opening, "revision": doc.revision,
        "open_files": open_files, "language_servers": view.language_servers.len(),
        "plugins": plugins, "workers": view.workers, "runtime_status": counters,
    }))
}

struct Git {
    namespace: String,
    digest: String,
    command: String,
    head: String,
}

impl Git {
    fn install(options: &Options, project: &Path) -> Result<Self> {
        let zip =
            PathBuf::from(env::var_os("NANOBUG_GIT_PLUGIN_ZIP").context("NANOBUG_GIT_PLUGIN_ZIP")?);
        let store = options.clone().store()?;
        let prepared = store.prepare(&zip)?;
        let grants = prepared.release.manifest.permissions.clone();
        let release = store.install(prepared, &grants)?.release;
        let namespace = release.manifest.identity().namespace();
        let head = String::from_utf8(fixture_git(project, &["rev-parse", "HEAD"])?)?;
        Ok(Self {
            command: command_id(&namespace, "open"),
            namespace,
            digest: release.digest,
            head: head.trim().into(),
        })
    }

    fn ready(&self, view: &View, scope: u64) -> bool {
        view.modules.iter().any(|(key, state)| {
            key.namespace == self.namespace
                && key.instance.project == scope
                && *state == State::Ready
        })
    }

    async fn configure(&self, handle: WindowHandle<Workspace>, app: &mut AsyncApp) -> Result<()> {
        wait(handle, app, |ws| {
            ws.command_registry().definition(&self.command).is_some()
                && self.ready(&ws.plugins.view, ws.projects.active().plugin_scope)
        })
        .await?;
        let git = env::split_paths(&env::var_os("PATH").context("PATH")?)
            .map(|path| path.join("git.exe"))
            .find(|path| path.is_file())
            .context("git.exe")?;
        let (reply, applied) = async_channel::bounded(1);
        let before = handle.update(app, |ws, _, _| -> Result<_> {
            let session = ws.plugins.session.as_ref().context("plugin session")?;
            session.send(Action::SetProjectExecution(
                ws.projects.active().plugin_scope,
                true,
            ))?;
            session.send(Action::WriteSettings(
                SettingsWrite::Manifest {
                    namespace: self.namespace.clone(),
                    digest: self.digest.clone(),
                    scope: ConfigScope::AllProjects,
                    owner_was_absent: true,
                    fields: vec![SettingPatch {
                        id: "git-path".into(),
                        before: BTreeMap::new(),
                        after: BTreeMap::from([("git-path".into(), json!(git))]),
                        restore_snapshot: false,
                    }],
                },
                reply,
            ))?;
            Ok(ws.plugins.view.runtime_status[&self.namespace].completed)
        })??;
        wait(handle, app, |_| !applied.is_empty() || applied.is_closed()).await?;
        applied.try_recv()?.map_err(anyhow::Error::msg)?;
        wait(handle, app, |ws| {
            ws.project_trust_area().is_none()
                && ws
                    .plugins
                    .view
                    .project_execution
                    .get(&ws.projects.active().plugin_scope)
                    == Some(&true)
                && ws
                    .plugins
                    .view
                    .runtime_status
                    .get(&self.namespace)
                    .is_some_and(|s| s.completed > before && s.pending == 0)
        })
        .await
    }

    /// A registered command is insufficient proof. Execute it and verify the fixture commit.
    async fn activate(&self, handle: WindowHandle<Workspace>, app: &mut AsyncApp) -> Result<()> {
        self.configure(handle, app).await?;
        let opening = handle.update(app, |ws, window, cx| -> Result<_> {
            let count = ws.plugins.view.runtime_status[&self.namespace].completed;
            for key in ["space", "g", "g"] {
                native_key(ws, key, window, cx)?;
            }
            Ok(count)
        })??;
        wait(handle, app, |ws| {
            ws.project_trust_area().is_some()
                || ws.plugins.surface.native().is_some_and(|panel| {
                    panel.frame().panes.iter().any(|pane| {
                        pane.id == "history"
                            && matches!(
                                 &pane.content, Content::List{rows,..}
                                 if rows.iter().any(|row|row.id==self.head)
                            )
                    })
                })
        })
        .await?;
        handle.update(app, |ws, window, cx| -> Result<()> {
            ensure!(
                ws.project_trust_area().is_none(),
                "Git blocked by project trust prompt"
            );
            ensure!(ws.plugins.view.runtime_status[&self.namespace].completed > opening);
            ensure!(
                ws.plugins
                    .surface
                    .key
                    .as_ref()
                    .is_some_and(|key| key.namespace == self.namespace)
            );
            native_key(ws, "q", window, cx)
        })??;
        wait(handle, app, |ws| {
            ws.plugins.surface.native().is_none()
                && !ws.plugins.view.startup_pending
                && ws.plugins.view.repository_tools.is_empty()
                && ws
                    .plugins
                    .view
                    .runtime_status
                    .get(&self.namespace)
                    .is_some_and(|s| s.pending == 0)
        })
        .await
    }
}

fn publish(path: Option<&Path>, evidence: &Value) -> Result<()> {
    if let Some(path) = path {
        StagedFile::new(path, &serde_json::to_vec(evidence)?)?.create_new()?;
    }
    Ok(())
}

fn check_document(ws: &Workspace, file: &Path) -> Result<()> {
    let context = ws.shortcut_context();
    ensure!(context.focus == "editor" && context.mode == "normal" && !ws.modal_open());
    let doc = &ws.projects.active().editor.vim().doc;
    ensure!(
        doc.path.as_deref().map(normalized_path) == Some(normalized_path(file)),
        "expected {file:?}, got {:?}",
        doc.path
    );
    ensure!(
        doc.text == TEXT && !doc.modified(),
        "unexpected document bytes {} or modified state {}",
        doc.text.len(),
        doc.modified()
    );
    ensure!(doc.location(doc.cursor) == (0, 0));
    Ok(())
}
