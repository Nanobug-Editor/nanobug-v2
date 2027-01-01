//! Real Git reference trees must remain interactive at the production WASM fuel budget.

use anyhow::{Context, Result, bail, ensure};
use nanobug_plugin_sdk::{
    Input, Instance, Output, PluginEvent, ServiceResult,
    panel::{Content, Panel},
};
use nanobug_plugin_wire::{Reply, Request, WIRE, receive, send};
use nanobug_ui_model::panel::ListSnapshotCache;
use serde_json::json;
use std::{
    collections::BTreeMap,
    fs::File,
    io::{BufReader, copy},
    path::Path,
    process::{Child, ChildStdin, Command, Stdio},
    sync::mpsc::{self, Receiver},
    time::{Duration, Instant},
};

/// Own the worker and bound pipe waits so a failed guest cannot leave the test hanging.
struct Worker {
    /// Runtime process isolated from the user's editor and plugin profile.
    child: Child,
    /// JSON-line protocol sender.
    input: ChildStdin,
    /// Replies decoded independently of the request thread.
    replies: Receiver<Result<Reply, String>>,
    /// Resolve the compact guest publication just as the editor Session does.
    lists: ListSnapshotCache,
    /// Unexpanded reply size measures transport savings independently of host row restoration.
    last_wire_bytes: usize,
}

impl Worker {
    /// Start the built WASM runtime and consume its version handshake.
    fn start() -> Result<Self> {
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
        let mut child = command.spawn().context("start WASM runtime")?;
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
            lists: ListSnapshotCache::default(),
            last_wire_bytes: 0,
        };
        ensure!(
            matches!(worker.next()?, Reply::Hello { wire: WIRE }),
            "runtime handshake"
        );
        Ok(worker)
    }

    /// Read the next complete reply, with a bounded compilation/execution deadline.
    fn next(&self) -> Result<Reply> {
        self.replies
            .recv_timeout(Duration::from_secs(30))
            .context("runtime reply deadline")?
            .map_err(anyhow::Error::msg)
    }

    /// Execute `request` and require a successful response carrying the same `id`.
    fn result(&mut self, id: u64, request: Request) -> Result<Output> {
        let started = Instant::now();
        send(&mut self.input, &request)?;
        let reply = self.next()?;
        self.last_wire_bytes = serde_json::to_vec(&reply)?.len();
        eprintln!(
            "refs request {id}: {:.3} ms, {} wire bytes",
            started.elapsed().as_secs_f64() * 1000.,
            self.last_wire_bytes
        );
        match reply {
            Reply::Result {
                id: actual,
                mut output,
                ..
            } if actual == id => {
                if let Some(panel) = output
                    .surface
                    .as_mut()
                    .and_then(|surface| surface.panel.as_mut())
                {
                    self.lists.resolve(panel).map_err(anyhow::Error::msg)?;
                }
                Ok(*output)
            }
            reply => bail!("interactive request {id} failed: {reply:?}"),
        }
    }

    /// Keep one interactive instance; service continuations and UI actions retain the same state.
    fn call(&mut self, id: u64, event: PluginEvent) -> Result<Output> {
        self.result(
            id,
            Request::Call {
                id,
                instance: instance(),
                input: Box::new(input(event)),
                interactive: true,
            },
        )
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// A synthetic project is enough: Git/helper execution is replaced only at the service boundary.
fn instance() -> Instance {
    Instance {
        project: 1,
        module: "git".into(),
    }
}

/// Common settings make the guest request a snapshot without running any local Git command.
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
        open_documents: Vec::new(),
    }
}

/// Extract only the real guest module from the user-selected built ZIP into this test's temp directory.
fn extract_guest(archive: &Path, destination: &Path) -> Result<()> {
    let mut zip = zip::ZipArchive::new(File::open(archive)?)?;
    copy(
        &mut zip.by_name("nanobug_git_plugin.wasm")?,
        &mut File::create(destination)?,
    )?;
    Ok(())
}

/// Require a valid native declaration rather than counting arbitrary JSON fragments in stdout.
fn panel(output: &Output) -> Result<&Panel> {
    let panel = output
        .surface
        .as_ref()
        .and_then(|surface| surface.panel.as_ref())
        .context("real Git WASM did not publish a native panel")?;
    panel.validate().map_err(anyhow::Error::msg)?;
    Ok(panel)
}

