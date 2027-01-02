//! Workspace seam tests with controlled external adapters and real filesystem operations.

use super::*;
use crate::grid::workspace::native_test;
use anyhow::{Result, ensure};
use nanobug::plugins::session::Options;
use std::{fs, time::Instant};

#[test]
#[ignore = "requires Windows DirectWrite and DirectX"]
fn native_file_sync_project_root_handoff_preserves_history_and_save_target() -> Result<()> {
    use nanobug::file_history::{HistorySource, HistoryStore};
    let temporary = tempfile::tempdir()?;
    let before = temporary.path().join("before");
    let after = temporary.path().join("after");
    fs::create_dir(&before)?;
    let path = before.join("tracked.txt");
    fs::write(&path, "base")?;
    let store = std::sync::Arc::new(HistoryStore::open(temporary.path().join("history"))?);
    let original = store
        .capture(&before, &path, b"base", HistorySource::Baseline, None)?
        .unwrap();
    let retained = store.clone();
    let options = Options::take(&mut vec!["--no-plugins".into()], temporary.path())?;
    native_test::run_async(
        path,
        options,
        move |workspace| {
            workspace.file_history.store = Some(retained.clone());
            workspace
                .projects
                .active_mut()
                .attach_file_history(retained)
                .into_iter()
                .for_each(|baseline| baseline.persist());
        },
        async move |handle, app| {
            let deadline = Instant::now() + Duration::from_secs(5);
            loop {
                if app.update(|app| {
                    handle.update(app, |workspace, _, _| workspace.file_changes.sequence > 0)
                })? {
                    break;
                }
                ensure!(
                    Instant::now() < deadline,
                    "initial root observation missing"
                );
                app.background_executor()
                    .timer(Duration::from_millis(20))
                    .await;
            }
            fs::rename(&before, &after)?;
            let deadline = Instant::now() + Duration::from_secs(8);
            loop {
                let moved = app.update(|app| {
                    handle.update(app, |workspace, _, _| {
                        let project = workspace.projects.active();
                        normalized_path(&project.root) == normalized_path(&after)
                            && project
                                .editor
                                .vim()
                                .doc
                                .path
                                .as_deref()
                                .map(normalized_path)
                                == Some(normalized_path(&after.join("tracked.txt")))
                    })
                })?;
                if moved {
                    break;
                }
                ensure!(
                    Instant::now() < deadline,
                    "history-approved root did not reach the native workspace"
                );
                app.background_executor()
                    .timer(Duration::from_millis(20))
                    .await;
            }
            app.update(|app| {
                handle.update(app, |workspace, _, _| {
                    workspace.projects.active_mut().editor.edit(|vim, _| {
                        vim.doc.replace(0..4, "saved", true);
                        vim.doc.save(None).unwrap();
                        Action::None
                    });
                })
            })?;
            let moved = after.join("tracked.txt");
            ensure!(fs::read_to_string(&moved)? == "saved" && !before.exists());
            let entries = store.list_file(&after, &moved)?;
            ensure!(entries[0].file_id == original.file_id && store.read(&original)? == b"base");
            Ok(())
        },
    )
}

