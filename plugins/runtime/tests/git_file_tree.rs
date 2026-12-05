//! Real Git WASM file-tree interaction under the runtime's ordinary interactive fuel limit.

use anyhow::{Context, Result, bail, ensure};
use nanobug_plugin_sdk::{
    Input, Instance, Output, PluginEvent, Reply, Request, ServiceResult, WIRE,
    panel::{Content, Panel},
    receive, send,
};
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
        let mut command = Command::new(env!("CARGO_BIN_EXE_nanobug-plugin-runtime"));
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
        document_sql_dialect: None,
        ui_state_enabled: false,
        ui_state: None,
        file_changes_contract: None,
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

    let work = worker.call(
        3,
        PluginEvent::Ui {
            action: "section".into(),
            argument: json!({"pane":"commit"}),
        },
    )?;
    let work = panel(&work)?;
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
            file.decoration == "M" && row.checked == Some(false),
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
    let escaped = worker.call(
        5,
        PluginEvent::Ui {
            action: "escape".into(),
            argument: json!({}),
        },
    )?;
    ensure!(
        panel(&escaped)?.closed,
        "Escape must remain responsive after the large tree"
    );
    Ok(())
}

/// Replay an actual helper response without involving Git startup in the guest's execution budget.
#[test]
#[ignore = "requires NANOBUG_GIT_PLUGIN_ZIP and NANOBUG_GIT_DIFF_REPLY"]
fn real_git_diff_keeps_complete_content_and_responsive_ui() -> Result<()> {
    replay_real_diff(false)
}

/// Selecting 49,999 inserted lines must remain an ordinary 6M-fuel action and a bounded helper request.
#[test]
#[ignore = "requires NANOBUG_GIT_PLUGIN_ZIP and a 50k-insertion NANOBUG_GIT_DIFF_REPLY"]
fn real_git_large_selection_fits_interactive_fuel_and_control_transport() -> Result<()> {
    replay_real_diff(true)
}

/// Exercise either ordinary diff navigation or the same flow with a near-complete line selection.
fn replay_real_diff(select_large: bool) -> Result<()> {
    let archive = std::env::var_os("NANOBUG_GIT_PLUGIN_ZIP").context("Git package")?;
    let reply_path =
        std::env::var_os("NANOBUG_GIT_DIFF_REPLY").context("captured helper response")?;
    let response = std::fs::read_to_string(reply_path)?;
    let value: serde_json::Value = serde_json::from_str(&response)?;
    let diff = &value["result"]["Ok"]["diff"];
    let path = diff["path"].as_str().context("diff path")?;
    // Worktree captures use the same diff display; only history navigation needs a synthetic OID.
    let oid = diff["source"]["commit"]
        .as_str()
        .unwrap_or("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa");
    let commit = json!({"oid":oid,"subject":"large diff","message":"large diff", "author":"Test",
        "time":"2026-12-02 00:00:00", "references":"", "parents":[]});
    let temp = tempfile::tempdir()?;
    let wasm = temp.path().join("git.wasm");
    extract_guest(Path::new(&archive), &wasm)?;
    let mut worker = Worker::start()?;
    worker.result(
        1,
        Request::Open {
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
    let history = worker.call(
        2,
        PluginEvent::Ui {
            action: "enter-reference".into(),
            argument: json!({"pane":"local", "id":"refs/heads/main"}),
        },
    )?;
    worker.call(3, PluginEvent::ServiceResult { result: ServiceResult {
        token: history.services[0].token, value: Ok(json!({"code":0, "truncated":false,"stderr":"",
            "stdout":json!({"result":{"Ok":{"kind":"history", "commits":[commit], "more":false}}}).to_string()})) } })?;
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
    let started = std::time::Instant::now();
    let shown = worker.call(
        7,
        PluginEvent::ServiceResult {
            result: ServiceResult {
                token: requested.services[0].token,
                value: Ok(json!({"code":0,"truncated":false,
            "stderr":"","stdout":response})),
            },
        },
    )?;
    eprintln!(
        "real diff: {} bytes, {:?}",
        response.len(),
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
            argument: json!({"pane":"files", "id":path}),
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
    if select_large {
        ensure!(
            diff["changes"]
                .as_array()
                .is_some_and(|changes| changes.len() == 50_000),
            "selection fixture must contain 50,000 independently selectable insertions"
        );
        let added = worker.call(
            12,
            PluginEvent::Ui {
                action: "add-lines".into(),
                argument: json!({"pane":"new", "lines":[0, 49_999]}),
            },
        )?;
        ensure_retained_diff(panel(&added)?, panel(&shown)?)?;
        let mut committing = input(PluginEvent::Ui {
            action: "commit".into(),
            argument: json!({}),
        });
        committing.draft = "all but the last line".into();
        let requested = worker.result(
            13,
            Request::Call {
                id: 13,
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
        ensure!(
            request["operation"]["selections"][0]["changes"].as_str()
                == Some(format!("b:{}7", "f".repeat(12_499)).as_str()),
            "large line selection lost or added changes"
        );
        eprintln!("49,999 selected lines: helper input {} bytes", stdin.len());
    }
    let escaped = worker.call(
        11,
        PluginEvent::Ui {
            action: "escape".into(),
            argument: json!({}),
        },
    )?;
    ensure!(
        panel(&escaped)?
            .panes
            .iter()
            .any(|pane| pane.id == "history"),
        "Escape did not return to history"
    );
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