/// Replay an installed package against the exact snapshot that failed in the native editor.
#[test]
#[ignore = "requires NANOBUG_GIT_PLUGIN_WASM or ZIP and optional NANOBUG_GIT_REFS_SNAPSHOT"]
fn real_git_reference_trees_and_history_activation_fit_interactive_budget() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let wasm = if let Some(wasm) = std::env::var_os("NANOBUG_GIT_PLUGIN_WASM") {
        std::path::PathBuf::from(wasm)
    } else {
        let archive = std::env::var_os("NANOBUG_GIT_PLUGIN_ZIP").context("set real Git package")?;
        let wasm = temp.path().join("git.wasm");
        extract_guest(Path::new(&archive), &wasm)?;
        wasm
    };
    let mut snapshot: serde_json::Value =
        if let Some(path) = std::env::var_os("NANOBUG_GIT_REFS_SNAPSHOT") {
            serde_json::from_slice(&std::fs::read(path)?)?
        } else {
            fixture()
        };
    if let Ok(limit) = std::env::var("NANOBUG_GIT_REFS_LIMIT") {
        snapshot["result"]["Ok"]["snapshot"]["references"]
            .as_array_mut()
            .unwrap()
            .truncate(limit.parse()?);
    }
    let count = snapshot["result"]["Ok"]["snapshot"]["references"]
        .as_array()
        .unwrap()
        .len();
    let first = snapshot["result"]["Ok"]["snapshot"]["references"][0]["name"].clone();
    let action = std::env::var("NANOBUG_GIT_REFS_ACTION").unwrap_or_else(|_| "activate".into());
    eprintln!("reference fixture: {count} refs, action={action}");
    let mut worker = Worker::start()?;
    let opened = worker.result(
        1,
        Request::Open {
            compatibility: None,
            id: 1,
            instance: instance(),
            wasm,
            interactive: true,
            input: Box::new(input(PluginEvent::Command {
                id: "open".into(),
                argument: json!(null),
            })),
        },
    )?;
    let token = opened.services.first().context("snapshot service")?.token;
    let loaded = worker.call(
        2,
        PluginEvent::ServiceResult {
            result: ServiceResult {
                token,
                value: Ok(
                    json!({"code":0,"truncated":false,"stdout":snapshot.to_string(),"stderr":""}),
                ),
            },
        },
    )?;
    ensure!(!panel(&loaded)?.closed, "snapshot keeps panel open");
    let output = if action == "activate" {
        worker.call(
            3,
            PluginEvent::Ui {
                action: "enter-reference".into(),
                argument: json!({"pane":"local","id":first}),
            },
        )?
    } else {
        worker.call(
            3,
            PluginEvent::Ui {
                action: "section".into(),
                argument: json!({"pane":action}),
            },
        )?
    };
    if action == "activate" {
        ensure!(
            output.services.len() == 1,
            "main activation must request history rather than leaving a blank panel"
        );
        verify_reference_interactions(&mut worker, &snapshot)?;
    } else {
        ensure!(
            panel(&output)?.focus.as_deref() == Some(action.as_str()),
            "section must acknowledge focus"
        );
        ensure!(
            panel(&output)?.panes.iter().any(|pane| pane.id == action
                && matches!(&pane.content, Content::List { rows, .. } if !rows.is_empty())),
            "section must expose reference rows"
        );
    }
    Ok(())
}

/// Match libgit2's reference counts and nested remote names without embedding its repository data.
fn fixture() -> serde_json::Value {
    let scale = std::env::var("NANOBUG_GIT_REFS_SCALE")
        .ok()
        .and_then(|value| value.parse::<usize>().ok())
        .unwrap_or(1);
    let mut references = vec![
        json!({"name":"refs/heads/main","display":"main","kind":"local","oid":"a".repeat(40),"upstream":null,"current":true}),
    ];
    references.extend((0..148 * scale).map(|index| json!({"name":format!("refs/remotes/origin/contributor-{}/feature-{index}",index%12),"display":format!("origin/contributor-{}/feature-{index}",index%12),"kind":"remote","oid":"b".repeat(40),"upstream":null,"current":false})));
    references.extend((0..125 * scale).map(|index| json!({"name":format!("refs/tags/v1.{index}.0"),"display":format!("v1.{index}.0"),"kind":"tag","oid":"c".repeat(40),"upstream":null,"current":false})));
    json!({"result":{"Ok":{"kind":"snapshot","snapshot":{"root":"C:/fixture","head":"a".repeat(40),"branch":"main","references":references,"files":[],"remotes":["origin"],"upstream":null,"merge":null}}}})
}

/// Inspect fully resolved native rows; this catches invalid retained selections after folding.
fn rows<'a>(output: &'a Output, id: &str) -> Result<&'a nanobug_plugin_sdk::panel::Rows> {
    let pane = panel(output)?
        .panes
        .iter()
        .find(|pane| pane.id == id)
        .context("reference pane")?;
    let Content::List { rows, .. } = &pane.content else {
        bail!("expected reference list")
    };
    Ok(rows)
}

