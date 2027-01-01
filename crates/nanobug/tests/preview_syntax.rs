//! Transient previews use installed language code without becoming ordinary project documents.

use nanobug::plugins::{
    package::InstallStore,
    session::{Action, DocumentSyntax, Options, PreviewSyntaxError, Project, Session, State},
};
use nanobug_plugin_sdk::{DocumentSnapshot, Permission, language::SyntaxKind};
use std::{
    fs::{self, File},
    io::Write,
    path::Path,
    sync::Arc,
    time::{Duration, Instant},
};
use zip::{ZipWriter, write::SimpleFileOptions};

/// A real WASM document provider first asks the parser, then returns a known keyword range.
fn install_provider(profile: &Path, zip: &Path) {
    let first = r#"{"await_service":true,"services":[{"token":1,"operation":{"service":"query_syntax","language":"rust","query":"(\"fn\") @keyword"}}]}"#;
    let second = r#"{"document_features":{"highlights":[{"range":{"start":0,"end":2},"kind":"keyword"}],"folds":[],"symbols":[]},"message":"preview output must remain isolated","edits":[{"start":0,"end":0,"text":"bad"}]}"#;
    install_guest(profile, zip, first, second);
}

/// Share a real installed guest fixture across capability-boundary cases.
fn install_guest(profile: &Path, zip: &Path, first: &str, second: &str) {
    let manifest = "name='Preview Syntax'\nid='preview-syntax'\nversion='1.0.0'\npermissions=['read_document','read_project','run_tool']\n[engines]\nnanobug='*'\n[[modules]]\nid='document'\nwasm='main.wasm'\nrule='detect.js'\nprovides=['document']\ndocument_extensions=['rs']\n[[modules]]\nid='complete'\nwasm='main.wasm'\nrule='detect.js'\nprovides=['complete']\ndocument_extensions=['rs']\n[modules.language_server]\nexecutable='rust-analyzer'\nlanguage='rust'\nextensions=['rs']\nargs=[]\n";
    let bytes = |text: &str| {
        text.bytes()
            .map(|byte| format!("\\{byte:02x}"))
            .collect::<String>()
    };
    let wasm = wat::parse_str(format!(
        r#"(module
        (memory (export "memory") 20)
        (global $called (mut i32) (i32.const 0))
        (data (i32.const 16) "{}") (data (i32.const 4096) "{}")
        (func (export "nb_alloc") (param i32) (result i32) i32.const 8192)
        (func (export "nb_run") (param i32 i32) (result i64)
            global.get $called i32.eqz
            if (result i64)
                i32.const 1 global.set $called i64.const {}
            else i64.const {} end)
        (func (export "nb_free") (param i32 i32)))"#,
        bytes(first),
        bytes(second),
        (16_u64 << 32) | first.len() as u64,
        (4096_u64 << 32) | second.len() as u64
    ))
    .unwrap();
    let mut archive = ZipWriter::new(File::create(zip).unwrap());
    for (name, data) in [
        ("nanobug-plugin.toml", manifest.as_bytes()),
        ("main.wasm", wasm.as_slice()),
        (
            "detect.js",
            b"export default { document: () => false, complete: () => false };".as_slice(),
        ),
    ] {
        archive
            .start_file(name, SimpleFileOptions::default())
            .unwrap();
        archive.write_all(data).unwrap();
    }
    archive.finish().unwrap();
    let store = InstallStore::new(profile.to_path_buf());
    let prepared = store.prepare(zip).unwrap();
    store
        .install(
            prepared,
            &[
                Permission::ReadDocument,
                Permission::ReadProject,
                Permission::RunTool,
            ]
            .into(),
        )
        .unwrap();
}

