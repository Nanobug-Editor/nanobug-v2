//! Exercise topology publication, expansion and pagination through the installed Git WASM.

use super::git_plugin::{action, configure, git, panel};
use super::*;
use nanobug_plugin_sdk::panel::{Content, Layout, Panel, Row};
use serde_json::{Value, json};
use std::collections::BTreeSet;

/// Create one real object with `parents` and `subject` without changing the fixture's worktree.
fn commit(root: &Path, tree: &str, parents: &[&str], subject: &str) -> String {
    let mut args = vec!["commit-tree", tree, "-m", subject];
    for parent in parents {
        args.extend(["-p", parent]);
    }
    git(root, &args)
}

/// Install the explicitly selected ZIP and wait for its own declared release version.
fn install_git(session: &Session) -> String {
    let archive = PathBuf::from(
        std::env::var_os("NANOBUG_GIT_PLUGIN_ZIP").expect("select the built Git ZIP"),
    );
    session.send(Action::InspectZip(archive)).unwrap();
    let inspection = Instant::now();
    let review = loop {
        let view = session.view();
        if let Some(review) = &view.review { break review.clone(); }
        assert!(!view.message.starts_with("Install rejected:"), "{}",view.message);
        assert!(inspection.elapsed() < Duration::from_secs(40), "cold ZIP inspection timed out: {}",view.message);
        std::thread::sleep(Duration::from_millis(30));
    };
    let namespace = review.manifest.identity().namespace();
    let version = review.manifest.version.clone();
    session.send(Action::Approve(review.token)).unwrap();
    wait(session, |view| {
        !view.installing
            && view.review.is_none()
            && view.installed.iter().any(|record| {
                record.release.manifest.identity().namespace() == namespace
                    && record.release.manifest.version == version
            })
    });
    namespace
}

/// Return published list rows for `pane`, without inspecting guest state or rendering internals.
fn rows<'a>(panel: &'a Panel, pane: &str) -> Option<Vec<Row>> {
    panel.panes.iter().find_map(|entry| {
        if entry.id == pane
            && let Content::List { rows, .. } = &entry.content
        {
            Some(rows.to_vec())
        } else {
            None
        }
    })
}

