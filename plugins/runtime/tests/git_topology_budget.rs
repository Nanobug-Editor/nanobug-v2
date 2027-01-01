//! Exercise accumulated Git topology rows with the real guest and unchanged runtime fuel budgets.

use anyhow::{Context, Result, bail, ensure};
use nanobug_plugin_sdk::{
    Input, Instance, Output, PluginEvent, Service, ServiceResult,
    panel::{Content, Panel},
};
use nanobug_plugin_wire::{Reply, Request, WIRE, receive, send};
use nanobug_ui_model::{OwnerContext, panel::ListSnapshotCache};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    fs::File,
    io::{BufReader, copy},
    path::Path,
    process::{Child, ChildStdin, Command, Stdio},
    sync::mpsc::{self, Receiver},
    time::Duration,
};

/// Own one real WASM worker, keeping synchronous calls bounded and cleaning up failed runs.
struct Worker {
    /// Isolated runtime process; its ordinary interactive fuel policy is not overridden.
    child: Child,
    /// JSON-line request pipe into the runtime.
    input: ChildStdin,
    /// Replies decoded on a dedicated reader so a trapped guest cannot hang the test.
    replies: Receiver<Result<Reply, String>>,
    /// Next wire request ID, independent of the guest's service continuation tokens.
    next_id: u64,
    /// Resolve compact list references exactly as the production Session does before publication.
    lists: ListSnapshotCache,
    /// Size of the last unexpanded wire reply, before host-side baseline resolution.
    last_wire_bytes: usize,
    /// Number of literal history rows in the latest wire reply, absent if its pane is hidden.
    last_history_rows: Option<usize>,
    /// Guest compute excludes worker startup, pipe transfer, and host baseline materialization.
    last_compute_us: u64,
    /// Time spent resolving retained rows on the host after decoding the wire reply.
    last_resolve: Duration,
    /// End-to-end request time including JSON transfer and retained baseline resolution.
    last_roundtrip: Duration,
    /// Exercise durable navigation checkpoints when the installed host negotiates UI storage.
    ui_state_enabled: bool,
    /// Exercise the negotiated publisher with actual host acknowledgements in the same fuel lane.
    ui_grant: Option<nanobug_plugin_sdk::ui::Grant>,
    ui_store: nanobug_ui_model::SceneStore,
    ui_adapter: nanobug_ui_model::panel::NativeResourceAdapter,
}

