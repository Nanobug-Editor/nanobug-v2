//! Exercise stateful service continuations through the real bounded WASM worker.

use nanobug_plugin_sdk::{GridSurface, Input, Instance, Output, PluginEvent, ServiceResult};
use nanobug_plugin_wire::{Reply, Request, WIRE, receive, send};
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
            compatibility: None,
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
        syntax_highlighting: false,
        event,
        document: None,
        document_filetype: None,
        document_profile: None,
        settings: BTreeMap::new(),
        draft: String::new(),
        viewport: None,
        canvas_sync: None,
        ui_state_enabled: false,
        ui_state: None,
        file_changes_contract: None,
        ui: None,
        native_panel_contract: None,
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

/// Large retained scenes use only the negotiated envelope; both old and new guests remain bounded.
#[test]
fn negotiated_ui_memory_envelope_does_not_change_ordinary_plugins() {
    let temp = tempfile::tempdir().unwrap();
    let mut worker = Worker::start();
    for (module, negotiated, pages, allowed) in [
        ("ordinary-large", false, 1280, false),
        ("ui-large", true, 1280, true),
        ("ui-over-limit", true, 4096, false),
    ] {
        let wasm = temp.path().join(format!("{module}.wasm"));
        let output = serde_json::to_vec(&Output::default()).unwrap();
        let encoded = output
            .iter()
            .map(|byte| format!("\\{byte:02x}"))
            .collect::<String>();
        let source = format!(
            r#"(module
            (memory (export "memory") 1)
            (data (i32.const 0) "{encoded}")
            (func (export "nb_alloc") (param i32) (result i32) i32.const 8192)
            (func (export "nb_free") (param i32 i32))
            (func (export "nb_run") (param i32 i32) (result i64)
                i32.const {pages} memory.grow i32.const -1 i32.eq if unreachable end
                i64.const {}))"#,
            output.len()
        );
        std::fs::write(&wasm, wat::parse_str(source).unwrap()).unwrap();
        let mut value = input(PluginEvent::Open);
        if negotiated {
            value.ui = Some(nanobug_plugin_sdk::ui::Grant {
                contract: nanobug_plugin_sdk::ui::CONTRACT.into(),
                session: 1,
                surfaces: vec![],
                guards: vec![],
            });
        }
        let reply = worker.request(Request::Open {
            compatibility: None,
            id: 1,
            instance: instance(module),
            wasm,
            input: Box::new(value),
            interactive: true,
        });
        assert_eq!(
            matches!(reply, Reply::Result { .. }),
            allowed,
            "{module}: {reply:?}"
        );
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

/// A fixed response isolates protocol limits from guest serialization work and memory growth.
fn fixed_output_fixture(path: &Path, output: &Output, declared_length: Option<usize>) {
    let bytes = serde_json::to_vec(output).unwrap();
    let length = declared_length.unwrap_or(bytes.len());
    let escaped: String = bytes.iter().map(|byte| format!("\\{byte:02x}")).collect();
    let source = format!(
        r#"(module
        (memory (export "memory") 64)
        (data (i32.const 0) "{escaped}")
        (func (export "nb_alloc") (param i32) (result i32) i32.const 2097152)
        (func (export "nb_free") (param i32 i32))
        (func (export "nb_run") (param i32 i32) (result i64) i64.const {length}))"#
    );
    std::fs::write(path, wat::parse_str(source).unwrap()).unwrap();
}

/// Ordinary calls keep their prior envelope even though native data callbacks have a larger one.
#[test]
fn ordinary_input_and_output_limits_remain_bounded() {
    let temp = tempfile::tempdir().unwrap();
    let small = temp.path().join("small.wasm");
    let mut response = Output {
        surface: Some(GridSurface {
            title: "initial".into(),
            ..Default::default()
        }),
        ..Default::default()
    };
    fixed_output_fixture(&small, &response, None);
    let mut worker = Worker::start();
    worker.open("small", &small);
    let payload = "x".repeat(nanobug_plugin_sdk::MAX_ORDINARY_MESSAGE);
    let rejected = worker.call(
        "small",
        PluginEvent::Ui {
            action: "large".into(),
            argument: json!(&payload),
        },
    );
    assert!(
        matches!(rejected, Reply::Error { message, .. } if message.contains("input exceeds message limit"))
    );
    let rejected = worker.call(
        "small",
        PluginEvent::ServiceResult {
            result: ServiceResult {
                token: 1,
                value: Ok(json!(&payload)),
            },
        },
    );
    assert!(
        matches!(rejected, Reply::Error { message, .. } if message.contains("input exceeds message limit"))
    );
    let mut native = input(PluginEvent::ServiceResult {
        result: ServiceResult {
            token: 1,
            value: Ok(json!(&payload)),
        },
    });
    native.native_panel_contract = Some(nanobug_plugin_sdk::panel::CONTRACT.into());
    assert_title(
        worker.request(Request::Call {
            id: 4,
            instance: instance("small"),
            input: Box::new(native),
            interactive: true,
        }),
        "initial",
    );

    response.surface.as_mut().unwrap().title =
        "x".repeat(nanobug_plugin_sdk::MAX_ORDINARY_MESSAGE / 2);
    let large = temp.path().join("large-ordinary.wasm");
    fixed_output_fixture(&large, &response, None);
    let rejected = worker.request(Request::Open {
        compatibility: None,
        id: 3,
        instance: instance("large-ordinary"),
        wasm: large,
        input: Box::new(input(PluginEvent::Open)),
        interactive: true,
    });
    assert!(
        matches!(rejected, Reply::Error { message, .. } if message.contains("ordinary WASM response exceeds its limit"))
    );
}

