//! Real isolated workers exercise the same public syntax seam used by host and plugin callers.
use super::*;
use nanobug_plugin_sdk::syntax::{SyntaxRequest, SyntaxResponse, SyntaxStatus};

fn highlight(editor: &Session, path: &str, text: &str) -> SyntaxResponse {
    highlight_in(
        editor,
        nanobug_plugin_sdk::view::ViewContext::Preview,
        path,
        text,
    )
}

fn highlight_in(
    editor: &Session,
    context: nanobug_plugin_sdk::view::ViewContext,
    path: &str,
    text: &str,
) -> SyntaxResponse {
    let (reply, result) = async_channel::bounded(1);
    let request = SyntaxRequest {
        document: DocumentSnapshot {
            path: Some(path.into()),
            opening: 100,
            revision: 1,
            text: text.into(),
        },
        filetype: None,
    };
    if context == nanobug_plugin_sdk::view::ViewContext::Preview {
        editor.highlight_syntax(None, request, reply).unwrap();
    } else {
        editor
            .highlight_syntax_in(context, None, request, reply)
            .unwrap();
    }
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
fn syntax_provider_scope_and_cache_follow_the_host_view_context() {
    use nanobug_plugin_sdk::view::ViewContext::*;
    let temp = tempfile::tempdir().unwrap();
    let editor = session(&temp.path().join("profile"), false);
    let path = temp.path().join("scoped.zip");
    let manifest = "name='Scoped Syntax'\nid='scoped-syntax'\nversion='1.0.0'\npermissions=['read_document']\n\
        [engines]\nnanobug='^0.1.1'\n[[modules]]\nid='workspace'\nwasm='main.wasm'\n\
        provides=['syntax']\ndocument_extensions=['nbx']\n\
        [modules.view]\ncontexts=['diff']\ncapabilities=['syntax_highlight']\n";
    bundle_guest(
        &path,
        manifest,
        "false",
        r#"{"document_features":{"highlights":[{"range":{"start":0,"end":5},"kind":"keyword"}],"folds":[],"symbols":[]}}"#,
        false,
    );
    let namespace = install(&editor, path, "1.0.0");
    for context in [Preview, Diff, Merge, Embedded, Editor, Diff] {
        let response = highlight_in(&editor, context, "source.nbx", "hello");
        if context == Diff {
            assert_eq!(response.provider, Some(format!("{namespace}:workspace")));
            assert_eq!(response.highlights.len(), 1);
        } else {
            assert_eq!(response.status, SyntaxStatus::Unavailable, "{context:?}");
        }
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
fn syntax_markdown_fences_use_installed_provider_and_refresh() {
    use nanobug_plugin_sdk::language::SyntaxKind;

    let temp = tempfile::tempdir().unwrap();
    let editor = session(&temp.path().join("profile"), false);
    let archive = temp.path().join("syntax.zip");
    bundle_guest(
        &archive,
        "name='Fence Syntax'\nid='fence-syntax'\nversion='1.0.0'\npermissions=['read_document']\n\
         [engines]\nnanobug='^0.1.1'\n[[modules]]\nid='workspace'\nwasm='main.wasm'\nrule='detect.js'\n\
         provides=['syntax']\ndocument_extensions=['nbx']\ndocument_filetypes=['fixture']\n",
        "false",
        r#"{"document_features":{"highlights":[{"range":{"start":0,"end":5},"kind":"keyword"}],"folds":[],"symbols":[]}}"#,
        false,
    );
    let namespace = install(&editor, archive, "1.0.0");
    // UTF-8 prefixes, quote markers and CRLF must never shift colors into Markdown delimiters.
    let source = "中文\n\n```fixture\nhello world\n```\n\n> ```fixture\r\n> hello 二\r\n> ```\r\n\n```unknown\nhello fallback\n```\n";
    let result = highlight(&editor, "guide.md", source);
    assert_eq!(result.status, SyntaxStatus::Ready, "{:?}", result.message);
    for text in ["hello world", "hello 二"] {
        let start = source.find(text).unwrap();
        assert!(
            result.highlights.iter().any(|span| {
                span.kind == SyntaxKind::Keyword
                    && span.range.start == start
                    && span.range.end == start + 5
            }),
            "missing fenced keyword at {start}: {:?}",
            result.highlights
        );
    }
    let unknown = source.find("hello fallback").unwrap();
    assert!(
        !result
            .highlights
            .iter()
            .any(|span| span.kind == SyntaxKind::Keyword && span.range.start == unknown)
    );
    let edited = format!("新的一行\n{source}");
    let updated = highlight(&editor, "guide.md", &edited);
    assert!(
        updated
            .highlights
            .iter()
            .any(|span| span.kind == SyntaxKind::Keyword
                && span.range.start == edited.find("hello world").unwrap())
    );
    assert!(
        editor.view().modules.is_empty(),
        "fences must not activate project modules"
    );
    editor
        .send(Action::SetEnabled(namespace.clone(), false))
        .unwrap();
    wait(&editor, |view| {
        view.installed
            .iter()
            .any(|r| r.release.manifest.identity().namespace() == namespace && !r.enabled)
    });
    let disabled = highlight(&editor, "guide.md", source);
    assert_eq!(disabled.status, SyntaxStatus::Ready);
    assert!(
        !disabled
            .highlights
            .iter()
            .any(|span| span.kind == SyntaxKind::Keyword)
    );
    assert!(
        disabled
            .highlights
            .iter()
            .any(|span| span.kind == SyntaxKind::MarkupCodeBlock)
    );
    editor
        .send(Action::SetEnabled(namespace.clone(), true))
        .unwrap();
    wait(&editor, |view| {
        view.installed
            .iter()
            .any(|r| r.release.manifest.identity().namespace() == namespace && r.enabled)
    });
    assert_eq!(
        highlight(&editor, "guide.md", source).highlights,
        result.highlights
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
