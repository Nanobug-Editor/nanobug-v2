//! Cross-ticket workflows through the real installed ZIP and declared native panel actions.

use super::git_plugin::{action, configure, git, panel};
use super::*;
use nanobug_plugin_sdk::panel::{Content, MenuItem, Panel};
use serde_json::{Value, json};

/// Initialize a disposable fixture with deterministic author and newline policy.
fn initialize(root: &Path) {
    git(root, &["init", "-b", "main"]);
    git(root, &["config", "user.name", "Git flow acceptance"]);
    git(root, &["config", "user.email", "flows@example.invalid"]);
    git(root, &["config", "core.autocrlf", "false"]);
}

/// Install the actual distributable and open its declared command in an isolated profile.
fn open(temp: &Path, project: &Project) -> (Session, Key) {
    let session = session(&temp.join("profile"), false);
    session.projects(Some(project.id), vec![project.clone()]);
    let namespace = super::git_loading::install_current_git(&session);
    configure(&session, &namespace);
    session
        .send(Action::SetProjectExecution(project.id, true))
        .unwrap();
    let key = Key {
        namespace,
        instance: Instance {
            project: project.id,
            module: "git".into(),
        },
    };
    wait(&session, |view| {
        view.modules.get(&key) == Some(&State::Ready)
            && view.project_execution.get(&project.id) == Some(&true)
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
    panel(&session, &key, |panel| {
        panel.panes.iter().any(|pane| matches!(&pane.content, Content::List { rows, .. } if rows.iter().any(|row| row.current)))
    });
    (session, key)
}

/// Visible labels carry both helper failures and independently successful local outcomes.
fn says(panel: &Panel, text: &str) -> bool {
    panel
        .notice
        .as_ref()
        .is_some_and(|notice| notice.message.contains(text))
        || panel.panes.iter().any(
            |pane| matches!(&pane.content, Content::Label { text: value } if value.contains(text)),
        )
}

/// Exercise the manifest-driven repository contract via the installed guest and helper.
#[test]
#[ignore = "requires matching runtime and NANOBUG_GIT_PLUGIN_ZIP"]
fn checkout_waits_for_the_owning_projects_save_result() {
    use nanobug_plugin_sdk::panel::MenuKind;
    let temp = tempfile::tempdir().unwrap();
    let project = project(temp.path(), 1);
    initialize(&project.root);
    fs::write(project.root.join("tracked.txt"), "main\n").unwrap();
    git(&project.root, &["add", "."]);
    git(&project.root, &["commit", "-m", "base"]);
    git(&project.root, &["branch", "topic"]);
    let (session, key) = open(temp.path(), &project);
    let current = || git(&project.root, &["symbolic-ref", "--short", "HEAD"]);
    let checkout = || {
        action(
            &session,
            &key,
            "local",
            "menu",
            json!({"id":"refs/heads/topic"}),
        );
        let view = panel(&session, &key, |p| p.context_menu.is_some());
        let menu = view.surfaces[&key]
            .frame
            .panel
            .as_ref()
            .unwrap()
            .context_menu
            .as_ref()
            .unwrap();
        let item = menu.tree.levels["root"]
            .items
            .iter()
            .find(|item| item.id == "root:checkout")
            .unwrap();
        let MenuKind::Action {
            action: command,
            argument,
        } = &item.kind
        else {
            panic!("checkout command")
        };
        action(
            &session,
            &key,
            "@menu",
            command,
            menu.action_argument(argument, Some(&item.id)),
        );
        let view = wait(&session, |v| !v.repository_tools.is_empty());
        let (&id, request) = view.repository_tools.first_key_value().unwrap();
        assert_eq!(request.root, project.root.canonicalize().unwrap());
        assert_eq!(request.project, project.id);
        assert_eq!(current(), "main");
        id
    };
    let cancelled = checkout();
    session
        .send(Action::RepositorySaved(
            cancelled,
            Err("fixture conflict".into()),
        ))
        .unwrap();
    wait(&session, |v| {
        v.repository_tools.is_empty()
            && v.logs.get(&key.namespace).is_some_and(|lines| {
                lines
                    .iter()
                    .any(|line| line.contains("保存未完成，Git 操作未执行：fixture conflict"))
            })
            && v.runtime_status[&key.namespace].pending == 0
    });
    assert_eq!(current(), "main");
    let saved = checkout();
    assert_ne!(saved, cancelled);
    session
        .send(Action::RepositorySaved(saved, Ok(())))
        .unwrap();
    panel(&session, &key, |p| {
        p.panes.iter().any(|pane| {
            matches!(&pane.content, Content::List { rows, .. } if rows.iter().any(|row|
            row.id == "refs/heads/topic" && row.current))
        })
    });
    assert_eq!(current(), "topic");
}

/// Activate the exact action and payload of a currently visible enabled menu item.
fn menu_choice(session: &Session, key: &Key, predicate: impl Fn(&MenuItem) -> bool) {
    let view = panel(session, key, |panel| {
        panel.menu.as_ref().is_some_and(|menu| {
            menu.items
                .iter()
                .any(|item| !item.disabled && predicate(item))
        })
    });
    let item = view.surfaces[key]
        .frame
        .panel
        .as_ref()
        .unwrap()
        .menu
        .as_ref()
        .unwrap()
        .items
        .iter()
        .find(|item| !item.disabled && predicate(item))
        .unwrap()
        .clone();
    let revision = view.surfaces[key].frame.panel.as_ref().unwrap().revision;
    action(session, key, "@menu", &item.action, item.argument);
    panel(session, key, |panel| panel.revision > revision);
}

/// Open the context menu through its ordinary key binding.
fn menu(session: &Session, key: &Key, pane: &str, argument: Value) {
    action(session, key, pane, "menu", argument);
    panel(session, key, |panel| panel.menu.is_some());
}

/// Section rows can already be visible before their selection takes effect.
fn settled_action(session: &Session, key: &Key, pane: &str, command: &str, argument: Value) {
    let revision = session.view().surfaces[key].revision;
    action(session, key, pane, command, argument);
    wait(session, |view| {
        view.surfaces[key].revision > revision && view.runtime_status[&key.namespace].pending == 0
    });
}

/// A write can publish its notice before the follow-up history replaces the panel.
/// Sending another menu action against that interim revision would discard it.
fn settled_notice(session: &Session, key: &Key, text: &str) {
    wait(session, |view| {
        view.runtime_status[&key.namespace].pending == 0
            && view.surfaces[key]
                .frame
                .panel
                .as_ref()
                .is_some_and(|panel| says(panel, text))
    });
}

/// An external commit or fetch changes the write target. Refresh the working tree
/// explicitly, since refreshing a history query alone updates only its commit list.
fn refresh_remote(session: &Session, key: &Key) {
    settled_action(
        session,
        key,
        "remote",
        "section",
        json!({"section":"commit"}),
    );
    settled_action(session, key, "work-files", "refresh", Value::Null);
    settled_action(
        session,
        key,
        "work-files",
        "section",
        json!({"section":"remote"}),
    );
}

/// Add a genuine visual line range through the diff's published context menu.
fn select_lines(session: &Session, key: &Key, path: &str, start: usize, end: usize) {
    let already_open = session.view().surfaces[key].frame.panel.as_ref().unwrap().panes.iter().any(|pane| pane.id == "new" && matches!(&pane.content, Content::Text { document } if document.path.as_deref() == Some(path)));
    if !already_open {
        action(
            session,
            key,
            "work-files",
            "open-working-file",
            json!({"id":format!("unstaged:{path}")}),
        );
        panel(session, key, |panel| {
            panel.panes.iter().any(|pane| pane.id == "new" && matches!(&pane.content, Content::Text { document } if document.path.as_deref() == Some(path)))
        });
    }
    // Wait for the verified document binding as well as the initial preview.
    wait(session, |v| {
        v.runtime_status[&key.namespace].pending==0
        && v.surfaces[key].frame.panel.as_ref().unwrap().panes.iter().any(|p|p.id=="new" &&
        matches!(&p.content,Content::Text{document} if document.binding.is_some() && document.path.as_deref()==Some(path)))
    });
    menu(session, key, "new", json!({"lines":[start,end]}));
    menu_choice(session, key, |item| item.action == "add-lines");
    panel(session, key, |panel| {
        panel.panes.iter().any(|pane| matches!(&pane.content, Content::List { rows, .. }
            if rows.iter().enumerate().any(|(index,row)| row.id == format!("unstaged:{path}")
                && panel.row(&pane.id,index,row).checkbox == Some(nanobug_plugin_sdk::panel::CheckState::Mixed))))
    });
    // The menu can remain visible while selecting additional ranges.
    let view = session.view();
    if view.surfaces[key]
        .frame
        .panel
        .as_ref()
        .unwrap()
        .menu
        .is_some()
    {
        action(session, key, "@menu", "close-menu", Value::Null);
        panel(session, key, |panel| panel.menu.is_none());
    }
}

/// Commit selections from multiple files/ranges; a rejected push is retried independently.
#[test]
#[ignore = "requires matching runtime and NANOBUG_GIT_PLUGIN_ZIP"]
fn selected_lines_commit_push_failure_and_retry_are_one_local_commit() {
    let temp = tempfile::tempdir().unwrap();
    let project = project(temp.path(), 1);
    initialize(&project.root);
    let remote = temp.path().join("remote.git");
    fs::create_dir(&remote).unwrap();
    git(&remote, &["init", "--bare"]);
    git(
        &project.root,
        &[
            "remote",
            "add",
            "origin",
            &temp.path().join("missing.git").to_string_lossy(),
        ],
    );
    fs::write(project.root.join("a.txt"), "one\ntwo\nthree\nfour\nfive\n").unwrap();
    fs::write(project.root.join("b.txt"), "one\ntwo\nthree\n").unwrap();
    fs::write(project.root.join("unchecked.txt"), "base\n").unwrap();
    git(&project.root, &["add", "."]);
    git(&project.root, &["commit", "-m", "base"]);
    fs::write(
        project.root.join("a.txt"),
        "one\nselected one\nthree\nselected two\nfive\n",
    )
    .unwrap();
    fs::write(
        project.root.join("b.txt"),
        "one\ntwo\nthree\nselected addition\nunchecked addition\n",
    )
    .unwrap();
    fs::write(project.root.join("unchecked.txt"), "staged but unchecked\n").unwrap();
    git(&project.root, &["add", "unchecked.txt"]);
    let (session, key) = open(temp.path(), &project);
    session
        .send(Action::SetDraft(key.clone(), "multi file partial".into()))
        .unwrap();
    action(
        &session,
        &key,
        "local",
        "section",
        json!({"section":"commit"}),
    );
    panel(&session, &key, |panel| {
        panel.panes.iter().any(|pane| pane.id == "work-files")
    });
    select_lines(&session, &key, "a.txt", 1, 2);
    select_lines(&session, &key, "a.txt", 3, 4);
    select_lines(&session, &key, "b.txt", 3, 4);
    action(&session, &key, "commit-buttons", "commit-push", Value::Null);
    menu_choice(&session, &key, |item| {
        item.action == "remote-select" && item.argument["remote"] == "origin"
    });
    panel(&session, &key, |panel| {
        panel.panes.iter().any(|pane| pane.id == "prompt")
    });
    assert_eq!(
        git(&project.root, &["rev-list", "--count", "HEAD"]),
        "1",
        "destination must precede local commit"
    );
    action(
        &session,
        &key,
        "prompt",
        "prompt-change",
        json!({"text":"published"}),
    );
    panel(&session, &key, |panel| {
        panel.panes.iter().any(|pane| pane.id == "prompt" && matches!(&pane.content, Content::Text { document } if document.text == "published"))
    });
    action(
        &session,
        &key,
        "prompt-buttons",
        "prompt-confirm",
        Value::Null,
    );
    panel(&session, &key, |panel| says(panel, "推送失败"));
    wait(&session, |view| {
        view.surfaces
            .get(&key)
            .is_some_and(|surface| surface.draft.is_empty())
    });
    let committed = git(&project.root, &["rev-parse", "HEAD"]);
    assert_eq!(
        git(&project.root, &["show", "HEAD:a.txt"]),
        "one\nselected one\nthree\nselected two\nfive"
    );
    assert_eq!(
        git(&project.root, &["show", "HEAD:b.txt"]),
        "one\ntwo\nthree\nselected addition"
    );
    assert_eq!(git(&project.root, &["show", "HEAD:unchecked.txt"]), "base");
    assert_eq!(
        git(&project.root, &["diff", "--cached", "--name-only"]),
        "unchecked.txt"
    );
    assert_eq!(git(&project.root, &["diff", "--name-only"]), "b.txt");
    git(
        &project.root,
        &["remote", "set-url", "origin", &remote.to_string_lossy()],
    );
    menu(&session, &key, "work-files", json!({"id":"unstaged:b.txt"}));
    menu_choice(&session, &key, |item| item.action == "remote-push");
    confirm_push(&session, &key, &project.root);
    panel(&session, &key, |p| {
        says(p, &format!("推送到 {}", &committed[..8]))
    });
    assert_eq!(
        git(&remote, &["rev-parse", "refs/heads/published"]),
        committed
    );
    assert_eq!(git(&project.root, &["rev-list", "--count", "HEAD"]), "2");
}

/// Complete the public save request for this disposable, entirely on-disk project.
fn acknowledge_clean(session: &Session, key: &Key, root: &Path) {
    let view = wait(session, |v| !v.repository_tools.is_empty());
    let (&id, request) = view.repository_tools.first_key_value().unwrap();
    assert_eq!(request.project, key.instance.project);
    assert_eq!(request.root, root.canonicalize().unwrap());
    session.send(Action::RepositorySaved(id, Ok(()))).unwrap();
}

/// Reference changes are selected through the public, target-bound context menu.
fn remote_command(session: &Session, key: &Key, root: &Path, command: &str) {
    use nanobug_plugin_sdk::panel::MenuKind;
    let row = "refs/remotes/origin/topic";
    action(session, key, "remote", "menu", json!({"id":row}));
    let view = wait(session, |v| {
        v.runtime_status[&key.namespace].pending == 0
            && v.surfaces[key]
                .frame
                .panel
                .as_ref()
                .unwrap()
                .context_menu
                .is_some()
    });
    let menu = view.surfaces[key]
        .frame
        .panel
        .as_ref()
        .unwrap()
        .context_menu
        .as_ref()
        .unwrap();
    let entry = menu.tree.levels["root"]
        .items
        .iter()
        .find(|i| i.id == format!("root:{command}"))
        .unwrap();
    assert!(entry.selectable(), "{:?}", entry.disabled_reason);
    let MenuKind::Action {
        action: op,
        argument,
    } = &entry.kind
    else {
        panic!("action expected")
    };
    action(
        session,
        key,
        "@menu",
        op,
        menu.action_argument(argument, Some(&entry.id)),
    );
    acknowledge_clean(session, key, root);
}

fn confirm_push(session: &Session, key: &Key, root: &Path) {
    panel(session, key, |p| {
        p.panes.iter().any(|pane| pane.id == "review-actions")
    });
    action(
        session,
        key,
        "review-actions",
        "review-confirm",
        Value::Null,
    );
    acknowledge_clean(session, key, root);
}

/// Remote tracking and ff-only refusal lead to explicit three-way merge, then separate push.
#[test]
#[ignore = "requires matching runtime and NANOBUG_GIT_PLUGIN_ZIP"]
fn tracked_branch_divergence_resolves_through_three_panes_and_separate_push() {
    let temp = tempfile::tempdir().unwrap();
    let project = project(temp.path(), 1);
    initialize(&project.root);
    let remote = temp.path().join("remote.git");
    fs::create_dir(&remote).unwrap();
    git(&remote, &["init", "--bare"]);
    fs::write(project.root.join("a.txt"), "left=base;right=base\n").unwrap();
    fs::write(project.root.join("b.txt"), "base\n").unwrap();
    git(&project.root, &["add", "."]);
    git(&project.root, &["commit", "-m", "base"]);
    git(
        &project.root,
        &["remote", "add", "origin", &remote.to_string_lossy()],
    );
    git(&project.root, &["push", "origin", "main:topic"]);
    let (session, key) = open(temp.path(), &project);
    menu(&session, &key, "work-files", json!({}));
    menu_choice(&session, &key, |item| item.action == "remote-fetch");
    menu_choice(&session, &key, |item| {
        item.action == "remote-select" && item.argument["remote"] == "origin"
    });
    settled_notice(&session, &key, "获取引用");
    settled_action(
        &session,
        &key,
        "local",
        "section",
        json!({"section":"remote"}),
    );
    panel(&session, &key, |panel| {
        panel.panes.iter().any(|pane| pane.id == "remote" && matches!(&pane.content, Content::List { rows, .. } if rows.iter().any(|row| row.id == "refs/remotes/origin/topic")))
    });
    remote_command(&session, &key, &project.root, "checkout");
    settled_notice(&session, &key, "跟踪 origin/topic");
    assert_eq!(
        git(&project.root, &["symbolic-ref", "--short", "HEAD"]),
        "topic"
    );
    assert_eq!(
        git(&project.root, &["rev-parse", "--abbrev-ref", "@{upstream}"]),
        "origin/topic"
    );
    fs::write(project.root.join("a.txt"), "left=current;right=base\n").unwrap();
    fs::write(project.root.join("b.txt"), "current\n").unwrap();
    git(&project.root, &["commit", "-am", "local side"]);
    let current = git(&project.root, &["rev-parse", "HEAD"]);
    let peer = temp.path().join("peer");
    git(
        temp.path(),
        &[
            "clone",
            "--branch",
            "topic",
            &remote.to_string_lossy(),
            &peer.to_string_lossy(),
        ],
    );
    git(&peer, &["config", "user.name", "Peer"]);
    git(&peer, &["config", "user.email", "peer@example.invalid"]);
    git(&peer, &["config", "core.autocrlf", "false"]);
    fs::write(peer.join("a.txt"), "left=base;right=incoming\n").unwrap();
    fs::write(peer.join("b.txt"), "incoming\n").unwrap();
    git(&peer, &["commit", "-am", "remote side"]);
    git(&peer, &["push"]);
    let incoming = git(&peer, &["rev-parse", "HEAD"]);
    refresh_remote(&session, &key);
    menu(&session, &key, "work-files", json!({}));
    menu_choice(&session, &key, |item| item.action == "remote-pull");
    panel(&session, &key, |panel| {
        says(panel, "fast-forward") || says(panel, "快进")
    });
    assert_eq!(
        git(&project.root, &["rev-parse", "refs/remotes/origin/topic"]),
        incoming,
        "the rejected pull must still fetch the remote tip"
    );
    assert_eq!(git(&project.root, &["rev-parse", "HEAD"]), current);
    assert!(!project.root.join(".git/MERGE_HEAD").exists());
    refresh_remote(&session, &key);
    remote_command(&session, &key, &project.root, "merge");
    panel(&session, &key, |panel| {
        panel.panes.iter().any(|pane| {
            pane.id == "conflicts"
                && matches!(&pane.content, Content::List { rows, .. } if rows.len() == 2)
        })
    });
    action(
        &session,
        &key,
        "conflicts",
        "merge-open",
        json!({"id":"a.txt"}),
    );
    let view = panel(&session, &key, |panel| {
        panel.panes.iter().any(|pane| pane.id == "merge-result")
    });
    let revision = view.surfaces[&key]
        .frame
        .panel
        .as_ref()
        .unwrap()
        .panes
        .iter()
        .find_map(|pane| match &pane.content {
            Content::Text { document } if pane.id == "merge-result" => Some(document.revision),
            _ => None,
        })
        .unwrap();
    action(
        &session,
        &key,
        "merge-tools",
        "merge-transform",
        json!({"transform":"resolve_simple"}),
    );
    panel(&session, &key, |panel| {
        panel.panes.iter().any(|pane| pane.id == "merge-result" && matches!(&pane.content, Content::Text { document } if document.revision > revision && document.text == "left=current;right=incoming\n"))
    });
    action(
        &session,
        &key,
        "merge-result",
        "merge-change",
        json!({"text":"combined a\n","document_revision":1}),
    );
    panel(&session, &key, |panel| {
        panel.panes.iter().any(|pane| pane.id == "merge-result" && matches!(&pane.content, Content::Text { document } if document.text == "combined a\n"))
    });
    action(&session, &key, "merge-actions", "merge-apply", Value::Null);
    panel(&session, &key, |panel| {
        panel.panes.iter().any(|pane| pane.id == "merge-result" && matches!(&pane.content, Content::Text { document } if document.path.as_deref() == Some("b.txt")))
    });
    assert_eq!(git(&project.root, &["rev-parse", "HEAD"]), current);
    action(
        &session,
        &key,
        "merge-result",
        "merge-change",
        json!({"text":"combined b\n","document_revision":1}),
    );
    panel(&session, &key, |panel| {
        panel.panes.iter().any(|pane| pane.id == "merge-result" && matches!(&pane.content, Content::Text { document } if document.text == "combined b\n"))
    });
    action(
        &session,
        &key,
        "merge-actions",
        "merge-save-close",
        Value::Null,
    );
    panel(&session, &key, |panel| {
        panel.panes.iter().any(|pane| matches!(&pane.content, Content::Buttons { items } if items.iter().any(|item| item.action == "merge-finish" && !item.disabled)))
    });
    action(&session, &key, "merge-actions", "merge-finish", Value::Null);
    acknowledge_clean(&session, &key, &project.root);
    settled_notice(&session, &key, "合并已完成");
    let merged = git(&project.root, &["rev-parse", "HEAD"]);
    assert_eq!(
        git(&project.root, &["show", "-s", "--format=%P", "HEAD"]),
        format!("{current} {incoming}")
    );
    assert_eq!(git(&project.root, &["show", "HEAD:a.txt"]), "combined a");
    assert_eq!(git(&project.root, &["show", "HEAD:b.txt"]), "combined b");
    assert_eq!(
        git(&remote, &["rev-parse", "refs/heads/topic"]),
        incoming,
        "merge completion must not push"
    );
    menu(&session, &key, "work-files", json!({}));
    menu_choice(&session, &key, |item| item.action == "remote-push");
    confirm_push(&session, &key, &project.root);
    panel(&session, &key, |p| {
        says(p, &format!("推送到 {}", &merged[..8]))
    });
    assert_eq!(git(&remote, &["rev-parse", "refs/heads/topic"]), merged);
}
