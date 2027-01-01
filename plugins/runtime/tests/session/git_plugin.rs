//! Install the real independent Git ZIP and inspect only published session behavior.

use super::*;
use nanobug::plugins::session::{SettingPatch, SettingsWrite};
use nanobug_plugin_sdk::panel::{Content, Panel};
use serde_json::{Value, json};
use std::{collections::BTreeMap, process::Command};

/// Real command setup is confined to a disposable repository and never touches the checkout.
pub(super) fn git(root: &Path, args: &[&str]) -> String {
    let mut command = Command::new("git");
    command.current_dir(root).args(args);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x08000000);
    }
    let output = command.output().unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap().trim().to_owned()
}

/// Publish a declaration-bound native event using the exact currently displayed revision.
pub(super) fn action(session: &Session, key: &Key, pane: &str, action: &str, argument: Value) {
    let view = session.view();
    let surface = &view.surfaces[key];
    let panel = surface.frame.panel.as_ref().unwrap();
    eprintln!(
        "Git action {pane}::{action}, panel={}, revision={}",
        panel.id, panel.revision
    );
    session
        .send(Action::PanelAction {
            key: key.clone(),
            generation: surface.generation,
            surface_revision: surface.revision,
            origin: nanobug::plugins::session::PanelOrigin::UserInput,
            panel_id: panel.id.clone(),
            panel_revision: panel.revision,
            menu: (pane == "@menu").then(|| panel.menu.clone()).flatten(),
            checkbox: None,
            pane: pane.into(),
            action: action.into(),
            argument,
        })
        .unwrap();
}

/// Resolve the same generation-bound sources the native editor renders. Assertions on
/// the raw control frame (including its size) still use the original published View.
pub(super) fn displayed(view: &View, key: &Key, source: &Panel) -> Panel {
    let mut panel = source.clone();
    let generation = view.surfaces[key].generation;
    for pane in &mut panel.panes {
        let Content::Text { document } = &mut pane.content else {
            continue;
        };
        if let Some(binding) = document.binding {
            let live = &view.document_bindings[&binding];
            assert_eq!((&live.owner, live.generation), (key, generation));
            if document.snapshot.is_none() {
                // The disposable project's clean local buffer is represented by its
                // document grant alone after staging a different file.
                assert!(document.text.is_empty());
                document.text = std::fs::read_to_string(&live.path).unwrap();
                continue;
            }
        }
        let Some(snapshot) = document.snapshot else {
            continue;
        };
        assert!(document.text.is_empty() && (document.read_only || document.binding.is_some()));
        let Some(grant) = view.comparison_bindings.get(&snapshot.handle) else {
            continue;
        };
        assert_eq!((&grant.owner, grant.generation), (key, generation));
        let side = snapshot.side as usize;
        document.text = grant.data.documents[side].text.to_string();
        if let Some(group) = &document.presentation.scroll_group {
            document.presentation = nanobug_plugin_sdk::comparison::compact_presentations(
                &grant.data.prepared.alignment,
                group,
            )[side]
                .clone();
        }
    }
    panel
}

