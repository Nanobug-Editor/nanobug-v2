//! Real-worker tests for native previews in ordinary installation profiles.

use super::*;

/// Package a preview fixture with `policy`, keeping it independent of the UI experiment.
fn preview_bundle(path: &Path, policy: &str) {
    let manifest = "name = 'Image Fixture'\nid = 'image-fixture'\nversion = '1.0.0'\n\
        permissions = ['read_document']\n[engines]\nnanobug = '^0.1.1'\n\
        [[modules]]\nid = 'workspace'\nwasm = 'main.wasm'\nprovides = ['preview']\n\
        document_extensions = ['png', 'svg']\n";
    bundle_guest(path, manifest, "true", policy, false);
}

/// Make an empty read-only file snapshot with a stable opening identity.
fn image(root: &Path, name: &str, opening: u64) -> Arc<DocumentSnapshot> {
    Arc::new(DocumentSnapshot {
        path: Some(root.join(name)),
        opening,
        revision: 0,
        text: String::new(),
    })
}

#[test]
fn preview_policies_cover_inactive_files_and_retire_on_close_rename_and_disable() {
    let temp = tempfile::tempdir().unwrap();
    let archive = temp.path().join("image.zip");
    preview_bundle(
        &archive,
        r#"{"file_preview":{"kind":"surface","version":1}}"#,
    );
    let editor = session(&temp.path().join("profile"), false);
    let namespace = install(&editor, archive, "1.0.0");
    let owner = key(&namespace, 1);
    let mut workspace = project(temp.path(), 1);
    workspace.document = Some(image(&workspace.root, "notes.txt", 1));
    workspace.open_documents = vec![
        image(&workspace.root, "first.PNG", 2),
        image(&workspace.root, "second.svg", 3),
    ];
    editor.projects(Some(1), vec![workspace.clone()]);
    let view = wait(&editor, |view| view.file_previews.len() == 2);
    assert_eq!(view.modules.get(&owner), Some(&State::Ready));
    assert!(view.file_previews.contains_key(&(owner.clone(), 2)));
    assert!(view.file_previews.contains_key(&(owner.clone(), 3)));
    assert!(view.surfaces.is_empty());

    // A renamed file retains its opening but must lose the old provider policy immediately.
    workspace.open_documents = vec![
        image(&workspace.root, "renamed.txt", 2),
        image(&workspace.root, "second.svg", 3),
    ];
    editor.projects(Some(1), vec![workspace.clone()]);
    wait(&editor, |view| {
        view.file_previews.len() == 1 && !view.file_previews.contains_key(&(owner.clone(), 2))
    });
    workspace.open_documents.clear();
    editor.projects(Some(1), vec![workspace.clone()]);
    wait(&editor, |view| view.file_previews.is_empty());
    workspace
        .open_documents
        .push(image(&workspace.root, "third.png", 4));
    editor.projects(Some(1), vec![workspace]);
    wait(&editor, |view| view.file_previews.len() == 1);
    editor.send(Action::SetEnabled(namespace, false)).unwrap();
    wait(&editor, |view| {
        view.modules.get(&owner) == Some(&State::Disabled) && view.file_previews.is_empty()
    });
}

#[test]
fn preview_rejects_invalid_policy_and_discards_other_output() {
    let temp = tempfile::tempdir().unwrap();
    let archive = temp.path().join("image.zip");
    preview_bundle(
        &archive,
        r#"{"file_preview":{"kind":"surface","version":999},"edits":[{"start":0,"end":0,"text":"bad"}],"surface":{"title":"unexpected"}}"#,
    );
    let editor = session(&temp.path().join("profile"), false);
    let namespace = install(&editor, archive, "1.0.0");
    let owner = key(&namespace, 1);
    let mut workspace = project(temp.path(), 1);
    workspace.document = Some(image(&workspace.root, "sample.png", 1));
    editor.projects(Some(1), vec![workspace]);
    let view = wait(&editor, |view| {
        view.modules.get(&owner) == Some(&State::Ready)
            && view
                .runtime_status
                .get(&namespace)
                .is_some_and(|status| status.completed >= 2 && status.pending == 0)
    });
    assert!(view.file_previews.is_empty());
    assert!(view.surfaces.is_empty());
}

