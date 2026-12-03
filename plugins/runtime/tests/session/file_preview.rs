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
        r#"{"file_preview":{"kind":"image","minimum_short_edge":240}}"#,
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
        r#"{"file_preview":{"kind":"image","minimum_short_edge":-1},"edits":[{"start":0,"end":0,"text":"bad"}],"surface":{"title":"unexpected"}}"#,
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
        r#"{"file_preview":{"kind":"image","minimum_short_edge":240}}"#,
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

#[test]
#[ignore = "requires NANOBUG_IMAGE_PLUGIN_ZIP pointing to a built Image release package"]
fn release_image_plugin_publishes_policy_through_normal_installation() {
    let archive =
        PathBuf::from(std::env::var_os("NANOBUG_IMAGE_PLUGIN_ZIP").expect("built Image ZIP"));
    let temp = tempfile::tempdir().unwrap();
    let editor = session(&temp.path().join("profile"), false);
    let namespace = install(&editor, archive, "0.1.0");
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
            nanobug_plugin_sdk::FilePreview::Image {
                minimum_short_edge: 240.0
            }
        );
    }
    assert!(!view.development);
}