impl Worker {
    /// Start the built runtime and verify its wire handshake before loading any guest.
    fn start() -> Result<Self> {
        // Windows acceptance can use the matching optimized release without extending deadlines
        // to accommodate Cranelift's debug-build compilation cost.
        let runtime = std::env::var_os("NANOBUG_TEST_RUNTIME")
            .unwrap_or_else(|| env!("CARGO_BIN_EXE_nanobug-plugin-runtime").into());
        let mut command = Command::new(runtime);
        command
            .arg("wasm")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            command.creation_flags(0x0800_0000);
        }
        let mut child = command.spawn().context("start topology WASM worker")?;
        let input = child.stdin.take().context("runtime stdin")?;
        let output = child.stdout.take().context("runtime stdout")?;
        let (sender, replies) = mpsc::channel();
        std::thread::spawn(move || {
            let mut output = BufReader::new(output);
            loop {
                let reply = match receive::<Reply>(&mut output) {
                    Ok(Some(reply)) => Ok(reply),
                    Ok(None) => break,
                    Err(error) => Err(error.to_string()),
                };
                let failed = reply.is_err();
                if sender.send(reply).is_err() || failed {
                    break;
                }
            }
        });
        let worker = Self {
            child,
            input,
            replies,
            next_id: 1,
            lists: ListSnapshotCache::default(),
            last_wire_bytes: 0,
            last_history_rows: None,
            last_compute_us: 0,
            last_resolve: Duration::ZERO,
            last_roundtrip: Duration::ZERO,
            ui_state_enabled: false,
            ui_grant: None,
            ui_store: Default::default(),
            ui_adapter: Default::default(),
        };
        ensure!(
            matches!(worker.next()?, Reply::Hello { wire: WIRE }),
            "runtime handshake"
        );
        Ok(worker)
    }

    /// Consume one reply with a finite startup/execution deadline.
    fn next(&self) -> Result<Reply> {
        self.replies
            .recv_timeout(Duration::from_secs(30))
            .context("topology reply deadline")?
            .map_err(anyhow::Error::msg)
    }

    fn enable_publication(&mut self) {
        use nanobug_plugin_sdk::ui::*;
        let handle = self.ui_store.open(OwnerContext::new(9, 1), 1).unwrap();
        self.ui_grant = Some(Grant {
            contract: CONTRACT.into(),
            session: 9,
            surfaces: vec![handle],
            guards: vec![],
        });
        self.ui_state_enabled = true;
    }

    /// Resolve the host's acknowledged scene, including when a stale callback
    /// was correctly ignored and therefore sent no replacement transaction.
    fn current_scene(&mut self) -> Result<nanobug_plugin_sdk::GridSurface> {
        let owner = OwnerContext::new(9, 1);
        let grant = self.ui_grant.as_ref().context("missing UI grant")?;
        let scene = self
            .ui_store
            .surface(owner, grant.surfaces[0])
            .context("missing Git scene")?;
        let panel = self.ui_adapter.prepare(scene).map_err(anyhow::Error::msg)?;
        Ok(nanobug_plugin_sdk::GridSurface {
            panel: Some(panel),
            ..Default::default()
        })
    }

    /// Execute `request` and reject errors, including fuel exhaustion, instead of accepting a stale frame.
    fn result(&mut self, id: u64, request: Request) -> Result<Output> {
        let started = std::time::Instant::now();
        let control = matches!(&request, Request::Call { input, .. }
            if matches!(&input.event, PluginEvent::UiPublication { .. }));
        let ordinary = matches!(&request, Request::Call { input, .. }
            if matches!(&input.event, PluginEvent::Ui { .. } | PluginEvent::Command { .. }));
        send(&mut self.input, &request)?;
        let reply = self.next()?;
        self.last_wire_bytes = serde_json::to_vec(&reply)?.len();
        match reply {
            Reply::Result {
                id: actual,
                mut output,
                timing,
            } if actual == id => {
                self.last_compute_us = timing.map_or(0, |timing| timing.compute_us);
                if self.ui_grant.is_some() {
                    if let Some(publication) = output.ui.take() {
                        use nanobug_plugin_sdk::ui::*;
                        let owner = OwnerContext::new(9, 1);
                        let receipt = self.ui_store.apply(owner, &publication.transaction);
                        ensure!(
                            matches!(receipt, UiReceipt::Accepted { .. }),
                            "host rejected: {receipt:?}"
                        );
                        let handle = self.ui_grant.as_ref().unwrap().surfaces[0];
                        let panel = self
                            .ui_adapter
                            .prepare(self.ui_store.surface(owner, handle).unwrap())
                            .map_err(anyhow::Error::msg)?;
                        self.last_history_rows =
                            panel.panes.iter().find_map(|pane| match &pane.content {
                                Content::List { rows, .. } if pane.id == "history" => {
                                    Some(rows.len())
                                }
                                _ => None,
                            });
                        output.surface = Some(nanobug_plugin_sdk::GridSurface {
                            panel: Some(panel),
                            ..Default::default()
                        });
                        let metrics = (
                            self.last_compute_us,
                            self.last_wire_bytes,
                            self.last_history_rows,
                        );
                        let acknowledgement = self.call(PluginEvent::UiPublication {
                            notice: Notice::Receipt { receipt },
                        })?;
                        ensure!(
                            acknowledgement.services.is_empty(),
                            "receipt ran business requests"
                        );
                        (
                            self.last_compute_us,
                            self.last_wire_bytes,
                            self.last_history_rows,
                        ) = metrics;
                    }
                    if output.ui_maintenance && !control {
                        let metrics = (
                            self.last_compute_us,
                            self.last_wire_bytes,
                            self.last_history_rows,
                        );
                        let mut complete = false;
                        for _ in 0..2048 {
                            let reply = self.call(PluginEvent::UiPublication {
                                notice: nanobug_plugin_sdk::ui::Notice::Maintenance,
                            })?;
                            ensure!(
                                reply.services.is_empty() && reply.ui_state.is_empty(),
                                "cleanup reran business work"
                            );
                            if !reply.ui_maintenance {
                                complete = true;
                                break;
                            }
                        }
                        ensure!(complete, "UI cleanup did not quiesce");
                        output.surface = Some(self.current_scene()?);
                        (
                            self.last_compute_us,
                            self.last_wire_bytes,
                            self.last_history_rows,
                        ) = metrics;
                    }
                    self.last_roundtrip = started.elapsed();
                    return Ok(*output);
                }
                let panel = output
                    .surface
                    .as_mut()
                    .and_then(|surface| surface.panel.as_mut())
                    .context("Git reply omitted its native panel")?;
                self.last_history_rows = panel.panes.iter().find_map(|pane| match &pane.content {
                    Content::List { rows, .. } if pane.id == "history" => Some(rows.len()),
                    _ => None,
                });
                if ordinary {
                    // The context menu has its own action payload, independent of list length.
                    let menu_bytes = panel
                        .context_menu
                        .as_ref()
                        .map(serde_json::to_vec)
                        .transpose()?
                        .map_or(0, |data| data.len());
                    ensure!(
                        menu_bytes < 16 * 1024
                            && self.last_wire_bytes.saturating_sub(menu_bytes) < 16 * 1024,
                        "ordinary publication sent {} bytes (menu: {menu_bytes}) instead of a compact reference",
                        self.last_wire_bytes
                    );
                }
                let resolving = std::time::Instant::now();
                // Match Session's opted-in retention for hydrated panels that are still hidden.
                let closed = panel.closed;
                if self.ui_state_enabled {
                    panel.closed = false;
                }
                let resolved = self.lists.resolve(panel);
                panel.closed = closed;
                resolved.map_err(anyhow::Error::msg)?;
                self.last_resolve = resolving.elapsed();
                self.last_roundtrip = started.elapsed();
                Ok(*output)
            }
            reply => bail!("topology request {id} failed: {reply:?}"),
        }
    }

    /// Load the package's `wasm` module and open its Git panel through the ordinary command event.
    fn open(&mut self, wasm: std::path::PathBuf) -> Result<Output> {
        let id = self.next_id;
        self.next_id += 1;
        let mut opening = input(PluginEvent::Command {
            id: "open".into(),
            argument: Value::Null,
        });
        opening.ui_state_enabled = self.ui_state_enabled;
        opening.ui = self.ui_grant.clone();
        self.result(
            id,
            Request::Open {
                compatibility: None,
                id,
                wasm,
                instance: instance(),
                interactive: true,
                input: Box::new(opening),
            },
        )
    }

    /// Run `event` in the retained instance; UI events receive the runtime's normal 6M fuel budget.
    fn call(&mut self, event: PluginEvent) -> Result<Output> {
        let id = self.next_id;
        self.next_id += 1;
        let mut input = input(event);
        input.ui_state_enabled = self.ui_state_enabled;
        input.ui = self.ui_grant.clone();
        self.result(
            id,
            Request::Call {
                id,
                instance: instance(),
                interactive: true,
                input: Box::new(input),
            },
        )
    }

    /// Send a normal UI `action` and its declared `argument`, without a service-result budget override.
    fn ui(&mut self, action: &str, argument: Value) -> Result<Output> {
        self.call(PluginEvent::Ui {
            action: action.into(),
            argument,
        })
    }

    /// Deliver a complete synthetic helper `reply` through the existing data-continuation policy.
    fn service(&mut self, token: u32, reply: Value) -> Result<Output> {
        self.call(PluginEvent::ServiceResult {
            result: ServiceResult {
                token,
                value: Ok(json!({"code":0,"truncated":false,"stderr":"",
                "stdout":json!({"result":{"Ok":reply}}).to_string()})),
            },
        })
    }

    /// Complete the initial repository read so subsequent history replies also checkpoint real UI data.
    fn seed_repository(&mut self, opening: &Output) -> Result<Output> {
        let request = opening
            .services
            .first()
            .context("initial repository snapshot request")?;
        self.service(
            request.token,
            json!({"kind":"snapshot","snapshot":{
                "root":"C:/fixture", "head":oid(0), "branch":"main",
                "references":[{"name":"refs/heads/main", "display":"main", "kind":"local",
                    "oid":oid(0), "upstream":null, "current":true}],
                "files":[], "remotes":[], "upstream":null, "merge":null
            }}),
        )
    }
}

