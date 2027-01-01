//! Actual installed Git checkpoints survive cold Sessions and stay scoped to one repository.

use super::git_loading::install_current_git;
use super::git_plugin::{action, configure, displayed, git};
use super::*;
use nanobug_plugin_sdk::panel::{Content, Panel};
use serde_json::{Value, json};

/// Time out with compact pane metadata rather than dumping a many-megabyte restored document.
fn panel(session: &Session, key: &Key, predicate: impl Fn(&Panel) -> bool) -> Arc<View> {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let view = session.view();
        assert!(
            view.runtime_status
                .get(&key.namespace)
                .is_none_or(|status| status.errors == 0),
            "Plugin call failed: {:?}; logs={:?}",
            view.runtime_status,
            view.logs
        );
        if let Some(panel) = view
            .surfaces
            .get(key)
            .and_then(|surface| surface.frame.panel.as_ref())
        {
            if predicate(&displayed(&view, key, panel)) {
                return view;
            }
            assert!(
                Instant::now() < deadline,
                "focus={:?}; closed={}; notice={:?}; panes={:?}; status={:?}; logs={:?}",
                panel.focus,
                panel.closed,
                panel.notice,
                panel
                    .panes
                    .iter()
                    .map(|pane| (
                        pane.id.as_str(),
                        match &pane.content {
                            Content::Text { document } =>
                                format!("text {} bytes", document.text.len()),
                            Content::List { rows, .. } => format!("{} rows", rows.len()),
                            _ => "other".into(),
                        }
                    ))
                    .collect::<Vec<_>>(),
                view.runtime_status,
                view.logs
            );
        } else {
            assert!(Instant::now() < deadline, "No panel; logs={:?}", view.logs);
        }
        std::thread::sleep(Duration::from_millis(30));
    }
}

fn text<'a>(panel: &'a Panel, id: &str) -> Option<&'a str> {
    panel.panes.iter().find_map(|pane| match &pane.content {
        Content::Text { document } if pane.id == id => Some(document.text.as_str()),
        _ => None,
    })
}

fn has_commit(panel: &Panel, oid: &str) -> bool {
    panel.panes.iter().any(|pane| pane.id == "history"
        && matches!(&pane.content, Content::List { rows, .. } if rows.iter().any(|row| row.id == oid)))
}

/// A real explicit command uses the same live guest as the editor's Leader binding.
fn toggle(session: &Session, key: &Key) {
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
}

/// Complete the public exit flush before dropping the supervisor, without touching user profiles.
fn flush(session: &Session) {
    let (reply, receive) = async_channel::bounded(1);
    session.send(Action::FlushForExit(reply)).unwrap();
    receive.recv_blocking().unwrap().unwrap();
}

