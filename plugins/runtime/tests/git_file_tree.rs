//! Real Git WASM file-tree interaction under the runtime's ordinary interactive fuel limit.

use anyhow::{Context, Result, bail, ensure};
use nanobug_plugin_sdk::{
    Input, Instance, Output, PluginEvent, ServiceResult,
    panel::{Content, Panel},
};
use nanobug_plugin_wire::{Reply, Request, WIRE, receive, send};
use serde_json::json;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::File,
    io::{BufReader, copy},
    path::Path,
    process::{Child, ChildStdin, Command, Stdio},
    sync::mpsc::{self, Receiver},
    time::Duration,
};

#[path = "git_file_tree/working.rs"]
mod working;

/// Own the worker and bound pipe waits so a failed guest cannot leave the test hanging.
struct Worker {
    /// Runtime process isolated from the user's editor and plugin profile.
    child: Child,
    /// JSON-line protocol sender.
    input: ChildStdin,
    /// Replies decoded independently of the request thread.
    replies: Receiver<Result<Reply, String>>,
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
        send(&mut self.input, &request)?;
        match self.next()? {
            Reply::Result {
                id: actual, output, ..
            } if actual == id => Ok(*output),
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

/// More than 238 visible file/directory rows must remain complete and respond to subsequent UI keys.
#[test]
#[ignore = "requires a built Git package selected by NANOBUG_GIT_PLUGIN_ZIP"]
fn real_git_file_tree_and_escape_fit_the_interactive_fuel_budget() -> Result<()> {
    let archive = std::env::var_os("NANOBUG_GIT_PLUGIN_ZIP")
        .context("set NANOBUG_GIT_PLUGIN_ZIP to the real built package")?;
    let temp = tempfile::tempdir()?;
    let wasm = temp.path().join("git.wasm");
    extract_guest(Path::new(&archive), &wasm)?;
    let paths: Vec<_> = (0..200)
        .map(|index| {
            format!(
                "src/grid/windows/feature-{:02}/components/module-{index:03}.rs",
                index % 20
            )
        })
        .collect();
    let files: Vec<_> = paths
        .iter()
        .map(|path| {
            json!({
                "path":path, "status":"M", "source":{"kind":"unstaged"}, "version":"a".repeat(64),
            })
        })
        .collect();
    let snapshot_reply = json!({"result":{"Ok":{"kind":"snapshot","snapshot":{
        "root":"C:/fixture", "head":"a".repeat(40), "branch":"main", "references":[],
        "files":files, "remotes":[], "upstream":null, "merge":null,
    }}}});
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
    let token = opened
        .services
        .first()
        .context("Git snapshot service request")?
        .token;
    let snapshot = worker.call(
        2,
        PluginEvent::ServiceResult {
            result: ServiceResult {
                token,
                value: Ok(json!({
                    "code":0, "truncated":false, "stdout":snapshot_reply.to_string(), "stderr":"",
                })),
            },
        },
    )?;
    ensure!(
        !panel(&snapshot)?.closed,
        "snapshot must keep the panel open"
    );
    let mut baselines = nanobug_ui_model::panel::ListSnapshotCache::default();
    baselines
        .resolve(&mut panel(&snapshot)?.clone())
        .map_err(anyhow::Error::msg)?;

    let work = worker.call(
        3,
        PluginEvent::Ui {
            action: "section".into(),
            argument: json!({"pane":"commit"}),
        },
    )?;
    let mut work = panel(&work)?.clone();
    ensure!(
        work.list_snapshots["work-files"].retain_rows,
        "entry must reuse the data callback's baseline"
    );
    baselines.resolve(&mut work).map_err(anyhow::Error::msg)?;
    ensure!(
        !work.closed,
        "entering the working tree must not close the panel"
    );
    let pane = work
        .panes
        .iter()
        .find(|pane| pane.id == "work-files")
        .context("working file tree")?;
    let Content::List { rows, .. } = &pane.content else {
        bail!("working files must be a list");
    };
    ensure!(
        rows.len() >= 238,
        "large fixture unexpectedly omitted directories: {} rows",
        rows.len()
    );
    let leaves: Vec<_> = rows.iter().filter(|row| row.expanded.is_none()).collect();
    ensure!(
        leaves.len() == paths.len(),
        "interactive rendering dropped file rows"
    );
    let mut published = BTreeSet::new();
    for row in leaves {
        let file = row
            .file
            .as_ref()
            .context("file row lost native Explorer metadata")?;
        ensure!(
            file.decoration.is_empty()
                && row.file_status == Some(nanobug_plugin_sdk::panel::FileStatus::Modified)
                && row.checked.is_none()
                && !row.current,
            "status and persistent selection must remain independent of filenames"
        );
        published.insert(file.path.as_str());
    }
    ensure!(
        published == paths.iter().map(String::as_str).collect(),
        "file identities changed"
    );
    let selected = worker.call(
        4,
        PluginEvent::Ui {
            action: "select".into(),
            argument: json!({"pane":"work-files", "id":format!("unstaged:{}", paths[0])}),
        },
    )?;
    ensure!(
        panel(&selected)?
            .panes
            .iter()
            .any(|pane| pane.id == "work-files"
                && matches!(&pane.content, Content::List { selected, .. }
            if selected.as_deref() == Some(format!("unstaged:{}", paths[0]).as_str()))),
        "file selection must still work after the large tree renders"
    );
    let marked = worker.call(
        5,
        PluginEvent::Ui {
            action: "check-file".into(),
            argument: json!({"pane":"work-files", "id":format!("unstaged:{}", paths[0])}),
        },
    )?;
    let mut marked = panel(&marked)?.clone();
    ensure!(
        marked.list_snapshots["work-files"].retain_rows,
        "selection must not republish file geometry"
    );
    baselines.resolve(&mut marked).map_err(anyhow::Error::msg)?;
    ensure!(marked.panes.iter().any(|pane| pane.id == "work-files" && matches!(&pane.content,
        Content::List { rows, .. } if rows.iter().any(|row| row.checkbox == Some(nanobug_plugin_sdk::panel::CheckState::Checked) && row.id == format!("unstaged:{}", paths[0])))),
        "marking a file must fit the same interactive budget");
    let all = worker.call(
        6,
        PluginEvent::Ui {
            action: "check-directory".into(),
            argument: json!({"pane":"work-files","id":"group:unstaged"}),
        },
    )?;
    let mut all = panel(&all)?.clone();
    baselines.resolve(&mut all).map_err(anyhow::Error::msg)?;
    ensure!(all.panes.iter().any(|pane| pane.id == "work-files" && matches!(&pane.content,
        Content::List { rows, .. } if rows.iter().filter(|row| row.expanded.is_none() && row.checkbox == Some(nanobug_plugin_sdk::panel::CheckState::Checked)).count() == paths.len())),
        "selecting a directory must include all descendants without exhausting the UI budget");
    let cleared = worker.call(
        7,
        PluginEvent::Ui {
            action: "check-directory".into(),
            argument: json!({"pane":"work-files","id":"group:unstaged"}),
        },
    )?;
    let mut cleared = panel(&cleared)?.clone();
    ensure!(
        cleared.list_snapshots["work-files"].retain_rows,
        "deselecting a directory must reuse the published file geometry"
    );
    baselines
        .resolve(&mut cleared)
        .map_err(anyhow::Error::msg)?;
    ensure!(cleared.panes.iter().any(|pane| pane.id == "work-files" && matches!(&pane.content,
        Content::List { rows, .. } if rows.iter().all(|row| row.checkbox == Some(nanobug_plugin_sdk::panel::CheckState::Unchecked)))),
        "a second directory toggle must clear all descendants within the UI budget");
    let escaped = worker.call(
        8,
        PluginEvent::Ui {
            action: "escape".into(),
            argument: json!({}),
        },
    )?;
    ensure!(
        !panel(&escaped)?.closed && panel(&escaped)?.focus.as_deref() == Some("commit"),
        "Escape must return from the large working tree to the commit draft"
    );
    Ok(())
}

/// A large changed-file tree must not consume the interactive budget before a deleted diff opens.
#[test]
#[ignore = "requires NANOBUG_GIT_PLUGIN_ZIP"]
fn real_git_deleted_file_in_large_commit_keeps_ui_responsive() -> Result<()> {
    let archive = std::env::var_os("NANOBUG_GIT_PLUGIN_ZIP").context("built Git ZIP")?;
    let temp = tempfile::tempdir()?;
    let wasm = temp.path().join("git.wasm");
    extract_guest(Path::new(&archive), &wasm)?;
    let mut worker = Worker::start()?;
    let event = |action: &str, argument| PluginEvent::Ui {
        action: action.into(),
        argument,
    };
    let call = |worker: &mut Worker, id, event| {
        let mut input = input(event);
        input.ui_state_enabled = true;
        worker.result(
            id,
            Request::Call {
                id,
                instance: instance(),
                input: Box::new(input),
                interactive: true,
            },
        )
    };
    let response = |token, reply| PluginEvent::ServiceResult {
        result: ServiceResult {
            token,
            value: Ok(json!({"code":0,"truncated":false,"stderr":"",
            "stdout":json!({"result":{"Ok":reply}}).to_string()})),
        },
    };
    let mut initial = input(PluginEvent::Command {
        id: "open".into(),
        argument: json!(null),
    });
    initial.ui_state_enabled = true;
    worker.result(
        1,
        Request::Open {
            compatibility: None,
            id: 1,
            instance: instance(),
            wasm,
            interactive: true,
            input: Box::new(initial),
        },
    )?;
    let oid = "a".repeat(40);
    let commit = json!({"oid":oid,"subject":"delete file","message":"delete file","author":"Test",
        "time":"2026-12-04 00:00:00","references":"","parents":["b".repeat(40)]});
    let history = call(
        &mut worker,
        2,
        event(
            "enter-reference",
            json!({"pane":"local","id":"refs/heads/main"}),
        ),
    )?;
    call(
        &mut worker,
        3,
        response(history.services[0].token, initial_history(&commit)),
    )?;
    let detail = call(
        &mut worker,
        4,
        event("open-commit", json!({"pane":"history","id":oid})),
    )?;
    let files: Vec<_> = (0..350)
        .map(|index| {
            json!({
        "path":format!("src/grid/windows/feature-{}/components/module-{index}.rs", index % 30),
        "status":"D"})
        })
        .collect();
    let path = files[0]["path"].as_str().unwrap();
    call(
        &mut worker,
        5,
        response(
            detail.services[0].token,
            json!({"kind":"commit_detail",
        "detail":{"commit":commit,"parent":0,"files":files}}),
        ),
    )?;
    let opened = call(
        &mut worker,
        6,
        event("open-file", json!({"pane":"files","id":path})),
    )?;
    ensure!(
        panel(&opened)?.focus.as_deref() == Some("new"),
        "Enter did not enter the deleted file diff"
    );
    ensure!(
        opened.services.len() == 1,
        "Enter did not request the deleted version"
    );
    let diff = json!({"path":path,"source":{"kind":"history","commit":oid,"parent":0},"version":"deleted",
        "new":{"exists":false,"mode":"100644","text":""},
        "old":{"exists":true,"mode":"100644","text":"deleted\n"},
        "rows":[[null,0,"deletion",null]],"changes":[]});
    let preview = call(
        &mut worker,
        7,
        response(opened.services[0].token, json!({"kind":"diff","diff":diff})),
    )?;
    ensure!(
        panel(&preview)?.notice.is_none(),
        "deleted preview failed: {:?}",
        panel(&preview)?.notice
    );
    ensure!(
        panel(&preview)?.panes.iter().any(|pane| pane.id == "old"
            && matches!(&pane.content, Content::Text { document } if document.text == "deleted\n")),
        "deleted preview did not publish the parent's text"
    );
    let escaped = call(
        &mut worker,
        8,
        event("escape", json!({"pane":"new","focus":"new"})),
    )?;
    ensure!(
        panel(&escaped)?.focus.as_deref() == Some("files"),
        "Escape did not return to the file tree"
    );
    let start = std::time::Instant::now();
    for id in 9..109 {
        let selected = call(
            &mut worker,
            id,
            event("select", json!({"pane":"files","id":path})),
        )?;
        ensure!(
            selected.services.is_empty(),
            "cached selection must not re-read Git"
        );
        ensure!(
            panel(&selected)?.list_snapshots["files"].retain_rows,
            "selection resent the file tree"
        );
        ensure!(
            serde_json::to_vec(&selected)?.len() < 16 * 1024,
            "selection payload grew with the file tree"
        );
    }
    eprintln!(
        "350-file tree: 100 cached selections in {:?}, each below 16 KiB under unchanged UI fuel",
        start.elapsed()
    );
    Ok(())
}

/// Replay an actual helper response without involving Git startup in the guest's execution budget.
#[test]
#[ignore = "requires NANOBUG_GIT_PLUGIN_ZIP and NANOBUG_GIT_DIFF_REPLY"]
fn real_git_diff_keeps_complete_content_and_responsive_ui() -> Result<()> {
    replay_real_diff(None)
}

/// Selecting 49,999 inserted lines must remain an ordinary 6M-fuel action and a bounded helper request.
#[test]
#[ignore = "requires NANOBUG_GIT_PLUGIN_ZIP and a 50k-insertion NANOBUG_GIT_DIFF_REPLY"]
fn real_git_large_selection_fits_interactive_fuel_and_control_transport() -> Result<()> {
    replay_real_diff(Some(49_999..50_000))?;
    replay_real_diff(Some(20_000..30_000))
}

/// First-page replies carry authoritative order separately from new summaries.
fn initial_history(commit: &serde_json::Value) -> serde_json::Value {
    json!({
        "kind":"history_delta",
        "entries":[{"oid":commit["oid"],"parents":commit["parents"],"references":commit["references"]}],
        "commits":[commit],"more":false
    })
}

/// A working diff has no commit identity. Feed it through the automatic preview
/// for the selected index or worktree row, just as the installed helper does.
fn open_working_diff(
    worker: &mut Worker,
    opened: &Output,
    diff: &serde_json::Value,
    row: &str,
) -> Result<Output> {
    let snapshot = json!({
        "root":"C:/fixture", "head":"a".repeat(40), "branch":"main", "references":[],
        "files":[{"path":diff["path"],"source":diff["source"],"version":diff["version"],"status":"M"}],
        "remotes":[], "upstream":null, "merge":null,
    });
    let response = |token, reply| PluginEvent::ServiceResult {
        result: ServiceResult {
            token,
            value: Ok(json!({"code":0,"truncated":false,"stderr":"",
                "stdout":json!({"result":{"Ok":reply}}).to_string()})),
        },
    };
    let token = opened.services.first().context("initial snapshot")?.token;
    worker.call(
        2,
        response(token, json!({"kind":"snapshot","snapshot":snapshot})),
    )?;
    let work = worker.call(
        3,
        PluginEvent::Ui {
            action: "section".into(),
            argument: json!({"section":"commit"}),
        },
    )?;
    let token = work.services.first().context("working preview")?.token;
    let active = worker.call(
        4,
        PluginEvent::Ui {
            action: "open-working-file".into(),
            argument: json!({"pane":"work-files","id":row}),
        },
    )?;
    ensure!(panel(&active)?.focus.as_deref() == Some("new"));
    worker.call(5, response(token, json!({
        "kind":"work_preview", "snapshot":snapshot, "diff":diff, "diff_error":null, "message":""
    })))
}

/// Open a captured historical diff from its actual commit in the file list.
fn open_history_diff(
    worker: &mut Worker,
    diff: &serde_json::Value,
    path: &str,
    response: String,
) -> Result<Output> {
    let oid = diff["source"]["commit"]
        .as_str()
        .context("history commit")?;
    let commit = json!({"oid":oid,"subject":"large diff","message":"large diff", "author":"Test",
        "time":"2026-12-02 00:00:00", "references":"", "parents":[]});
    let history = worker.call(
        2,
        PluginEvent::Ui {
            action: "enter-reference".into(),
            argument: json!({"pane":"local", "id":"refs/heads/main"}),
        },
    )?;
    worker.call(
        3,
        PluginEvent::ServiceResult {
            result: ServiceResult {
                token: history.services[0].token,
                value: Ok(json!({"code":0, "truncated":false,"stderr":"",
            "stdout":json!({"result":{"Ok":initial_history(&commit)}}).to_string()})),
            },
        },
    )?;
    let detail = worker.call(
        4,
        PluginEvent::Ui {
            action: "open-commit".into(),
            argument: json!({"pane":"history", "id":oid}),
        },
    )?;
    worker.call(
        5,
        PluginEvent::ServiceResult {
            result: ServiceResult {
                token: detail.services[0].token,
                value: Ok(json!({"code":0,"truncated":false,"stderr":"",
            "stdout":json!({"result":{"Ok":{"kind":"commit_detail", "detail":{
                "commit":commit,"parent":0,"files":[{"path":path,"status":"M"}]}}}}).to_string()})),
            },
        },
    )?;
    let requested = worker.call(
        6,
        PluginEvent::Ui {
            action: "open-file".into(),
            argument: json!({"pane":"files", "id":path}),
        },
    )?;
    worker.call(
        7,
        PluginEvent::ServiceResult {
            result: ServiceResult {
                token: requested.services[0].token,
                value: Ok(json!({"code":0,"truncated":false,
            "stderr":"","stdout":response})),
            },
        },
    )
}

/// An optional omitted range describes the hole in an otherwise complete selection.
fn replay_real_diff(omitted: Option<std::ops::Range<usize>>) -> Result<()> {
    let archive = std::env::var_os("NANOBUG_GIT_PLUGIN_ZIP").context("Git package")?;
    let reply_path =
        std::env::var_os("NANOBUG_GIT_DIFF_REPLY").context("captured helper response")?;
    let response = std::fs::read_to_string(reply_path)?;
    let response_size = response.len();
    let value: serde_json::Value = serde_json::from_str(&response)?;
    let diff = &value["result"]["Ok"]["diff"];
    let path = diff["path"].as_str().context("diff path")?;
    let source = diff["source"]["kind"].as_str().context("diff source")?;
    let working = matches!(source, "unstaged" | "staged");
    ensure!(
        omitted.is_none() || working,
        "line selection requires a working diff"
    );
    let (pane, row) = if working {
        ("work-files", format!("{source}:{path}"))
    } else {
        ("files", path.to_owned())
    };
    let temp = tempfile::tempdir()?;
    let wasm = temp.path().join("git.wasm");
    extract_guest(Path::new(&archive), &wasm)?;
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
    let started = std::time::Instant::now();
    let shown = if working {
        open_working_diff(&mut worker, &opened, diff, &row)?
    } else {
        open_history_diff(&mut worker, diff, path, response)?
    };
    eprintln!(
        "real diff: {} bytes, {:?}",
        response_size,
        started.elapsed()
    );
    for (pane, side) in [("new", "new"), ("old", "old")] {
        let content = &panel(&shown)?
            .panes
            .iter()
            .find(|item| item.id == pane)
            .context("diff pane")?
            .content;
        let Content::Text { document } = content else {
            bail!("diff pane is not text")
        };
        ensure!(
            Some(document.text.as_str()) == diff[side]["text"].as_str(),
            "complete source text was lost"
        );
        ensure!(
            !document.retain_content,
            "initial publication must contain full documents"
        );
        ensure!(
            document.presentation.rows.len() == diff["rows"].as_array().context("rows")?.len(),
            "alignment rows were lost"
        );
        let expected_rows: Vec<_> = diff["rows"]
            .as_array()
            .unwrap()
            .iter()
            .map(|row| diff_row_line(row, side))
            .collect();
        ensure!(
            document.presentation.rows == expected_rows,
            "source line alignment changed"
        );
        let expected_marks: BTreeMap<_, _> = diff["rows"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|row| {
                let line = diff_row_line(row, side)?;
                let kind = match if row.is_array() {
                    row[2].as_str()?
                } else {
                    row["kind"].as_str()?
                } {
                    "addition" => nanobug_plugin_sdk::panel::ChangeKind::Added,
                    "deletion" => nanobug_plugin_sdk::panel::ChangeKind::Deleted,
                    "modification" => nanobug_plugin_sdk::panel::ChangeKind::Modified,
                    _ => return None,
                };
                Some((line, std::mem::discriminant(&kind)))
            })
            .collect();
        let actual_marks: BTreeMap<_, _> = document
            .presentation
            .marks
            .iter()
            .flat_map(|mark| {
                (mark.start..mark.end).map(move |line| (line, std::mem::discriminant(&mark.kind)))
            })
            .collect();
        ensure!(
            actual_marks == expected_marks,
            "changed-line colors were lost or extended over equal lines"
        );
    }
    // These ordinary UI calls must remain within 6M fuel after a large result is retained.
    let menu = worker.call(
        8,
        PluginEvent::Ui {
            action: "menu".into(),
            argument: json!({"pane":"new"}),
        },
    )?;
    ensure!(panel(&menu)?.menu.is_some(), "large diff menu did not open");
    ensure_retained_diff(panel(&menu)?, panel(&shown)?)?;
    let selected = worker.call(
        9,
        PluginEvent::Ui {
            action: "select".into(),
            argument: json!({"pane":pane, "id":row}),
        },
    )?;
    ensure_retained_diff(panel(&selected)?, panel(&shown)?)?;
    let closed = worker.call(
        10,
        PluginEvent::Ui {
            action: "close-menu".into(),
            argument: json!({}),
        },
    )?;
    ensure!(
        panel(&closed)?.menu.is_none(),
        "large diff menu did not close"
    );
    ensure_retained_diff(panel(&closed)?, panel(&shown)?)?;
    if let Some(omitted) = omitted {
        ensure!(
            diff["changes"]
                .as_array()
                .is_some_and(|changes| changes.len() == 50_000),
            "selection fixture must contain 50,000 independently selectable insertions"
        );
        // Exercise edits to an existing large selection as well as the first mark.
        for (id, action, start, end) in [
            (11, "add-lines", 0, 49_999),
            (12, "remove-lines", 20_000, 49_999),
            (13, "add-lines", 20_000, 50_000),
            (14, "remove-lines", omitted.start, omitted.end),
        ] {
            let changed = worker.call(
                id,
                PluginEvent::Ui {
                    action: action.into(),
                    argument: json!({"pane":"new", "lines":[start, end]}),
                },
            )?;
            ensure_retained_diff(panel(&changed)?, panel(&shown)?)?;
        }
        let mut committing = input(PluginEvent::Ui {
            action: "commit".into(),
            argument: json!({}),
        });
        let message = format!("omit lines {}..{}", omitted.start, omitted.end);
        committing.draft = message.clone();
        let requested = worker.result(
            15,
            Request::Call {
                id: 15,
                instance: instance(),
                input: Box::new(committing),
                interactive: true,
            },
        )?;
        let request = requested
            .services
            .first()
            .context("partial commit service")?;
        let nanobug_plugin_sdk::Service::RunToolInput { stdin, .. } = &request.operation else {
            bail!("partial commit must use the bounded helper channel");
        };
        ensure!(
            stdin.len() <= 256 * 1024,
            "large selection exceeded the helper input limit"
        );
        let request: serde_json::Value = serde_json::from_str(stdin)?;
        let operation = &request["operation"];
        ensure!(operation["kind"] == "commit" && operation["message"] == message);
        let selections = operation["selections"].as_array().context("selections")?;
        ensure!(
            selections.len() == 1
                && selections[0]["path"] == path
                && selections[0]["source"] == diff["source"]
                && selections[0]["version"] == diff["version"],
            "selection no longer identifies the displayed file version"
        );
        let changes = selections[0]["changes"]
            .as_str()
            .context("compact selection")?;
        let expected = if omitted.end == 50_000 {
            format!("r:0-{}", omitted.start)
        } else {
            format!("r:0-{},{}-50000", omitted.start, omitted.end)
        };
        ensure!(
            changes == expected,
            "selection must omit exactly {omitted:?}"
        );
        eprintln!(
            "{} selected lines: helper input {} bytes",
            50_000 - omitted.len(),
            stdin.len()
        );
    }
    let target = if working { "commit" } else { "history" };
    for (id, focus, expected) in [(16, "new", pane), (17, pane, target)] {
        let escaped = worker.call(
            id,
            PluginEvent::Ui {
                action: "escape".into(),
                argument: json!({"focus":focus}),
            },
        )?;
        ensure!(
            panel(&escaped)?.focus.as_deref() == Some(expected),
            "Escape from {focus} did not focus {expected}"
        );
    }
    Ok(())
}

/// New tuple wire and earlier object captures must describe the same physical source line.
fn diff_row_line(row: &serde_json::Value, side: &str) -> Option<usize> {
    let value = if row.is_array() {
        &row[if side == "new" { 0 } else { 1 }]
    } else {
        &row[side]
    };
    value.as_u64().map(|line| line as usize)
}

/// Ordinary UI actions retain both large native documents without rebuilding their text or rows.
fn ensure_retained_diff(panel: &Panel, original: &Panel) -> Result<()> {
    for id in ["new", "old"] {
        let pane = panel
            .panes
            .iter()
            .find(|pane| pane.id == id)
            .context("retained diff pane")?;
        let Content::Text { document } = &pane.content else {
            bail!("retained diff is not text");
        };
        let original = original
            .panes
            .iter()
            .find(|pane| pane.id == id)
            .context("original diff pane")?;
        let Content::Text { document: expected } = &original.content else {
            bail!("original diff is not text");
        };
        ensure!(
            document.retain_content
                && document.text.is_empty()
                && document.presentation.rows.is_empty()
                && document.presentation.marks.is_empty()
                && document.id == expected.id
                && document.revision == expected.revision,
            "{id} rebuilt large content during an ordinary UI action"
        );
    }
    Ok(())
}
