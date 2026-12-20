//! Exercise branch deltas through the packaged guest, native helper and host list cache.

use super::git_loading::install_current_git;
use super::git_plugin::{action, configure, git};
use super::*;
use nanobug_plugin_sdk::panel::{Content, Layout, Panel, Row};
use serde_json::{Value, json};

/// Read resolved public history rows instead of inspecting private guest state.
fn history(panel: &Panel) -> Vec<Row> {
    panel
        .panes
        .iter()
        .find_map(|pane| match &pane.content {
            Content::List { rows, .. } if pane.id == "history" => Some(rows.to_vec()),
            _ => None,
        })
        .unwrap_or_default()
}

/// Watch every observed frame through completion, rejecting empty transitions and runtime errors.
pub(super) fn settled(session: &Session, key: &Key, after: u64, require_rows: bool) -> Arc<View> {
    let started = Instant::now();
    loop {
        let view = session.view();
        let status = view.runtime_status.get(&key.namespace);
        assert!(
            status.is_none_or(|status| status.errors == 0),
            "runtime error: {:?}",
            view.logs
        );
        if let Some(panel) = view
            .surfaces
            .get(key)
            .and_then(|surface| surface.frame.panel.as_ref())
        {
            if require_rows {
                assert!(
                    !history(panel).is_empty(),
                    "branch transition cleared history"
                );
            }
            if panel.revision > after
                && status.is_some_and(|status| status.pending == 0)
                && !history(panel).is_empty()
                && !switching(&panel.layout)
            {
                return view;
            }
        }
        assert!(
            started.elapsed() < Duration::from_secs(20),
            "branch read timed out: {:?}",
            view.logs
        );
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Retained history names its old reference until the branch's atomic replacement is accepted.
fn switching(layout: &Layout) -> bool {
    match layout {
        Layout::Frame { title, child } => title.starts_with("提交历史 · ") || switching(child),
        Layout::Split { children, .. } => children.iter().any(|child| switching(&child.node)),
        _ => false,
    }
}

/// Read-only performance/regression check against an explicit complex repository such as libgit2.
#[test]
#[ignore = "requires NANOBUG_GIT_PLUGIN_ZIP and NANOBUG_GIT_PAGING_REPO (read-only)"]
fn installed_git_branch_switches_reuse_history_without_empty_frames() {
    let temp = tempfile::tempdir().unwrap();
    let root = PathBuf::from(
        std::env::var_os("NANOBUG_GIT_PAGING_REPO").expect("select read-only repository"),
    );
    let before = git(&root, &["status", "--porcelain=v1"]);
    let tip = git(&root, &["rev-parse", "HEAD"]);
    let references = git(
        &root,
        &[
            "for-each-ref",
            "--format=%(refname)",
            "refs/remotes",
            "refs/tags",
        ],
    );
    let references: Vec<_> = references
        .lines()
        .filter(|name| !name.ends_with("/HEAD"))
        .collect();
    let alias = references
        .iter()
        .find(|reference| git(&root, &["rev-parse", reference]) == tip)
        .expect("remote alias for HEAD");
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
    let mut view = settled(&session, &key, 0, false);
    for _ in 0..2 {
        let panel = view.surfaces[&key].frame.panel.as_ref().unwrap();
        let rows = history(panel);
        let revision = panel.revision;
        action(
            &session,
            &key,
            "history",
            "history-reach-end",
            json!({"loaded":rows.len(),"last_id":rows.last().unwrap().id}),
        );
        view = settled(&session, &key, revision, true);
    }
    let panel = view.surfaces[&key].frame.panel.as_ref().unwrap();
    assert_eq!(history(panel).len(), 300);
    let baseline = panel.list_snapshots["history"].revision;
    let mut targets = vec![*alias];
    targets.extend(
        references
            .iter()
            .copied()
            .filter(|reference| reference.starts_with("refs/remotes/") && reference != alias)
            .take(6),
    );
    targets.extend(
        references
            .iter()
            .copied()
            .filter(|reference| reference.starts_with("refs/tags/"))
            .take(2),
    );
    targets.extend([*alias, "refs/heads/main", *alias]);
    for (index, reference) in targets.iter().enumerate() {
        let expected = git(
            &root,
            &[
                "log",
                "--topo-order",
                "--max-count=100",
                "--format=%H",
                reference,
                "--",
            ],
        );
        let expected: Vec<_> = expected.lines().collect();
        let panel = view.surfaces[&key].frame.panel.as_ref().unwrap();
        let revision = panel.revision;
        let pane = if reference.starts_with("refs/tags/") {
            "tags"
        } else if reference.starts_with("refs/heads/") {
            "local"
        } else {
            "remote"
        };
        let start = Instant::now();
        action(
            &session,
            &key,
            pane,
            "enter-reference",
            json!({"id":reference}),
        );
        view = settled(&session, &key, revision, true);
        let panel = view.surfaces[&key].frame.panel.as_ref().unwrap();
        assert!(panel.notice.is_none(), "{reference}: {:?}", panel.notice);
        assert!(
            history(panel)
                .iter()
                .take(100)
                .map(|row| row.id.as_str())
                .eq(expected)
        );
        if index == 0 {
            assert_eq!(history(panel).len(), 300);
            assert_eq!(
                panel.list_snapshots["history"].revision, baseline,
                "same tip retains the published baseline"
            );
        }
        eprintln!(
            "git-incremental {reference}: wall_ms={:.2} worker={:?}",
            start.elapsed().as_secs_f64() * 1000.,
            view.runtime_status[&key.namespace].last_worker_timing
        );
    }
    assert_eq!(git(&root, &["rev-parse", "HEAD"]), tip);
    assert_eq!(git(&root, &["status", "--porcelain=v1"]), before);
}