#[test]
#[ignore = "requires Windows DirectWrite and DirectX"]
fn native_file_sync_checktime_continues_after_keeping_the_first_conflict() -> Result<()> {
    use crate::grid::windows::native_panel::Effect;
    use nanobug::commands::{Call, Source, Status};
    use serde_json::json;
    let temporary = tempfile::tempdir()?;
    let first = temporary.path().join("first.txt");
    let second = temporary.path().join("second.txt");
    fs::write(&first, "first base")?;
    fs::write(&second, "second base")?;
    let next = second.clone();
    let options = Options::take(&mut vec!["--no-plugins".into()], temporary.path())?;
    native_test::run_async(
        first.clone(),
        options,
        move |workspace| {
            let project = workspace.projects.active_mut();
            project.editor.edit(|vim, _| {
                vim.doc.replace(0..10, "first draft", true);
                Action::None
            });
            let number = project.list_unloaded_file(next, None);
            assert!(project.select_session_buffer(number, 0.));
            project.editor.edit(|vim, _| {
                vim.doc.replace(0..11, "second draft", true);
                Action::None
            });
        },
        async move |handle, app| {
            fs::write(&first, "first external")?;
            fs::write(&second, "second external")?;
            app.update(|app| {
                handle.update(app, |workspace, window, cx| {
                    workspace.execute_ex_input("checktime", "test", 1, false, window, cx)
                })
            })?;
            let mut previous = None;
            for expected in ["first draft", "second draft"] {
                let deadline = Instant::now() + Duration::from_secs(5);
                loop {
                    let ready = app.update(|app| {
                        handle.update(app, |workspace, _, _| {
                            workspace
                                .file_changes
                                .conflict
                                .as_ref()
                                .is_some_and(|session| {
                                    serde_json::to_string(session.window.panel.frame())
                                        .unwrap()
                                        .contains(expected)
                                })
                        })
                    })?;
                    if ready {
                        break;
                    }
                    ensure!(
                        Instant::now() < deadline,
                        "checktime queue did not reach {expected}"
                    );
                    app.background_executor()
                        .timer(Duration::from_millis(20))
                        .await;
                }
                previous = Some(app.update(|app| {
                    handle.update(app, |workspace, window, cx| -> Result<_> {
                        let gesture = Call::user(Source::Menu);
                        let captured = workspace.command_registry().capture(
                            "file.keep",
                            &json!({}),
                            &gesture,
                            workspace,
                        )?;
                        if let Some(stale) = previous.take() {
                            let outcome = workspace.execute_command(
                                "file.keep",
                                json!({}),
                                stale,
                                window,
                                cx,
                            );
                            ensure!(
                                outcome.status() == Status::Unavailable,
                                "previous response applied to next conflict"
                            );
                            for call in [gesture.macro_playback(), gesture.held()] {
                                let outcome = workspace.execute_command(
                                    "file.reload",
                                    json!({}),
                                    call,
                                    window,
                                    cx,
                                );
                                ensure!(matches!(
                                    outcome.status(),
                                    Status::Unavailable | Status::Denied
                                ));
                            }
                        }
                        workspace
                            .file_changes
                            .conflict
                            .as_mut()
                            .unwrap()
                            .window
                            .pending
                            .push(Effect::Action {
                                pane: "conflict-actions".into(),
                                action: "keep".into(),
                                argument: serde_json::Value::Null,
                            });
                        workspace.flush_file_conflict_actions(window, cx);
                        Ok(captured)
                    })
                })??);
            }
            Ok(())
        },
    )
}

/// A tracked closed file remains observed by its active project without waiting for draft checkpoints.
#[test]
#[ignore = "requires Windows DirectWrite and DirectX"]
fn native_file_sync_archives_tracked_closed_files_through_shared_observation() -> Result<()> {
    use nanobug::file_history::{HistorySource, HistoryStore};
    let temporary = tempfile::tempdir()?;
    let root = temporary.path().join("project");
    fs::create_dir(&root)?;
    let open = root.join("open.txt");
    let tracked = root.join("closed.txt");
    fs::write(&open, "open")?;
    fs::write(&tracked, "baseline")?;
    let store = std::sync::Arc::new(HistoryStore::open(temporary.path().join("history"))?);
    store.capture(&root, &tracked, b"baseline", HistorySource::Baseline, None)?;
    let retained = store.clone();
    let options = Options::take(&mut vec!["--no-plugins".into()], temporary.path())?;
    native_test::run_async(
        open,
        options,
        move |workspace| workspace.file_history.store = Some(retained),
        async move |_handle, app| {
            fs::write(&tracked, "external revision")?;
            let deadline = Instant::now() + Duration::from_secs(5);
            loop {
                let entries = store.list_file(&root, &tracked)?;
                if entries
                    .first()
                    .is_some_and(|entry| entry.source == HistorySource::ExternalChange)
                {
                    ensure!(store.read(&entries[0])? == b"external revision");
                    break;
                }
                ensure!(
                    Instant::now() < deadline,
                    "tracked closed file waited for the old 30-second disk poll"
                );
                app.background_executor()
                    .timer(Duration::from_millis(20))
                    .await;
            }
            Ok(())
        },
    )
}