/// The same filename in separate panes receives policies bound to each opening and revision.
#[test]
fn same_image_path_in_two_openings_keeps_independent_policies() {
    let temp = tempfile::tempdir().unwrap();
    let archive = temp.path().join("image.zip");
    preview_bundle(
        &archive,
        r#"{"file_preview":{"kind":"surface","version":1}}"#,
    );
    let editor = session(&temp.path().join("profile"), false);
    let namespace = install(&editor, archive, "1.0.0");
    let owner = key(&namespace, 1);
    let mut workspace = project(temp.path(), 1);
    workspace.document = Some(image(&workspace.root, "same.png", 11));
    workspace.open_documents = vec![image(&workspace.root, "same.png", 12)];
    editor.projects(Some(1), vec![workspace.clone()]);
    let view = wait(&editor, |view| view.file_previews.len() == 2);
    let first = &view.file_previews[&(owner.clone(), 11)];
    let second = &view.file_previews[&(owner.clone(), 12)];
    assert_eq!(first.path, second.path);
    assert_eq!(first.version, (11, 0));
    assert_eq!(second.version, (12, 0));
    assert!(!Arc::ptr_eq(first, second));
    Arc::make_mut(&mut workspace.open_documents[0]).revision = 1;
    editor.projects(Some(1), vec![workspace.clone()]);
    wait(&editor, |view| {
        view.file_previews
            .get(&(owner.clone(), 11))
            .is_some_and(|policy| policy.version == (11, 0))
            && view
                .file_previews
                .get(&(owner.clone(), 12))
                .is_some_and(|policy| policy.version == (12, 1))
    });
    workspace.document = Some(image(&workspace.root, "notes.txt", 13));
    editor.projects(Some(1), vec![workspace]);
    wait(&editor, |view| {
        view.file_previews.len() == 1 && view.file_previews.contains_key(&(owner.clone(), 12))
    });
}

/// A declaration alone must not replace text in any other view, even during installation.
#[test]
fn preview_registration_is_scoped_before_the_first_editor_request() {
    use nanobug_plugin_sdk::view::ViewContext;
    let temp = tempfile::tempdir().unwrap();
    let archive = temp.path().join("analysis.zip");
    bundle_guest(
        &archive,
        VIEW_MANIFEST,
        "true",
        r#"{"file_preview":{"kind":"surface","version":1}}"#,
        false,
    );
    let editor = session(&temp.path().join("profile"), false);
    let namespace = install(&editor, archive, "1.0.0");
    let owner = key(&namespace, 1);
    let mut workspace = project(temp.path(), 1);
    workspace.document = Some(image(&workspace.root, "table.csv", 1));
    editor.projects(Some(1), vec![workspace]);
    let view = wait(&editor, |v| v.preview_providers.contains_key(&owner));
    let provider = &view.preview_providers[&owner];
    let path = Path::new("table.csv");
    assert!(!editor.can_preview_file(path).unwrap());
    assert!(view.file_previews.is_empty());
    assert!(provider.accepts_view(ViewContext::Diff, path));
    assert!(!provider.accepts_view(ViewContext::Merge, path));
    assert!(provider.connect_for(ViewContext::Editor, path).is_err());
    assert!(provider.connect().is_err());
}

const VIEW_MANIFEST: &str = r#"
name = 'Analysis'
id = 'analysis'
version = '1.0.0'
permissions = ['read_document']
[engines]
nanobug = '^0.1.1'
[[modules]]
id = 'workspace'
wasm = 'main.wasm'
provides = ['preview']
document_extensions = ['csv']
[modules.view]
contexts = ['diff']
capabilities = ['compare_text', 'split', 'replace_text', 'custom_scroll']
"#;

#[test]
#[ignore = "build the release wasm32-unknown-unknown view-preview SDK example first"]
fn negotiated_surface_grant_crosses_the_installed_wasm_worker() {
    use nanobug_plugin_sdk::{preview::Update, view::ViewContext};
    let temp = tempfile::tempdir().unwrap();
    let archive = temp.path().join("analysis.zip");
    let wasm = fs::read(
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/wasm32-unknown-unknown/release/examples/view_preview.wasm"),
    )
    .unwrap();
    let mut zip = ZipWriter::new(File::create(&archive).unwrap());
    for (name, bytes) in [
        ("nanobug-plugin.toml", VIEW_MANIFEST.as_bytes()),
        ("main.wasm", &wasm),
    ] {
        zip.start_file(name, SimpleFileOptions::default()).unwrap();
        zip.write_all(bytes).unwrap();
    }
    zip.finish().unwrap();
    let editor = session(&temp.path().join("profile"), false);
    let owner = key(&install(&editor, archive, "1.0.0"), 1);
    editor.projects(Some(1), vec![project(temp.path(), 1)]);
    let view = wait(&editor, |v| v.preview_providers.contains_key(&owner));
    let provider = &view.preview_providers[&owner];
    let mut client = provider
        .connect_for(ViewContext::Diff, Path::new("table.csv"))
        .unwrap();
    let mut update = Update {
        viewport: [300., 100.],
        dpi: 1.,
        now: 1.,
        locale: "en".into(),
        extension: "csv".into(),
        embedded: true,
        events: vec![],
        state: String::new(),
        retained: None,
        source_len: None,
    };
    let (frame, pixels) = client.update(update.clone(), Some(b"1,2\n")).unwrap();
    assert_eq!(frame.hint, "diff");
    assert_eq!(frame.state, "4");
    assert_eq!(pixels, [vec![64, 100, 120, 255]]);
    update.retained = Some(frame.texture);
    update.state = frame.state;
    let (next, pixels) = client.update(update.clone(), None).unwrap();
    assert_eq!(next.state, "4");
    assert!(pixels.is_empty());
    update.extension = "txt".into();
    assert!(client.update(update, None).is_err());
}

