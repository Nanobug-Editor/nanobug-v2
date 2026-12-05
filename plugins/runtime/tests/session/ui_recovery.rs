//! Faults cross the actual installed SDK worker, serialized replies and supervisor control queue.
use super::*;
use nanobug_plugin_sdk::{panel::Content, ui::UiReceipt};
use serde_json::Value;

fn package(path: &Path) {
    let wasm = fs::read(
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/wasm32-unknown-unknown/release/examples/ui_recovery.wasm"),
    )
    .unwrap();
    let manifest = format!(
        "name='UI Recovery Fixture'\nid='ui-recovery'\nversion='1.0.0'\npermissions=['read_project']\n[engines]\nnanobug='>=0.1.0'\n[experiments]\nui_update={:?}\n[[modules]]\nid='workspace'\nwasm='main.wasm'\nrule='detect.js'\ninteractive=true\n",
        nanobug_plugin_sdk::ui::CONTRACT
    );
    let mut zip = ZipWriter::new(File::create(path).unwrap());
    for (name, bytes) in [
        ("nanobug-plugin.toml", manifest.as_bytes()),
        ("main.wasm", wasm.as_slice()),
        ("detect.js", b"return true;".as_slice()),
    ] {
        zip.start_file(name, SimpleFileOptions::default()).unwrap();
        zip.write_all(bytes).unwrap();
    }
    zip.finish().unwrap();
}

fn command(session: &Session, key: &Key, id: &str) -> Value {
    let (reply, answer) = async_channel::bounded(1);
    session
        .send(Action::Invoke {
            key: key.clone(),
            event: PluginEvent::Command {
                id: id.into(),
                argument: Value::Null,
            },
            reply: Some(reply),
            timeout: Duration::from_secs(4),
        })
        .unwrap();
    let start = Instant::now();
    loop {
        match answer.try_recv() {
            Ok(value) => return value.unwrap().output.service_value.unwrap_or(Value::Null),
            Err(async_channel::TryRecvError::Empty) => {}
            Err(error) => panic!("{id}: {error}"),
        }
        assert!(
            start.elapsed() < Duration::from_secs(12),
            "command {id} timed out: {:?}",
            session.view().logs
        );
        std::thread::sleep(Duration::from_millis(10));
    }
}
fn state_until(session: &Session, key: &Key, predicate: impl Fn(&Value) -> bool) -> Value {
    let start = Instant::now();
    loop {
        let state = command(session, key, "state");
        if predicate(&state) {
            return state;
        }
        assert!(
            start.elapsed() < Duration::from_secs(8),
            "no expected receipt: {state}"
        );
        std::thread::sleep(Duration::from_millis(15));
    }
}
fn receipts(state: &Value) -> Vec<UiReceipt> {
    serde_json::from_value(state["receipts"].clone()).unwrap()
}
fn label(view: &View, key: &Key) -> String {
    let Content::Label { text } =
        &view.surfaces[key].frame.panel.as_ref().unwrap().panes[0].content
    else {
        panic!()
    };
    text.clone()
}

