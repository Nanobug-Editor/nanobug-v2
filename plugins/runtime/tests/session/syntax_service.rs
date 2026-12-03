//! Real isolated workers exercise the same public syntax seam used by host and plugin callers.
use super::*;
use nanobug_plugin_sdk::syntax::{SyntaxRequest, SyntaxResponse, SyntaxStatus};

fn highlight(editor: &Session, path: &str, text: &str) -> SyntaxResponse {
    let (reply, result) = async_channel::bounded(1);
    editor
        .highlight_syntax(
            None,
            SyntaxRequest {
                document: DocumentSnapshot {
                    path: Some(path.into()),
                    opening: 100,
                    revision: 1,
                    text: text.into(),
                },
                filetype: None,
            },
            reply,
        )
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        if let Ok(result) = result.try_recv() {
            return result;
        }
        assert!(Instant::now() < deadline, "syntax reply timed out");
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn syntax_installed_provider_is_callable_without_project_and_invalidates_when_disabled() {
    let temp = tempfile::tempdir().unwrap();
    let editor = session(&temp.path().join("profile"), false);
    let path = temp.path().join("syntax.zip");
    let manifest = "name='Syntax Fixture'\nid='syntax-fixture'\nversion='1.0.0'\npermissions=['read_document']\n\
        [engines]\nnanobug='^0.1.1'\n[[modules]]\nid='workspace'\nwasm='main.wasm'\nrule='detect.js'\n\
        provides=['syntax']\ndocument_extensions=['nbx']\ndocument_filetypes=['fixture']\n";
    bundle_guest(
        &path,
        manifest,
        "false",
        r#"{"document_features":{"highlights":[{"range":{"start":0,"end":5},"kind":"keyword"}],"folds":[],"symbols":[]}}"#,
        false,
    );
    let namespace = install(&editor, path, "1.0.0");
    let first = highlight(&editor, "virtual.nbx", "hello world");
    assert_eq!(first.status, SyntaxStatus::Ready, "{:?}", first.message);
    assert_eq!(first.highlights.len(), 1);
    assert_eq!(
        first.provider.as_deref(),
        Some(format!("{namespace}:workspace").as_str())
    );
    assert!(
        editor.view().modules.is_empty(),
        "isolated syntax must not activate project modules"
    );
    assert!(editor.view().surfaces.is_empty());
    editor
        .send(Action::SetEnabled(namespace.clone(), false))
        .unwrap();
    wait(&editor, |v| {
        v.installed
            .iter()
            .any(|r| r.release.manifest.identity().namespace() == namespace && !r.enabled)
    });
    assert_eq!(
        highlight(&editor, "virtual.nbx", "hello world").status,
        SyntaxStatus::Unavailable
    );
    editor
        .send(Action::SetEnabled(namespace.clone(), true))
        .unwrap();
    wait(&editor, |v| {
        v.installed
            .iter()
            .any(|r| r.release.manifest.identity().namespace() == namespace && r.enabled)
    });
    assert_eq!(
        highlight(&editor, "virtual.nbx", "hello world")
            .highlights
            .len(),
        1
    );
}

#[test]
fn syntax_builtin_large_source_reaches_tail_and_cache_preserves_version() {
    let temp = tempfile::tempdir().unwrap();
    let editor = session(&temp.path().join("profile"), false);
    let text = format!("/*{}*/\nint tail = 42;\n", "x".repeat(150 * 1024));
    let result = highlight(&editor, "version.c", &text);
    assert_eq!(result.status, SyntaxStatus::Ready, "{:?}", result.message);
    assert!(result.highlights.iter().any(|s| s.range.start > 150 * 1024));
    let cached = highlight(&editor, "version.c", &text);
    assert_eq!(cached.highlights, result.highlights);
}

#[test]
#[ignore = "build the SDK syntax-client WASM example before running this acceptance test"]
fn syntax_sdk_client_can_request_large_markdown_without_document_or_execution_permission() {
    let temp = tempfile::tempdir().unwrap();
    let archive = temp.path().join("client.zip");
    let mut zip = ZipWriter::new(File::create(&archive).unwrap());
    let manifest = "name='Syntax Client'\nid='syntax-client'\nversion='1.0.0'\n[engines]\nnanobug='^0.1.1'\n\
        [[modules]]\nid='workspace'\nwasm='main.wasm'\n";
    let wasm = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/wasm32-unknown-unknown/release/examples/syntax_client.wasm");
    for (name, bytes) in [
        ("nanobug-plugin.toml", manifest.as_bytes().to_vec()),
        (
            "main.wasm",
            fs::read(wasm).expect("build SDK syntax-client WASM example before running this test"),
        ),
    ] {
        zip.start_file(name, SimpleFileOptions::default()).unwrap();
        zip.write_all(&bytes).unwrap();
    }
    zip.finish().unwrap();
    let editor = session(&temp.path().join("profile"), false);
    let namespace = install(&editor, archive, "1.0.0");
    editor.projects(Some(1), vec![project(temp.path(), 1)]);
    let owner = key(&namespace, 1);
    wait(&editor, |v| v.modules.get(&owner) == Some(&State::Ready));
    for event in [
        PluginEvent::Ui {
            action: "highlight".into(),
            argument: serde_json::Value::Null,
        },
        PluginEvent::ServiceResult {
            result: nanobug_plugin_sdk::ServiceResult {
                token: 0,
                value: Ok(serde_json::json!({"text": "owned service data"})),
            },
        },
    ] {
        let (reply, response) = async_channel::bounded(1);
        editor
            .send(Action::Invoke {
                key: owner.clone(),
                event,
                reply: Some(reply),
                timeout: Duration::from_secs(20),
            })
            .unwrap();
        let response = response.recv_blocking().unwrap().unwrap();
        assert_eq!(response.output.message, "syntax-client-ok");
    }
    // The same client must not recursively request new colors from a syntax reply.
    let (reply, response) = async_channel::bounded(1);
    editor
        .send(Action::Invoke {
            key: owner,
            event: PluginEvent::ServiceResult {
                result: nanobug_plugin_sdk::ServiceResult {
                    token: 0,
                    value: Ok(serde_json::json!({
                        "opening":17,"revision":2,"status":"ready","provider":"builtin:markdown",
                        "highlights":[],"truncated":false,"message":null,
                    })),
                },
            },
            reply: Some(reply),
            timeout: Duration::from_secs(20),
        })
        .unwrap();
    assert!(
        response
            .recv_blocking()
            .unwrap()
            .unwrap_err()
            .contains("Expected one awaited service")
    );
}
