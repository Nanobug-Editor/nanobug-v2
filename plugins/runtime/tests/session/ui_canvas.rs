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
    // A negotiated surface starts a fresh epoch sequence on each worker. Exercise a
    // retained real hit through that boundary, including the same action name.
    let stale = Action::SurfaceAction {
        key: key.clone(),
        generation: first.surfaces[&key].generation,
        revision: initial,
        action: "reuse".into(),
        argument: json!({"x":40.0,"y":40.0}),
    };
    session
        .send(Action::SetEnabled(namespace.clone(), false))
        .unwrap();
    wait(&session, |view| {
        !view.surfaces.contains_key(&key) && !view.workers.contains_key(&namespace)
    });
    session
        .send(Action::SetEnabled(namespace.clone(), true))
        .unwrap();
    let replacement = wait(&session, |view| {
        view.surfaces
            .get(&key)
            .is_some_and(|s| s.generation != first.surfaces[&key].generation)
    });
    let current = &replacement.surfaces[&key];
    assert_eq!(current.revision, initial, "old and new frame epochs differ");
    let before = wait(&session, |view| {
        view.runtime_status[&namespace].pending == 0
    });
    session.send(stale).unwrap();
    command(&session, &key, "state");
    let after = wait(&session, |view| {
        let status = view.runtime_status[&namespace];
        status.pending == 0 && status.completed > before.runtime_status[&namespace].completed
    });
    assert_eq!(
        after.surfaces[&key].revision, current.revision,
        "an obsolete Canvas hit was delivered to the replacement worker"
    );
    session
        .send(Action::SurfaceAction {
            key: key.clone(),
            generation: current.generation,
            revision: current.revision,
            action: "reuse".into(),
            argument: json!({"x":40.0,"y":40.0}),
        })
        .unwrap();
    wait(&session, |view| {
        view.surfaces[&key].revision > current.revision
    });
    session.projects(None, vec![]);
    wait(&session, |view| !view.surfaces.contains_key(&key));
    drop(first);
    drop(second);
    drop(drawing);
    assert!(weak.upgrade().is_none());
}