#[test]
#[ignore = "requires matching runtime and NANOBUG_GIT_PLUGIN_ZIP"]
fn installed_git_checkpoint_restores_cold_ui_reopens_and_invalidates_changed_history() {
    let temp = tempfile::tempdir().unwrap();
    let project = project(temp.path(), 1);
    git(&project.root, &["init", "-b", "main"]);
    git(&project.root, &["config", "user.name", "Checkpoint test"]);
    git(
        &project.root,
        &["config", "user.email", "checkpoint@example.invalid"],
    );
    git(&project.root, &["config", "core.autocrlf", "false"]);
    let before: String = (0..20_000)
        .map(|line| format!("let checkpoint_{line:05} = \"before\";\n"))
        .collect();
    let after = before.replace(
        "checkpoint_12345 = \"before\"",
        "checkpoint_12345 = \"after\"",
    );
    eprintln!(
        "git-persistence fixture: 20000 lines per side; old={} bytes new={} bytes",
        before.len(),
        after.len()
    );
    fs::write(project.root.join("sample.rs"), &before).unwrap();
    git(&project.root, &["add", "."]);
    git(&project.root, &["commit", "-m", "base"]);
    fs::write(project.root.join("sample.rs"), &after).unwrap();
    git(&project.root, &["commit", "-am", "cached commit"]);
    git(&project.root, &["tag", "checkpoint-tag"]);
    let head = git(&project.root, &["rev-parse", "HEAD"]);
    let profile = temp.path().join("profile");
    let first = session(&profile, false);
    first.projects(Some(1), vec![project.clone()]);
    let namespace = install_current_git(&first);
    configure(&first, &namespace);
    first.send(Action::SetProjectExecution(1, true)).unwrap();
    let key = Key {
        namespace,
        instance: Instance {
            project: 1,
            module: "git".into(),
        },
    };
    wait(&first, |view| {
        view.modules.get(&key) == Some(&State::Ready)
            && view.project_execution.get(&1) == Some(&true)
    });
    eprintln!("git-persistence: first guest ready");
    toggle(&first, &key);
    panel(&first, &key, |panel| has_commit(panel, &head));
    eprintln!("git-persistence: initial history ready");
    let detail_started = Instant::now();
    action(&first, &key, "history", "open-commit", json!({"id":head}));
    panel(&first, &key, |panel| {
        panel.focus.as_deref() == Some("files") && text(panel, "new") == Some(after.as_str())
    });
    eprintln!(
        "git-persistence: full 20k-line diff ready in {:.2}ms",
        detail_started.elapsed().as_secs_f64() * 1000.
    );
    action(
        &first,
        &key,
        "files",
        "open-file",
        json!({"id":"sample.rs"}),
    );
    let ordinary = panel(&first, &key, |panel| panel.focus.as_deref() == Some("new"));
    eprintln!(
        "git-persistence ordinary open-file: {:?}",
        ordinary.runtime_status[&key.namespace]
    );
    // Closing the panel must retain immutable baselines even before a full application restart.
    action(&first, &key, "new", "close", json!({"focus":"new"}));
    panel(&first, &key, |panel| panel.closed);
    let warm_started = Instant::now();
    toggle(&first, &key);
    let warm = panel(&first, &key, |panel| {
        !panel.closed
            && panel.focus.as_deref() == Some("new")
            && text(panel, "new") == Some(after.as_str())
    });
    assert_eq!(
        text(
            &displayed(
                &warm,
                &key,
                warm.surfaces[&key].frame.panel.as_ref().unwrap()
            ),
            "old"
        ),
        Some(before.as_str())
    );
    eprintln!(
        "git-persistence: warm cached reopen {:.2}ms; {:?}",
        warm_started.elapsed().as_secs_f64() * 1000.,
        warm.runtime_status[&key.namespace]
    );
    wait(&first, |view| {
        view.runtime_status
            .get(&key.namespace)
            .is_some_and(|status| status.pending == 0)
    });
    // A tiny check reply refreshes mutable status while the large immutable diff stays cached.
    toggle(&first, &key);
    panel(&first, &key, |panel| panel.closed);
    fs::write(
        project.root.join("workspace-extra.txt"),
        "small mutable change\n",
    )
    .unwrap();
    toggle(&first, &key);
    panel(&first, &key, |panel| !panel.closed);
    let checked = wait(&first, |view| {
        view.runtime_status
            .get(&key.namespace)
            .is_some_and(|status| status.pending == 0)
    });
    assert_eq!(
        checked.runtime_status[&key.namespace].errors, 0,
        "{:?}",
        checked.logs
    );
    assert_eq!(
        text(
            &displayed(
                &checked,
                &key,
                checked.surfaces[&key].frame.panel.as_ref().unwrap()
            ),
            "new"
        ),
        Some(after.as_str())
    );
    eprintln!("git-persistence: small status check retained 20k-line diff");
    flush(&first);
    drop(first);

    let started = Instant::now();
    let cold = session(&profile, false);
    cold.projects(Some(1), vec![project.clone()]);
    let restored = panel(&cold, &key, |panel| {
        panel.closed && has_commit(panel, &head) && panel.focus.as_deref() == Some("new")
    });
    let restored_panel = &displayed(
        &restored,
        &key,
        restored.surfaces[&key].frame.panel.as_ref().unwrap(),
    );
    assert_eq!(restored_panel.focus.as_deref(), Some("new"));
    // Handles are generation-scoped. Restoring navigation must not restore access
    // to the old sources before a fresh user command reauthorizes the comparison.
    assert!(restored.comparison_bindings.is_empty());
    for side in ["old", "new"] {
        assert_eq!(text(restored_panel, side), Some(""));
    }
    assert!(has_commit(restored_panel, &head));
    assert!(restored_panel.panes.iter().any(|pane| pane.id == "tags"
        && matches!(&pane.content, Content::List { rows, .. } if rows.iter().any(|row| row.text.contains("checkpoint-tag")))));
    eprintln!(
        "git-persistence cold cached Open: {:.2}ms (includes worker startup)",
        started.elapsed().as_secs_f64() * 1000.
    );
    eprintln!(
        "git-persistence cold Open status: {:?}",
        restored.runtime_status[&key.namespace]
    );
    // The hidden Open can restore the navigation target. The command reacquires sources.
    let cached_started = Instant::now();
    toggle(&cold, &key);
    let reopened = panel(&cold, &key, |panel| {
        !panel.closed
            && panel.focus.as_deref() == Some("new")
            && text(panel, "new") == Some(after.as_str())
            && text(panel, "old") == Some(before.as_str())
    });
    assert!(!reopened.comparison_bindings.is_empty());
    eprintln!(
        "git-persistence cold cached Command reopen: {:.2}ms",
        cached_started.elapsed().as_secs_f64() * 1000.
    );
    let unchanged = wait(&cold, |view| {
        view.runtime_status
            .get(&key.namespace)
            .is_some_and(|status| status.pending == 0)
    });
    assert_eq!(
        unchanged.runtime_status[&key.namespace].errors, 0,
        "{:?}",
        unchanged.logs
    );
    assert_eq!(
        unchanged.surfaces[&key]
            .frame
            .panel
            .as_ref()
            .unwrap()
            .focus
            .as_deref(),
        Some("new")
    );

    toggle(&cold, &key);
    panel(&cold, &key, |panel| panel.closed);
    fs::write(project.root.join("sample.rs"), "externally changed\n").unwrap();
    git(
        &project.root,
        &["commit", "-am", "external commit after checkpoint"],
    );
    let changed = git(&project.root, &["rev-parse", "HEAD"]);
    toggle(&cold, &key);
    panel(&cold, &key, |panel| {
        !panel.closed && has_commit(panel, &changed)
    });
    let complete = wait(&cold, |view| {
        view.runtime_status
            .get(&key.namespace)
            .is_some_and(|status| status.pending == 0)
    });
    assert_eq!(
        complete.runtime_status[&key.namespace].errors, 0,
        "{:?}",
        complete.logs
    );

    flush(&cold);
    drop(cold);
    // Reusing a transient project number in another Session must not cross canonical roots.
    let other = super::project(&temp.path().join("other"), 1);
    git(&other.root, &["init", "-b", "main"]);
    let other_session = session(&profile, false);
    other_session.projects(Some(1), vec![other]);
    let isolated = wait(&other_session, |view| {
        view.modules.get(&key) == Some(&State::Ready)
            && view
                .surfaces
                .get(&key)
                .and_then(|surface| surface.frame.panel.as_ref())
                .is_some()
    });
    let other_panel = isolated.surfaces[&key].frame.panel.as_ref().unwrap();
    assert!(!has_commit(other_panel, &head) && !has_commit(other_panel, &changed));
    assert_ne!(text(other_panel, "new"), Some(after.as_str()));
    flush(&other_session);
}
