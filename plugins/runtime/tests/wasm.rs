//! Exercise stateful service continuations through the real bounded WASM worker.

use nanobug_plugin_sdk::{
    GridSurface, Input, Instance, Output, PluginEvent, Reply, Request, ServiceResult, WIRE,
    receive, send,
};
use serde_json::json;
use std::{
    collections::BTreeMap,
    io::BufReader,
    path::Path,
    process::{Child, ChildStdin, Command, Stdio},
    sync::mpsc,
    time::Duration,
};

/// Each test owns a worker process and exercises the public JSON-lines protocol.
struct Worker {
    /// Private runtime process, terminated when this test drops its owner.
    child: Child,
    /// Requests use the normal versioned protocol over stdin.
    input: ChildStdin,
    /// A reader thread permits bounded waits even when guest execution fails.
    replies: mpsc::Receiver<Reply>,
}

impl Worker {
    /// Launch the built runtime and consume its wire-version handshake.
    fn start() -> Self {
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
        let mut child = command.spawn().unwrap();
        let input = child.stdin.take().unwrap();
        let stdout = child.stdout.take().unwrap();
        let (sender, replies) = mpsc::channel();
        std::thread::spawn(move || {
            let mut reader = BufReader::new(stdout);
            while let Ok(Some(reply)) = receive::<Reply>(&mut reader) {
                if sender.send(reply).is_err() {
                    break;
                }
            }
        });
        let worker = Self {
            child,
            input,
            replies,
        };
        assert!(matches!(worker.next(), Reply::Hello { wire: WIRE }));
        worker
    }

    /// Require the next reply within the fixture's small execution deadline.
    fn next(&self) -> Reply {
        self.replies.recv_timeout(Duration::from_secs(5)).unwrap()
    }

    /// Send one request and await its reply without switching the runtime process.
    fn request(&mut self, request: Request) -> Reply {
        send(&mut self.input, &request).unwrap();
        self.next()
    }

    /// Open `wasm` as the named interactive module and verify its initial state.
    fn open(&mut self, module: &str, wasm: &Path) {
        let reply = self.request(Request::Open {
            id: 1,
            instance: instance(module),
            wasm: wasm.to_path_buf(),
            input: Box::new(input(PluginEvent::Open)),
            interactive: true,
        });
        assert_title(reply, "initial");
    }

    /// Deliver `event` to the same named interactive instance.
    fn call(&mut self, module: &str, event: PluginEvent) -> Reply {
        self.request(Request::Call {
            id: 2,
            instance: instance(module),
            input: Box::new(input(event)),
            interactive: true,
        })
    }
}

impl Drop for Worker {
    /// Reap the isolated worker even when a fuel assertion fails.
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Assign each named fixture module to one synthetic project.
fn instance(module: &str) -> Instance {
    Instance {
        project: 1,
        module: module.into(),
    }
}

/// Wrap the requested event without unrelated editor state or capabilities.
fn input(event: PluginEvent) -> Input {
    Input {
        event,
        document: None,
        document_filetype: None,
        document_sql_dialect: None,
        settings: BTreeMap::new(),
        draft: String::new(),
        viewport: None,
        canvas_sync: None,
        open_documents: vec![],
    }
}

/// Model a bounded asynchronous data reply.
fn service_result() -> PluginEvent {
    PluginEvent::ServiceResult {
        result: ServiceResult {
            token: 1,
            value: Ok(json!({"rows": []})),
        },
    }
}

/// Model an ordinary selection event that must retain the smaller UI budget.
fn ui() -> PluginEvent {
    PluginEvent::Ui {
        action: "select".into(),
        argument: json!(null),
    }
}

/// Compare the fixture's published state with the expected title.
fn assert_title(reply: Reply, title: &str) {
    match reply {
        Reply::Result { output, .. } => assert_eq!(output.surface.unwrap().title, title),
        reply => panic!("expected {title} surface, received {reply:?}"),
    }
}

/// Distinguish a deliberate work-limit rejection from unrelated worker failures.
fn assert_fuel_exhausted(reply: Reply) {
    match reply {
        Reply::Error { message, .. } => assert!(message.contains("fuel"), "{message}"),
        reply => panic!("expected a bounded computation failure, received {reply:?}"),
    }
}

/// The second event performs bounded work, then publishes state that later UI events must retain.
fn stateful_fixture(path: &Path, iterations: u32) {
    let output = |title: &str| {
        serde_json::to_vec(&Output {
            surface: Some(GridSurface {
                title: title.into(),
                ..Default::default()
            }),
            ..Default::default()
        })
        .unwrap()
    };
    let initial = output("initial");
    let ready = output("ready");
    let escaped = |bytes: &[u8]| {
        bytes
            .iter()
            .map(|byte| format!("\\{byte:02x}"))
            .collect::<String>()
    };
    let source = format!(
        r#"(module
        (memory (export "memory") 1)
        (global $calls (mut i32) (i32.const 0))
        (global $ready (mut i32) (i32.const 0))
        (data (i32.const 0) "{}")
        (data (i32.const 2048) "{}")
        (func (export "nb_alloc") (param i32) (result i32) i32.const 8192)
        (func (export "nb_free") (param i32 i32))
        (func (export "nb_run") (param i32 i32) (result i64) (local $left i32)
            global.get $calls i32.const 1 i32.add global.set $calls
            global.get $calls i32.const 2 i32.eq
            if
                i32.const {iterations} local.set $left
                loop $work
                    local.get $left i32.const 1 i32.sub local.tee $left
                    br_if $work
                end
                i32.const 1 global.set $ready
            end
            global.get $ready
            if (result i64)
                i64.const {}
            else
                i64.const {}
            end))"#,
        escaped(&initial),
        escaped(&ready),
        (2048_u64 << 32) | ready.len() as u64,
        initial.len(),
    );
    std::fs::write(path, wat::parse_str(source).unwrap()).unwrap();
}

#[test]
/// A completed data callback leaves its changed state in the original interactive guest.
fn an_interactive_service_result_completes_data_work_and_keeps_its_ui_state() {
    let temp = tempfile::tempdir().unwrap();
    let wasm = temp.path().join("stateful.wasm");
    stateful_fixture(&wasm, 2_000_000);
    let mut worker = Worker::start();
    worker.open("data", &wasm);
    assert_title(worker.call("data", service_result()), "ready");
    assert_title(worker.call("data", ui()), "ready");
}

#[test]
/// Granting data work must not increase the allowance for commands or selection events.
fn ordinary_interactive_events_keep_the_smaller_work_allowance() {
    let temp = tempfile::tempdir().unwrap();
    let wasm = temp.path().join("stateful.wasm");
    stateful_fixture(&wasm, 2_000_000);
    let mut worker = Worker::start();
    worker.open("ui", &wasm);
    assert_fuel_exhausted(worker.call("ui", ui()));
    worker.open("command", &wasm);
    assert_fuel_exhausted(worker.call(
        "command",
        PluginEvent::Command {
            id: "open".into(),
            argument: json!(null),
        },
    ));
}

#[test]
/// The data allowance remains finite even for an interactive module.
fn interactive_service_results_still_have_a_finite_work_allowance() {
    let temp = tempfile::tempdir().unwrap();
    let wasm = temp.path().join("stateful.wasm");
    stateful_fixture(&wasm, 20_000_000);
    let mut worker = Worker::start();
    worker.open("data", &wasm);
    assert_fuel_exhausted(worker.call("data", service_result()));
}