/// Await a complete history baseline while reporting failures without dumping all rendered rows.
fn await_count(session: &Session, key: &Key, count: usize) -> Arc<View> {
    let started = Instant::now();
    loop {
        let view = session.view();
        assert!(
            view.runtime_status
                .get(&key.namespace)
                .is_none_or(|status| status.errors == 0),
            "paging runtime error waiting for {count} rows: status={:?}, modules={:?}, logs={:?}, message={}, notices={:?}",
            view.runtime_status,
            view.modules,
            view.logs,view.message,view.surfaces.get(key).map(|surface| (&surface.frame.lines,surface.frame.panel.as_ref().map(|panel| &panel.notice)))
        );
        if view
            .surfaces
            .get(key)
            .and_then(|surface| surface.frame.panel.as_ref())
            .and_then(|panel| rows(panel, "history"))
            .is_some_and(|rows| rows.len() >= count)
        {
            return view;
        }
        assert!(
            started.elapsed() < Duration::from_secs(20),
            "waiting for {count} rows; logs={:?}",
            view.logs
        );
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// Verify `key` restores a bounded prefix of Git's `expected` order before opening, then page
/// that same `session` to the end so a truncated durable cache cannot hide gaps or duplicates.
fn verify_cold_history_and_resume(session: &Session, key: &Key, expected: &[String]) {
    let started = Instant::now();
    let mut current = await_count(session, key, 100.min(expected.len()));
    let restored_panel = current.surfaces[key].frame.panel.as_ref().unwrap();
    let restored_rows = rows(restored_panel, "history").unwrap();
    let mut count = restored_rows.len();
    assert!(count <= expected.len(), "cold cache contains extra commits");
    assert!(
        restored_rows.iter().map(|row| &row.id).eq(expected[..count].iter()),
        "cold cache changed commit identity or order"
    );
    assert!(restored_panel.panes.iter().any(|pane| pane.id == "history"
        && matches!(&pane.content, Content::List { on_reach_end, .. }
            if on_reach_end.is_some() == (count < expected.len()))));
    eprintln!("git-paging-cold: restored {count}/{} rows in {:?}", expected.len(), started.elapsed());
    if count == expected.len() { return; }

    // A 6 MiB checkpoint can retain less than the full history. Resume only after the user-facing
    // open command; the prefix above must come from persistence, not a replacement Git query.
    session.send(Action::Invoke {
        key: key.clone(),
        event: PluginEvent::Command { id: "open".into(), argument: Value::Null },
        reply: None,
        timeout: Duration::from_secs(3),
    }).unwrap();
    current = panel(session, key, |panel| !panel.closed);
    while count < expected.len() {
        let current_panel = current.surfaces[key].frame.panel.as_ref().unwrap();
        let tail = rows(current_panel, "history").unwrap()[count - 1].id.clone();
        action(session, key, "history", "history-reach-end", json!({"loaded":count, "last_id":tail}));
        let next = (count + 100).min(expected.len());
        current = await_count(session, key, next);
        let current_rows = rows(current.surfaces[key].frame.panel.as_ref().unwrap(), "history").unwrap();
        assert_eq!(current_rows.len(), next);
        assert!(current_rows.iter().map(|row| &row.id).eq(expected[..next].iter()),
            "resumed history skipped, duplicated or reordered commits");
        count = next;
    }
    assert!(current.surfaces[key].frame.panel.as_ref().unwrap().panes.iter().any(|pane|
        pane.id == "history" && matches!(&pane.content, Content::List { on_reach_end: None, .. })));
    eprintln!("git-paging-cold: resumed through {count} rows in {:?}", started.elapsed());
}

/// Find the expanded table composition without depending on its enclosing sidebar/frame layout.
fn expanded(layout: &Layout) -> Option<(&str, Option<&str>)> {
    match layout {
        Layout::ExpandedRow { row, next, .. } => Some((row, next.as_deref())),
        Layout::Frame { child, .. } => expanded(child),
        Layout::Split { children, .. } => children.iter().find_map(|child| expanded(&child.node)),
        _ => None,
    }
}

/// Check the current row, up to three real following rows and the one fixed table heading.
fn assert_expanded(panel: &Panel, current: &Row, next: &[Row]) {
    assert_eq!(
        expanded(&panel.layout),
        Some((
            "history-summary",
            (!next.is_empty()).then_some("history-next")
        ))
    );
    assert_eq!(
        rows(panel, "history-summary").unwrap(),
        std::slice::from_ref(current)
    );
    assert!(panel.panes.iter().any(|pane| pane.id == "history-summary"
        && matches!(&pane.content, Content::List { header, .. } if header.len() == 5)));
    if !next.is_empty() {
        assert!(next.len() <= 3);
        assert_eq!(rows(panel, "history-next").unwrap(), next);
        assert!(panel.panes.iter().any(|pane| pane.id == "history-next"
            && matches!(&pane.content, Content::List { header, on_activate, .. }
                if header.is_empty() && on_activate.as_deref() == Some("open-commit"))));
    } else {
        assert!(
            rows(panel, "history-next").is_none(),
            "root history must not invent another row"
        );
    }
    panel.validate().unwrap();
}

/// Wait for both the selected identity and its asynchronous file panes, excluding stale details.
fn has_detail(panel: &Panel, id: &str) -> bool {
    rows(panel, "history-summary").is_some_and(|rows| rows.len() == 1 && rows[0].id == id)
        && panel.panes.iter().any(|pane| pane.id == "files")
}

/// Details retain adjacent topology rows; implicit boundary paging stays anchored if its ref moves.
#[test]
#[ignore = "requires matching runtime and NANOBUG_GIT_PLUGIN_ZIP"]
fn installed_git_topology_survives_detail_and_anchored_pagination() {
    let temp = tempfile::tempdir().unwrap();
    let project = project(temp.path(), 1);
    git(&project.root, &["init", "-b", "main"]);
    git(&project.root, &["config", "user.name", "Topology Test"]);
    git(
        &project.root,
        &["config", "user.email", "topology@example.invalid"],
    );
    let tree = git(&project.root, &["write-tree"]);
    let root = commit(&project.root, &tree, &[], "initial");
    let mut tip = root.clone();
    // One hundred rows is the helper's real page size, so the shared ancestor reaches page two.
    for index in 1..105 {
        tip = commit(&project.root, &tree, &[&tip], &format!("linear {index}"));
    }
    let left = commit(&project.root, &tree, &[&tip], "left change");
    let right = commit(&project.root, &tree, &[&tip], "right change");
    let merge = commit(&project.root, &tree, &[&left, &right], "merge branches");
    let unrelated = commit(&project.root, &tree, &[&root], "outside selected history");
    git(&project.root, &["update-ref", "refs/heads/main", &merge]);
    git(
        &project.root,
        &["update-ref", "refs/heads/unrelated", &unrelated],
    );
    let before_status = git(&project.root, &["status", "--porcelain=v1"]);
    eprintln!("git-topology: fixture ready");

    let session = session(&temp.path().join("profile"), false);
    session.projects(Some(1), vec![project.clone()]);
    let namespace = install_git(&session);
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
    eprintln!("git-topology: module ready");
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
    panel(&session, &key, |panel| {
        rows(panel, "local").is_some_and(|rows| {
            rows.iter()
                .any(|row| row.id == "refs/heads/main" && row.current)
        })
    });
    eprintln!("git-topology: snapshot ready");
    let first = panel(&session, &key, |panel| {
        rows(panel, "history").is_some_and(|rows| rows.len() == 100)
    });
    eprintln!("git-topology: first page ready");
    let first_panel = first.surfaces[&key].frame.panel.as_ref().unwrap();
    let first_rows = rows(first_panel, "history").unwrap();
    assert_eq!(first_rows[0].id, merge);
    assert!(first_panel.hints.contains("更多历史"));
    assert!(first_rows.iter().all(|row| row.graph.is_some()));
    assert_eq!(first_panel.focus.as_deref(), Some("local"));
    assert!(first_rows.iter().all(|row| row.columns.len() == 5));
    assert_eq!(first_rows[0].columns[0].text, merge[..8]);
    assert_eq!(first_rows[0].columns[1].text, "merge branches");
    let merge_graph = first_rows[0].graph.as_ref().unwrap();
    assert_eq!(merge_graph.lanes, 2);
    assert_eq!(merge_graph.outgoing.len(), 2);
    assert!(
        merge_graph
            .outgoing
            .iter()
            .all(|edge| edge.from == merge_graph.node)
    );
    assert_ne!(merge_graph.outgoing[0].to, merge_graph.outgoing[1].to);
    assert_ne!(merge_graph.outgoing[0].color, merge_graph.outgoing[1].color);
    assert!(
        first_rows
            .iter()
            .all(|row| (1..=2).contains(&row.graph.as_ref().unwrap().lanes))
    );
    let first_wire = serde_json::to_value(&first_rows).unwrap();

    action(
        &session,
        &key,
        "history",
        "open-commit",
        json!({"id":merge}),
    );
    let detail = panel(&session, &key, |panel| has_detail(panel, &merge));
    eprintln!("git-topology: detail ready");
    let detail_panel = detail.surfaces[&key].frame.panel.as_ref().unwrap();
    assert_expanded(detail_panel, &first_rows[0], &first_rows[1..4]);

    // The next sibling in topo order is not this leaf's actual parent used for the diff.
    assert!([left.as_str(), right.as_str()].contains(&first_rows[1].id.as_str()));
    assert!([left.as_str(), right.as_str()].contains(&first_rows[2].id.as_str()));
    assert_ne!(first_rows[1].id, first_rows[2].id);
    assert_eq!(
        git(
            &project.root,
            &["rev-parse", &format!("{}^", first_rows[1].id)]
        ),
        tip
    );
    assert_ne!(first_rows[2].id, tip);
    action(
        &session,
        &key,
        "history-next",
        "open-commit",
        json!({"id":first_rows[1].id}),
    );
    let sibling = panel(&session, &key, |panel| has_detail(panel, &first_rows[1].id));
    assert_expanded(
        sibling.surfaces[&key].frame.panel.as_ref().unwrap(),
        &first_rows[1],
        &first_rows[2..5],
    );
    // Activate the second and then third footer items by their real published row identity.
    for index in [3, 6] {
        action(
            &session,
            &key,
            "history-next",
            "open-commit",
            json!({"id":first_rows[index].id}),
        );
        let moved = panel(&session, &key, |panel| {
            has_detail(panel, &first_rows[index].id)
        });
        assert_expanded(
            moved.surfaces[&key].frame.panel.as_ref().unwrap(),
            &first_rows[index],
            &first_rows[index + 1..index + 4],
        );
    }
    action(&session, &key, "@panel", "escape", json!({"focus":"files"}));
    let restored = panel(&session, &key, |panel| {
        panel.focus.as_deref() == Some("history") && rows(panel, "history").is_some()
    });
    eprintln!("git-topology: history restored");
    let restored_panel = restored.surfaces[&key].frame.panel.as_ref().unwrap();
    assert_eq!(
        serde_json::to_value(rows(restored_panel, "history").unwrap()).unwrap(),
        first_wire
    );
    assert!(restored_panel.panes.iter().any(|pane| {
        pane.id == "history"
            && matches!(&pane.content, Content::List { selected: Some(id), .. } if id == &first_rows[6].id)
    }));

    // Two neighbors remain loaded at index 97, so expansion must fetch the third against the old tip.
    let newer = commit(
        &project.root,
        &tree,
        &[&merge],
        "arrived after opening history",
    );
    git(&project.root, &["update-ref", "refs/heads/main", &newer]);
    let expected = git(
        &project.root,
        &["log", "--topo-order", "--format=%H", &merge],
    );
    let expected_ids = expected.lines().collect::<Vec<_>>();
    assert_eq!(expected_ids.len(), 108);
    action(
        &session,
        &key,
        "history",
        "open-commit",
        json!({"id":first_rows[97].id}),
    );
    let boundary_revision = std::cell::Cell::new(0);
    let boundary = panel(&session, &key, |panel| {
        if boundary_revision.replace(panel.revision) != panel.revision {
            eprintln!(
                "git-topology: boundary revision={} focus={:?} history={} summary={:?} next={:?} notice={:?}",
                panel.revision,
                panel.focus,
                rows(panel, "history").map_or(0, |rows| rows.len()),
                rows(panel, "history-summary")
                    .and_then(|rows| rows.first().map(|row| row.id.clone())),
                rows(panel, "history-next")
                    .and_then(|rows| rows.first().map(|row| row.id.clone())),
                panel.notice
            );
        }
        has_detail(panel, &first_rows[97].id)
            && rows(panel, "history-next").is_some_and(|rows| {
                rows.iter()
                    .map(|row| row.id.as_str())
                    .eq(expected_ids[98..101].iter().copied())
            })
    });
    let boundary_panel = boundary.surfaces[&key].frame.panel.as_ref().unwrap();
    assert_eq!(
        rows(boundary_panel, "history-summary").unwrap(),
        &first_rows[97..98]
    );
    assert_eq!(
        boundary_panel.focus.as_deref(),
        Some("files"),
        "paging must not steal detail focus"
    );
    assert_eq!(
        expanded(&boundary_panel.layout),
        Some(("history-summary", Some("history-next")))
    );
    action(&session, &key, "@panel", "escape", json!({"focus":"files"}));
    let complete = panel(&session, &key, |panel| {
        panel.focus.as_deref() == Some("history")
            && rows(panel, "history").is_some_and(|rows| rows.len() == 108)
    });
    eprintln!("git-topology: second page ready");
    let complete_panel = complete.surfaces[&key].frame.panel.as_ref().unwrap();
    let complete_rows = rows(complete_panel, "history").unwrap();
    assert_expanded(boundary_panel, &complete_rows[97], &complete_rows[98..101]);
    assert_eq!(
        serde_json::to_value(&complete_rows[..100]).unwrap(),
        first_wire
    );
    assert_eq!(
        complete_rows
            .iter()
            .map(|row| &row.id)
            .collect::<BTreeSet<_>>()
            .len(),
        108
    );
    assert!(
        !complete_rows
            .iter()
            .any(|row| row.id == newer || row.id == unrelated)
    );
    assert_eq!(complete_rows.last().unwrap().id, root);
    assert!(
        complete_rows
            .last()
            .unwrap()
            .graph
            .as_ref()
            .unwrap()
            .outgoing
            .is_empty()
    );
    assert!(!complete_panel.hints.contains("更多历史"));
    assert!(complete_panel.panes.iter().any(|pane| pane.id == "history"
        && matches!(&pane.content, Content::List { selected: Some(id), .. } if id == &first_rows[97].id)));
    complete_panel.validate().unwrap();

    // The actual tail progressively shows two, one, then no following commits without filler rows.
    for index in 105..108 {
        let id = &complete_rows[index].id;
        action(&session, &key, "history", "open-commit", json!({"id":id}));
        let last = panel(&session, &key, |panel| has_detail(panel, id));
        assert_expanded(
            last.surfaces[&key].frame.panel.as_ref().unwrap(),
            &complete_rows[index],
            &complete_rows[index + 1..],
        );
        action(&session, &key, "@panel", "escape", json!({"focus":"files"}));
        panel(&session, &key, |panel| {
            panel.focus.as_deref() == Some("history") && panel.panes.iter().any(|pane| {
                pane.id == "history"
                    && matches!(&pane.content, Content::List { selected: Some(selected), .. } if selected == id)
            })
        });
    }
    // Re-enter the changed ref, then request the next page via the host's declaration-bound
    // viewport action. Ordinary scrolling must work without the legacy L shortcut.
    action(
        &session,
        &key,
        "local",
        "enter-reference",
        json!({"id":"refs/heads/main"}),
    );
    let reloaded = panel(&session, &key, |panel| {
        rows(panel, "history").is_some_and(|rows| rows.len() == 100 && rows[0].id == newer)
    });
    let reloaded_rows = rows(
        reloaded.surfaces[&key].frame.panel.as_ref().unwrap(),
        "history",
    )
    .unwrap();
    action(
        &session,
        &key,
        "history",
        "select",
        json!({"id":reloaded_rows[50].id}),
    );
    panel(&session, &key, |panel| {
        panel.panes.iter().any(|pane| pane.id == "history"
        && matches!(&pane.content, Content::List { selected: Some(id), .. } if id == &reloaded_rows[50].id))
    });
    let paging_started = std::time::Instant::now();
    action(
        &session,
        &key,
        "history",
        "history-reach-end",
        json!({
            "loaded":100, "last_id":reloaded_rows[99].id
        }),
    );
    let auto_loaded = panel(&session, &key, |panel| {
        rows(panel, "history").is_some_and(|rows| rows.len() == 109)
    });
    eprintln!(
        "git-topology: automatic page completed in {:?}",
        paging_started.elapsed()
    );
    let auto_panel = auto_loaded.surfaces[&key].frame.panel.as_ref().unwrap();
    let auto_rows = rows(auto_panel, "history").unwrap();
    assert_eq!(auto_rows[100].id, expected_ids[99]);
    assert_eq!(auto_rows.last().unwrap().id, root);
    assert_eq!(
        auto_rows
            .iter()
            .map(|row| &row.id)
            .collect::<BTreeSet<_>>()
            .len(),
        109
    );
    assert!(auto_panel.panes.iter().any(|pane| pane.id == "history"
        && matches!(&pane.content, Content::List { selected: Some(id), .. } if id == &reloaded_rows[50].id)),
        "automatic page changed selection; expected={}, actual={:?}", reloaded_rows[50].id,
        auto_panel.panes.iter().find_map(|pane| match &pane.content { Content::List { selected, .. } if pane.id == "history" => Some(selected), _ => None }));
    assert_eq!(auto_panel.focus.as_deref(), Some("history"));
    assert_eq!(git(&project.root, &["rev-parse", "HEAD"]), newer);
    assert_eq!(
        git(&project.root, &["status", "--porcelain=v1"]),
        before_status
    );
}

/// Run the built ZIP against an explicitly selected real repository without changing its files/refs.
/// This catches helper, Session validation, cumulative cache and paging costs absent in mock replies.
#[test]
#[ignore = "requires NANOBUG_GIT_PLUGIN_ZIP and NANOBUG_GIT_PAGING_REPO (read-only)"]
fn installed_git_history_pages_through_real_repository() {
    let temp = tempfile::tempdir().unwrap();
    // Explicit diagnostic profiles survive a failed cold assertion so the next attempt need not
    // replay the entire repository. The default profile remains isolated and temporary.
    let profile = std::env::var_os("NANOBUG_GIT_PAGING_PROFILE")
        .map(PathBuf::from)
        .unwrap_or_else(|| temp.path().join("profile"));
    let root = PathBuf::from(
        std::env::var_os("NANOBUG_GIT_PAGING_REPO").expect("select read-only paging repository"),
    );
    let tip = git(&root, &["rev-parse", "HEAD"]);
    let expected = git(&root, &["log", "--topo-order", "--format=%H", &tip]);
    let expected = expected.lines().map(str::to_owned).collect::<Vec<_>>();
    assert!(expected.len() > 100);
    let status = git(&root, &["status", "--porcelain=v1"]);
    let project = Project {
        id: 1,
        root: root.clone(),
        document: None,
        open_documents: Vec::new(),
    };
    let session = session(&profile, false);
    session.projects(Some(1), vec![project]);
    let namespace = install_git(&session);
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
    let mut current = await_count(&session, &key, 100);
    let mut count = 100;
    let started = Instant::now();
    let mut max_page = Duration::ZERO;
    while count < expected.len() {
        let current_panel = current.surfaces[&key].frame.panel.as_ref().unwrap();
        let tail = &rows(current_panel, "history").unwrap()[count - 1].id;
        let page_started = Instant::now();
        action(
            &session,
            &key,
            "history",
            "history-reach-end",
            json!({"loaded":count, "last_id":tail}),
        );
        let next = (count + 100).min(expected.len());
        current = await_count(&session, &key, next);
        max_page = max_page.max(page_started.elapsed());
        let current_rows = rows(
            current.surfaces[&key].frame.panel.as_ref().unwrap(),
            "history",
        )
        .unwrap();
        assert_eq!(current_rows.len(), next);
        assert!(
            current_rows[count..next]
                .iter()
                .map(|row| &row.id)
                .eq(expected[count..next].iter())
        );
        count = next;
        if count % 5000 == 0 || count == expected.len() {
            eprintln!(
                "git-paging-real: {count} rows, elapsed={:?}, max_page={max_page:?}",
                started.elapsed()
            );
        }
    }
    let final_panel = current.surfaces[&key].frame.panel.as_ref().unwrap();
    assert!(
        rows(final_panel, "history")
            .unwrap()
            .iter()
            .map(|row| &row.id)
            .eq(expected.iter())
    );
    assert!(final_panel.panes.iter().any(|pane| pane.id == "history"
        && matches!(
            &pane.content,
            Content::List {
                on_reach_end: None,
                ..
            }
        )));
    assert_eq!(git(&root, &["rev-parse", "HEAD"]), tip);
    assert_eq!(git(&root, &["status", "--porcelain=v1"]), status);

    // A fresh Session must restore the bounded checkpoint and resume any uncached tail.
    let (reply, result) = async_channel::bounded(1);
    session.send(Action::FlushForExit(reply)).unwrap();
    result.recv_blocking().unwrap().unwrap();
    eprintln!(
        "git-paging-real: flushed complete checkpoint at {}",
        profile.display()
    );
    drop(current);
    drop(session);
    let reopened = super::session(&profile, false);
    reopened.projects(
        Some(1),
        vec![Project {
            id: 1,
            root: root.clone(),
            document: None,
            open_documents: Vec::new(),
        }],
    );
    verify_cold_history_and_resume(&reopened, &key, &expected);
    assert_eq!(git(&root, &["rev-parse", "HEAD"]), tip);
    assert_eq!(git(&root, &["status", "--porcelain=v1"]), status);
}

/// Reinstall the current ZIP before any project starts, restore its bounded cache without an open
/// command, then verify paging resumes to Git's complete order without changing the repository.
#[test]
#[ignore = "requires NANOBUG_GIT_PLUGIN_ZIP, NANOBUG_GIT_PAGING_REPO and a seeded NANOBUG_GIT_PAGING_PROFILE"]
fn installed_git_history_cold_restores_preserved_real_profile() {
    let profile = PathBuf::from(
        std::env::var_os("NANOBUG_GIT_PAGING_PROFILE")
            .expect("select the previously seeded paging profile"),
    );
    assert!(
        profile.is_dir(),
        "paging profile must already exist: {}",
        profile.display()
    );
    let root = PathBuf::from(
        std::env::var_os("NANOBUG_GIT_PAGING_REPO")
            .expect("select the same read-only paging repository"),
    );
    let tip = git(&root, &["rev-parse", "HEAD"]);
    let expected = git(&root, &["log", "--topo-order", "--format=%H", &tip]);
    let expected = expected.lines().map(str::to_owned).collect::<Vec<_>>();
    assert!(expected.len() > 100);
    let before = git(&root, &["status", "--porcelain=v1"]);
    let reopened = session(&profile, false);
    let namespace = install_git(&reopened);
    assert!(
        reopened.view().modules.is_empty(),
        "install must finish before any cached project starts"
    );
    let key = Key {
        namespace,
        instance: Instance {
            project: 1,
            module: "git".into(),
        },
    };
    reopened.projects(
        Some(1),
        vec![Project {
            id: 1,
            root: root.clone(),
            document: None,
            open_documents: Vec::new(),
        }],
    );
    verify_cold_history_and_resume(&reopened, &key, &expected);
    assert_eq!(git(&root, &["rev-parse", "HEAD"]), tip);
    assert_eq!(git(&root, &["status", "--porcelain=v1"]), before);
}
