//! Measure real ZIP/helper continuations while requiring complete large diffs and usable navigation.

use super::git_plugin::{action, configure, displayed, git};
use super::*;
use nanobug_plugin_sdk::panel::{Content, Panel, TextDocument};
use serde_json::{Value, json};

#[path = "git_loading/large_snapshots.rs"]
mod large_snapshots;
#[path = "git_loading/working_navigation.rs"]
mod working_navigation;

/// The currently selected ZIP supplies its own version, so the regression survives package updates.
pub(super) fn install_current_git(session: &Session) -> String {
    let archive =
        PathBuf::from(std::env::var_os("NANOBUG_GIT_PLUGIN_ZIP").expect("select built Git ZIP"));
    session.send(Action::InspectZip(archive)).unwrap();
    // Package inspection may compile an original guest into a fresh profile cache. Its host
    // deadline is 30 s, unlike the 20 s interactive UI wait used after installation.
    let inspection_started = Instant::now();
    let review = loop {
        let view = session.view();
        if view.review.is_some() {
            break view;
        }
        assert!(
            !view.message.starts_with(super::localized_error_prefix(
                "plugin_feedback.install_rejected"
            )),
            "{}",
            view.message
        );
        assert!(
            inspection_started.elapsed() < Duration::from_secs(40),
            "ZIP inspection did not finish: {}",
            view.message
        );
        std::thread::sleep(Duration::from_millis(30));
    }
    .review
    .clone()
    .unwrap();
    eprintln!(
        "original Git ZIP inspection: {:?}",
        inspection_started.elapsed()
    );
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
    let diagnostic = std::cell::Cell::new(false);
    let view = wait(session, |view| {
        if start.elapsed() > Duration::from_secs(2) && !diagnostic.replace(true) {
            let state = view
                .surfaces
                .get(key)
                .and_then(|surface| surface.frame.panel.as_ref());
            eprintln!(
                "pending {label}: {:?}",
                state.map(|panel| (
                    &panel.focus,
                    panel.revision,
                    panel
                        .panes
                        .iter()
                        .map(|pane| (
                            &pane.id,
                            match &pane.content {
                                Content::List { selected, rows, .. } =>
                                    format!("{selected:?}; {} rows", rows.len()),
                                Content::Text { document } =>
                                    format!("{}; {} bytes", document.id, document.text.len()),
                                _ => String::new(),
                            }
                        ))
                        .collect::<Vec<_>>()
                ))
            );
        }
        view.runtime_status
            .get(&key.namespace)
            .is_some_and(|status| status.pending == 0)
            && view
                .surfaces
                .get(key)
                .and_then(|surface| surface.frame.panel.as_ref())
                .is_some_and(|panel| {
                    if !predicate(&displayed(view, key, panel)) {
                        return false;
                    }
                    if label == "automatic-history" {
                        assert!(panel.notice.is_none(), "{label}: {:?}", panel.notice);
                    }
                    !panel.panes.iter().any(|pane| {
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
            Some(document.as_ref())
        } else {
            None
        }
    })
}

/// A real service callback must continue through compare -> diff -> shared-document binding.
#[test]
#[ignore = "requires matching runtime and NANOBUG_GIT_PLUGIN_ZIP"]
fn installed_git_local_compare_continuation_keeps_user_provenance() {
    let temp = tempfile::tempdir().unwrap();
    let project = project(temp.path(), 1);
    for args in [
        vec!["init", "-b", "main"],
        vec!["config", "user.name", "Test"],
        vec!["config", "user.email", "test@example.invalid"],
        vec!["config", "core.autocrlf", "false"],
    ] {
        git(&project.root, &args);
    }
    fs::write(project.root.join("a.txt"), "before\n").unwrap();
    git(&project.root, &["add", "."]);
    git(&project.root, &["commit", "-m", "base"]);
    fs::write(project.root.join("a.txt"), "local edit\n").unwrap();
    let session = session(&temp.path().join("profile"), false);
    session.projects(Some(1), vec![project.clone()]);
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
            timeout: Duration::from_secs(2),
        })
        .unwrap();
    super::git_plugin::panel(&session, &key, |panel| {
        panel.panes.iter().any(|pane| {
            pane.id == "history"
                && matches!(&pane.content,Content::List{rows,..} if !rows.is_empty())
        })
    });
    action(
        &session,
        &key,
        "local",
        "menu",
        json!({"id":"refs/heads/main"}),
    );
    let view = super::git_plugin::panel(&session, &key, |panel| panel.context_menu.is_some());
    let menu = view.surfaces[&key]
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
        .find(|entry| entry.id == "root:work-diff")
        .unwrap();
    let nanobug_plugin_sdk::panel::MenuKind::Action {
        action: command,
        argument,
    } = &entry.kind
    else {
        panic!("work comparison action")
    };
    action(
        &session,
        &key,
        "@menu",
        command,
        menu.action_argument(argument, Some(&entry.id)),
    );
    let view = wait(&session, |view| {
        view.surfaces
            .get(&key)
            .and_then(|surface| surface.frame.panel.as_ref())
            .is_some_and(|panel| {
                document(panel, "new")
                    .is_some_and(|document| document.binding.is_some() && !document.read_only)
            })
    });
    let handle = document(view.surfaces[&key].frame.panel.as_ref().unwrap(), "new")
        .unwrap()
        .binding
        .unwrap();
    assert!(view.document_bindings.contains_key(&handle));
    assert_eq!(
        fs::read_to_string(project.root.join("a.txt")).unwrap(),
        "local edit\n"
    );
    assert_eq!(
        view.runtime_status[&key.namespace].errors, 0,
        "{:?}",
        view.logs
    );
}

/// Disk hints defer native reads; the next menu action completes one authorized refresh chain.
#[test]
#[ignore = "requires matching runtime and NANOBUG_GIT_PLUGIN_ZIP"]
fn installed_git_file_invalidation_waits_for_authorized_refresh() {
    let temp = tempfile::tempdir().unwrap();
    let project = project(temp.path(), 1);
    git(&project.root, &["init", "-b", "main"]);
    git(&project.root, &["config", "user.name", "Invalidation Test"]);
    git(
        &project.root,
        &["config", "user.email", "invalidation@example.invalid"],
    );
    fs::write(project.root.join("a.txt"), "base\n").unwrap();
    git(&project.root, &["add", "."]);
    git(&project.root, &["commit", "-m", "base"]);
    let head = git(&project.root, &["rev-parse", "HEAD"]);
    let session = session(&temp.path().join("profile"), false);
    session.projects(Some(1), vec![project.clone()]);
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
            timeout: Duration::from_secs(2),
        })
        .unwrap();
    let opened = measured_panel(
        &session,
        &key,
        "automatic-history",
        Instant::now(),
        |panel| {
            panel.panes.iter().any(|pane| {
                pane.id == "history"
                    && matches!(&pane.content,
            Content::List { rows, .. } if !rows.is_empty())
            })
        },
    );
    let revision = opened.surfaces[&key].revision;
    session
        .send(Action::SetDraft(key.clone(), "keep my draft".into()))
        .unwrap();
    fs::write(project.root.join("new.txt"), "changed on disk\n").unwrap();
    let (reply, answer) = async_channel::bounded(1);
    session
        .send(Action::Invoke {
            key: key.clone(),
            event: PluginEvent::FilesChanged {
                batch: nanobug_plugin_sdk::files::Batch {
                    sequence: 1,
                    rescan: true,
                    changes: vec![],
                },
            },
            reply: Some(reply),
            timeout: Duration::from_secs(2),
        })
        .unwrap();
    answer.recv_blocking().unwrap().unwrap();
    // The invocation can reply before the supervisor publishes its new frame.
    // A refresh sent against the idle pre-invalidation frame is correctly rejected.
    let view = wait(&session, |view| {
        view.surfaces[&key].revision > revision && view.runtime_status[&key.namespace].pending == 0
    });
    assert_eq!(view.surfaces[&key].draft, "keep my draft");
    assert!(
        view.surfaces[&key]
            .frame
            .panel
            .as_ref()
            .unwrap()
            .notice
            .is_none(),
        "passive invalidation tried to execute a native tool: {:?}",
        view.surfaces[&key].frame.panel.as_ref().unwrap().notice
    );
    // Opening the reference menu issues its own eligibility query. Explicitly refresh
    // the working tree first, then verify the menu is bound to the refreshed state.
    action(&session, &key, "local", "refresh", Value::Null);
    measured_panel(
        &session,
        &key,
        "refresh-after-invalidation",
        Instant::now(),
        |panel| {
            panel.panes.iter().any(|pane| {
                pane.id == "work-files"
                    && matches!(&pane.content,
            Content::List {rows,..} if rows.iter().any(|row|row.id=="unstaged:new.txt"))
            })
        },
    );
    action(
        &session,
        &key,
        "local",
        "menu",
        json!({"id":"refs/heads/main"}),
    );
    let view = measured_panel(
        &session,
        &key,
        "menu-after-invalidation",
        Instant::now(),
        |panel| {
            panel.context_menu.is_some() && panel.panes.iter().any(|pane| pane.id == "work-files"
            && matches!(&pane.content, Content::List { rows, .. } if rows.iter().any(|row| row.id == "unstaged:new.txt")))
        },
    );
    let surface = &view.surfaces[&key];
    let panel = surface.frame.panel.as_ref().unwrap();
    assert!(
        panel.notice.is_none(),
        "authorized continuation failed: {:?}",
        panel.notice
    );
    assert_eq!(surface.draft, "keep my draft");
    assert_eq!(git(&project.root, &["rev-parse", "HEAD"]), head);
}