fn wait<T>(mut poll: impl FnMut() -> Option<T>) -> T {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        if let Some(value) = poll() {
            return value;
        }
        assert!(Instant::now() < deadline, "preview request timed out");
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn highlight(
    session: &Session,
    document: DocumentSnapshot,
) -> Result<Option<DocumentSyntax>, String> {
    let (reply, response) = async_channel::bounded(1);
    session.highlight_preview(1, document, reply).unwrap();
    wait(|| response.try_recv().ok()).map_err(|error| error.to_string())
}

/// Publish an unrelated ordinary document so preview isolation can be observed through the View.
fn session(profile: &Path, root: &Path) -> Session {
    fs::create_dir_all(root).unwrap();
    let options = Options::take(
        &mut vec!["--plugin-profile".into(), profile.as_os_str().into()],
        root,
    )
    .unwrap();
    let (session, _) = Session::start(options);
    session.projects(
        Some(1),
        vec![Project {
            id: 1,
            root: root.to_path_buf(),
            document: Some(Arc::new(DocumentSnapshot {
                path: Some(root.join("README.md")),
                opening: 1,
                revision: 1,
                text: "ordinary document".into(),
            })),
            open_documents: Vec::new(),
        }],
    );
    wait(|| {
        let view = session.view();
        (view.installed.len() == 1
            && !view.modules.is_empty()
            && view
                .modules
                .values()
                .all(|state| *state == State::Unmatched))
        .then_some(())
    });
    session
}

#[test]
fn preview_highlighting_uses_installed_provider_without_activation_or_lsp() {
    let fixture = tempfile::tempdir().unwrap();
    let root = fixture.path().join("project");
    let profile = fixture.path().join("profile");
    install_provider(&profile, &fixture.path().join("plugin.zip"));
    let session = session(&profile, &root);
    let result = highlight(
        &session,
        DocumentSnapshot {
            path: Some(root.join("historic.rs")),
            opening: 41,
            revision: 3,
            text: "fn sample() {}\n".into(),
        },
    )
    .unwrap()
    .expect("installed provider must color the preview");
    assert_eq!(result.version, (41, 3));
    assert_eq!(result.path, root.join("historic.rs"));
    assert!(result.highlights.iter().any(|span| span.range.start == 0
        && span.range.end == 2
        && span.kind == SyntaxKind::Keyword));
    let view = session.view();
    assert!(
        view.modules
            .values()
            .all(|state| *state == State::Unmatched)
    );
    assert!(view.language_servers.is_empty() && view.document_presentations.is_empty());
    // The ordinary Markdown document can now use the shared built-in service;
    // a preview must never publish its private snapshot into the editor View.
    assert!(
        view.builtin_syntax
            .values()
            .all(|syntax| { syntax.path == root.join("README.md") && syntax.version == (1, 1) })
    );
    assert!(view.surfaces.is_empty());
    assert!(!view.message.contains("preview output"));

    // The reusable worker must create a new guest and execute its query again for another pane.
    let second = highlight(
        &session,
        DocumentSnapshot {
            path: Some(root.join("historic.rs")),
            opening: 42,
            revision: 7,
            text: "fn alternate() {}\n".into(),
        },
    )
    .unwrap()
    .expect("second preview remains highlighted");
    assert_eq!(second.version, (42, 7));
    assert!(!second.highlights.is_empty());
}

#[test]
fn previews_require_matching_enabled_installed_providers() {
    let fixture = tempfile::tempdir().unwrap();
    let root = fixture.path().join("project");
    let profile = fixture.path().join("profile");
    install_provider(&profile, &fixture.path().join("plugin.zip"));
    let session = session(&profile, &root);
    let mut document = DocumentSnapshot {
        path: Some(root.join("historic.sql")),
        opening: 20,
        revision: 1,
        text: "SELECT 1".into(),
    };
    assert!(highlight(&session, document.clone()).unwrap().is_none());
    let namespace = session.view().installed[0]
        .release
        .manifest
        .identity()
        .namespace();
    session.send(Action::SetEnabled(namespace, false)).unwrap();
    wait(|| {
        session
            .view()
            .modules
            .values()
            .all(|state| *state == State::Disabled)
            .then_some(())
    });
    document.path = Some(root.join("historic.rs"));
    document.text = "fn sample() {}".into();
    assert!(highlight(&session, document).unwrap().is_none());
}

/// Queue saturation is an explicit retryable outcome, and does not poison the retained snapshot.
#[test]
fn preview_queue_pressure_can_recover_the_same_snapshot() {
    let fixture = tempfile::tempdir().unwrap();
    let root = fixture.path().join("project");
    let profile = fixture.path().join("profile");
    install_provider(&profile, &fixture.path().join("plugin.zip"));
    let session = session(&profile, &root);
    let mut requests = Vec::new();
    // A cold real worker keeps the serial lane occupied while the bounded queue fills.
    // This exercises Session dispatch and the actual pool rather than synthesizing Busy replies.
    for opening in 300..324 {
        let document = DocumentSnapshot {
            path: Some(root.join("historic.rs")),
            opening,
            revision: 1,
            text: "fn retained_snapshot() {}\n".into(),
        };
        let (reply, response) = async_channel::bounded(1);
        session
            .highlight_preview(1, document.clone(), reply)
            .unwrap();
        requests.push((document, response));
    }
    let mut rejected = None;
    let mut completed = 0;
    for (document, response) in requests {
        match wait(|| response.try_recv().ok()) {
            Ok(Some(result)) => {
                assert_eq!(result.version, (document.opening, document.revision));
                completed += 1;
            }
            Err(PreviewSyntaxError::Busy) => rejected = Some(document),
            Err(PreviewSyntaxError::Failed(error)) => panic!("provider failed: {error}"),
            Ok(None) => panic!("installed provider disappeared during queue pressure"),
        }
    }
    assert!(completed > 0, "queued work must still complete");
    let document = rejected.expect("the bounded preview queue must report retryable pressure");
    let version = (document.opening, document.revision);
    let result = highlight(&session, document)
        .unwrap()
        .expect("retry after the queue drains");
    assert_eq!(result.version, version);
    assert!(
        result
            .highlights
            .iter()
            .any(|span| span.kind == SyntaxKind::Keyword)
    );
}

#[test]
fn preview_refuses_non_syntax_services_even_with_matching_grants() {
    for operation in [
        r#"{"service":"read_project_text","path":"secret.txt"}"#,
        r#"{"service":"run_tool","tool":"rust-analyzer","args":[]}"#,
    ] {
        let fixture = tempfile::tempdir().unwrap();
        let root = fixture.path().join("project");
        let profile = fixture.path().join("profile");
        let first = format!(
            r#"{{"await_service":true,"services":[{{"token":1,"operation":{operation}}}]}}"#
        );
        install_guest(&profile, &fixture.path().join("plugin.zip"), &first, "{}");
        let session = session(&profile, &root);
        let error = highlight(
            &session,
            DocumentSnapshot {
                path: Some(root.join("historic.rs")),
                opening: 20,
                revision: 1,
                text: "fn sample() {}".into(),
            },
        )
        .err()
        .expect("non-syntax services must be refused");
        assert!(error.contains("only syntax parsing and queries"), "{error}");
        let view = session.view();
        assert!(
            view.modules
                .values()
                .all(|state| *state == State::Unmatched)
        );
        assert!(view.language_servers.is_empty() && view.document_presentations.is_empty());
        assert!(!view.message.contains("rust-analyzer"));
    }
}

/// Optional installed-package acceptance uses the actual SQL guest and its full syntax query.
#[test]
#[ignore = "set NANOBUG_SQL_PREVIEW_PACKAGE to an existing SQL plugin ZIP"]
fn actual_sql_package_colors_preview_without_ordinary_sql_activation() {
    let zip = std::env::var_os("NANOBUG_SQL_PREVIEW_PACKAGE").expect("SQL package ZIP path");
    let fixture = tempfile::tempdir().unwrap();
    let root = fixture.path().join("project");
    let profile = fixture.path().join("profile");
    let store = InstallStore::new(profile.clone());
    let prepared = store.prepare(Path::new(&zip)).unwrap();
    let grants = prepared.release.manifest.permissions.clone();
    store.install(prepared, &grants).unwrap();
    let session = session(&profile, &root);
    for (index, name) in ["query.sql", "query.pgsql"].into_iter().enumerate() {
        let document = DocumentSnapshot {
            path: Some(root.join(name)),
            opening: 100 + index as u64,
            revision: 2,
            text: "SELECT id AS title, 'name', 3.14 FROM users WHERE id = $1;\n".into(),
        };
        let result = highlight(&session, document)
            .unwrap()
            .expect("SQL plugin syntax");
        for role in [
            nanobug_plugin_sdk::language::SyntaxKind::extension("sql.table").unwrap(),
            nanobug_plugin_sdk::language::SyntaxKind::extension("sql.column").unwrap(),
            nanobug_plugin_sdk::language::SyntaxKind::extension("sql.alias").unwrap(),
            nanobug_plugin_sdk::language::SyntaxKind::extension("sql.parameter").unwrap(),
            SyntaxKind::Float,
        ] {
            assert!(
                result.highlights.iter().any(|span| span.kind == role),
                "{name}: missing {role:?}"
            );
        }
        assert!(
            result
                .highlights
                .iter()
                .any(|span| span.kind == SyntaxKind::Keyword)
        );
        assert!(
            result
                .highlights
                .iter()
                .any(|span| span.kind == SyntaxKind::String)
        );
    }
    let view = session.view();
    assert!(
        view.modules
            .values()
            .all(|state| *state == State::Unmatched)
    );
    assert!(view.language_servers.is_empty() && view.document_presentations.is_empty());
    assert!(
        view.active_profiles.is_empty(),
        "preview SQL dialect must not replace the editor's active routing"
    );
}

/// The actual Rust package must use its guest query without ordinary rust-analyzer activation.
#[test]
#[ignore = "set NANOBUG_RUST_PREVIEW_PACKAGE to an existing Rust plugin ZIP"]
fn actual_rust_package_colors_preview_without_ordinary_rust_activation() {
    let zip = std::env::var_os("NANOBUG_RUST_PREVIEW_PACKAGE").expect("Rust package ZIP path");
    let fixture = tempfile::tempdir().unwrap();
    let root = fixture.path().join("project");
    let profile = fixture.path().join("profile");
    let store = InstallStore::new(profile.clone());
    let prepared = store.prepare(Path::new(&zip)).unwrap();
    let grants = prepared.release.manifest.permissions.clone();
    store.install(prepared, &grants).unwrap();
    let session = session(&profile, &root);
    let document = DocumentSnapshot {
        path: Some(root.join("historic.rs")),
        opening: 200,
        revision: 9,
        text: "fn main() { let message = \"hello\"; }\n".into(),
    };
    let result = highlight(&session, document)
        .unwrap()
        .expect("Rust plugin syntax");
    assert!(
        result
            .highlights
            .iter()
            .any(|span| span.kind == SyntaxKind::Keyword)
    );
    assert!(
        result
            .highlights
            .iter()
            .any(|span| span.kind == SyntaxKind::String)
    );
    let view = session.view();
    assert!(
        view.modules
            .values()
            .all(|state| *state == State::Unmatched)
    );
    assert!(view.language_servers.is_empty() && view.document_presentations.is_empty());
}

#[test]
#[ignore = "set NANOBUG_TEST_GRAMMAR to a tree-sitter-json.wasm dependency fixture"]
fn installed_wasm_grammar_is_used_by_preview_and_selection_until_uninstalled() {
    let bytes = fs::read(std::env::var_os("NANOBUG_TEST_GRAMMAR").unwrap()).unwrap();
    let fixture = tempfile::tempdir().unwrap();
    let root = fixture.path();
    let profile = root.join("profile");
    let zip = root.join("parser.zip");
    let mut archive = ZipWriter::new(File::create(&zip).unwrap());
    archive
        .start_file("nanobug-plugin.toml", SimpleFileOptions::default())
        .unwrap();
    archive
        .write_all(
            br#"name = "Example grammar"
id = "example-grammar"
version = "1.0.0"
permissions = ["read_document"]
[engines]
nanobug = "*"
[[languages]]
filetype = "custom"
extensions = ["custom"]
grammar = "custom"
parser = { wasm = "parser.wasm", symbol = "json", highlights = "(number) @number" }
"#,
        )
        .unwrap();
    archive
        .start_file("parser.wasm", SimpleFileOptions::default())
        .unwrap();
    archive.write_all(&bytes).unwrap();
    archive.finish().unwrap();
    let store = InstallStore::new(profile.clone());
    let installed = store
        .install(
            store.prepare(&zip).unwrap(),
            &[Permission::ReadDocument].into(),
        )
        .unwrap();
    let options = Options::take(
        &mut vec!["--plugin-profile".into(), profile.into_os_string()],
        root,
    )
    .unwrap();
    let (session, _) = Session::start(options);
    session.projects(
        Some(1),
        vec![Project {
            id: 1,
            root: root.to_owned(),
            document: None,
            open_documents: Vec::new(),
        }],
    );
    wait(|| (session.view().installed.len() == 1).then_some(()));
    let doc = DocumentSnapshot {
        path: Some(root.join("a.custom")),
        opening: 5,
        revision: 1,
        text: "[17]".into(),
    };
    let nodes = session.syntax_nodes("custom", doc.clone()).unwrap();
    assert!(wait(|| nodes.try_recv().ok()).unwrap().contains(&(1..3)));
    let syntax = highlight(&session, doc.clone())
        .unwrap()
        .expect("custom parser");
    assert!(
        syntax
            .highlights
            .iter()
            .any(|s| s.kind == SyntaxKind::Number && s.range.start == 1)
    );
    session
        .send(Action::Uninstall(
            installed.release.manifest.identity().namespace(),
        ))
        .unwrap();
    wait(|| session.view().installed.is_empty().then_some(()));
    let nodes = session.syntax_nodes("custom", doc).unwrap();
    assert!(wait(|| nodes.try_recv().ok()).is_err());
}