impl Drop for Worker {
    /// Ensure a failed fuel assertion never leaves a runtime process running.
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Use one synthetic project; external Git execution is replaced only at its helper reply boundary.
fn instance() -> Instance {
    Instance {
        project: 1,
        module: "git".into(),
    }
}

/// Supply the current trusted native contract and configured Git path for each `event`.
fn input(event: PluginEvent) -> Input {
    Input {
        syntax_highlighting: false,
        event,
        document: None,
        document_filetype: None,
        document_profile: None,
        ui_state_enabled: false,
        ui_state: None,
        file_changes_contract: None,
        ui: None,
        native_panel_contract: Some(nanobug_plugin_sdk::panel::CONTRACT.into()),
        settings: BTreeMap::from([("git-path".into(), json!("C:/Git/git.exe"))]),
        draft: String::new(),
        viewport: None,
        canvas_sync: None,
        open_documents: vec![],
    }
}

/// Produce a deterministic SHA-shaped identifier for synthetic commit `index`.
fn oid(index: usize) -> String {
    format!("{:040x}", index + 1)
}

/// Build `count` topologically ordered commits as repeated diamonds, retaining ordered true parents.
fn commits(count: usize) -> Vec<Value> {
    (0..count).map(|index| {
        let parents: Vec<_> = match index % 4 {
            0 => vec![index + 1, index + 2],
            1 => vec![index + 2],
            2 | 3 => vec![index + 1],
            _ => unreachable!(),
        }.into_iter().filter(|parent| *parent < count).map(oid).collect();
        json!({"oid":oid(index),"subject":format!("提交 {index:04}: preserve topology while browsing history"),
            "message":"","author":"Topology test","time":"2026-12-02 12:00:00",
            "references":if index == 0 { "HEAD -> main, origin/main" } else { "" },"parents":parents})
    }).collect()
}

#[test]
#[ignore = "requires a built Git ZIP; retains the real 6M interactive fuel ceiling"]
fn negotiated_git_pages_and_acknowledgements_keep_bounded_work() -> Result<()> {
    let archive = std::env::var_os("NANOBUG_GIT_PLUGIN_ZIP").context("Git ZIP")?;
    let temp = tempfile::tempdir()?;
    let wasm = temp.path().join("git.wasm");
    let mut zip = zip::ZipArchive::new(File::open(archive)?)?;
    copy(
        &mut zip.by_name("nanobug_git_plugin.wasm")?,
        &mut File::create(&wasm)?,
    )?;
    let count = std::env::var("NANOBUG_GIT_HISTORY_TARGET")
        .ok()
        .and_then(|n| n.parse::<usize>().ok())
        .unwrap_or(10_000);
    let commits = commits(count);
    let mut worker = Worker::start()?;
    worker.enable_publication();
    let opened = worker.open(wasm)?;
    worker.seed_repository(&opened)?;
    let requested = worker.ui(
        "enter-reference",
        json!({"pane":"local","id":"refs/heads/main"}),
    )?;
    let mut token = history_request(&requested, "refs/heads/main", 0)?;
    for start in (0..count).step_by(100) {
        let end = (start + 100).min(count);
        let reply = history_reply(&commits[start..end], start, end < count);
        let loaded = worker
            .service(token, reply)
            .with_context(|| format!("page ending at {end}"))?;
        ensure!(
            list(&loaded, "history")?.0.len() == end,
            "missing page rows"
        );
        if end % 1000 == 0 {
            eprintln!(
                "negotiated {end}: data compute={}us wire={}B",
                worker.last_compute_us, worker.last_wire_bytes
            );
        }
        if end < count {
            let next = worker
                .ui("more-history", json!({"pane":"history"}))
                .with_context(|| format!("request after {end}"))?;
            token = history_request(&next, &oid(0), end)?;
        }
    }
    Ok(())
}

/// Compact repository checkpoints expand into paths, ancestor rows and acknowledged UI resources.
/// Exercise both cold restoration and the following ordinary-budget gestures with no user profile.
#[test]
#[ignore = "requires a built Git ZIP; retains the real runtime fuel policy"]
fn negotiated_git_cold_work_tree_restores_long_paths_and_keeps_gestures_bounded() -> Result<()> {
    let archive = std::env::var_os("NANOBUG_GIT_PLUGIN_ZIP").context("Git ZIP")?;
    let temp = tempfile::tempdir()?;
    let wasm = temp.path().join("git.wasm");
    let mut zip = zip::ZipArchive::new(File::open(archive)?)?;
    copy(
        &mut zip.by_name("nanobug_git_plugin.wasm")?,
        &mut File::create(&wasm)?,
    )?;
    let paths: Vec<_> = (0..2800).map(|index| format!(
        ".codex/work/unified-ui-updates/before-{}/src/grid/windows/plugin_surface/native/module-{index:04}.rs",
        index % 17)).collect();
    let files: Vec<_> = paths
        .iter()
        .map(|path| {
            json!({
                "path":path,"status":"A","source":{"kind":"unstaged"},"version":"a".repeat(64)
            })
        })
        .collect();
    let mut first = Worker::start()?;
    first.enable_publication();
    let opened = first.open(wasm.clone())?;
    let loaded = first.service(opened.services[0].token, json!({"kind":"snapshot","snapshot":{
        "root":"C:/fixture","head":oid(0),"branch":"main",
        "references":[{"name":"refs/heads/main","display":"main","kind":"local","oid":oid(0),"upstream":null,"current":true}],
        "files":files,"remotes":[],"upstream":null,"merge":null
    }}))?;
    let mut saved = loaded.ui_state;
    let requested = first.ui(
        "enter-reference",
        json!({"pane":"local","id":"refs/heads/main"}),
    )?;
    saved.extend(requested.ui_state);
    let commits = commits(40);
    let loaded = first.service(requested.services[0].token, json!({"kind":"history_delta",
        "entries":commits.iter().map(|commit| json!({"oid":commit["oid"],"parents":commit["parents"],"references":commit["references"]})).collect::<Vec<_>>(),
        "commits":commits,"more":false}))?;
    saved.extend(loaded.ui_state);
    drop(first);

    let mut cold = Worker::start()?;
    cold.enable_publication();
    let mut opening = input(PluginEvent::Open);
    opening.ui = cold.ui_grant.clone();
    opening.ui_state_enabled = true;
    opening.ui_state = Some(nanobug_plugin_sdk::ui_state::Snapshot { values: saved });
    let id = cold.next_id;
    cold.next_id += 1;
    let restored = cold.result(
        id,
        Request::Open {
            compatibility: None,
            id,
            wasm,
            instance: instance(),
            interactive: true,
            input: Box::new(opening),
        },
    )?;
    ensure!(
        restored.services.is_empty() && restored.ui_state.is_empty(),
        "cold restore queried Git or rewrote the checkpoint"
    );
    ensure!(
        list(&restored, "history")?.0.len() == 40,
        "cold restore lost history"
    );
    ensure!(
        list(&restored, "work-files")?
            .0
            .iter()
            .filter(|row| row.expanded.is_none())
            .count()
            == paths.len(),
        "cold restore lost pending files"
    );
    eprintln!(
        "cold 2800 long paths: compute={}us, wire={}B",
        cold.last_compute_us, cold.last_wire_bytes
    );
    cold.call(PluginEvent::Command {
        id: "open".into(),
        argument: Value::Null,
    })?;
    let work = cold.ui("section", json!({"section":"commit"}))?;
    ensure!(
        panel(&work)?.focus.as_deref() == Some("work-files"),
        "first work gesture lost focus"
    );
    let selected = format!("unstaged:{}", paths[0]);
    let checked = cold.ui("check-file", json!({"pane":"work-files","id":selected}))?;
    let frame = panel(&checked)?;
    let rows = list(&checked, "work-files")?.0;
    let (index, row) = rows
        .iter()
        .enumerate()
        .find(|(_, row)| row.id == selected)
        .context("restored leaf")?;
    ensure!(
        frame.row("work-files", index, row).checkbox
            == Some(nanobug_plugin_sdk::panel::CheckState::Checked),
        "cold tree did not repaint its first checkbox"
    );
    eprintln!(
        "cold first checkbox: compute={}us, wire={}B",
        cold.last_compute_us, cold.last_wire_bytes
    );
    Ok(())
}

/// Require a valid complete native `output` before inspecting rows or menu/focus transitions.
#[test]
#[ignore = "requires a built Git ZIP and the production interactive budget"]
fn negotiated_git_directory_checks_remain_bounded() -> Result<()> {
    let archive = std::env::var_os("NANOBUG_GIT_PLUGIN_ZIP").context("Git ZIP")?;
    let temp = tempfile::tempdir()?;
    let wasm = temp.path().join("git.wasm");
    let mut zip = zip::ZipArchive::new(File::open(archive)?)?;
    copy(
        &mut zip.by_name("nanobug_git_plugin.wasm")?,
        &mut File::create(&wasm)?,
    )?;
    let count = std::env::var("NANOBUG_GIT_CHECK_FILES")
        .ok()
        .and_then(|value| value.parse::<usize>().ok())
        .unwrap_or(252);
    let files: Vec<_> = (0..count).map(|index| json!({
        "path":format!(".codex/work/before-{}/src/grid/windows/module-{index:04}.rs", index % 12),
        "status":"A","source":{"kind":"unstaged"},"version":"a".repeat(64)
    })).collect();
    let snapshot = json!({"root":"C:/fixture","head":oid(0),"branch":"main","references":[],
        "files":files,"remotes":[],"upstream":null,"merge":null});
    let mut worker = Worker::start()?;
    worker.enable_publication();
    let opened = worker.open(wasm)?;
    worker.service(
        opened.services[0].token,
        json!({"kind":"snapshot","snapshot":snapshot}),
    )?;
    let work = worker.ui("section", json!({"section":"commit"}))?;
    worker.service(work.services[0].token, json!({"kind":"work_preview","snapshot":snapshot,"diff":null,"diff_error":null,"message":""}))?;
    for checked in [true, false, true, false] {
        let output = worker.ui(
            "check-file",
            json!({"pane":"work-files","id":"group:unstaged"}),
        )?;
        let frame = panel(&output)?;
        let rows = list(&output, "work-files")?.0;
        let expected = if checked {
            nanobug_plugin_sdk::panel::CheckState::Checked
        } else {
            nanobug_plugin_sdk::panel::CheckState::Unchecked
        };
        let matched = rows
            .iter()
            .enumerate()
            .filter(|(index, row)| {
                row.id.starts_with("unstaged:")
                    && frame.row("work-files", *index, row).checkbox == Some(expected)
            })
            .count();
        ensure!(
            matched == count,
            "incomplete batch selection: {matched}/{count}"
        );
        eprintln!(
            "directory {count} checked={checked}: compute={}us wire={}B settled={:?}",
            worker.last_compute_us, worker.last_wire_bytes, worker.last_roundtrip
        );
        if checked {
            let refresh = worker.ui("refresh", json!({"pane":"work-files"}))?;
            worker.service(refresh.services[0].token, json!({"kind":"work_preview","snapshot":snapshot,"diff":null,"diff_error":null,"message":""}))?;
            worker.ui("escape", json!({"pane":"work-files"}))?;
            let closed = worker.ui("close", json!({"pane":"commit"}))?;
            ensure!(
                panel(&closed)?.closed,
                "q did not close after a large selection"
            );
            // The history command leaves the working tree. Return through the commit
            // activity and settle its automatic preview before toggling again.
            let reopened = worker.call(PluginEvent::Command {
                id: "commit-files".into(),
                argument: Value::Null,
            })?;
            ensure!(
                !panel(&reopened)?.closed,
                "large selection blocked reopening"
            );
            let preview = reopened.services.first().context("reopened work preview")?;
            worker.service(preview.token, json!({
                "kind":"work_preview","snapshot":snapshot,"diff":null,"diff_error":null,"message":""
            }))?;
        }
    }
    Ok(())
}

/// Require a valid complete native `output` before inspecting rows or menu/focus transitions.
fn panel(output: &Output) -> Result<&Panel> {
    let panel = output
        .surface
        .as_ref()
        .and_then(|surface| surface.panel.as_ref())
        .context("Git panel missing")?;
    // Worker already validates legacy frames through ListSnapshotCache and negotiated scenes
    // through NativeResourceAdapter. Do not reapply the old 16 MiB wire cap to hydrated resources.
    Ok(panel)
}

/// Inspect the named `pane` as an actual native list, returning its rows and selection.
fn list<'a>(
    output: &'a Output,
    pane: &str,
) -> Result<(&'a nanobug_plugin_sdk::panel::Rows, Option<&'a str>)> {
    let content = &panel(output)?
        .panes
        .iter()
        .find(|item| item.id == pane)
        .with_context(|| format!("missing pane {pane}"))?
        .content;
    let Content::List { rows, selected, .. } = content else {
        bail!("{pane} is not a list");
    };
    Ok((rows, selected.as_deref()))
}