#[test]
#[ignore = "requires built runtime and SDK ui-recovery WASM example"]
fn sdk_recovers_from_saturation_faults_and_closes_without_control_side_effects() {
    let temp = tempfile::tempdir().unwrap();
    let archive = temp.path().join("recovery.zip");
    package(&archive);
    let session = session(&temp.path().join("profile"), false);
    let project = project(temp.path(), 1);
    session.projects(Some(1), vec![project.clone()]);
    let namespace = install(&session, archive, "1.0.0");
    let key = key(&namespace, 1);
    wait(&session, |view| view.surfaces.contains_key(&key));
    state_until(&session, &key, |value| {
        receipts(value)
            .iter()
            .any(|r| matches!(r, UiReceipt::Accepted { id: 1, .. }))
    });
    // Pin genuine frames as a slow native consumer would, filling the fixed capacity of 64.
    let mut held = vec![session.view()];
    assert!(
        session.view().open_files.is_empty(),
        "a control callback forged a navigation operation"
    );
    for counter in 1..64 {
        command(&session, &key, "advance");
        held.push(wait(&session, |view| {
            label(view, &key) == counter.to_string()
        }));
        state_until(&session, &key, |value| {
            receipts(value)
                .iter()
                .any(|r| matches!(r,UiReceipt::Accepted{id,..} if *id==counter+1))
        });
    }
    fs::write(temp.path().join("target.txt"), "navigation survives Busy").unwrap();
    command(&session, &key, "navigate");
    let busy = state_until(&session, &key, |value| {
        receipts(value)
            .iter()
            .any(|r| matches!(r, UiReceipt::Busy { .. }))
    });
    assert_eq!(label(&session.view(), &key), "63");
    assert_eq!(busy["ready"], 0);
    let view = wait(&session, |view| !view.open_files.is_empty());
    let request = &view.open_files[0];
    assert_eq!(request.key, key);
    assert_eq!(request.path.file_name().unwrap(), "target.txt");
    session
        .send(Action::OpenFileHandled {
            key: key.clone(),
            generation: request.generation,
            token: request.token,
        })
        .unwrap();
    wait(&session, |view| view.open_files.is_empty());
    std::thread::sleep(Duration::from_millis(150));
    assert_eq!(
        command(&session, &key, "state")["receipts"],
        busy["receipts"],
        "Busy created a retry storm"
    );
    drop(held);
    eprintln!("released 64 pinned frames");
    wait(&session, |view| label(view, &key) == "64");
    state_until(&session, &key, |value| {
        value["ready"] == 1
            && receipts(value)
                .iter()
                .any(|r| matches!(r, UiReceipt::Accepted { id: 65, .. }))
    });
    let prior = session.view();
    command(&session, &key, "duplicate");
    state_until(&session, &key, |value| {
        receipts(value)
            .iter()
            .any(|r| matches!(r, UiReceipt::Duplicate { id: 65, .. }))
    });
    assert!(Arc::ptr_eq(
        &prior.surfaces[&key].frame,
        &session.view().surfaces[&key].frame
    ));
    drop(prior);
    command(&session, &key, "break-base");
    wait(&session, |view| label(view, &key) == "65");
    let resync = state_until(&session, &key, |value| {
        receipts(value)
            .iter()
            .any(|r| matches!(r, UiReceipt::Accepted { id: 67, .. }))
    });
    assert_eq!(
        receipts(&resync)
            .iter()
            .filter(|r| matches!(r, UiReceipt::NeedSnapshot { .. }))
            .count(),
        1
    );
    for (fault, counter) in [("reject", 66), ("stale", 68)] {
        let previous = label(&session.view(), &key);
        command(&session, &key, fault);
        state_until(&session, &key, |value| {
            receipts(value)
                .last()
                .is_some_and(|r| matches!(r, UiReceipt::Rejected { .. } | UiReceipt::Stale { .. }))
        });
        assert_eq!(label(&session.view(), &key), previous);
        command(&session, &key, "advance");
        wait(&session, |view| {
            label(view, &key) == (counter + 1).to_string()
        });
    }
    eprintln!("faults recovered");
    session
        .send(Action::SetDraft(key.clone(), "保留草稿".into()))
        .unwrap();
    command(&session, &key, "maintenance");
    state_until(&session, &key, |value| {
        value["maintenance"].as_u64().unwrap_or(0) > 0
    });
    assert_eq!(session.view().surfaces[&key].draft, "保留草稿");
    command(&session, &key, "navigate");
    wait(&session, |view| !view.open_files.is_empty());
    let start = Instant::now();
    let close = session.drain_for_close(Some(1)).unwrap();
    loop {
        match close.try_recv() {
            Ok(result) => {
                result.unwrap();
                break;
            }
            Err(async_channel::TryRecvError::Empty) => {}
            Err(error) => panic!("{error}"),
        }
        assert!(
            start.elapsed() < Duration::from_secs(3),
            "control cleanup stalled close"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
    session.projects(None, Vec::new());
    wait(&session, |view| !view.surfaces.contains_key(&key));
    wait(&session, |view| view.open_files.is_empty());
    eprintln!("closed during maintenance");
    for _ in 0..4 {
        session.projects(Some(1), vec![project.clone()]);
        wait(&session, |view| {
            view.surfaces.contains_key(&key) && label(view, &key) == "0"
        });
        session.projects(None, Vec::new());
        wait(&session, |view| !view.surfaces.contains_key(&key));
    }
    session.projects(Some(1), vec![project]);
    let before = wait(&session, |view| view.surfaces.contains_key(&key));
    let generation = before.surfaces[&key].generation;
    eprintln!("trapping worker generation {generation}");
    let (reply, answer) = async_channel::bounded(1);
    session
        .send(Action::Invoke {
            key: key.clone(),
            event: PluginEvent::Command {
                id: "crash".into(),
                argument: Value::Null,
            },
            reply: Some(reply),
            timeout: Duration::from_secs(4),
        })
        .unwrap();
    let crash_started = Instant::now();
    loop {
        if let Ok(reply) = answer.try_recv() {
            assert!(reply.is_err());
            break;
        }
        assert!(
            crash_started.elapsed() < Duration::from_secs(12),
            "trapped call did not resolve: {:?}",
            session.view().logs
        );
        std::thread::sleep(Duration::from_millis(10));
    }
    eprintln!("worker trapped; restarting");
    session.send(Action::Retry(namespace.clone())).unwrap();
    wait(&session, |view| {
        view.surfaces
            .get(&key)
            .is_some_and(|surface| surface.generation > generation)
    });
    assert_eq!(label(&session.view(), &key), "0");
    drop(before);
    command(&session, &key, "advance");
    wait(&session, |view| label(view, &key) == "1");
    eprintln!(
        "real SDK: 64-frame saturation, one Busy/Ready, duplicate, bounded resync, reject/stale, draft isolation, close, four reopen cycles and trapped-worker restart passed; lifecycle {:?}",
        start.elapsed()
    );
}
