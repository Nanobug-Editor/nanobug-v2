//! Measure real ZIP/helper continuations while requiring complete large diffs and usable navigation.

use super::git_plugin::{action, configure, git};
use super::*;
use nanobug_plugin_sdk::panel::{Content, Panel, TextDocument};
use serde_json::{Value, json};

/// The currently selected ZIP supplies its own version, so the regression survives package updates.
fn install_current_git(session: &Session) -> String {
    let archive =
        PathBuf::from(std::env::var_os("NANOBUG_GIT_PLUGIN_ZIP").expect("select built Git ZIP"));
    session.send(Action::InspectZip(archive)).unwrap();
    let review = wait(session, |view| view.review.is_some())
        .review
        .clone()
        .unwrap();
    let namespace = review.manifest.identity().namespace();
    let version = review.manifest.version.clone();
    session.send(Action::Approve(review.token)).unwrap();
    wait(session, |view| {
        view.installed.iter().any(|record| {
            record.release.manifest.identity().namespace() == namespace
                && record.release.manifest.version == version
        })
    });
    namespace
}

/// Observe a finished published frame, recording wall time separately from the last WASM call.
fn measured_panel(
    session: &Session,
    key: &Key,
    label: &str,
    start: Instant,
    predicate: impl Fn(&Panel) -> bool,
) -> Arc<View> {
    let view = wait(session, |view| {
        view.runtime_status
            .get(&key.namespace)
            .is_some_and(|status| status.pending == 0)
            && view
                .surfaces
                .get(key)
                .and_then(|surface| surface.frame.panel.as_ref())
                .is_some_and(|panel| {
                    predicate(panel)
                        && !panel.panes.iter().any(|pane| {
                            matches!(&pane.content, Content::Label { text }
                                if text.contains("正在读取 Git"))
                        })
                })
    });
    let status = view.runtime_status[&key.namespace];
    assert_eq!(status.errors, 0, "{label}: {:?}", view.logs);
    assert_eq!(view.modules.get(key), Some(&State::Ready));
    assert!(status.last_worker_timing.is_some());
    eprintln!(
        "git-loading {label}: wall_ms={:.2} last_worker_timing={:?} completed={} reply_bytes={}",
        start.elapsed().as_secs_f64() * 1000.,
        status.last_worker_timing,
        status.completed,
        status.reply_wire_bytes,
    );
    view
}

/// Read only the published document; no guest state or private runtime hook is used.
fn document<'a>(panel: &'a Panel, pane_id: &str) -> Option<&'a TextDocument> {
    panel.panes.iter().find_map(|pane| {
        if pane.id == pane_id
            && let Content::Text { document } = &pane.content
        {
            Some(document)
        } else {
            None
        }
    })
}