/// Verify that the first `count` fixture commits and complete two-lane graph survive publication.
fn assert_history(output: &Output, count: usize) -> Result<()> {
    let (rows, _) = list(output, "history")?;
    ensure!(
        rows.len() == count,
        "history omitted rows: {} != {count}",
        rows.len()
    );
    for (index, row) in rows.iter().enumerate() {
        ensure!(
            row.id == oid(index),
            "commit identity/order changed at row {index}"
        );
        let graph = row.graph.as_ref().context("history row lost topology")?;
        ensure!(
            graph.lanes == 2 && graph.node < 2,
            "invalid diamond lane placement"
        );
        ensure!(
            row.columns.len() == 5 && row.columns[0].text == row.id[..8],
            "topology displaced metadata columns"
        );
        if index % 4 == 0 {
            ensure!(graph.outgoing.len() == 2, "merge row lost a parent edge");
        }
        if index + 1 == 1_000 {
            ensure!(graph.outgoing.is_empty(), "root has a false parent edge");
        } else {
            ensure!(
                !graph.outgoing.is_empty(),
                "loaded page falsely terminates an ancestor edge"
            );
        }
    }
    Ok(())
}

/// A branch switch reconciles identities and decorations. Only subsequent pages
/// append a plain list of summaries anchored at the selected tip.
fn history_reply(batch: &[Value], skip: usize, more: bool) -> Value {
    if skip > 0 {
        return json!({"kind":"history","commits":batch,"more":more});
    }
    let entries = batch
        .iter()
        .map(|commit| {
            json!({
                "oid":commit["oid"], "parents":commit["parents"], "references":commit["references"]
            })
        })
        .collect::<Vec<_>>();
    json!({"kind":"history_delta","entries":entries,"commits":batch,"more":more})
}