/// Replay ordinary navigation, folding, refresh and reopening without changing the runtime budget.
fn verify_reference_interactions(worker: &mut Worker, snapshot: &serde_json::Value) -> Result<()> {
    let references = snapshot["result"]["Ok"]["snapshot"]["references"]
        .as_array()
        .unwrap();
    let mut id = 4;
    for (section, kind) in [
        ("tags", "tag"),
        ("remote", "remote"),
        ("local", "local"),
        ("tags", "tag"),
    ] {
        let expected: Vec<_> = references
            .iter()
            .filter(|reference| reference["kind"] == kind)
            .map(|reference| reference["name"].as_str().unwrap())
            .collect();
        let output = worker.call(
            id,
            PluginEvent::Ui {
                action: "section".into(),
                argument: json!({"pane":section}),
            },
        )?;
        id += 1;
        ensure!(
            worker.last_wire_bytes < 16 * 1024,
            "section resent all reference rows"
        );
        let actual: Vec<_> = rows(&output, section)?
            .iter()
            .filter(|row| row.expanded.is_none())
            .map(|row| row.id.as_str())
            .collect();
        ensure!(
            actual.len() == expected.len() && expected.iter().all(|id| actual.contains(id)),
            "reference leaves were lost or changed"
        );
        if let Some(selected) = expected.last() {
            let output = worker.call(
                id,
                PluginEvent::Ui {
                    action: "select".into(),
                    argument: json!({"pane":section,"id":selected}),
                },
            )?;
            id += 1;
            ensure!(
                worker.last_wire_bytes < 16 * 1024,
                "selection resent all reference rows"
            );
            panel(&output)?;
        }
    }
    let output = worker.call(
        id,
        PluginEvent::Ui {
            action: "section".into(),
            argument: json!({"pane":"remote"}),
        },
    )?;
    id += 1;
    if let Some(directory) = rows(&output, "remote")?
        .iter()
        .find(|row| row.expanded.is_some())
        .map(|row| row.id.clone())
    {
        let before = rows(&output, "remote")?.len();
        for expanded in [false, true] {
            let folded = worker.call(
                id,
                PluginEvent::Ui {
                    action: "enter-reference".into(),
                    argument: json!({"pane":"remote","id":directory}),
                },
            )?;
            id += 1;
            let rows = rows(&folded, "remote")?;
            ensure!(
                rows.iter()
                    .find(|row| row.id == directory)
                    .unwrap()
                    .expanded
                    == Some(expanded),
                "directory fold did not change"
            );
            ensure!(
                if expanded {
                    rows.len() == before
                } else {
                    rows.len() < before
                },
                "fold lost reference data"
            );
        }
    }
    let refresh = worker.call(
        id,
        PluginEvent::Ui {
            action: "refresh".into(),
            argument: json!({}),
        },
    )?;
    id += 1;
    let refreshed = supply_snapshot(worker, id, &refresh, snapshot)?;
    id += 1;
    ensure!(
        !panel(&refreshed)?.closed,
        "refresh unexpectedly closed panel"
    );
    let closed = worker.call(
        id,
        PluginEvent::Command {
            id: "open".into(),
            argument: json!(null),
        },
    )?;
    id += 1;
    ensure!(
        panel(&closed)?.closed,
        "toggle must close and invalidate host baselines"
    );
    let reopened = worker.call(
        id,
        PluginEvent::Command {
            id: "open".into(),
            argument: json!(null),
        },
    )?;
    id += 1;
    ensure!(
        worker.last_wire_bytes < 16 * 1024 && rows(&reopened, "tags")?.is_empty(),
        "reopening serialized old rows on the UI budget"
    );
    let loaded = supply_snapshot(worker, id, &reopened, snapshot)?;
    ensure!(
        rows(&loaded, "tags")?.len()
            == references
                .iter()
                .filter(|reference| reference["kind"] == "tag")
                .count(),
        "reopened baseline lost tags"
    );
    Ok(())
}

/// Feed the helper boundary with the complete repository snapshot and the real pending token.
fn supply_snapshot(
    worker: &mut Worker,
    id: u64,
    request: &Output,
    snapshot: &serde_json::Value,
) -> Result<Output> {
    let token = request
        .services
        .first()
        .context("snapshot request token")?
        .token;
    worker.call(
        id,
        PluginEvent::ServiceResult {
            result: ServiceResult {
                token,
                value: Ok(
                    json!({"code":0,"truncated":false,"stdout":snapshot.to_string(),"stderr":""}),
                ),
            },
        },
    )
}