/// Large helper replies must finish, retain every line, and leave Escape and later requests usable.
#[test]
#[ignore = "requires matching runtime and NANOBUG_GIT_PLUGIN_ZIP"]
fn installed_git_large_diff_finishes_and_returns_to_history() {
    let temp = tempfile::tempdir().unwrap();
    let project = project(temp.path(), 1);
    git(&project.root, &["init", "-b", "main"]);
    git(&project.root, &["config", "user.name", "Git loading test"]);
    git(
        &project.root,
        &["config", "user.email", "loading@example.invalid"],
    );
    git(&project.root, &["config", "core.autocrlf", "false"]);
    let before: String = (0..750)
        .map(|line| format!("let value_{line:04} = \"fixture content for comparison\";\n"))
        .collect();
    let after = before.replace(
        "let value_0375 = \"fixture content for comparison\";",
        "let value_0375 = \"modified content for comparison\";",
    );
    // Hit both supported limits: 1,440 lines of 41 bytes plus 60 lines of 40 bytes.
    let maximum_text = |fill: &str| -> String {
        (0..1500)
            .map(|line| format!("{}\n", fill.repeat(if line < 1440 { 40 } else { 39 })))
            .collect()
    };
    let maximum_before = maximum_text("a");
    let maximum_after = maximum_text("b");
    assert_eq!(maximum_before.len(), 60 * 1024);
    assert_eq!(maximum_after.len(), 60 * 1024);
    fs::write(project.root.join("large.rs"), &before).unwrap();
    fs::write(project.root.join("max.rs"), &maximum_before).unwrap();
    fs::write(project.root.join("small.rs"), "old small\n").unwrap();
    git(&project.root, &["add", "."]);
    git(&project.root, &["commit", "-m", "base"]);
    fs::write(project.root.join("large.rs"), &after).unwrap();
    fs::write(project.root.join("max.rs"), &maximum_after).unwrap();
    fs::write(project.root.join("small.rs"), "new small\nsecond line\n").unwrap();
    git(
        &project.root,
        &["commit", "-am", "changed\n\ncomplete detail message"],
    );
    let head = git(&project.root, &["rev-parse", "HEAD"]);

    let session = session(&temp.path().join("profile"), false);
    session.projects(Some(1), vec![project.clone()]);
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
    let start = Instant::now();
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
    measured_panel(&session, &key, "snapshot", start, |panel| {
        panel.panes.iter().any(|pane| {
            pane.id == "local"
                && matches!(&pane.content, Content::List { rows, .. }
                if rows.iter().any(|row| row.id == "refs/heads/main" && row.current))
        })
    });

    let start = Instant::now();
    action(
        &session,
        &key,
        "local",
        "enter-reference",
        json!({"id":"refs/heads/main"}),
    );
    measured_panel(&session, &key, "history", start, |panel| {
        panel.panes.iter().any(|pane| {
            pane.id == "history"
                && matches!(&pane.content, Content::List { rows, .. }
                if rows.len() == 2 && rows[0].id == head)
        })
    });
    let start = Instant::now();
    action(&session, &key, "history", "open-commit", json!({"id":head}));
    measured_panel(&session, &key, "detail", start, |panel| {
        document(panel, "message")
            .is_some_and(|document| document.text == "changed\n\ncomplete detail message")
            && panel.panes.iter().any(|pane| {
                pane.id == "files"
                    && matches!(&pane.content, Content::List { rows, .. }
                    if rows.iter().any(|row| row.id == "large.rs")
                        && rows.iter().any(|row| row.id == "max.rs")
                        && rows.iter().any(|row| row.id == "small.rs"))
            })
    });
    let start = Instant::now();
    action(
        &session,
        &key,
        "files",
        "open-file",
        json!({"id":"large.rs"}),
    );
    let view = measured_panel(&session, &key, "large-diff", start, |panel| {
        document(panel, "new").is_some_and(|document| document.text == after)
            && document(panel, "old").is_some_and(|document| document.text == before)
    });
    let panel = view.surfaces[&key].frame.panel.as_ref().unwrap();
    for pane in ["new", "old"] {
        let document = document(panel, pane).unwrap();
        assert_eq!(document.path.as_deref(), Some("large.rs"));
        assert_eq!(document.text.lines().count(), 750);
        assert!(document.read_only);
        assert_eq!(
            document.presentation.rows,
            (0..750).map(Some).collect::<Vec<_>>()
        );
        assert!(
            document
                .presentation
                .marks
                .iter()
                .any(|mark| mark.start == 375 && mark.end == 376)
        );
    }

    let start = Instant::now();
    action(&session, &key, "@panel", "escape", json!({"focus":"files"}));
    measured_panel(&session, &key, "escape", start, |panel| {
        !panel.closed
            && !panel.panes.iter().any(|pane| pane.id == "files")
            && panel.panes.iter().any(|pane| {
                pane.id == "history"
                    && matches!(&pane.content, Content::List { selected, rows, .. }
                    if selected.as_deref() == Some(head.as_str()) && rows.len() == 2)
            })
    });
    let start = Instant::now();
    action(&session, &key, "history", "open-commit", json!({"id":head}));
    measured_panel(&session, &key, "detail-again", start, |panel| {
        panel.panes.iter().any(|pane| pane.id == "files")
    });
    let start = Instant::now();
    action(&session, &key, "files", "open-file", json!({"id":"max.rs"}));
    let view = measured_panel(&session, &key, "maximum-diff", start, |panel| {
        document(panel, "new").is_some_and(|document| document.text == maximum_after)
            && document(panel, "old").is_some_and(|document| document.text == maximum_before)
    });
    let panel = view.surfaces[&key].frame.panel.as_ref().unwrap();
    for pane in ["new", "old"] {
        let document = document(panel, pane).unwrap();
        assert_eq!(document.path.as_deref(), Some("max.rs"));
        assert_eq!(document.text.len(), 60 * 1024);
        assert_eq!(document.text.lines().count(), 1500);
        assert!(document.read_only);
        assert_eq!(
            document.presentation.rows,
            (0..1500).map(Some).collect::<Vec<_>>()
        );
        // Check every physical line is marked, regardless of how ranges are coalesced.
        for line in 0..1500 {
            assert!(document.presentation.marks.iter().any(|mark| {
                mark.start <= line
                    && line < mark.end
                    && matches!(mark.kind, nanobug_plugin_sdk::panel::ChangeKind::Modified)
            }));
        }
    }
    let start = Instant::now();
    action(&session, &key, "new", "menu", json!({}));
    measured_panel(&session, &key, "maximum-menu", start, |panel| {
        panel.menu.is_some()
            && document(panel, "new").is_some_and(|document| document.text == maximum_after)
    });
    let start = Instant::now();
    action(&session, &key, "files", "select", json!({"id":"small.rs"}));
    measured_panel(&session, &key, "maximum-select", start, |panel| {
        panel.menu.is_some()
            && panel.panes.iter().any(|pane| {
                pane.id == "files"
                    && matches!(&pane.content, Content::List { selected, .. }
                        if selected.as_deref() == Some("small.rs"))
            })
            && document(panel, "new").is_some_and(|document| document.text == maximum_after)
    });
    let start = Instant::now();
    action(&session, &key, "@menu", "close-menu", Value::Null);
    measured_panel(&session, &key, "maximum-close-menu", start, |panel| {
        panel.menu.is_none()
            && document(panel, "new").is_some_and(|document| document.text == maximum_after)
    });
    let start = Instant::now();
    action(&session, &key, "@panel", "escape", json!({"focus":"files"}));
    measured_panel(&session, &key, "maximum-escape", start, |panel| {
        !panel.closed
            && !panel.panes.iter().any(|pane| pane.id == "files")
            && panel.panes.iter().any(|pane| {
                pane.id == "history"
                    && matches!(&pane.content, Content::List { selected, rows, .. }
                        if selected.as_deref() == Some(head.as_str()) && rows.len() == 2)
            })
    });
    let start = Instant::now();
    action(&session, &key, "history", "open-commit", json!({"id":head}));
    measured_panel(&session, &key, "detail-after-maximum", start, |panel| {
        panel.panes.iter().any(|pane| pane.id == "files")
    });
    let start = Instant::now();
    action(
        &session,
        &key,
        "files",
        "open-file",
        json!({"id":"small.rs"}),
    );
    measured_panel(&session, &key, "small-diff-after-large", start, |panel| {
        document(panel, "new").is_some_and(|document| {
            document.path.as_deref() == Some("small.rs")
                && document.text == "new small\nsecond line\n"
        }) && document(panel, "old").is_some_and(|document| document.text == "old small\n")
    });
    assert_eq!(git(&project.root, &["rev-parse", "HEAD"]), head);
    assert_eq!(git(&project.root, &["status", "--porcelain"]), "");
}
