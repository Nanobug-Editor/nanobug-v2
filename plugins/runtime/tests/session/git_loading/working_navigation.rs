//! Read-only reproduction against a selected existing repository; all plugin state stays temporary.

use super::*;

/// Replay the reported pending-file navigation without modifying the selected repository or user profile.
#[test]
#[ignore = "requires NANOBUG_GIT_PLUGIN_ZIP, NANOBUG_GIT_NAV_REPO and NANOBUG_GIT_NAV_FILE"]
fn installed_git_existing_working_diff_keeps_navigation() {
    let temp = tempfile::tempdir().unwrap();
    let root = PathBuf::from(std::env::var_os("NANOBUG_GIT_NAV_REPO").unwrap());
    let path = std::env::var("NANOBUG_GIT_NAV_FILE").unwrap();
    let before = git(&root, &["status", "--porcelain=v1"]);
    let head = git(&root, &["rev-parse", "HEAD"]);
    let session = session(&temp.path().join("profile"), false);
    session.projects(
        Some(1),
        vec![Project {
            id: 1,
            root: root.clone(),
            document: None,
            open_documents: vec![],
        }],
    );
    let namespace = install_current_git(&session);
    configure(&session, &namespace);
    session
        .send(Action::SampleRuntime(namespace.clone(), true))
        .unwrap();
    session.send(Action::SetProjectExecution(1, true)).unwrap();
    let key = Key {
        namespace,
        instance: Instance {
            project: 1,
            module: "git".into(),
        },
    };
    wait(&session, |view| {
        view.modules.get(&key) == Some(&State::Ready)
            && view.project_execution.get(&1) == Some(&true)
            && view.sampling.contains(&key.namespace)
    });
    session
        .send(Action::Invoke {
            key: key.clone(),
            event: PluginEvent::Command {
                id: "open".into(),
                argument: Value::Null,
            },
            reply: None,
            timeout: Duration::from_secs(2),
        })
        .unwrap();
    measured_panel(&session, &key, "existing-ready", Instant::now(), |panel| {
        panel.panes.iter().any(|pane| pane.id == "history")
    });
    action(
        &session,
        &key,
        "local",
        "section",
        json!({"section":"commit"}),
    );
    let work = measured_panel(&session, &key, "existing-work", Instant::now(), |panel| {
        panel.focus.as_deref() == Some("work-files") && document(panel, "new").is_some()
    });
    let panel = work.surfaces[&key].frame.panel.as_ref().unwrap();
    let other = panel
        .panes
        .iter()
        .find_map(|pane| {
            if pane.id == "work-files" {
                if let Content::List { rows, .. } = &pane.content {
                    rows.iter()
                        .find(|row| {
                            row.id.starts_with("unstaged:")
                                && row.id != format!("unstaged:{path}")
                                && row.id.ends_with(".rs")
                        })
                        .map(|row| row.id["unstaged:".len()..].to_owned())
                } else {
                    None
                }
            } else {
                None
            }
        })
        .expect("another changed Rust file");
    for target in [path, other] {
        action(
            &session,
            &key,
            "work-files",
            "open-working-file",
            json!({"id":format!("unstaged:{target}")}),
        );
        measured_panel(&session, &key, "existing-enter", Instant::now(), |panel| {
            panel.focus.as_deref() == Some("new")
                && document(panel, "new")
                    .is_some_and(|doc| doc.path.as_deref() == Some(target.as_str()))
        });
        action(&session, &key, "@panel", "escape", json!({"focus":"new"}));
        measured_panel(&session, &key, "existing-escape", Instant::now(), |panel| {
            panel.focus.as_deref() == Some("work-files")
        });
    }
    assert_eq!(git(&root, &["status", "--porcelain=v1"]), before);
    assert_eq!(git(&root, &["rev-parse", "HEAD"]), head);
}