/// Entry, cursor reads and inward/outward navigation must work through the real host service gate.
#[test]
#[ignore = "requires matching runtime and NANOBUG_GIT_PLUGIN_ZIP"]
fn installed_git_working_flow_automatically_previews_files() {
    let temp = tempfile::tempdir().unwrap();
    let project = project(temp.path(), 1);
    git(&project.root, &["init", "-b", "main"]);
    git(&project.root, &["config", "user.name", "Working flow test"]);
    git(
        &project.root,
        &["config", "user.email", "working@example.invalid"],
    );
    git(&project.root, &["config", "core.autocrlf", "false"]);
    for path in ["a.txt", "b.txt"] {
        fs::write(project.root.join(path), "before\n").unwrap();
    }
    git(&project.root, &["add", "."]);
    git(&project.root, &["commit", "-m", "base"]);
    fs::write(project.root.join("a.txt"), "after a\n").unwrap();
    fs::write(project.root.join("b.txt"), "after b\n").unwrap();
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
    measured_panel(&session, &key, "working-ready", Instant::now(), |panel| {
        panel.panes.iter().any(|pane| {
            pane.id == "history"
                && matches!(&pane.content,
            Content::List { rows, .. } if !rows.is_empty())
        })
    });
    action(
        &session,
        &key,
        "local",
        "section",
        json!({"section":"commit"}),
    );
    let first = measured_panel(&session, &key, "working-first", Instant::now(), |panel| {
        panel.focus.as_deref() == Some("work-files")
            && document(panel, "new").is_some_and(|doc| doc.text == "after a\n")
    });
    // The native keyboard queues the final cursor change and a gesture on that
    // same row together. A separate send can race the preview's first repaint.
    let surface = &first.surfaces[&key];
    let panel = surface.frame.panel.as_ref().unwrap();
    let pane = panel
        .panes
        .iter()
        .find(|pane| pane.id == "work-files")
        .unwrap();
    assert!(nanobug::plugins::session::checkbox_cursor_callback(
        pane, "select"
    ));
    let gesture = |name: &str| Action::PanelAction {
        origin: nanobug::plugins::session::PanelOrigin::UserInput,
        key: key.clone(),
        generation: surface.generation,
        surface_revision: surface.revision,
        panel_id: panel.id.clone(),
        panel_revision: panel.revision,
        menu: None,
        checkbox: if name == "check-file" {
            surface.displayed_checkbox()
        } else {
            None
        },
        pane: pane.id.clone(),
        action: name.into(),
        argument: json!({
            "id": "unstaged:b.txt", "selected": "unstaged:b.txt",
            "pane": pane.id, "focus": panel.focus, "focus_revision": panel.focus_revision,
            "rows_revision": panel.list_snapshots[&pane.id].revision
        }),
    };
    let checking = Instant::now();
    session
        .send_after_selection(Box::new(gesture("select")), gesture("check-file"))
        .unwrap();
    let checked = wait(&session, |view| {
        view.surfaces.get(&key).and_then(|surface| surface.frame.panel.as_ref())
        .is_some_and(|panel| panel.panes.iter().any(|pane| pane.id == "work-files" && matches!(&pane.content,
            Content::List { rows, .. } if rows.iter().enumerate().any(|(index, row)| row.id == "unstaged:b.txt"
                && panel.row(&pane.id, index, row).checkbox == Some(nanobug_plugin_sdk::panel::CheckState::Checked)))))
    });
    eprintln!(
        "git-loading checkbox-during-preview: wall_ms={:.2}, pending={}",
        checking.elapsed().as_secs_f64() * 1000.,
        checked.runtime_status[&key.namespace].pending
    );
    assert!(
        checked.runtime_status[&key.namespace].pending > 0,
        "checkbox feedback must not wait for the pending file preview"
    );
    measured_panel(&session, &key, "working-next", Instant::now(), |panel| {
        panel.focus.as_deref() == Some("work-files")
            && document(panel, "new").is_some_and(|doc| doc.text == "after b\n")
    });
    action(
        &session,
        &key,
        "work-files",
        "check-directory",
        json!({"id":"unstaged:b.txt"}),
    );
    measured_panel(
        &session,
        &key,
        "working-directory-selection",
        Instant::now(),
        |panel| {
            panel.panes.iter().any(|pane| pane.id == "work-files" && matches!(&pane.content,
            Content::List { rows, .. } if rows.iter().enumerate().filter(|(index, row)| row.expanded.is_none() && panel.row(&pane.id, *index, row).checkbox == Some(nanobug_plugin_sdk::panel::CheckState::Checked)).count() == 2))
        },
    );
    // Once the preview is loaded, s must publish only selection state, with no helper round trip.
    for checked in [false, true, false, true] {
        let service_requests = session.view().runtime_status[&key.namespace].service_requests;
        let started = Instant::now();
        action(
            &session,
            &key,
            "work-files",
            "check-file",
            json!({"id":"unstaged:b.txt"}),
        );
        let view = measured_panel(&session, &key, "working-checkbox", started, |panel| {
            document(panel, "new").is_some_and(|doc| doc.text == "after b\n")
                && panel.panes.iter().any(|pane| pane.id == "work-files" && matches!(&pane.content,
                    Content::List { rows, .. } if rows.iter().enumerate().any(|(index, row)| row.id == "unstaged:b.txt"
                        && (panel.row(&pane.id, index, row).checkbox == Some(nanobug_plugin_sdk::panel::CheckState::Checked)) == checked)))
        });
        assert_eq!(
            view.runtime_status[&key.namespace].service_requests, service_requests,
            "checkbox-only input must not run Git or reload the comparison"
        );
    }
    action(
        &session,
        &key,
        "work-files",
        "open-working-file",
        json!({"id":"unstaged:b.txt"}),
    );
    measured_panel(&session, &key, "working-enter", Instant::now(), |panel| {
        panel.focus.as_deref() == Some("new")
            && document(panel, "new").is_some_and(|doc| doc.text == "after b\n")
    });
    action(&session, &key, "@panel", "escape", json!({"focus":"new"}));
    measured_panel(
        &session,
        &key,
        "working-back-files",
        Instant::now(),
        |panel| panel.focus.as_deref() == Some("work-files"),
    );
    action(
        &session,
        &key,
        "@panel",
        "escape",
        json!({"focus":"work-files"}),
    );
    measured_panel(
        &session,
        &key,
        "working-back-draft",
        Instant::now(),
        |panel| panel.focus.as_deref() == Some("commit"),
    );
    action(&session, &key, "commit", "enter-work-files", Value::Null);
    measured_panel(
        &session,
        &key,
        "working-draft-enter",
        Instant::now(),
        |panel| panel.focus.as_deref() == Some("work-files"),
    );
    let state = session.view();
    let frame = state.surfaces[&key].frame.panel.as_ref().unwrap();
    assert!(frame.validated_action("work-files", "stage-file"));
    action(
        &session,
        &key,
        "work-files",
        "stage-file",
        json!({"id":"unstaged:b.txt"}),
    );
    measured_panel(&session, &key, "working-stage", Instant::now(), |panel| {
        document(panel, "new").is_some_and(|doc| doc.text == "after a\n")
            && panel.panes.iter().any(|pane| {
                pane.id == "work-files"
                    && matches!(&pane.content,
                Content::List { rows, .. } if rows.iter().any(|row| row.id == "staged:b.txt"))
            })
    });
    assert_eq!(
        git(&project.root, &["diff", "--cached", "--name-only"]),
        "b.txt"
    );
    assert_eq!(git(&project.root, &["diff", "--name-only"]), "a.txt");
}

