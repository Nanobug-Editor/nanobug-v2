//! Real negotiated Canvas declarations, immutable resource reuse and retirement.
use super::*;
use serde_json::{Value, json};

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
            timeout: Duration::from_secs(5),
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

#[test]
#[ignore = "requires runtime and SDK ui-canvas WASM"]
fn sdk_canvas_reuses_images_rejects_stale_viewport_and_releases_on_close() {
    let temp = tempfile::tempdir().unwrap();
    let archive = temp.path().join("canvas.zip");
    let wasm = fs::read(
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/wasm32-unknown-unknown/release/examples/ui_canvas.wasm"),
    )
    .unwrap();
    let manifest = format!(
        "name='UI Canvas'\nid='ui-canvas'\nversion='1.0.0'\npermissions=[]\n[engines]\nnanobug='>=0.1.0'\n[experiments]\nui_update={:?}\n[[modules]]\nid='workspace'\nwasm='main.wasm'\nrule='detect.js'\ninteractive=true\n",
        nanobug_plugin_sdk::ui::CONTRACT
    );
    let mut zip = ZipWriter::new(File::create(&archive).unwrap());
    for (name, bytes) in [("nanobug-plugin.toml", manifest.as_bytes()), ("main.wasm",wasm.as_slice()), ("detect.js", b"return true;".as_slice()), ("image.svg", br#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16"><path d="M0 0H16V16H0Z"/></svg>"#.as_slice())] {
        zip.start_file(name, SimpleFileOptions::default()).unwrap(); zip.write_all(bytes).unwrap();
    }
    zip.finish().unwrap();
    let session = session(&temp.path().join("profile"), false);
    session.projects(Some(1), vec![project(temp.path(), 1)]);
    let namespace = install(&session, archive, "1.0.0");
    let key = key(&namespace, 1);
    let first = wait(&session, |view| {
        view.surfaces
            .get(&key)
            .is_some_and(|surface| surface.drawing.is_some())
    });
    let frame = first.surfaces[&key].publication.as_ref().unwrap();
    assert!(!frame.is_presented());
    let drawing = first.surfaces[&key].drawing.as_ref().unwrap().clone();
    assert!(drawing.assets.contains_key("image.svg"));
    let weak = Arc::downgrade(&drawing);
    let initial = first.surfaces[&key].revision;
    command(&session, &key, "reuse");
    let second = wait(&session, |view| {
        view.surfaces
            .get(&key)
            .is_some_and(|surface| surface.revision > initial)
    });
    assert!(Arc::ptr_eq(
        &drawing,
        second.surfaces[&key].drawing.as_ref().unwrap()
    ));
    let unchanged = second.surfaces[&key].revision;
    command(&session, &key, "invalid");
    let deadline = Instant::now();
    while command(&session, &key, "state")["receipt"]["type"] != json!("rejected") {
        assert!(deadline.elapsed() < Duration::from_secs(8));
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(session.view().surfaces[&key].revision, unchanged);
    command(&session, &key, "new");
    wait(&session, |view| {
        view.surfaces
            .get(&key)
            .is_some_and(|surface| surface.revision > unchanged)
    });
    session.projects(None, vec![]);
    wait(&session, |view| !view.surfaces.contains_key(&key));
    drop(first);
    drop(second);
    drop(drawing);
    assert!(weak.upgrade().is_none());
}
