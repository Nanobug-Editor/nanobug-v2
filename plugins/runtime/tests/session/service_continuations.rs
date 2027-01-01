//! Exercise provenance using a deliberately delayed background measurement and a duplicate user token.
use super::*;
use serde_json::json;

#[test]
fn background_read_chain_progresses_without_a_gesture_but_stops_at_its_budget() {
    let temp = tempfile::tempdir().unwrap();
    let archive = temp.path().join("bounded-reads.zip");
    let request=json!({"services":[{"token":1,"operation":{"service":"measure_text","lines":[{"text":"next bounded read","size":14}]}}]}).to_string();
    let escaped = request
        .bytes()
        .map(|byte| format!("\\{byte:02x}"))
        .collect::<String>();
    let wasm = wat::parse_str(format!(
        r#"(module (memory (export "memory") 20)
        (data (i32.const 32) "{escaped}")
        (func (export "nb_alloc") (param i32) (result i32) i32.const 16384)
        (func (export "nb_run") (param i32 i32) (result i64) i64.const {})
        (func (export "nb_free") (param i32 i32)))"#,
        (32_u64 << 32) | request.len() as u64
    ))
    .unwrap();
    let manifest = format!(
        "name='Bounded Reads'\nid='bounded-reads'\nversion='1.0.0'\npermissions=['read_project']\n[engines]\nnanobug='*'\n[experiments]\nnative_panel={:?}\n[[modules]]\nid='workspace'\nwasm='main.wasm'\nrule='detect.js'\ninteractive=true\n",
        nanobug_plugin_sdk::panel::CONTRACT
    );
    let mut zip = ZipWriter::new(File::create(&archive).unwrap());
    for (name, bytes) in [
        ("nanobug-plugin.toml", manifest.as_bytes()),
        ("main.wasm", wasm.as_slice()),
        ("detect.js", b"return true;".as_slice()),
    ] {
        zip.start_file(name, SimpleFileOptions::default()).unwrap();
        zip.write_all(bytes).unwrap();
    }
    zip.finish().unwrap();
    let editor = session(&temp.path().join("profile"), true);
    editor.projects(Some(1), vec![project(temp.path(), 1)]);
    let namespace = install(&editor, archive, "1.0.0");
    let mut count = 0;
    loop {
        let view = wait(&editor, |view| {
            !view.text_measurements.is_empty()
                || (count > 0
                    && view
                        .runtime_status
                        .get(&namespace)
                        .is_some_and(|status| status.pending == 0))
        });
        let Some((&id, _)) = view.text_measurements.iter().next() else {
            break;
        };
        count += 1;
        assert!(
            count <= 16,
            "background work must not restart its chain budget"
        );
        let completed = view.runtime_status[&namespace].completed;
        editor
            .send(Action::TextMeasured(id, json!({"width":100})))
            .unwrap();
        wait(&editor, |view| {
            view.runtime_status
                .get(&namespace)
                .is_some_and(|status| status.completed > completed)
        });
    }
    assert_eq!(
        count, 16,
        "background preview callbacks must be able to request subsequent reads"
    );
    assert!(editor.view().workspace_requests.is_empty());
    // Start a new user chain, then close while its host result is still outstanding.
    let (reply, answer) = async_channel::bounded(1);
    editor
        .send(Action::Invoke {
            key: key(&namespace, 1),
            event: PluginEvent::Command {
                id: "measure".into(),
                argument: json!(null),
            },
            reply: Some(reply),
            timeout: Duration::from_secs(3),
        })
        .unwrap();
    answer.recv_blocking().unwrap().unwrap();
    let view = wait(&editor, |view| !view.text_measurements.is_empty());
    let id = *view.text_measurements.keys().next().unwrap();
    let drained = editor.drain_for_close(Some(1)).unwrap();
    editor
        .send(Action::Invoke {
            key: key(&namespace, 1),
            event: PluginEvent::Command {
                id: "probe-sealed".into(),
                argument: json!(null),
            },
            reply: None,
            timeout: Duration::from_secs(3),
        })
        .unwrap();
    wait(&editor, |view| {
        view.message == "Project is waiting for confirmed plugin commands to finish"
    });
    assert!(
        drained.is_empty(),
        "close acknowledged before an authorized callback settled"
    );
    editor
        .send(Action::TextMeasured(id, json!({"width":100})))
        .unwrap();
    wait(&editor, |_| !drained.is_empty());
    drained.try_recv().unwrap().unwrap();
    let view = wait(&editor, |view| view.runtime_status[&namespace].pending == 0);
    assert!(
        view.text_measurements.is_empty(),
        "callback resumed work after close acknowledged"
    );
}