/// Deleting a file must replace the previous preview and keep Enter/Escape callbacks usable.
#[test]
#[ignore = "requires matching runtime and NANOBUG_GIT_PLUGIN_ZIP"]
fn installed_git_deleted_file_preview_and_enter_remain_responsive() {
    let temp = tempfile::tempdir().unwrap();
    let project = project(temp.path(), 1);
    git(&project.root, &["init", "-b", "main"]);
    git(&project.root, &["config", "user.name", "Deletion test"]);
    git(
        &project.root,
        &["config", "user.email", "deletion@example.invalid"],
    );
    git(&project.root, &["config", "core.autocrlf", "false"]);
    let deleted = (0..2_000)
        .map(|line| format!("fn line_{line}() {{}}\n"))
        .collect::<String>();
    fs::write(project.root.join("a.txt"), "before\n").unwrap();
    fs::write(project.root.join("deleted.rs"), &deleted).unwrap();
    for index in 0..350 {
        let directory = project.root.join(format!(
            "src/grid/windows/feature-{}/components",
            index % 30
        ));
        fs::create_dir_all(&directory).unwrap();
        fs::write(directory.join(format!("module-{index}.rs")), "before\n").unwrap();
    }
    git(&project.root, &["add", "."]);
    git(&project.root, &["commit", "-m", "base"]);
    fs::write(project.root.join("a.txt"), "after\n").unwrap();
    fs::remove_file(project.root.join("deleted.rs")).unwrap();
    for index in 0..350 {
        fs::write(
            project.root.join(format!(
                "src/grid/windows/feature-{}/components/module-{index}.rs",
                index % 30
            )),
            "after\n",
        )
        .unwrap();
    }
    git(&project.root, &["commit", "-am", "delete file"]);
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
    measured_panel(
        &session,
        &key,
        "automatic-history",
        Instant::now(),
        |panel| {
            panel.panes.iter().any(|pane| {
                pane.id == "history"
                    && matches!(&pane.content,
            Content::List { rows, .. } if rows.first().is_some_and(|row| row.id == head))
            })
        },
    );
    action(&session, &key, "history", "open-commit", json!({"id":head}));
    measured_panel(&session, &key, "before-deletion", Instant::now(), |panel| {
        document(panel, "new").is_some_and(|doc| doc.text == "after\n")
    });
    action(
        &session,
        &key,
        "files",
        "select",
        json!({"id":"deleted.rs"}),
    );
    let view = measured_panel(&session, &key, "deleted-preview", Instant::now(), |panel| {
        panel.focus.as_deref() == Some("files")
            && document(panel, "new")
                .is_some_and(|doc| doc.path.as_deref() == Some("deleted.rs") && doc.text.is_empty())
            && document(panel, "old").is_some_and(|doc| doc.text == deleted)
    });
    let requests_before = view.runtime_status[&key.namespace].service_requests;
    action(
        &session,
        &key,
        "files",
        "open-file",
        json!({"id":"deleted.rs"}),
    );
    let entered = measured_panel(&session, &key, "deleted-enter", Instant::now(), |panel| {
        panel.focus.as_deref() == Some("new")
            && document(panel, "old").is_some_and(|doc| doc.text == deleted)
    });
    assert_eq!(
        entered.runtime_status[&key.namespace].service_requests,
        requests_before
    );
    action(&session, &key, "@panel", "escape", json!({"focus":"new"}));
    measured_panel(&session, &key, "deleted-escape", Instant::now(), |panel| {
        panel.focus.as_deref() == Some("files")
    });
    action(&session, &key, "files", "select", json!({"id":"a.txt"}));
    measured_panel(&session, &key, "after-deletion", Instant::now(), |panel| {
        document(panel, "new").is_some_and(|doc| doc.text == "after\n")
    });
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
    let sparse_lines = std::env::var("NANOBUG_GIT_DIFF_LINES")
        .ok()
        .and_then(|value| value.parse::<usize>().ok())
        .unwrap_or(20_000);
    let before: String = (0..sparse_lines)
        .map(|line| format!("let x{line}=0;//中\n"))
        .collect();
    let after = before.replace("let x375=0;//中", "let x375=1;//文");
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
    let panel = &displayed(
        &view,
        &key,
        view.surfaces[&key].frame.panel.as_ref().unwrap(),
    );
    for pane in ["new", "old"] {
        let document = document(panel, pane).unwrap();
        assert_eq!(document.path.as_deref(), Some("large.rs"));
        assert_eq!(document.text.lines().count(), sparse_lines);
        assert!(document.read_only);
        assert_eq!(
            (0..document.presentation.row_count())
                .map(|i| document.presentation.row_at(i))
                .collect::<Vec<_>>(),
            (0..sparse_lines).map(Some).collect::<Vec<_>>()
        );
        assert!(
            document
                .presentation
                .marks
                .iter()
                .any(|mark| mark.start == 375 && mark.end == 376)
        );
    }

    let requests_before = view.runtime_status[&key.namespace].service_requests;
    let start = Instant::now();
    action(
        &session,
        &key,
        "files",
        "open-file",
        json!({"id":"large.rs"}),
    );
    let entered = measured_panel(&session, &key, "cached-first-file-enter", start, |panel| {
        panel.focus.as_deref() == Some("new")
            && document(panel, "new").is_some_and(|document| document.text == after)
    });
    assert_eq!(
        entered.runtime_status[&key.namespace].service_requests, requests_before,
        "Enter on the loaded immutable preview must not invoke the helper again"
    );
    let start = Instant::now();
    action(&session, &key, "@panel", "escape", json!({"focus":"new"}));
    measured_panel(&session, &key, "first-diff-back-to-files", start, |panel| {
        panel.focus.as_deref() == Some("files")
            && panel.panes.iter().any(|pane| {
                pane.id == "files"
                    && matches!(&pane.content, Content::List { selected, .. }
                    if selected.as_deref() == Some("large.rs"))
            })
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
    let panel = &displayed(
        &view,
        &key,
        view.surfaces[&key].frame.panel.as_ref().unwrap(),
    );
    for pane in ["new", "old"] {
        let document = document(panel, pane).unwrap();
        assert_eq!(document.path.as_deref(), Some("max.rs"));
        assert_eq!(document.text.len(), 820_000);
        assert_eq!(document.text.lines().count(), 20_000);
        assert!(document.read_only);
        assert_eq!(
            (0..document.presentation.row_count())
                .map(|i| document.presentation.row_at(i))
                .collect::<Vec<_>>(),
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
    let requests_before = view.runtime_status[&key.namespace].service_requests;
    let start = Instant::now();
    action(&session, &key, "files", "open-file", json!({"id":"max.rs"}));
    let entered = measured_panel(&session, &key, "cached-maximum-enter", start, |panel| {
        panel.focus.as_deref() == Some("new")
            && document(panel, "new").is_some_and(|document| document.id == maximum_document_id)
    });
    assert_eq!(
        entered.runtime_status[&key.namespace].service_requests, requests_before,
        "Entering the selected large preview must publish focus without another helper result"
    );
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
            && panel.panes.iter().any(|pane| {
                pane.id == "files"
                    && matches!(&pane.content, Content::List { selected, .. }
                    if selected.as_deref() == Some("max.rs"))
            })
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
    action(&session, &key, "files", "select", json!({"id":"small.rs"}));
    measured_panel(&session, &key, "small-diff-after-large", start, |panel| {
        panel.focus.as_deref() == Some("files")
            && document(panel, "new").is_some_and(|document| {
                document.path.as_deref() == Some("small.rs")
                    && document.text == "new small\nsecond line\n"
            })
            && document(panel, "old").is_some_and(|document| document.text == "old small\n")
    });
    action(
        &session,
        &key,
        "files",
        "open-file",
        json!({"id":"small.rs"}),
    );
    super::git_plugin::panel(&session, &key, |panel| {
        panel.focus.as_deref() == Some("new")
    });
    // The native pane supplies its actual owner on Escape, including the old comparison side.
    let start = Instant::now();
    action(&session, &key, "@panel", "escape", json!({"focus":"old"}));
    measured_panel(&session, &key, "old-diff-back-to-files", start, |panel| {
        panel.focus.as_deref() == Some("files")
            && panel.panes.iter().any(|pane| {
                pane.id == "files"
                    && matches!(&pane.content, Content::List { selected, .. }
                    if selected.as_deref() == Some("small.rs"))
            })
            && document(panel, "new")
                .is_some_and(|document| document.path.as_deref() == Some("small.rs"))
    });
    assert_eq!(git(&project.root, &["rev-parse", "HEAD"]), head);
    assert_eq!(git(&project.root, &["status", "--porcelain"]), "");
}