#[test]
#[ignore = "requires NANOBUG_IMAGE_PLUGIN_ZIP pointing to a built Image release package"]
fn release_image_plugin_publishes_policy_through_normal_installation() {
    let archive =
        PathBuf::from(std::env::var_os("NANOBUG_IMAGE_PLUGIN_ZIP").expect("built Image ZIP"));
    let temp = tempfile::tempdir().unwrap();
    let editor = session(&temp.path().join("profile"), false);
    let namespace = install(&editor, archive, "0.2.0");
    let owner = Key {
        namespace,
        instance: Instance {
            project: 1,
            module: "preview".into(),
        },
    };
    let mut workspace = project(temp.path(), 1);
    workspace.document = Some(image(&workspace.root, "large.png", 1));
    workspace.open_documents = vec![
        image(&workspace.root, "vector.svg", 2),
        image(&workspace.root, "photo.webp", 3),
        image(&workspace.root, "photo.jpe", 4),
    ];
    editor.projects(Some(1), vec![workspace]);
    let view = wait(&editor, |view| view.file_previews.len() == 4);
    for opening in 1..=4 {
        assert_eq!(
            view.file_previews[&(owner.clone(), opening)].preview,
            nanobug_plugin_sdk::FilePreview::Surface { version: 1 }
        );
    }
    assert!(!view.development);
    // This exercises the shipped guest, binary transport, per-pane state and retained texture path.
    use nanobug_plugin_sdk::preview::{Event, Update};
    let provider = &view.preview_providers[&owner];
    assert!(provider.accepts_snapshot(std::path::Path::new("snapshot.raster")));
    assert!(provider.accepts_snapshot(std::path::Path::new("snapshot.svg")));
    assert!(!provider.accepts_snapshot(std::path::Path::new("snapshot.txt")));
    let mut client = provider.connect().unwrap();
    let svg = include_bytes!("../../../../assets/icons/pane-close.svg");
    let mut update = Update {
        viewport: [800., 600.],
        dpi: 1.,
        now: 0.,
        locale: "zh-CN".into(),
        extension: "svg".into(),
        embedded: false,
        events: vec![],
        state: String::new(),
        retained: None,
        source_len: None,
    };
    let (first, pixels) = client.update(update.clone(), Some(svg)).unwrap();
    assert_eq!(first.rect, [280., 180., 240., 240.]);
    assert_eq!(first.texture.size, [256, 256]);
    assert_eq!(pixels.len(), 1);
    assert!(pixels[0].as_chunks::<4>().0.iter().any(|p| p[3] == 255));
    assert!(first.hint.contains("WASD"));
    update.state = first.state.clone();
    update.retained = Some(first.texture);
    update.events = vec![
        Event::Press([3., 5.]),
        Event::Drag([83., 45.]),
        Event::Release,
    ];
    let (moved, pixels) = client.update(update.clone(), None).unwrap();
    assert!(pixels.is_empty());
    assert_eq!(moved.rect, [360., 220., 240., 240.]);
    update.state = moved.state;
    update.events = vec![Event::Wheel([0., 240. * 2_f32.ln()])];
    update.dpi = 2.;
    let (zoom, pixels) = client.update(update.clone(), None).unwrap();
    assert!(zoom.next_frame && zoom.texture.size[0] >= 960 && !pixels.is_empty());
    update.now = 2.;
    update.state = zoom.state;
    update.retained = Some(zoom.texture);
    update.events.clear();
    let (settled, pixels) = client.update(update.clone(), None).unwrap();
    assert_eq!(settled.rect, [240., 100., 480., 480.]);
    assert!(pixels.is_empty() && !settled.next_frame);
    update.state = first.state;
    update.dpi = 1.;
    update.retained = Some(first.texture);
    let (split, pixels) = client.update(update.clone(), None).unwrap();
    assert_eq!(split.rect, first.rect);
    assert!(pixels.is_empty());

    let mut snapshot = provider.connect().unwrap();
    update.embedded = true;
    update.extension = "raster".into();
    update.retained = None;
    update.state.clear();
    let png = include_bytes!("../../../../assets/nanobug-logo.png");
    let (frame, pixels) = snapshot.update(update.clone(), Some(png)).unwrap();
    assert!(frame.hint.is_empty() && frame.valid() && !pixels.is_empty());

    let mut invalid = provider.connect().unwrap();
    assert!(
        invalid
            .update(update, Some(b"invalid raster data"))
            .is_err()
    );
}