/// A passive dirty conflict opens only on command and rejects a decision after newer local input.
#[test]
#[ignore = "requires Windows DirectWrite and DirectX"]
fn native_file_sync_dirty_conflict_is_reopenable_and_rejects_stale_choice() -> Result<()> {
    use crate::grid::windows::native_panel::Effect;
    let temporary = tempfile::tempdir()?;
    let path = temporary.path().join("draft.txt");
    fs::write(&path, "base\n")?;
    let options = Options::take(&mut vec!["--no-plugins".into()], temporary.path())?;
    native_test::run_async(
        path.clone(),
        options,
        |workspace| {
            workspace.projects.active_mut().editor.edit(|vim, _| {
                vim.doc.replace(0..4, "draft", true);
                Action::None
            });
        },
        async move |handle, app| {
            fs::write(&path, "disk\n")?;
            let deadline = Instant::now() + Duration::from_secs(5);
            loop {
                let observed = app.update(|app| {
                    handle.update(app, |workspace, _, _| {
                        let doc = &workspace.projects.active().editor.vim().doc;
                        doc.has_disk_conflict()
                            && doc.text == "draft\n"
                            && workspace.file_changes.conflict.is_none()
                    })
                })?;
                if observed {
                    break;
                }
                ensure!(
                    Instant::now() < deadline,
                    "dirty conflict not retained passively"
                );
                app.background_executor()
                    .timer(Duration::from_millis(20))
                    .await;
            }
            for attempt in 0..2 {
                app.update(|app| {
                    handle.update(app, |workspace, window, cx| {
                        workspace.execute_ex_input(
                            "checktime",
                            "file-sync-test",
                            1,
                            false,
                            window,
                            cx,
                        );
                    })
                })?;
                let deadline = Instant::now() + Duration::from_secs(5);
                loop {
                    let open = app.update(|app| {
                        handle.update(app, |workspace, _, _| {
                            workspace.file_changes.conflict.is_some()
                                && workspace.plugin_surface_area().is_some()
                        })
                    })?;
                    if open {
                        break;
                    }
                    ensure!(
                        Instant::now() < deadline,
                        "explicit comparison did not open"
                    );
                    app.background_executor()
                        .timer(Duration::from_millis(20))
                        .await;
                }
                app.update(|app| {
                    handle.update(app, |workspace, window, cx| -> Result<()> {
                        if attempt == 0 {
                            workspace.projects.active_mut().editor.edit(|vim, _| {
                                vim.doc.replace(0..5, "new draft", true);
                                Action::None
                            });
                        }
                        workspace
                            .file_changes
                            .conflict
                            .as_mut()
                            .unwrap()
                            .window
                            .pending
                            .push(Effect::Action {
                                pane: "conflict-actions".into(),
                                action: "reload".into(),
                                argument: serde_json::Value::Null,
                            });
                        workspace.flush_file_conflict_actions(window, cx);
                        let doc = &workspace.projects.active().editor.vim().doc;
                        if attempt == 0 {
                            ensure!(
                                doc.text == "new draft\n"
                                    && doc.modified()
                                    && workspace.file_changes.conflict.is_some(),
                                "stale decision discarded new input"
                            );
                            workspace
                                .file_changes
                                .conflict
                                .as_mut()
                                .unwrap()
                                .window
                                .pending
                                .push(Effect::Close);
                            workspace.flush_file_conflict_actions(window, cx);
                        } else {
                            ensure!(
                                doc.text == "disk\n"
                                    && !doc.modified()
                                    && workspace.file_changes.conflict.is_none(),
                                "fresh reload not accepted"
                            );
                        }
                        Ok(())
                    })
                })??;
            }
            Ok(())
        },
    )
}