#[test]
fn command_callbacks_reach_only_instances_opened_with_the_command_contract() {
    let temp = tempfile::tempdir().unwrap();
    let wasm = temp.path().join("listener.wasm");
    fixed_output_fixture(&wasm, &Output::default(), None);
    let mut worker = Worker::start();
    for (module, commands) in [("old", false), ("listener", true)] {
        assert!(matches!(
            worker.request(Request::Open {
                compatibility: Some(nanobug_plugin_wire::Compatibility {
                    commands,
                    ..Default::default()
                }),
                id: 1,
                instance: instance(module),
                wasm: wasm.clone(),
                input: Box::new(input(PluginEvent::Open)),
                interactive: true,
            }),
            Reply::Result { .. }
        ));
        for event in [
            PluginEvent::BeforeSave {
                subscription: "gate".into(),
            },
            PluginEvent::CommandCompleted {
                subscription: "saved".into(),
                command: "file.save".into(),
                status: nanobug_plugin_sdk::commands::Status::Success,
                opening: None,
            },
        ] {
            let reply = worker.call(module, event);
            if commands {
                assert!(matches!(reply, Reply::Result { .. }), "{reply:?}");
            } else {
                assert!(
                    matches!(reply, Reply::Error { message, .. } if message.contains("negotiated contract"))
                );
            }
        }
    }
}

/// Only native-panel responses can cross the ordinary output limit, with a finite native ceiling.
#[test]
fn native_panel_output_has_its_own_finite_limit() {
    let temp = tempfile::tempdir().unwrap();
    let output: Output = serde_json::from_value(json!({"surface":{"panel":{
        "id":"large", "layout":{"type":"pane","id":"text"},
        "panes":[{"id":"text","title":"Text","content":{"type":"label","text":"x".repeat(600 * 1024)}}]
    }}})).unwrap();
    let wasm = temp.path().join("native.wasm");
    fixed_output_fixture(&wasm, &output, None);
    let mut worker = Worker::start();
    for (module, contract) in [
        ("no-contract", None),
        (
            "old-contract",
            Some(nanobug_plugin_sdk::panel::FOOTER_CONTRACT.into()),
        ),
    ] {
        let mut ordinary = input(PluginEvent::Open);
        ordinary.native_panel_contract = contract;
        let rejected = worker.request(Request::Open {
            compatibility: None,
            id: 1,
            instance: instance(module),
            wasm: wasm.clone(),
            input: Box::new(ordinary),
            interactive: true,
        });
        assert!(
            matches!(rejected, Reply::Error { message, .. } if message.contains("ordinary WASM response exceeds its limit"))
        );
    }
    let mut native = input(PluginEvent::Open);
    native.native_panel_contract = Some(nanobug_plugin_sdk::panel::CONTRACT.into());
    let accepted = worker.request(Request::Open {
        compatibility: None,
        id: 1,
        instance: instance("native"),
        wasm,
        input: Box::new(native.clone()),
        interactive: true,
    });
    assert!(
        matches!(accepted, Reply::Result { output, .. } if output.surface.as_ref().is_some_and(|surface| surface.panel.is_some()))
    );
    let oversized = temp.path().join("oversized-native.wasm");
    fixed_output_fixture(
        &oversized,
        &Output::default(),
        Some(nanobug_plugin_sdk::MAX_NATIVE_PANEL_OUTPUT + 1),
    );
    let rejected = worker.request(Request::Open {
        compatibility: None,
        id: 2,
        instance: instance("oversized-native"),
        wasm: oversized,
        input: Box::new(native),
        interactive: true,
    });
    assert!(
        matches!(rejected, Reply::Error { message, .. } if message.contains("invalid WASM response"))
    );
}

/// A valid native panel cannot lend its allowance to ordinary service replies or messages.
#[test]
fn native_panel_cannot_hide_oversized_ordinary_fields() {
    let temp = tempfile::tempdir().unwrap();
    let mut output: Output = serde_json::from_value(json!({"surface":{"panel":{
        "id":"valid", "layout":{"type":"pane","id":"text"},
        "panes":[{"id":"text","title":"Text","content":{"type":"label","text":"small"}}]
    }}}))
    .unwrap();
    let mut native = input(PluginEvent::Open);
    native.native_panel_contract = Some(nanobug_plugin_sdk::panel::CONTRACT.into());
    let mut worker = Worker::start();
    for module in ["service-value", "message"] {
        if module == "service-value" {
            output.service_value = Some(json!("x".repeat(600 * 1024)));
        } else {
            output.service_value = None;
            output.message = "x".repeat(600 * 1024);
        }
        let wasm = temp.path().join(format!("{module}.wasm"));
        fixed_output_fixture(&wasm, &output, None);
        let rejected = worker.request(Request::Open {
            compatibility: None,
            id: 1,
            instance: instance(module),
            wasm,
            input: Box::new(native.clone()),
            interactive: true,
        });
        assert!(
            matches!(rejected, Reply::Error { message, .. } if message.contains("ordinary WASM response exceeds its limit"))
        );
    }
    output.message.clear();
    output
        .surface
        .as_mut()
        .unwrap()
        .panel
        .as_mut()
        .unwrap()
        .panes
        .clear();
    let wasm = temp.path().join("invalid-panel.wasm");
    fixed_output_fixture(&wasm, &output, None);
    let rejected = worker.request(Request::Open {
        compatibility: None,
        id: 1,
        instance: instance("invalid-panel"),
        wasm,
        input: Box::new(native),
        interactive: true,
    });
    assert!(matches!(rejected, Reply::Error { message, .. } if message.contains("1–64 panes")));
}
