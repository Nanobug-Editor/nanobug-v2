//! Existing stress repository, real installed ZIP and public host snapshot/syntax channels.
use super::*;

#[test]
#[ignore = "requires NANOBUG_GIT_PLUGIN_ZIP and NANOBUG_GIT_STRESS_ROOT"]
fn installed_git_complete_large_snapshots_use_small_control_messages() {
    let temp = tempfile::tempdir().unwrap();
    let mut project = project(temp.path(), 1);
    project.root = PathBuf::from(std::env::var_os("NANOBUG_GIT_STRESS_ROOT").unwrap());
    let original = git(&project.root, &["status", "--porcelain"]);
    let original_head = git(&project.root, &["rev-parse", "HEAD"]);
    let commit = git(
        &project.root,
        &["rev-parse", "refs/heads/codex/stress/20261207"],
    );
    let session = session(&temp.path().join("profile"), false);
    session.projects(Some(1), vec![project.clone()]);
    let namespace = install_current_git(&session);
    configure(&session, &namespace);
    session.send(Action::SetProjectExecution(1, true)).unwrap();
    session
        .send(Action::SampleRuntime(namespace.clone(), true))
        .unwrap();
    let key = Key {
        namespace,
        instance: Instance {
            project: 1,
            module: "git".into(),
        },
    };
    wait(&session, |v| {
        v.modules.get(&key) == Some(&State::Ready) && v.project_execution.get(&1) == Some(&true)
    });
    session
        .send(Action::Invoke {
            key: key.clone(),
            event: PluginEvent::Command {
                id: "open".into(),
                argument: Value::Null,
            },
            reply: None,
            timeout: Duration::from_secs(3),
        })
        .unwrap();
    super::super::git_plugin::panel(&session, &key, |p| {
        p.panes.iter().any(|p| {
            p.id == "history" && matches!(&p.content,Content::List{rows,..} if !rows.is_empty())
        })
    });
    action(
        &session,
        &key,
        "history",
        "open-commit",
        json!({"id":commit}),
    );
    super::super::git_plugin::panel(&session, &key, |p| p.panes.iter().any(|p| p.id == "files"));
    for (path, lines) in [
        ("stress/large/lines_200k.rs", 200_000),
        ("stress/large/lines_60k.md", 60_000),
        ("stress/large/long_lines.txt", 128),
    ] {
        let started = Instant::now();
        action(&session, &key, "files", "select", json!({"id":path}));
        let view = wait(&session, |v| {
            v.surfaces
                .get(&key)
                .and_then(|s| s.frame.panel.as_ref())
                .and_then(|p| document(p, "new"))
                .is_some_and(|d| {
                    d.path.as_deref() == Some(path)
                        && d.snapshot
                            .is_some_and(|s| v.comparison_bindings.contains_key(&s.handle))
                })
        });
        let panel = view.surfaces[&key].frame.panel.as_ref().unwrap();
        let doc = document(panel, "new").unwrap();
        assert!(
            doc.text.is_empty(),
            "source body must stay out of the plugin frame"
        );
        let grant = &view.comparison_bindings[&doc.snapshot.unwrap().handle];
        assert_eq!(grant.owner, key);
        let full = &grant.data.documents[0];
        assert!(full.starts.len() >= lines, "missing final lines");
        let expected = git(&project.root, &["show", &format!("{commit}:{path}")]);
        assert_eq!(full.text.trim_end(), expected);
        assert!(!grant.data.prepared.alignment.changes().is_empty());
        assert!(
            grant.data.prepared.alignment.spans().len() < 80,
            "sparse change projection should stay compact"
        );
        let metadata = serde_json::to_vec(doc).unwrap().len();
        assert!(
            metadata < 8192,
            "large text leaked into control metadata: {metadata}"
        );
        eprintln!(
            "large-snapshot {path}: {} bytes, {} lines, {} spans, {} metadata bytes, {:.0} ms",
            full.text.len(),
            full.starts.len(),
            grant.data.prepared.alignment.spans().len(),
            metadata,
            started.elapsed().as_secs_f64() * 1000.
        );
        if path.ends_with(".rs") || path.ends_with(".md") {
            let line = lines.saturating_sub(16);
            let range = full.starts[line]..full.text.len();
            let (reply, receive) = async_channel::bounded(1);
            session
                .highlight_snapshot(
                    nanobug::plugins::session::SnapshotSyntax {
                        source: full.content_snapshot(),
                        path: Some(path.into()),
                        opening: full.opening,
                        filetype: None,
                        ranges: vec![range.clone()],
                    },
                    reply,
                )
                .unwrap();
            let syntax = receive.recv_blocking().unwrap();
            assert_eq!(
                syntax.status,
                nanobug_plugin_sdk::syntax::SyntaxStatus::Ready,
                "{syntax:?}"
            );
            assert!(
                syntax
                    .highlights
                    .iter()
                    .any(|s| s.range.start >= range.start),
                "late-file syntax is missing"
            );
        }
        let count = view.runtime_status[&key.namespace].service_requests;
        action(&session, &key, "files", "open-file", json!({"id":path}));
        let view =
            super::super::git_plugin::panel(&session, &key, |p| p.focus.as_deref() == Some("new"));
        assert_eq!(
            view.runtime_status[&key.namespace].service_requests, count,
            "Enter should reuse captured sources"
        );
        action(&session, &key, "@panel", "escape", json!({"focus":"new"}));
        super::super::git_plugin::panel(&session, &key, |p| p.focus.as_deref() == Some("files"));
    }
    assert_eq!(git(&project.root, &["rev-parse", "HEAD"]), original_head);
    assert_eq!(git(&project.root, &["status", "--porcelain"]), original);
}