/// Verify the helper reference or immutable pagination tip and return its issued token.
fn history_request(output: &Output, tip: &str, skip: usize) -> Result<u32> {
    ensure!(output.services.len() == 1, "one history request expected");
    let service = &output.services[0];
    let Service::RunToolInput { stdin, .. } = &service.operation else {
        bail!("expected helper input");
    };
    let request: Value = serde_json::from_str(stdin)?;
    if skip == 0 {
        let operation = &request["operation"];
        ensure!(
            operation["kind"] == "history_delta"
                && operation["reference"] == tip
                && operation["known"]
                    .as_array()
                    .is_some_and(|known| known.len() <= 100),
            "expected branch reconciliation for {tip}"
        );
        return Ok(service.token);
    }
    ensure!(
        matches!(
            request["operation"]["kind"].as_str(),
            Some("history" | "history_preview")
        ),
        "wrong helper request"
    );
    ensure!(
        request["operation"]["reference"] == tip,
        "pagination lost its tip anchor"
    );
    ensure!(request["operation"]["skip"] == skip, "history skip changed");
    if request["operation"]["kind"] == "history_preview" {
        ensure!(
            request["operation"]["commit"] == oid(skip - 1) && request["operation"]["parent"] == 0,
            "combined request changed its detail target"
        );
    }
    Ok(service.token)
}

/// One thousand merged commits must retain complete graphs and ordinary-budget UI interactions.
#[test]
#[ignore = "requires a built Git package selected by NANOBUG_GIT_PLUGIN_ZIP"]
fn real_git_thousand_commit_topology_keeps_interactive_fuel_budget() -> Result<()> {
    let archive =
        std::env::var_os("NANOBUG_GIT_PLUGIN_ZIP").context("set NANOBUG_GIT_PLUGIN_ZIP")?;
    let temp = tempfile::tempdir()?;
    let wasm = temp.path().join("git.wasm");
    let mut zip = zip::ZipArchive::new(File::open(Path::new(&archive))?)?;
    copy(
        &mut zip.by_name("nanobug_git_plugin.wasm")?,
        &mut File::create(&wasm)?,
    )?;
    let commits = commits(1_000);
    let mut worker = Worker::start()?;
    let opening = worker.open(wasm)?;
    worker.seed_repository(&opening)?;
    let requested = worker.ui(
        "enter-reference",
        json!({"pane":"local","id":"refs/heads/main"}),
    )?;
    let mut token = history_request(&requested, "refs/heads/main", 0)?;
    let started = std::time::Instant::now();
    for page in 0..10 {
        let end = (page + 1) * 100;
        let batch = &commits[page * 100..end];
        let reply = history_reply(batch, page * 100, end < commits.len());
        let loaded = worker.service(token, reply)?;
        assert_history(&loaded, end)?;
        if end < commits.len() {
            let more = worker.ui("more-history", json!({"pane":"history"}))?;
            assert_history(&more, end)?;
            token = history_request(&more, &oid(0), end)?;
        }
    }
    eprintln!(
        "real WASM: 1,000 topology rows across ten pages in {:?}",
        started.elapsed()
    );

    let selected_id = oid(997);
    let selected = worker.ui("select", json!({"pane":"history","id":selected_id}))?;
    assert_history(&selected, commits.len())?;
    ensure!(
        list(&selected, "history")?.1 == Some(selected_id.as_str()),
        "selection was lost"
    );

    let menu = worker.ui("menu", json!({"pane":"history","id":selected_id}))?;
    assert_history(&menu, commits.len())?;
    ensure!(panel(&menu)?.context_menu.is_some(), "menu did not open");
    let escaped = worker.ui("escape", json!({"pane":"history"}))?;
    assert_history(&escaped, commits.len())?;
    ensure!(
        panel(&escaped)?.context_menu.is_none() && !panel(&escaped)?.closed,
        "Escape did not dismiss only the menu"
    );

    let detail = worker.ui("open-commit", json!({"pane":"history","id":selected_id}))?;
    let (summary, _) = list(&detail, "history-summary")?;
    ensure!(
        summary.len() == 1 && summary[0].id == selected_id,
        "detail summary changed commit"
    );
    ensure!(
        summary[0].graph.is_none(),
        "summary should release the graph column"
    );
    ensure!(
        panel(&detail)?
            .panes
            .iter()
            .all(|pane| pane.id != "history-next"),
        "detail should release all footer rows"
    );
    let returned = worker.ui("escape", json!({"pane":"history-summary"}))?;
    assert_history(&returned, commits.len())?;
    ensure!(
        list(&returned, "history")?.1 == Some(selected_id.as_str()),
        "return lost history selection"
    );

    let local = worker.ui("escape", json!({"pane":"history"}))?;
    assert_history(&local, commits.len())?;
    ensure!(
        panel(&local)?.focus.as_deref() == Some("local"),
        "Escape did not return to the branch pane"
    );
    let closed = worker.ui("close", json!({"pane":"local"}))?;
    ensure!(panel(&closed)?.closed, "close did not dismiss Git");
    ensure!(
        worker.last_wire_bytes < 16 * 1024,
        "closing serialized hidden history"
    );

    // Cache resolution intentionally clears baselines on closure. Reopening must publish them on
    // a data continuation, rather than making this ordinary command serialize a thousand rows.
    let reopened = worker.call(PluginEvent::Command {
        id: "open".into(),
        argument: Value::Null,
    })?;
    ensure!(!panel(&reopened)?.closed, "Git did not reopen");
    ensure!(
        worker.last_wire_bytes < 16 * 1024,
        "reopening exceeded the compact UI reply bound"
    );
    ensure!(
        worker.last_history_rows.unwrap_or(0) == 0,
        "reopening serialized all history before its data callback"
    );
    let service = reopened.services.first().context("reopen history check")?;
    let Service::RunToolInput { stdin, .. } = &service.operation else {
        bail!("reopening did not request a history check");
    };
    let request: Value = serde_json::from_str(stdin)?;
    let operation = &request["operation"];
    ensure!(
        operation["kind"] == "check" && operation["tip"] == oid(0),
        "unexpected reopen request: {operation}"
    );
    let restored = worker.service(
        service.token,
        json!({"kind":"checked", "fingerprint":operation["snapshot_fingerprint"],
            "snapshot":null, "commits":null, "more":false, "history_error":null}),
    )?;
    ensure!(
        worker.last_history_rows == Some(commits.len()),
        "reopening did not republish a full baseline"
    );
    assert_history(&restored, commits.len())?;
    ensure!(
        list(&restored, "history")?.1 == Some(selected_id.as_str()),
        "reopening lost history selection"
    );
    Ok(())
}