#[test]
#[ignore = "requires Windows DirectWrite and DirectX"]
fn native_file_sync_rename_preserves_drafts_but_not_a_reloaded_buffer_number() -> Result<()> {
    use nanobug::filesystem::changes::{FileIdentity, VerifiedMove};
    let temp = tempfile::tempdir()?;
    let kept = temp.path().join("kept.txt");
    let stale = temp.path().join("stale.txt");
    fs::write(&kept, "before")?;
    fs::write(&stale, "old")?;
    let options = Options::take(&mut vec!["--no-plugins".into()], temp.path())?;
    native_test::run_async(
        kept.clone(),
        options,
        |_| {},
        async move |handle, app| {
            handle.update(app, |ws, window, cx| -> Result<()> {
                let number = ws
                    .projects
                    .active_mut()
                    .comparison_document(&stale)?
                    .buffer_number();
                let targets = ws.file_change_targets();
                let previous = targets.iter().find(|t| t.number == number).unwrap().opening;
                let mut batch = ChangeBatch {
                    sequence: ws.file_changes.sequence + 1,
                    ..Default::default()
                };
                for path in [&kept, &stale] {
                    let old = FileIdentity::at(path);
                    let moved = path.with_extension("moved");
                    fs::rename(path, &moved)?;
                    ensure!(old.is_some() && old == FileIdentity::at(&moved));
                    batch.moves.push(VerifiedMove {
                        from: normalized_path(path),
                        to: normalized_path(&moved),
                    });
                }
                let project = ws.projects.active_mut();
                project.editor.edit(|vim, _| {
                    vim.doc.replace(0..6, "draft", true);
                    Action::None
                });
                ensure!(project.unload_session_buffer(number, 0.));
                fs::write(&stale, "replacement")?;
                project.load_detached_buffer(number)?;
                ensure!(project.session_buffer(number).unwrap().vim.doc.opening != previous);
                let sequence = batch.sequence;
                ws.publish_file_changes(
                    Publication {
                        targets,
                        captures: Arc::default(),
                        batch,
                        approved_roots: Vec::new(),
                    },
                    window,
                    cx,
                );
                ensure!(
                    ws.file_changes.sequence == sequence && ws.file_changes.publication.is_none()
                );
                let project = ws.projects.active();
                let draft = &project.editor.vim().doc;
                ensure!(
                    draft.text == "draft"
                        && draft.modified()
                        && draft.path.as_deref().map(normalized_path)
                            == Some(normalized_path(&kept.with_extension("moved")))
                );
                let replacement = &project.session_buffer(number).unwrap().vim.doc;
                ensure!(
                    replacement.text == "replacement"
                        && replacement.path.as_deref().map(normalized_path)
                            == Some(normalized_path(&stale)),
                    "old move reached a reloaded buffer"
                );
                Ok(())
            })?
        },
    )
}

