//! Measure real ZIP/helper continuations while requiring complete large diffs and usable navigation.

use super::git_plugin::{action, configure, git};
use super::*;
use nanobug_plugin_sdk::panel::{Content, Panel, TextDocument};
use serde_json::{Value, json};

/// The currently selected ZIP supplies its own version, so the regression survives package updates.
pub(super) fn install_current_git(session: &Session) -> String {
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
                    if label == "automatic-history" {
                        assert!(panel.notice.is_none(), "{label}: {:?}", panel.notice);
                    }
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
    let before: String = (0..20_000)
        .map(|line| format!("let value_{line:05} = \"fixture line text\";\n"))
        .collect();
    let after = before.replace(
        "let value_00375 = \"fixture line text\";",
        "let value_00375 = \"modified line text\";",
    );
    // Both sparse and all-line replacements must cross the old 60 KiB/1,500-line boundary.
    let maximum_text = |fill: &str| -> String {
        (0..20_000)
            .map(|_| format!("{}\n", fill.repeat(40)))
            .collect()
    };
    let maximum_before = maximum_text("a");
    let maximum_after = maximum_text("b");
    assert_eq!(maximum_before.len(), 820_000);
    assert_eq!(maximum_after.len(), 820_000);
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
    measured_panel(&session, &key, "automatic-history", start, |panel| {
        panel.focus.as_deref() == Some("local")
            && panel.panes.iter().any(|pane| {
                pane.id == "local"
                    && matches!(&pane.content, Content::List { rows, selected, .. }
                if selected.as_deref() == Some("refs/heads/main")
                    && rows.iter().any(|row| row.id == "refs/heads/main" && row.current))
            })
            && panel.panes.iter().any(|pane| {
                pane.id == "history"
                    && matches!(&pane.content, Content::List { rows, .. }
                if rows.len() == 2 && rows[0].id == head)
            })
    });
    let start = Instant::now();
    action(&session, &key, "history", "open-commit", json!({"id":head}));
    let view = measured_panel(
        &session,
        &key,
        "automatic-first-file-diff",
        start,
        |panel| {
            panel.focus.as_deref() == Some("files")
                && document(panel, "message")
                    .is_some_and(|document| document.text == "changed\n\ncomplete detail message")
                && panel.panes.iter().any(|pane| {
                    pane.id == "files"
                        && matches!(&pane.content, Content::List { rows, selected, .. }
                    if selected.as_deref() == Some("large.rs")
                        && rows.iter().any(|row| row.id == "large.rs")
                        && rows.iter().any(|row| row.id == "max.rs")
                        && rows.iter().any(|row| row.id == "small.rs"))
                })
                && document(panel, "new").is_some_and(|document| document.text == after)
                && document(panel, "old").is_some_and(|document| document.text == before)
        },
    );
    let panel = view.surfaces[&key].frame.panel.as_ref().unwrap();
    for pane in ["new", "old"] {
        let document = document(panel, pane).unwrap();
        assert_eq!(document.path.as_deref(), Some("large.rs"));
        assert_eq!(document.text.lines().count(), 20_000);
        assert!(document.read_only);
        assert_eq!(
            document.presentation.rows,
            (0..20_000).map(Some).collect::<Vec<_>>()
        );
        assert!(
            document
                .presentation
                .marks
                .iter()
                .any(|mark| mark.start == 375 && mark.end == 376)
        );
    }

    let completed = view.runtime_status[&key.namespace].completed;
    let start = Instant::now();
    action(&session, &key, "files", "open-file", json!({"id":"large.rs"}));
    let entered = measured_panel(&session, &key, "cached-first-file-enter", start, |panel| {
        panel.focus.as_deref() == Some("new")
            && document(panel, "new").is_some_and(|document| document.text == after)
    });
    assert_eq!(entered.runtime_status[&key.namespace].completed, completed + 1,
        "Enter on the loaded immutable preview must not invoke the helper again");
    let start = Instant::now();
    action(&session, &key, "@panel", "escape", json!({"focus":"new"}));
    measured_panel(&session, &key, "first-diff-back-to-files", start, |panel| {
        panel.focus.as_deref() == Some("files")
            && panel.panes.iter().any(|pane| pane.id == "files"
                && matches!(&pane.content, Content::List { selected, .. }
                    if selected.as_deref() == Some("large.rs")))
            && document(panel, "new").is_some_and(|document| document.text == after)
    });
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
    action(&session, &key, "files", "select", json!({"id":"max.rs"}));
    let view = measured_panel(&session, &key, "maximum-diff", start, |panel| {
        panel.focus.as_deref() == Some("files")
            && document(panel, "new").is_some_and(|document| document.text == maximum_after)
            && document(panel, "old").is_some_and(|document| document.text == maximum_before)
    });
    let panel = view.surfaces[&key].frame.panel.as_ref().unwrap();
    for pane in ["new", "old"] {
        let document = document(panel, pane).unwrap();
        assert_eq!(document.path.as_deref(), Some("max.rs"));
        assert_eq!(document.text.len(), 820_000);
        assert_eq!(document.text.lines().count(), 20_000);
        assert!(document.read_only);
        assert_eq!(
            document.presentation.rows,
            (0..20_000).map(Some).collect::<Vec<_>>()
        );
        // Check every physical line is marked, regardless of how ranges are coalesced.
        for line in 0..20_000 {
            assert!(document.presentation.marks.iter().any(|mark| {
                mark.start <= line
                    && line < mark.end
                    && matches!(mark.kind, nanobug_plugin_sdk::panel::ChangeKind::Modified)
            }));
        }
    }
    let maximum_document_id = document(panel, "new").unwrap().id.clone();
    let completed = view.runtime_status[&key.namespace].completed;
    let start = Instant::now();
    action(&session, &key, "files", "open-file", json!({"id":"max.rs"}));
    let entered = measured_panel(&session, &key, "cached-maximum-enter", start, |panel| {
        panel.focus.as_deref() == Some("new")
            && document(panel, "new").is_some_and(|document| document.id == maximum_document_id)
    });
    assert_eq!(entered.runtime_status[&key.namespace].completed, completed + 1,
        "Entering the selected large preview must publish focus without another helper result");
    let start = Instant::now();
    action(&session, &key, "new", "menu", json!({}));
    measured_panel(&session, &key, "maximum-menu", start, |panel| {
        panel.menu.is_some()
            && document(panel, "new").is_some_and(|document| {
                !document.retain_content
                    && document.id == maximum_document_id
                    && document.text == maximum_after
            })
    });
    let start = Instant::now();
    action(&session, &key, "@menu", "close-menu", Value::Null);
    measured_panel(&session, &key, "maximum-close-menu", start, |panel| {
        panel.menu.is_none()
            && document(panel, "new").is_some_and(|document| {
                !document.retain_content
                    && document.id == maximum_document_id
                    && document.text == maximum_after
            })
    });
    let start = Instant::now();
    action(&session, &key, "@panel", "escape", json!({"focus":"new"}));
    measured_panel(&session, &key, "maximum-back-to-files", start, |panel| {
        panel.focus.as_deref() == Some("files")
            && panel.panes.iter().any(|pane| pane.id == "files"
                && matches!(&pane.content, Content::List { selected, .. }
                    if selected.as_deref() == Some("max.rs")))
            && document(panel, "new").is_some_and(|document| document.id == maximum_document_id)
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
        "select",
        json!({"id":"small.rs"}),
    );
    measured_panel(&session, &key, "small-diff-after-large", start, |panel| {
        panel.focus.as_deref() == Some("files") && document(panel, "new").is_some_and(|document| {
            document.path.as_deref() == Some("small.rs")
                && document.text == "new small\nsecond line\n"
        }) && document(panel, "old").is_some_and(|document| document.text == "old small\n")
    });
    action(&session, &key, "files", "open-file", json!({"id":"small.rs"}));
    super::git_plugin::panel(&session, &key, |panel| panel.focus.as_deref() == Some("new"));
    // The native pane supplies its actual owner on Escape, including the old comparison side.
    let start = Instant::now();
    action(&session, &key, "@panel", "escape", json!({"focus":"old"}));
    measured_panel(&session, &key, "old-diff-back-to-files", start, |panel| {
        panel.focus.as_deref() == Some("files")
            && panel.panes.iter().any(|pane| pane.id == "files"
                && matches!(&pane.content, Content::List { selected, .. }
                    if selected.as_deref() == Some("small.rs")))
            && document(panel, "new").is_some_and(|document| document.path.as_deref() == Some("small.rs"))
    });
    assert_eq!(git(&project.root, &["rev-parse", "HEAD"]), head);
    assert_eq!(git(&project.root, &["status", "--porcelain"]), "");
}