/// Many appended pages must keep ordinary navigation compact and within the unchanged 6M budget.
/// Print compute, host resolution, and end-to-end time separately to expose hidden full-list work.
#[test]
#[ignore = "requires a built Git package selected by NANOBUG_GIT_PLUGIN_ZIP"]
fn real_git_ten_thousand_commit_navigation_keeps_interactive_fuel_budget() -> Result<()> {
    let archive =
        std::env::var_os("NANOBUG_GIT_PLUGIN_ZIP").context("set NANOBUG_GIT_PLUGIN_ZIP")?;
    let temp = tempfile::tempdir()?;
    let wasm = temp.path().join("git.wasm");
    let mut zip = zip::ZipArchive::new(File::open(Path::new(&archive))?)?;
    copy(
        &mut zip.by_name("nanobug_git_plugin.wasm")?,
        &mut File::create(&wasm)?,
    )?;
    let commits = commits(10_000);
    let mut worker = Worker::start()?;
    worker.ui_state_enabled = true;
    let opening = worker.open(wasm)?;
    worker.seed_repository(&opening)?;
    let requested = worker.ui(
        "enter-reference",
        json!({"pane":"local","id":"refs/heads/main"}),
    )?;
    let mut token = history_request(&requested, "refs/heads/main", 0)?;
    let mut max_ui_compute_us = 0;
    let mut max_ui_wire_bytes = 0;
    let mut max_ui_resolve = Duration::ZERO;
    let mut max_ui_roundtrip = Duration::ZERO;
    let started = std::time::Instant::now();
    for page in 0..100 {
        let end = (page + 1) * 100;
        let loaded = worker
            .service(
                token,
                history_reply(&commits[page * 100..end], page * 100, end < commits.len()),
            )
            .with_context(|| format!("append page {} at {end} commits", page + 1))?;
        let (rows, _) = list(&loaded, "history")?;
        ensure!(rows.len() == end, "append lost earlier history rows");
        ensure!(
            rows.first().map(|row| row.id.as_str()) == Some(oid(0).as_str()),
            "tip moved"
        );
        ensure!(
            rows.last().map(|row| row.id.as_str()) == Some(oid(end - 1).as_str()),
            "page order moved"
        );
        if end == 100 || end % 1_000 == 0 {
            eprintln!(
                "append {end}: compute={}us wire={}B resolve={:?} roundtrip={:?}",
                worker.last_compute_us,
                worker.last_wire_bytes,
                worker.last_resolve,
                worker.last_roundtrip
            );
        }
        // Stay outside the automatic prefetch threshold; test the same ordinary select action at
        // increasing depths without a concurrent helper operation hiding its publication cost.
        let selected_id = oid(end - 25);
        let selected = worker
            .ui("select", json!({"pane":"history","id":selected_id}))
            .with_context(|| format!("ordinary navigation at {end} commits"))?;
        ensure!(
            list(&selected, "history")?.1 == Some(selected_id.as_str()),
            "selection moved"
        );
        ensure!(
            worker.last_history_rows == Some(0),
            "navigation resent immutable history rows"
        );
        ensure!(
            selected.services.is_empty(),
            "mid-page selection unexpectedly requested data"
        );
        max_ui_compute_us = max_ui_compute_us.max(worker.last_compute_us);
        max_ui_wire_bytes = max_ui_wire_bytes.max(worker.last_wire_bytes);
        max_ui_resolve = max_ui_resolve.max(worker.last_resolve);
        max_ui_roundtrip = max_ui_roundtrip.max(worker.last_roundtrip);
        if end == 100 || end % 1_000 == 0 {
            eprintln!(
                "select {end}: compute={}us wire={}B resolve={:?} roundtrip={:?}",
                worker.last_compute_us,
                worker.last_wire_bytes,
                worker.last_resolve,
                worker.last_roundtrip
            );
        }
        if end < commits.len() {
            let more = worker.ui("more-history", json!({"pane":"history"}))?;
            token = history_request(&more, &oid(0), end)?;
        }
    }
    eprintln!(
        "10,000 commits / 100 pages: {:?}; ordinary max compute={max_ui_compute_us}us \
        wire={max_ui_wire_bytes}B resolve={max_ui_resolve:?} roundtrip={max_ui_roundtrip:?}",
        started.elapsed()
    );
    Ok(())
}

/// Changing references must remain an ordinary-budget action after retaining a large old history.
#[test]
#[ignore = "requires a built Git package selected by NANOBUG_GIT_PLUGIN_ZIP"]
fn real_git_large_history_reference_activation_tags() -> Result<()> {
    large_history_reference_activation("tags", "refs/tags/v0.10.0")
}

/// Remote leaves share the same activation budget as tags, including disposal of the old history.
#[test]
#[ignore = "requires a built Git package selected by NANOBUG_GIT_PLUGIN_ZIP"]
fn real_git_large_history_reference_activation_remote() -> Result<()> {
    large_history_reference_activation("remote", "refs/remotes/origin/topic")
}