/// A proven native rename retains the buffer and makes its next save target the new path.
#[test]
#[ignore = "requires Windows DirectWrite and DirectX"]
fn native_file_sync_reliable_rename_preserves_buffer_and_save_target() -> Result<()> {
    let temporary = tempfile::tempdir()?;
    let from = temporary.path().join("before.txt");
    let to = temporary.path().join("after.txt");
    fs::write(&from, "retained content\n")?;
    let options = Options::take(&mut vec!["--no-plugins".into()], temporary.path())?;
    native_test::run_async(
        from.clone(),
        options,
        |_| {},
        async move |handle, app| {
            let deadline = Instant::now() + Duration::from_secs(5);
            let number = loop {
                let ready = app.update(|app| {
                    handle.update(app, |workspace, _, _| {
                        (workspace.file_changes.sequence > 0)
                            .then(|| workspace.projects.active().editor.vim().doc.buffer_number())
                    })
                })?;
                if let Some(number) = ready {
                    break number;
                }
                ensure!(
                    Instant::now() < deadline,
                    "initial observer baseline unavailable"
                );
                app.background_executor()
                    .timer(Duration::from_millis(20))
                    .await;
            };
            fs::rename(&from, &to)?;
            let destination = to.canonicalize()?;
            let deadline = Instant::now() + Duration::from_secs(5);
            loop {
                let moved = app.update(|app| {
                    handle.update(app, |workspace, _, _| {
                        let document = &workspace.projects.active().editor.vim().doc;
                        document.path.as_ref() == Some(&destination)
                            && document.buffer_number() == number
                            && document.text == "retained content\n"
                    })
                })?;
                if moved {
                    break;
                }
                ensure!(
                    Instant::now() < deadline,
                    "reliable rename did not retarget the existing document"
                );
                app.background_executor()
                    .timer(Duration::from_millis(20))
                    .await;
            }
            app.update(|app| {
                handle.update(app, |workspace, _, _| {
                    let project = workspace.projects.active_mut();
                    project
                        .editor
                        .edit_buffer(project.editor.active_index(), |vim, _| {
                            vim.doc.save(None).expect("save after verified rename");
                            Action::None
                        });
                })
            })?;
            ensure!(!from.exists() && fs::read_to_string(&to)? == "retained content\n");
            Ok(())
        },
    )
}

/// Saving a new file publishes its committed effect even when no OS notification can arrive.
#[test]
#[ignore = "requires Windows DirectWrite and DirectX"]
fn native_file_sync_internal_save_without_native_notifications() -> Result<()> {
    let temporary = tempfile::tempdir()?;
    let root = temporary.path().join("internal");
    fs::create_dir(&root)?;
    let options = Options::take(&mut vec!["--no-plugins".into()], temporary.path())?;
    native_test::run_async(
        root,
        options,
        |workspace| {
            workspace.file_changes.options.native_notifications = false;
            workspace.file_changes.options.poll_interval = Duration::from_secs(60);
        },
        async move |handle, app| {
            let deadline = Instant::now() + Duration::from_secs(5);
            loop {
                let initialized = app.update(|app| {
                    handle.update(app, |workspace, _, _| workspace.file_changes.sequence > 0)
                })?;
                if initialized {
                    break;
                }
                ensure!(
                    Instant::now() < deadline,
                    "initial observer baseline unavailable"
                );
                app.background_executor()
                    .timer(Duration::from_millis(20))
                    .await;
            }
            app.update(|app| {
                handle.update(app, |workspace, window, cx| {
                    workspace.run_vim(
                        |vim, register| {
                            vim.text("icommitted contents", register);
                            vim.key("Escape", register)
                        },
                        window,
                        cx,
                    );
                    workspace.execute_ex_input(
                        "write committed.txt",
                        "file-sync-test",
                        1,
                        false,
                        window,
                        cx,
                    );
                })
            })?;
            let deadline = Instant::now() + Duration::from_secs(2);
            loop {
                let observed = app.update(|app| {
                    handle.update(app, |workspace, _, _| {
                        workspace
                            .projects
                            .active()
                            .manager
                            .as_ref()
                            .unwrap()
                            .tree()
                            .entries
                            .iter()
                            .any(|entry| {
                                entry
                                    .path
                                    .file_name()
                                    .is_some_and(|name| name == "committed.txt")
                            })
                    })
                })?;
                if observed {
                    break;
                }
                ensure!(
                    Instant::now() < deadline,
                    "internal save waited for a native event or fallback poll"
                );
                app.background_executor()
                    .timer(Duration::from_millis(20))
                    .await;
            }
            Ok(())
        },
    )
}