#[test]
fn background_service_cannot_consume_a_later_user_requests_authority() {
    for mismatch in [false, true] {
        let temp = tempfile::tempdir().unwrap();
        let archive = temp.path().join("continuations.zip");
        let request=json!({"services":[{"token":1,"operation":{"service":"measure_text","lines":[{"text":"hold background reply","size":14}]}}]}).to_string();
        let escalation=json!({"services":[{"token":2,"operation":{"service":"workspace","request":{"kind":"open_project","path":temp.path().to_string_lossy()}}}]}).to_string();
        let finished = r#"{"message":"continuation-denied-complete"}"#;
        let data = |value: &str| {
            value
                .bytes()
                .map(|b| format!("\\{b:02x}"))
                .collect::<String>()
        };
        let token_key = i64::from_le_bytes(*b"\"token\":");
        let wasm=wat::parse_str(format!(r#"(module
        (memory (export "memory") 20)
        (data (i32.const 32) "{}") (data (i32.const 4096) "{}") (data (i32.const 8192) "{}")
        (func (export "nb_alloc") (param i32) (result i32) i32.const 16384)
        (func (export "nb_run") (param $input i32) (param $len i32) (result i64)
            (local $i i32)
            (block $miss (loop $scan
                (br_if $miss (i32.ge_u (i32.add (local.get $i) (i32.const 9)) (local.get $len)))
                (if (i64.eq (i64.load (i32.add (local.get $input) (local.get $i))) (i64.const {token_key}))
                    (then
                        (if (i32.eq (i32.load8_u (i32.add (local.get $input) (i32.add (local.get $i) (i32.const 8)))) (i32.const 49))
                            (then (return (i64.const {}))))
                        (return (i64.const {}))))
                (local.set $i (i32.add (local.get $i) (i32.const 1))) (br $scan)))
            i64.const {})
        (func (export "nb_free") (param i32 i32)))"#,
        data(&request),data(&escalation),data(finished),
        (4096_u64<<32)|escalation.len() as u64,(8192_u64<<32)|finished.len() as u64,(32_u64<<32)|request.len() as u64)).unwrap();
        let manifest = format!(
            "name='Continuation Fixture'\nid='continuation-fixture'\nversion='1.0.0'\npermissions=['read_project','change_files']\n[engines]\nnanobug='*'\n[experiments]\nnative_panel={:?}\n[[modules]]\nid='workspace'\nwasm='main.wasm'\nrule='detect.js'\ninteractive=true\n",
            nanobug_plugin_sdk::panel::CONTRACT
        );
        let mut zip = ZipWriter::new(File::create(&archive).unwrap());
        for (name, bytes) in [
            ("nanobug-plugin.toml", manifest.as_bytes()),
            ("main.wasm", wasm.as_slice()),
            ("detect.js", b"return true;".as_slice()),
        ] {
            zip.start_file(name, SimpleFileOptions::default()).unwrap();
            zip.write_all(bytes).unwrap();
        }
        zip.finish().unwrap();
        let editor = session(&temp.path().join("profile"), true);
        editor.projects(Some(1), vec![project(temp.path(), 1)]);
        let namespace = install(&editor, archive, "1.0.0");
        let view = wait(&editor, |view| !view.text_measurements.is_empty());
        let mut measurement = *view.text_measurements.keys().next().unwrap();
        if mismatch {
            use nanobug::plugins::session::ConfigEdit;
            let identity = view.installed[0].release.manifest.identity();
            let set_rule = |source: &str| {
                editor
                    .send(Action::EditConfig(
                        ConfigScope::Project(1),
                        ConfigEdit::Rule {
                            owner: identity.clone(),
                            module: "workspace".into(),
                            value: Some(Rule::Script(source.into())),
                        },
                    ))
                    .unwrap();
                editor
                    .send(Action::ApplyConfig(ConfigScope::Project(1)))
                    .unwrap();
            };
            set_rule("return false;");
            wait(&editor, |view| {
                view.modules.get(&key(&namespace, 1)) == Some(&State::Unmatched)
                    && view.runtime_status[&namespace].pending == 0
            });
            let retired = measurement;
            set_rule("return true;");
            let view = wait(&editor, |view| !view.text_measurements.is_empty());
            measurement = *view.text_measurements.keys().next().unwrap();
            assert_ne!(measurement, retired);
            // A late native reply for the canceled ID must not consume the replacement's token.
            editor
                .send(Action::TextMeasured(retired, json!({"width":999})))
                .unwrap();
        }
        let (reply, answer) = async_channel::bounded(1);
        editor
            .send(Action::Invoke {
                key: key(&namespace, 1),
                event: PluginEvent::Command {
                    id: "duplicate".into(),
                    argument: json!(null),
                },
                reply: Some(reply),
                timeout: Duration::from_secs(3),
            })
            .unwrap();
        answer.recv_blocking().unwrap().unwrap();
        let completed = editor.view().runtime_status[&namespace].completed;
        // Deliver the older background result after the explicit user invocation with the same token.
        editor
            .send(Action::TextMeasured(measurement, json!({"width":100})))
            .unwrap();
        let view = wait(&editor, |view| {
            view.runtime_status
                .get(&namespace)
                .is_some_and(|status| status.completed >= completed + 2 && status.pending == 0)
                || !view.workspace_requests.is_empty()
        });
        assert!(
            view.workspace_requests.is_empty(),
            "background reply acquired workspace navigation authority"
        );
        assert!(
            view.logs
                .iter()
                .any(|line| format!("{line:?}").contains("duplicate in-flight service token"))
        );
    }
}