/// Feed real retained WASM state page by page before exercising the declaration's reference action.
fn large_history_reference_activation(section: &str, reference: &str) -> Result<()> {
    let archive =
        std::env::var_os("NANOBUG_GIT_PLUGIN_ZIP").context("set NANOBUG_GIT_PLUGIN_ZIP")?;
    let temp = tempfile::tempdir()?;
    let wasm = temp.path().join("git.wasm");
    let mut zip = zip::ZipArchive::new(File::open(Path::new(&archive))?)?;
    copy(
        &mut zip.by_name("nanobug_git_plugin.wasm")?,
        &mut File::create(&wasm)?,
    )?;
    let count = std::env::var("NANOBUG_GIT_HISTORY_TARGET")
        .ok()
        .and_then(|value| value.parse::<usize>().ok())
        .unwrap_or(10_000);
    let commits = commits(count);
    let mut worker = Worker::start()?;
    worker.ui_state_enabled = true;
    if std::env::var_os("NANOBUG_GIT_UI_PUBLICATION").is_some() {
        worker.enable_publication();
    }
    let opening = worker.open(wasm)?;
    worker.service(opening.services[0].token, json!({"kind":"snapshot","snapshot":{
        "root":"C:/fixture", "head":oid(0), "branch":"main", "references":[
            {"name":"refs/heads/main","display":"main","kind":"local","oid":oid(0),"upstream":null,"current":true},
            {"name":"refs/tags/v0.10.0","display":"v0.10.0","kind":"tag","oid":oid(100),"upstream":null,"current":false},
            {"name":"refs/remotes/origin/topic","display":"origin/topic","kind":"remote","oid":oid(200),"upstream":null,"current":false}
        ], "files":[], "remotes":["origin"], "upstream":null, "merge":null
    }}))?;
    let requested = worker.ui(
        "enter-reference",
        json!({"pane":"local","id":"refs/heads/main"}),
    )?;
    let mut token = history_request(&requested, "refs/heads/main", 0)?;
    for start in (0..count).step_by(100) {
        let end = (start + 100).min(count);
        let loaded = worker.service(
            token,
            history_reply(&commits[start..end], start, end < count),
        )?;
        ensure!(
            list(&loaded, "history")?.0.len() == end,
            "page omitted old commits"
        );
        if end < count {
            let next = worker.ui("more-history", json!({"pane":"history"}))?;
            token = history_request(&next, &oid(0), end)?;
        }
    }
    worker.ui("section", json!({"pane":section}))?;
    worker.ui("select", json!({"pane":section,"id":reference}))?;
    let entered = worker
        .ui("enter-reference", json!({"pane":section,"id":reference}))
        .with_context(|| format!("activate {reference} after {count} cached commits"))?;
    let stale_token = history_request(&entered, reference, 0)?;
    ensure!(
        panel(&entered)?.focus.as_deref() == Some("history"),
        "activation did not focus history"
    );
    // A pending, failed or superseded read must preserve the entire accepted list.
    let verify_rows = |output: &Output, expected: &[Value]| -> Result<()> {
        let rows = list(output, "history")?.0;
        ensure!(
            rows.iter().map(|row| row.id.as_str()).eq(expected
                .iter()
                .map(|commit| commit["oid"].as_str().unwrap())),
            "branch switch lost, replaced or reordered visible commits"
        );
        Ok(())
    };
    verify_rows(&entered, &commits)?;
    eprintln!(
        "activate {reference} after {count} commits: compute={}us wire={}B roundtrip={:?}",
        worker.last_compute_us, worker.last_wire_bytes, worker.last_roundtrip
    );
    // Race a second Enter with an obsolete success and a failure in both orders.
    let (other_section, other_reference) = if section == "tags" {
        ("remote", "refs/remotes/origin/topic")
    } else {
        ("tags", "refs/tags/v0.10.0")
    };
    let latest = worker.ui(
        "enter-reference",
        json!({"pane":other_section,"id":other_reference}),
    )?;
    let latest_token = history_request(&latest, other_reference, 0)?;
    verify_rows(&latest, &commits)?;
    let failure = |worker: &mut Worker| {
        worker.call(PluginEvent::ServiceResult {
            result: ServiceResult {
                token: latest_token,
                value: Err("fixture history request failed".into()),
            },
        })
    };
    if section == "tags" {
        // This tiny failure receives the minimum 60M data budget, independent of the old cache size.
        let failed = failure(&mut worker)?;
        verify_rows(&failed, &commits)?;
        eprintln!(
            "first error callback retaining {count} commits: compute={}us wire={}B",
            worker.last_compute_us, worker.last_wire_bytes
        );
    }
    let replacement = |pane: &str| {
        let start = if pane == "tags" { 100 } else { 200 };
        &commits[start.min(count)..(start + 100).min(count)]
    };
    let mut stale = worker.service(stale_token, history_reply(replacement(section), 0, true))?;
    if worker.ui_grant.is_some() && stale.surface.is_none() {
        ensure!(
            stale.services.is_empty() && stale.ui_state.is_empty(),
            "obsolete reply started work or changed the checkpoint"
        );
        stale.surface = Some(worker.current_scene()?);
    }
    verify_rows(&stale, &commits)?;
    if section != "tags" {
        eprintln!(
            "first obsolete success retaining {count} commits: compute={}us wire={}B",
            worker.last_compute_us, worker.last_wire_bytes
        );
        let failed = failure(&mut worker)?;
        verify_rows(&failed, &commits)?;
    }
    let mut visible = commits.as_slice();
    for cycle in 0..8 {
        let (pane, reference) = if cycle % 2 == 0 {
            (section, reference)
        } else {
            (other_section, other_reference)
        };
        let requested = worker.ui("enter-reference", json!({"pane":pane,"id":reference}))?;
        let token = history_request(&requested, reference, 0)?;
        verify_rows(&requested, visible)?;
        if cycle % 3 == 0 {
            let failed = worker.call(PluginEvent::ServiceResult {
                result: ServiceResult {
                    token,
                    value: Err("fixture repeated read failed".into()),
                },
            })?;
            verify_rows(&failed, visible)?;
        } else {
            visible = replacement(pane);
            let loaded = worker.service(token, history_reply(visible, 0, false))?;
            verify_rows(&loaded, visible)?;
        }
    }
    Ok(())
}

/// The user's durable real topology must not make a tag activation exhaust the ordinary UI budget.
#[test]
#[ignore = "requires NANOBUG_GIT_PLUGIN_ZIP and read-only NANOBUG_GIT_UI_STATE_MANIFEST"]
fn real_git_preserved_history_reference_activation_tags() -> Result<()> {
    preserved_history_reference_activation("tags", "refs/tags/v0.10.0")
}

/// Cold restoration must preserve responsive remote activation with complex real graph lanes.
#[test]
#[ignore = "requires NANOBUG_GIT_PLUGIN_ZIP and read-only NANOBUG_GIT_UI_STATE_MANIFEST"]
fn real_git_preserved_history_reference_activation_remote() -> Result<()> {
    preserved_history_reference_activation(
        "remote",
        "refs/remotes/origin/bindings/libgit2sharp/022_1",
    )
}

/// Read checkpoint objects without modifying the installed profile, then restore an isolated guest.
fn preserved_history_reference_activation(section: &str, reference: &str) -> Result<()> {
    let archive =
        std::env::var_os("NANOBUG_GIT_PLUGIN_ZIP").context("set NANOBUG_GIT_PLUGIN_ZIP")?;
    let manifest = std::env::var_os("NANOBUG_GIT_UI_STATE_MANIFEST")
        .context("set NANOBUG_GIT_UI_STATE_MANIFEST")?;
    let manifest_path = Path::new(&manifest);
    let data: Value = serde_json::from_slice(&std::fs::read(manifest_path)?)?;
    let mut state = BTreeMap::new();
    for (key, object) in data["values"].as_object().context("checkpoint objects")? {
        let digest = object["digest"]
            .as_str()
            .context("checkpoint object digest")?;
        ensure!(
            digest.len() == 64 && digest.bytes().all(|byte| byte.is_ascii_hexdigit()),
            "invalid digest"
        );
        let bytes = std::fs::read(
            manifest_path
                .parent()
                .context("checkpoint directory")?
                .join(format!("{digest}.json")),
        )?;
        state.insert(key.clone(), serde_json::from_slice::<Value>(&bytes)?);
    }
    let count = state["git.data"]["history_count"]
        .as_u64()
        .context("cached history count")? as usize;
    let temp = tempfile::tempdir()?;
    let wasm = temp.path().join("git.wasm");
    let mut zip = zip::ZipArchive::new(File::open(Path::new(&archive))?)?;
    copy(
        &mut zip.by_name("nanobug_git_plugin.wasm")?,
        &mut File::create(&wasm)?,
    )?;
    let mut worker = Worker::start()?;
    worker.ui_state_enabled = true;
    if std::env::var_os("NANOBUG_GIT_UI_PUBLICATION").is_some() {
        worker.enable_publication();
    }
    let mut opening = input(PluginEvent::Open);
    opening.ui = worker.ui_grant.clone();
    opening.ui_state_enabled = true;
    opening.ui_state = Some(nanobug_plugin_sdk::ui_state::Snapshot { values: state });
    let id = worker.next_id;
    worker.next_id += 1;
    let restored = worker.result(
        id,
        Request::Open {
            compatibility: None,
            id,
            wasm,
            instance: instance(),
            interactive: true,
            input: Box::new(opening),
        },
    )?;
    ensure!(
        list(&restored, "history")?.0.len() == count,
        "cold restore lost history"
    );
    eprintln!(
        "cold restored {count} real commits: compute={}us",
        worker.last_compute_us
    );
    let opened = worker.call(PluginEvent::Command {
        id: "open".into(),
        argument: Value::Null,
    })?;
    ensure!(!panel(&opened)?.closed, "cached panel did not open");
    worker
        .ui("section", json!({"pane":section}))
        .context("select section after cold restore")?;
    worker
        .ui("select", json!({"pane":section,"id":reference}))
        .context("select leaf after cold restore")?;
    let entered = worker
        .ui("enter-reference", json!({"pane":section,"id":reference}))
        .with_context(|| format!("cold activate {reference} after {count} real cached commits"))?;
    ensure!(
        entered.services.len() == 1,
        "one branch reconciliation expected"
    );
    let Service::RunToolInput { stdin, .. } = &entered.services[0].operation else {
        bail!("expected branch helper input");
    };
    let request: Value = serde_json::from_str(stdin)?;
    ensure!(
        request["operation"]["kind"] == "history_delta"
            && request["operation"]["reference"] == reference
            && request["operation"]["known"]
                .as_array()
                .is_some_and(|known| (1..=100).contains(&known.len())),
        "branch activation must reconcile the retained history"
    );
    ensure!(
        panel(&entered)?.focus.as_deref() == Some("history"),
        "cold activation did not focus history"
    );
    eprintln!(
        "cold activate {reference}: compute={}us wire={}B",
        worker.last_compute_us, worker.last_wire_bytes
    );
    if worker.ui_grant.is_some() {
        // A controlled, disjoint branch result retires the large restored row baseline. Its receipt
        // is an ordinary-budget control event, just like a real helper continuation's acknowledgement.
        let replacements = commits(100);
        let loaded = worker
            .service(
                entered.services[0].token,
                history_reply(&replacements, 0, true),
            )
            .context("replace a large restored branch and acknowledge the new scene")?;
        ensure!(
            list(&loaded, "history")?.0.len() == 100,
            "branch result did not replace the accepted list"
        );
    }
    Ok(())
}

