//! The SDK example crosses actual ZIP installation, WASM memory and the supervisor channel.
use super::*;
use nanobug_plugin_sdk::{panel::Content, ui::UiReceipt};
use serde_json::{Value, json};

fn package(path: &Path) {
    let wasm = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/wasm32-unknown-unknown/release/examples/ui_publication.wasm");
    let bytes =
        fs::read(&wasm).expect("build SDK ui-publication example for wasm32-unknown-unknown first");
    let manifest = format!(
        "name='UI Publication Fixture'\nid='ui-publication'\nversion='1.0.0'\npermissions=[]\n[engines]\nnanobug='>=0.1.0'\n[experiments]\nui_update={:?}\n[[modules]]\nid='workspace'\nwasm='main.wasm'\nrule='detect.js'\ninteractive=true\n",
        nanobug_plugin_sdk::ui::CONTRACT
    );
    let mut zip = ZipWriter::new(File::create(path).unwrap());
    for (name, content) in [
        ("nanobug-plugin.toml", manifest.as_bytes()),
        ("main.wasm", bytes.as_slice()),
        ("detect.js", b"return true;".as_slice()),
    ] {
        zip.start_file(name, SimpleFileOptions::default()).unwrap();
        zip.write_all(content).unwrap();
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
    answer
        .recv_blocking()
        .unwrap()
        .unwrap()
        .output
        .service_value
        .unwrap_or(Value::Null)
}

fn await_receipt(session: &Session, key: &Key, id: u64) -> Value {
    let start = Instant::now();
    loop {
        let value = command(session, key, "state");
        if value["last"]["id"] == id {
            return value;
        }
        assert!(
            start.elapsed() < Duration::from_secs(5),
            "no receipt {id}: {value}"
        );
        std::thread::sleep(Duration::from_millis(25));
    }
}

#[test]
#[ignore = "requires the built runtime and real SDK ui-publication WASM example"]
fn sdk_publications_cross_wasm_and_preserve_atomic_acknowledged_scenes() {
    let temp = tempfile::tempdir().unwrap();
    let archive = temp.path().join("ui.zip");
    package(&archive);
    let mut unsupported = nanobug::plugins::package::HostCompatibility::current(false);
    unsupported.experiments.remove("ui_update");
    let old_host = InstallStore::with_compatibility(temp.path().join("old-profile"), unsupported);
    assert!(
        old_host.prepare(&archive).is_err(),
        "an unsupported required contract must fail before plugin enablement"
    );
    let session = session(&temp.path().join("profile"), false);
    session.projects(Some(1), vec![project(temp.path(), 1)]);
    let namespace = install(&session, archive, "1.0.0");
    let key = key(&namespace, 1);
    wait(&session, |view| {
        view.surfaces
            .get(&key)
            .is_some_and(|surface| surface.revision == 2)
    });
    let state = await_receipt(&session, &key, 2);
    assert_eq!(state["sequence"], 2);
    assert_eq!(
        state["presented"],
        json!([]),
        "acceptance must not claim a native paint"
    );
    let view = session.view();
    let surface = &view.surfaces[&key];
    let panel = surface.frame.panel.as_ref().unwrap();
    assert_eq!(panel.panes.len(), 3);
    assert!(panel.panes.iter().any(|pane| matches!(&pane.content, Content::Text { document } if document.text == "Updated source β\nSecond line\n")));
    assert!(panel.panes.iter().any(|pane| matches!(&pane.content, Content::Buttons { items } if items[0].action == "flip" && !items[0].disabled && items[0].label == "Commit")));
    // Headless protocol verification deliberately does not call finish(); pixels are tested natively.
    for (index, fault) in [
        "wrong-opening",
        "wrong-base",
        "wrong-layout",
        "wrong-document",
        "oversize",
        "immutable",
        "atomic",
        "wrong-request",
    ]
    .into_iter()
    .enumerate()
    {
        command(&session, &key, fault);
        let state = await_receipt(&session, &key, 101 + index as u64);
        let receipt: UiReceipt = serde_json::from_value(state["last"].clone()).unwrap();
        assert!(
            matches!(
                receipt,
                UiReceipt::Stale { .. }
                    | UiReceipt::NeedSnapshot { .. }
                    | UiReceipt::Rejected { .. }
            ),
            "{fault}: {receipt:?}"
        );
        let current = session.view();
        assert!(
            Arc::ptr_eq(&surface.frame, &current.surfaces[&key].frame),
            "{fault} changed the accepted scene"
        );
        assert_eq!(
            current.runtime_status[&namespace].errors, 0,
            "{fault} was incorrectly treated as worker failure"
        );
    }
}