/// Wait for a committed native view rather than sleeping for an assumed worker duration.
pub(super) fn panel(session: &Session, key: &Key, predicate: impl Fn(&Panel) -> bool) -> Arc<View> {
    let started = Instant::now();
    loop {
        let view = session.view();
        let native = view
            .surfaces
            .get(key)
            .and_then(|surface| surface.frame.panel.as_ref());
        if native.is_some_and(|panel| predicate(&displayed(&view, key, panel))) {
            return view;
        }
        assert!(
            started.elapsed() < Duration::from_secs(20),
            "native view timed out: {:?}; runtime={:?}; logs={:?}",
            native.map(|panel| (
                &panel.focus,
                panel.revision,
                panel.closed,
                panel
                    .panes
                    .iter()
                    .map(|pane| {
                        (
                            &pane.id,
                            if let Content::List { selected, .. } = &pane.content {
                                selected.as_deref()
                            } else {
                                None
                            },
                        )
                    })
                    .collect::<Vec<_>>()
            )),
            view.runtime_status,
            view.logs
        );
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Configure the declared executable through the same atomic setting write used by Apply.
pub(super) fn configure(session: &Session, namespace: &str) {
    let record = session
        .view()
        .installed
        .iter()
        .find(|record| record.release.manifest.identity().namespace() == namespace)
        .unwrap()
        .clone();
    let executable = std::env::split_paths(&std::env::var_os("PATH").unwrap())
        .map(|directory| directory.join(if cfg!(windows) { "git.exe" } else { "git" }))
        .find(|path| path.is_file())
        .unwrap();
    let (reply, result) = async_channel::bounded(1);
    session
        .send(Action::WriteSettings(
            SettingsWrite::Manifest {
                namespace: namespace.into(),
                digest: record.release.digest.clone(),
                scope: ConfigScope::AllProjects,
                owner_was_absent: true,
                fields: vec![SettingPatch {
                    id: "git-path".into(),
                    before: BTreeMap::new(),
                    after: BTreeMap::from([("git-path".into(), json!(executable))]),
                    restore_snapshot: false,
                }],
            },
            reply,
        ))
        .unwrap();
    result.recv_blocking().unwrap().unwrap();
}

/// Actual WASM-to-helper execution preserves browse/checkout separation and true-parent diff data.
#[test]
#[ignore = "requires matching runtime and NANOBUG_GIT_PLUGIN_ZIP"]
fn installed_git_plugin_reads_references_history_and_diff() {
    let temp = tempfile::tempdir().unwrap();
    let project = project(temp.path(), 1);
    git(&project.root, &["init", "-b", "main"]);
    git(&project.root, &["config", "user.name", "集成测试"]);
    git(
        &project.root,
        &["config", "user.email", "git@example.invalid"],
    );
    fs::write(project.root.join("中文 文件.txt"), "before\n").unwrap();
    git(&project.root, &["add", "."]);
    git(&project.root, &["commit", "-m", "初始提交"]);
    fs::write(project.root.join("中文 文件.txt"), "after\nextra\n").unwrap();
    git(&project.root, &["commit", "-am", "第二次提交"]);
    git(&project.root, &["branch", "feat/xiaoming/v1.0.8"]);
    let head = git(&project.root, &["rev-parse", "HEAD"]);
    let session = session(&temp.path().join("profile"), false);
    session.projects(Some(1), vec![project.clone()]);
    let namespace = super::git_loading::install_current_git(&session);
    configure(&session, &namespace);
    session.send(Action::SetProjectExecution(1, true)).unwrap();
    let key = Key {
        namespace: namespace.clone(),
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
            timeout: Duration::from_secs(2),
        })
        .unwrap();
    let view = panel(&session, &key, |panel| {
        panel.panes.iter().any(|pane| matches!(&pane.content, Content::List { rows, .. } if rows.iter().any(|row| row.id == "refs/heads/main" && row.current)))
    });
    let native = view.surfaces[&key].frame.panel.as_ref().unwrap();
    let local = native.panes.iter().find(|pane| pane.id == "local").unwrap();
    if let Content::List { rows, selected, .. } = &local.content {
        assert_eq!(selected.as_deref(), Some("refs/heads/main"));
        assert!(
            rows.iter()
                .any(|row| row.depth == 2 && row.id == "refs/heads/feat/xiaoming/v1.0.8")
        );
    } else {
        panic!("native branch tree expected");
    }
    action(
        &session,
        &key,
        "local",
        "select",
        json!({"id":"refs/heads/feat/xiaoming/v1.0.8"}),
    );
    panel(&session, &key, |panel| {
        panel.panes.iter().any(|pane| matches!(&pane.content, Content::List { selected, .. } if selected.as_deref() == Some("refs/heads/feat/xiaoming/v1.0.8")))
    });
    assert_eq!(
        git(&project.root, &["symbolic-ref", "HEAD"]),
        "refs/heads/main"
    );
    let previous_revision = session.view().surfaces[&key]
        .frame
        .panel
        .as_ref()
        .unwrap()
        .revision;
    action(
        &session,
        &key,
        "local",
        "enter-reference",
        json!({"id":"refs/heads/feat/xiaoming/v1.0.8"}),
    );
    // Preserved history rows are visible before the new branch has reconciled. Wait for that
    // transition to finish before activating a commit from the replacement reference.
    super::git_incremental::settled(&session, &key, previous_revision, true);
    panel(&session, &key, |panel| {
        panel.revision > previous_revision
            && panel.focus.as_deref() == Some("history")
            && panel.panes.iter().any(|pane| {
                pane.id == "history"
                    && matches!(&pane.content, Content::List { rows, .. } if rows.len() == 2)
            })
    });
    action(&session, &key, "history", "open-commit", json!({"id":head}));
    panel(&session, &key, |panel| {
        panel.focus.as_deref() == Some("files")
        && panel.panes.iter().any(|pane| pane.id == "new" && matches!(&pane.content, Content::Text { document } if document.text == "after\nextra\n"))
    });
    action(
        &session,
        &key,
        "files",
        "open-file",
        json!({"id":"中文 文件.txt"}),
    );
    let view = panel(&session, &key, |panel| {
        panel.focus.as_deref() == Some("new")
        && panel.panes.iter().any(|pane| pane.id == "new" && matches!(&pane.content, Content::Text { document } if document.text == "after\nextra\n"))
    });
    let native = displayed(
        &view,
        &key,
        view.surfaces[&key].frame.panel.as_ref().unwrap(),
    );
    assert!(native.panes.iter().any(|pane| pane.id == "old" && matches!(&pane.content, Content::Text { document } if document.text == "before\n" && document.read_only)));
    action(&session, &key, "new", "menu", json!({}));
    panel(&session, &key, |panel| panel.menu.is_some());
    action(&session, &key, "@menu", "close-menu", Value::Null);
    panel(&session, &key, |panel| panel.menu.is_none());
    action(&session, &key, "@panel", "escape", json!({"focus":"new"}));
    // Guest omission preserves the host's local cursor. Runtime-only tests observe the valid
    // file baseline; the native regression checks that its painted selection survives Esc.
    panel(&session, &key, |panel| {
        panel.focus.as_deref() == Some("files")
            && panel.panes.iter().any(|pane| {
                pane.id == "files"
                    && matches!(&pane.content, Content::List { rows, .. }
            if rows.iter().any(|row| row.id == "中文 文件.txt"))
            })
    });
    action(&session, &key, "@panel", "escape", json!({"focus":"files"}));
    panel(&session, &key, |panel| {
        panel.focus.as_deref() == Some("history")
            && !panel.panes.iter().any(|pane| pane.id == "files")
            && panel.panes.iter().any(|pane| {
                pane.id == "history"
                    && matches!(&pane.content, Content::List { selected, .. }
            if selected.as_deref() == Some(head.as_str()))
            })
    });
    action(
        &session,
        &key,
        "@panel",
        "escape",
        json!({"focus":"history"}),
    );
    panel(&session, &key, |panel| {
        !panel.closed
            && panel.focus.as_deref() == Some("local")
            && panel.panes.iter().any(|pane| {
                pane.id == "local"
                    && matches!(&pane.content, Content::List { selected, .. }
            if selected.as_deref() == Some("refs/heads/feat/xiaoming/v1.0.8"))
            })
    });
    assert_eq!(git(&project.root, &["rev-parse", "HEAD"]), head);
}

/// Selecting an unstaged file commits only it, leaving unchecked staged content intact.
#[test]
#[ignore = "requires matching runtime and NANOBUG_GIT_PLUGIN_ZIP"]
fn installed_git_plugin_commits_selection_and_clears_only_successful_draft() {
    let temp = tempfile::tempdir().unwrap();
    let project = project(temp.path(), 1);
    git(&project.root, &["init", "-b", "main"]);
    git(&project.root, &["config", "user.name", "Selection Test"]);
    git(
        &project.root,
        &["config", "user.email", "selection@example.invalid"],
    );
    for file in ["chosen.txt", "unchecked.txt"] {
        fs::write(project.root.join(file), "old\n").unwrap();
    }
    git(&project.root, &["add", "."]);
    git(&project.root, &["commit", "-m", "base"]);
    for file in ["chosen.txt", "unchecked.txt"] {
        fs::write(project.root.join(file), "changed\n").unwrap();
    }
    git(&project.root, &["add", "unchecked.txt"]);
    let session = session(&temp.path().join("profile"), false);
    session.projects(Some(1), vec![project.clone()]);
    let namespace = super::git_loading::install_current_git(&session);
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
    let activate = |id: &str| {
        session
            .send(Action::Invoke {
                key: key.clone(),
                event: PluginEvent::Command {
                    id: id.into(),
                    argument: Value::Null,
                },
                reply: None,
                timeout: Duration::from_secs(2),
            })
            .unwrap()
    };
    activate("commit-files");
    // The list can precede the automatic preview. Send the toggle against the
    // displayed preview revision, after the draft has also reached the host.
    panel(&session, &key, |panel| {
        panel.activity_command.as_deref() == Some("commit-files")
            && panel.focus.as_deref() == Some("work-files")
            && panel.panes.iter().any(|pane| {
                pane.id == "new"
                    && matches!(&pane.content,
            Content::Text { document } if document.text == "changed\n")
            })
            && panel.panes.iter().any(|pane| {
                pane.id == "work-files"
                    && matches!(&pane.content,
            Content::List { rows, .. } if rows.iter().any(|row| row.id == "unstaged:chosen.txt"))
            })
    });
    session
        .send(Action::SetDraft(key.clone(), "只提交所选文件".into()))
        .unwrap();
    let view =
        wait(&session, |view| {
            view.surfaces.get(&key).is_some_and(|surface| {
                surface.draft == "只提交所选文件"
                    && surface.frame.panel.as_ref().is_some_and(|panel| {
                        panel.panes.iter().any(|pane| pane.id == "commit-buttons")
                    })
            })
        });
    let native = view.surfaces[&key].frame.panel.as_ref().unwrap();
    assert!(native.panes.iter().any(|pane| matches!(&pane.content, Content::Buttons { items } if items.iter().any(|item| item.action == "commit" && item.disabled))));
    action(
        &session,
        &key,
        "work-files",
        "check-file",
        json!({"id":"unstaged:chosen.txt"}),
    );
    panel(&session, &key, |panel| {
        panel.panes.iter().any(|pane| {
            pane.id == "work-files"
                && matches!(&pane.content,
            Content::List { rows, .. } if rows.iter().enumerate().any(|(index, row)|
                row.id == "unstaged:chosen.txt" && panel.row(&pane.id, index, row).checkbox
                    == Some(nanobug_plugin_sdk::panel::CheckState::Checked)))
        }) && panel.panes.iter().any(|pane| {
            matches!(&pane.content, Content::Buttons { items }
                if items.iter().any(|item| item.action == "commit" && !item.disabled))
        })
    });
    activate("open");
    panel(&session, &key, |panel| {
        panel.activity_command.as_deref() == Some("open")
            && panel.panes.iter().any(|pane| {
                pane.id == "history"
                    && matches!(&pane.content,
            Content::List { rows, .. } if !rows.is_empty())
            })
    });
    activate("commit-files");
    let view = panel(&session, &key, |panel| {
        panel.activity_command.as_deref() == Some("commit-files")
            && panel.focus.as_deref() == Some("commit")
            && panel.panes.iter().any(|pane| {
                matches!(&pane.content, Content::Buttons { items }
            if items.iter().any(|item| item.action == "commit" && !item.disabled))
            })
    });
    assert_eq!(view.surfaces[&key].draft, "只提交所选文件");
    action(&session, &key, "commit-buttons", "commit", Value::Null);
    wait(&session, |view| {
        view.surfaces
            .get(&key)
            .is_some_and(|surface| surface.draft.is_empty())
    });
    assert_eq!(git(&project.root, &["show", "HEAD:chosen.txt"]), "changed");
    assert_eq!(git(&project.root, &["show", "HEAD:unchecked.txt"]), "old");
    assert_eq!(
        git(&project.root, &["diff", "--cached", "--name-only"]),
        "unchecked.txt"
    );
    assert_eq!(
        fs::read_to_string(project.root.join("unchecked.txt")).unwrap(),
        "changed\n"
    );
    assert_eq!(git(&project.root, &["rev-list", "--count", "HEAD"]), "2");
}