/// Run one read-only helper operation in `repository`, preserving the production response shape.
fn repository_reply(
    helper: &Path,
    repository: &Path,
    git: &str,
    operation: Value,
) -> Result<Value> {
    let mut command = Command::new(helper);
    command
        .current_dir(repository)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000);
    }
    let mut child = command
        .spawn()
        .context("start read-only Git fixture helper")?;
    serde_json::to_writer(
        child.stdin.take().context("helper stdin")?,
        &json!({"git_path":git,"operation":operation}),
    )?;
    let output = child.wait_with_output()?;
    ensure!(
        output.status.success(),
        "Git fixture helper failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let mut value: Value = serde_json::from_slice(&output.stdout)?;
    value
        .get_mut("result")
        .and_then(|value| value.get_mut("Ok"))
        .map(Value::take)
        .with_context(|| format!("Git fixture helper returned {value}"))
}

/// Real branch/tag counts and merge frontiers exercise checkpoint work absent from diamond fixtures.
#[test]
#[ignore = "requires NANOBUG_GIT_PLUGIN_ZIP, NANOBUG_GIT_TEST_REPO and NANOBUG_GIT_PATH"]
fn real_repository_paginated_history_keeps_data_and_navigation_budgets() -> Result<()> {
    let archive =
        std::env::var_os("NANOBUG_GIT_PLUGIN_ZIP").context("set NANOBUG_GIT_PLUGIN_ZIP")?;
    let repository =
        std::env::var_os("NANOBUG_GIT_TEST_REPO").context("set NANOBUG_GIT_TEST_REPO")?;
    let git = std::env::var("NANOBUG_GIT_PATH").context("set NANOBUG_GIT_PATH")?;
    let target: usize = std::env::var("NANOBUG_GIT_HISTORY_TARGET")
        .unwrap_or_else(|_| "2000".into())
        .parse()?;
    let temp = tempfile::tempdir()?;
    let wasm = temp.path().join("git.wasm");
    let helper = temp.path().join("nanobug-git-helper.exe");
    let mut zip = zip::ZipArchive::new(File::open(Path::new(&archive))?)?;
    for (name, destination) in [
        ("nanobug_git_plugin.wasm", &wasm),
        ("nanobug-git-helper.exe", &helper),
    ] {
        copy(&mut zip.by_name(name)?, &mut File::create(destination)?)?;
    }
    // Direct fixture extraction bypasses the installer's executable preparation.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&helper, std::fs::Permissions::from_mode(0o700))?;
    }
    let mut worker = Worker::start()?;
    worker.ui_state_enabled = true;
    let opening = worker.open(wasm)?;
    let browse = repository_reply(
        &helper,
        Path::new(&repository),
        &git,
        json!({"kind":"browse", "reference":null, "limit":100}),
    )?;
    let tip = browse["commits"][0]["oid"]
        .as_str()
        .context("repository has no commits")?
        .to_owned();
    let mut count = browse["commits"]
        .as_array()
        .context("browse commits")?
        .len();
    let mut more = browse["more"].as_bool().unwrap_or(false);
    let opening_token = opening.services.first().context("opening service")?.token;
    worker.service(opening_token, browse)?;
    while more && count < target {
        let requested = worker.ui("more-history", json!({"pane":"history"}))?;
        let token = history_request(&requested, &tip, count)?;
        let reply = repository_reply(
            &helper,
            Path::new(&repository),
            &git,
            json!({"kind":"history", "reference":tip, "skip":count, "limit":100}),
        )?;
        let received = reply["commits"]
            .as_array()
            .context("history commits")?
            .len();
        let input_bytes = serde_json::to_vec(&reply)?.len();
        more = reply["more"].as_bool().unwrap_or(false);
        count += received;
        let loaded = worker.service(token, reply).with_context(|| {
            format!("real repository append {count}, {input_bytes} input bytes")
        })?;
        let (rows, _) = list(&loaded, "history")?;
        ensure!(rows.len() == count, "real history omitted loaded commits");
        let selected_id = rows[count.saturating_sub(25)].id.clone();
        eprintln!(
            "real append {count}: input={input_bytes}B compute={}us wire={}B resolve={:?} roundtrip={:?}",
            worker.last_compute_us,
            worker.last_wire_bytes,
            worker.last_resolve,
            worker.last_roundtrip
        );
        let selected = worker.ui("select", json!({"pane":"history","id":selected_id}))?;
        ensure!(
            list(&selected, "history")?.1 == Some(selected_id.as_str()),
            "real selection moved"
        );
        eprintln!(
            "real select {count}: compute={}us wire={}B resolve={:?} roundtrip={:?}",
            worker.last_compute_us,
            worker.last_wire_bytes,
            worker.last_resolve,
            worker.last_roundtrip
        );
    }
    ensure!(
        count >= target || !more,
        "real history stopped before target"
    );
    Ok(())
}
