//! A real guest can listen and later read its private event list through a second command.
pub(super) mod guards;
mod playback;

use super::*;
use nanobug::commands::Status;
use nanobug::plugins::session::{Action, ConfigEdit, ConfigScope};

const COMMANDS: &str = "
[[commands]]
id='listen'
title='Subscribe or unsubscribe'
module='main'
api={access='user',parameters=[{name='subscription',kind='json'}],result='json'}
[[commands]]
id='notices'
title='Take notices'
module='main'
api={access='user',result='json'}";

async fn listen(
    handle: WindowHandle<Workspace>,
    app: &mut AsyncApp,
    owner: &str,
    request: Value,
) -> Result<Value> {
    Ok(run(
        handle,
        app,
        &command_id(owner, "listen"),
        json!({"subscription":request}),
    )
    .await??)
}

async fn notices(
    handle: WindowHandle<Workspace>,
    app: &mut AsyncApp,
    owner: &str,
) -> Result<Value> {
    Ok(run(handle, app, &command_id(owner, "notices"), json!({})).await??)
}

fn check(id: &str, order: i16, timeout: u16) -> Value {
    json!({"kind":"subscribe","id":id,"filter":{"event":"before_save","order":order,"timeout_ms":timeout}})
}

fn with_save_guest(
    test: impl AsyncFnOnce(
        WindowHandle<Workspace>,
        &mut AsyncApp,
        String,
        std::path::PathBuf,
    ) -> Result<()>
    + 'static,
) -> Result<()> {
    let (folder, options) = fixture()?;
    let root = folder.path().join("project");
    let path = root.join("README.md");
    fs::write(&path, "before")?;
    let owner = install(
        &folder.path().join("plugins"),
        "Checker",
        "permissions=['observe_commands','before_save']\nexperiments.commands='commands-1'",
        COMMANDS,
    )?;
    native_test::run_async_visible(
        root,
        options,
        |ws| {
            ws.projects
                .active_mut()
                .focus_pane(crate::grid::workspace::layout::Focus::Editor)
        },
        async move |handle, app| {
            native_test::prepare_project_layout(handle, app).await?;
            wait(handle, app, |ws| {
                ws.plugins.view.modules.values().any(|s| *s == State::Ready)
            })
            .await?;
            handle.update(app, |ws, w, cx| {
                ws.projects.active_mut().editor.edit(|vim, _| {
                    vim.doc.replace(0..6, "draft", true);
                    nanobug::vim::Action::None
                });
                ws.sync(w, cx);
            })?;
            test(handle, app, owner, path).await
        },
    )
}

#[test]
#[ignore = "requires Windows GPUI, matching runtime and NANOBUG_COMMAND_BRIDGE_WASM"]
fn native_file_history_awaits_the_save_hook_and_keeps_the_rejected_transaction() -> Result<()> {
    use nanobug::file_history::{HistorySource, HistoryStore};
    use std::sync::Arc;

    with_save_guest(async |handle, app, owner, path| {
        let tmp = tempfile::tempdir()?;
        let store = Arc::new(HistoryStore::open(tmp.path().join("history"))?);
        let root = path.parent().unwrap();
        store.capture(root, &path, b"older", HistorySource::Baseline, None)?;
        handle.update(app, |ws, _, _| ws.file_history.store = Some(store.clone()))?;
        ensure!(listen(handle, app, &owner, check("veto", 0, 1000)).await?["status"] == "success");
        run(handle, app, "history.open", json!({"source":"editor"})).await??;
        run(handle, app, "history.compare", json!({})).await??;
        let (restore, answer) = handle.update(app, |ws, w, cx| -> Result<_> {
            let restore = ws.execute_command(
                "history.restore",
                json!({}),
                Call::user(Source::Menu),
                w,
                cx,
            );
            ensure!(
                restore.status() == Status::Running,
                "restore did not wait for an answer"
            );
            let answer = ws.execute_command(
                "history.confirm_save",
                json!({}),
                Call::user(Source::Keyboard),
                w,
                cx,
            );
            ensure!(
                answer.status() == Status::Running && restore.status() == Status::Running,
                "history finished before the guest replied: {:?}, {:?}",
                answer.status(),
                restore.status()
            );
            Ok((restore, answer))
        })??;
        for request in [restore, answer] {
            let failure = request.wait().await.unwrap_err();
            ensure!(
                failure.status == Status::Denied && failure.code == "save_vetoed",
                "{failure:?}"
            );
        }
        ensure!(fs::read(&path)? == b"before");
        let backups = store
            .list_file(root, &path)?
            .into_iter()
            .filter(|entry| entry.source == HistorySource::BeforeRestore)
            .collect::<Vec<_>>();
        ensure!(backups.len() == 1 && store.read(&backups[0])? == b"draft");
        handle.update(app, |ws, _, _| -> Result<()> {
            let doc = &ws.projects.active().editor.vim().doc;
            ensure!(doc.text == "older" && doc.modified() && doc.save_generation() == 0);
            ensure!(ws.file_history.window.is_some());
            Ok(())
        })??;
        run(handle, app, "history.close", json!({})).await??;
        run(
            handle,
            app,
            "workspace.undo_group",
            json!({"kind":"restore"}),
        )
        .await??;
        ensure!(
            handle.update(app, |ws, _, _| ws.projects.active().editor.vim().doc.text
                == "draft")?
        );
        let seen = notices(handle, app, &owner).await?;
        ensure!(
            seen == json!([{"check":"veto","text":null,"has_path":false}]),
            "{seen}"
        );
        Ok(())
    })
}

#[test]
#[ignore = "requires Windows GPUI, matching runtime and NANOBUG_COMMAND_BRIDGE_WASM"]
fn native_save_veto_received_on_time_survives_a_busy_ui_thread() -> Result<()> {
    with_save_guest(async |handle, app, owner, path| {
        ensure!(listen(handle, app, &owner, check("veto", 0, 400)).await?["status"] == "success");
        let save = handle.update(app, |ws, w, cx| {
            let save = ws.execute_command("file.save", json!({}), Call::user(Source::Menu), w, cx);
            // Simulate a late UI wakeup. The supervisor and the real guest still run.
            std::thread::sleep(Duration::from_millis(650));
            save
        })?;
        let result = save.wait().await;
        ensure!(
            matches!(&result, Err(error) if error.code == "save_vetoed"),
            "{result:?}"
        );
        ensure!(fs::read_to_string(path)? == "before");
        Ok(())
    })
}

#[test]
#[ignore = "requires Windows GPUI, matching runtime and NANOBUG_COMMAND_BRIDGE_WASM"]
fn native_optional_save_checks_warn_fail_or_time_out_without_blocking_the_write() -> Result<()> {
    use crate::grid::render::MessageLevel;
    with_save_guest(async |handle, app, owner, path| {
        for (id, timeout, reason) in [
            ("warn", 1000, "plugin_feedback.save_check_warning"),
            ("empty", 1000, "plugin_feedback.save_check_failed"),
            ("slow", 2, "plugin_feedback.save_check_timeout"),
        ] {
            ensure!(
                listen(handle, app, &owner, check(id, 0, timeout)).await?["status"] == "success"
            );
            let generation = handle.update(app, |ws, _, _| {
                ws.projects.active().editor.vim().doc.save_generation()
            })?;
            run(handle, app, "file.save", json!({})).await??;
            ensure!(fs::read_to_string(&path)? == "draft");
            handle.update(app, |ws, _, _| -> Result<()> {
                let expected =
                    nanobug::i18n::format(reason, &[("check", &format!("Checker/main/{id}"))]);
                ensure!(
                    ws.notifications.latest().is_some_and(
                        |toast| toast.matches_message(MessageLevel::Warning, &expected)
                    ),
                    "missing {expected}"
                );
                ensure!(ws.projects.active().editor.vim().doc.save_generation() == generation + 1);
                Ok(())
            })??;
            ensure!(
                listen(handle, app, &owner, json!({"kind":"unsubscribe","id":id})).await?["status"]
                    == "success"
            );
            let observed = notices(handle, app, &owner).await?;
            ensure!(
                observed == json!([{"check":id,"text":null,"has_path":false}]),
                "{id}: {observed}"
            );
        }
        wait(handle, app, |ws| ws.notifications.latest().is_none()).await?;
        ensure!(fs::read_to_string(path)? == "draft");
        Ok(())
    })
}

#[test]
#[ignore = "requires Windows GPUI, matching runtime and NANOBUG_COMMAND_BRIDGE_WASM"]
fn native_save_check_rejects_concurrent_and_stale_writes_and_reports_cancellation_once()
-> Result<()> {
    with_save_guest(async |handle, app, owner, path| {
        for request in [
            check("allow", 0, 1000),
            json!({"kind":"subscribe","id":"cancel","filter":{"event":"completed","command":"file.save","status":"cancelled"}}),
        ] {
            ensure!(listen(handle, app, &owner, request).await?["status"] == "success");
        }
        let save = handle.update(app, |ws, w, cx| -> Result<_> {
            let save =
                ws.execute_command("file.save", json!({}), Call::user(Source::Keyboard), w, cx);
            ensure!(save.status() == Status::Running);
            let second =
                ws.execute_command("file.save", json!({}), Call::user(Source::Menu), w, cx);
            ensure!(second.into_ready() == Some(Err(Failure::unavailable("save_in_progress"))));
            ensure!(save.cancel());
            Ok(save)
        })??;
        ensure!(save.wait().await == Err(Failure::cancelled()));
        ensure!(fs::read_to_string(&path)? == "before");
        let stale = handle.update(app, |ws, w, cx| -> Result<_> {
            let save =
                ws.execute_command("file.save", json!({}), Call::user(Source::Keyboard), w, cx);
            ensure!(save.status() == Status::Running);
            ws.projects.active_mut().editor.edit(|vim, _| {
                vim.doc.replace(0..5, "newer", true);
                nanobug::vim::Action::None
            });
            ws.sync(w, cx);
            Ok(save)
        })??;
        ensure!(stale.wait().await == Err(Failure::unavailable("stale_document")));
        ensure!(fs::read_to_string(&path)? == "before");
        run(handle, app, "file.save", json!({})).await??;
        ensure!(fs::read_to_string(path)? == "newer");
        let observed = notices(handle, app, &owner).await?;
        let completed = observed
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|v| v.get("notice"))
            .collect::<Vec<_>>();
        ensure!(
            json!(completed)
                == json!([{"event":"command_completed","subscription":"cancel","command":"file.save","status":"cancelled"}]),
            "{observed}"
        );
        Ok(())
    })
}

#[test]
#[ignore = "requires Windows GPUI, matching runtime and NANOBUG_COMMAND_BRIDGE_WASM"]
fn native_save_confirmation_does_not_deliver_old_results_after_replacement_or_uninstall()
-> Result<()> {
    with_save_guest(async |handle, app, owner, path| {
        let watch = json!({"kind":"subscribe","id":"written","filter":{"event":"completed","command":"file.save"}});
        ensure!(listen(handle, app, &owner, watch.clone()).await?["status"] == "success");
        let send = |app: &mut AsyncApp, action| {
            handle.update(app, |ws, _, _| {
                ws.plugins.session.as_ref().unwrap().send(action)
            })
        };
        let name = command_id(&owner, "listen");
        for step in ["unsubscribe", "disable", "uninstall"] {
            let save = handle.update(app, |ws, w, cx| -> Result<_> {
                let save = ws.execute_command(
                    "file.save",
                    json!({"force":true}),
                    Call::user(Source::Menu),
                    w,
                    cx,
                );
                ensure!(
                    save.status() == Status::Running && ws.command_prompt.is_some(),
                    "{step}: {:?}",
                    save.status()
                );
                Ok(save)
            })??;
            match step {
                "unsubscribe" => {
                    let result = listen(
                        handle,
                        app,
                        &owner,
                        json!({"kind":"unsubscribe","id":"written"}),
                    )
                    .await?;
                    ensure!(result["status"] == "success");
                }
                "disable" => {
                    send(app, Action::SetEnabled(owner.clone(), false))??;
                    wait(handle, app, |ws| {
                        ws.command_registry().definition(&name).is_none()
                    })
                    .await?;
                    send(app, Action::SetEnabled(owner.clone(), true))??;
                    wait(handle, app, |ws| {
                        ws.command_registry().definition(&name).is_some()
                    })
                    .await?;
                }
                _ => {
                    send(app, Action::Uninstall(owner.clone()))??;
                    wait(handle, app, |ws| {
                        ws.plugins.view.installed.is_empty()
                            && ws.command_registry().definition(&name).is_none()
                    })
                    .await?;
                }
            }
            if step != "uninstall" {
                ensure!(listen(handle, app, &owner, watch.clone()).await?["status"] == "success");
            }
            handle.update(app, |ws, w, cx| -> Result<()> {
                ws.key_down(
                    &gpui::KeyDownEvent {
                        // Only confirm the last write. Approval is intentionally reusable.
                        keystroke: gpui::Keystroke::parse(if step == "uninstall" {
                            "y"
                        } else {
                            "escape"
                        })?,
                        is_held: false,
                        prefer_character_input: false,
                    },
                    w,
                    cx,
                );
                ensure!(ws.command_prompt.is_none());
                Ok(())
            })??;
            let result = save.wait().await;
            if step == "uninstall" {
                result?;
                ensure!(fs::read_to_string(&path)? == "draft");
            } else {
                ensure!(result == Err(Failure::cancelled()), "{step}: {result:?}");
                let observed = notices(handle, app, &owner).await?;
                ensure!(observed == json!([]), "{step}: {observed}");
                run(handle, app, "file.save", json!({})).await??;
                let fresh = notices(handle, app, &owner).await?;
                ensure!(
                    fresh.as_array().is_some_and(|list| list.len() == 1)
                        && fresh[0]["notice"]["subscription"] == "written",
                    "{fresh}"
                );
            }
        }
        run(handle, app, "file.save", json!({})).await??;
        Ok(())
    })
}

#[test]
#[ignore = "requires Windows GPUI, matching runtime and NANOBUG_COMMAND_BRIDGE_WASM"]
fn native_plugin_settings_disable_one_save_check_without_disabling_the_guest() -> Result<()> {
    use crate::grid::windows::plugin_manager::Detail;
    let (folder, options) = fixture()?;
    let profile = folder.path().join("plugins");
    let root = folder.path().join("project");
    fs::write(root.join("README.md"), "private draft")?;
    let owner = install(
        &profile,
        "Policy",
        "permissions=['before_save']\nexperiments.commands='commands-1'",
        COMMANDS,
    )?;
    native_test::run_async_visible(
        root,
        options,
        |ws| {
            ws.projects
                .active_mut()
                .focus_pane(crate::grid::workspace::layout::Focus::Editor)
        },
        async move |handle, app| {
            native_test::prepare_project_layout(handle, app).await?;
            wait(handle, app, |ws| {
                ws.plugins.view.modules.values().any(|s| *s == State::Ready)
            })
            .await?;
            for request in [check("veto", -1, 1000), check("other", 1, 1000)] {
                ensure!(listen(handle, app, &owner, request).await?["status"] == "success");
            }
            let scope = ConfigScope::AllProjects;
            for disabled in [true, false] {
                handle.update(app, |ws, w, cx| -> Result<()> {
                    ws.open_plugin_manager(w, cx);
                    ws.plugins
                        .manager
                        .focus_detail(owner.clone(), Detail::Settings);
                    ws.plugins.manager.all_projects = true;
                    ws.plugin_refresh(w, cx);
                    let rows = ws.plugin_manager_view().into_action_rows();
                    ensure!(
                        rows.iter().any(|r| r.label.contains("main/other")),
                        "missing second hook"
                    );
                    let index = rows
                        .iter()
                        .position(|r| r.label.contains("main/veto"))
                        .context("missing save hook switch")?;
                    ws.plugins.manager.selection = index;
                    Ok(())
                })??;
                run(handle, app, "plugins.activate", json!({})).await??;
                wait(handle, app, |ws| {
                    ws.plugins
                        .view
                        .configurations
                        .get(&scope)
                        .is_some_and(|item| item.draft.is_some())
                })
                .await?;
                super::manager::select_apply(handle, app).await?;
                run(handle, app, "plugins.apply", json!({})).await??;
                wait(handle, app, |ws| {
                    ws.plugins
                        .view
                        .configurations
                        .get(&scope)
                        .is_some_and(|item| item.draft.is_none())
                })
                .await?;
                // Leave settings, its overview, and finally the package list.
                for _ in 0..3 {
                    run(handle, app, "plugins.back", json!({})).await??;
                }
                ensure!(!handle.update(app, |ws, _, _| ws.plugins.open)?);
                let result = run(handle, app, "file.save", json!({})).await?;
                let actual = notices(handle, app, &owner).await?;
                let expected = if disabled { "other" } else { "veto" };
                ensure!(result.is_ok() == disabled, "{result:?}");
                ensure!(
                    actual == json!([{"check":expected,"text":null,"has_path":false}]),
                    "{actual}"
                );
            }
            Ok(())
        },
    )
}

#[test]
#[ignore = "requires Windows GPUI, matching runtime and NANOBUG_COMMAND_BRIDGE_WASM"]
fn native_command_notifications_reserve_capacity_for_saves_and_interactive_commands() -> Result<()>
{
    let (folder, options) = fixture()?;
    let profile = folder.path().join("plugins");
    let root = folder.path().join("project");
    let path = root.join("README.md");
    fs::write(&path, "sample")?;
    let owner = install(
        &profile,
        "SlowListener",
        "permissions=['observe_commands','execute_commands','read_document']\nexperiments.commands='commands-1'",
        COMMANDS,
    )?;
    native_test::run_async_visible(
        root,
        options,
        |ws| {
            ws.projects
                .active_mut()
                .focus_pane(crate::grid::workspace::layout::Focus::Editor)
        },
        async move |handle, app| {
            native_test::prepare_project_layout(handle, app).await?;
            wait(handle, app, |ws| {
                ws.plugins.view.modules.values().any(|s| *s == State::Ready)
            })
            .await?;
            for (id, command) in [("pressure", "buffer.pin"), ("save", "file.save")] {
                let request = json!({"kind":"subscribe","id":id,"filter":{"event":"completed","command":command}});
                ensure!(listen(handle, app, &owner, request).await?["status"] == "success");
            }
            let query = handle.update(app, |ws, w, cx| -> Result<_> {
                for _ in 0..512 {
                    let status = ws
                        .execute_command(
                            "buffer.pin",
                            json!({"pinned":"invalid"}),
                            Call::user(Source::Keyboard),
                            w,
                            cx,
                        )
                        .status();
                    ensure!(status == Status::Failed);
                }
                let save =
                    ws.execute_command("file.save", json!({}), Call::user(Source::Keyboard), w, cx);
                ensure!(save.status() == Status::Success);
                Ok(ws.execute_command(
                    &command_id(&owner, "notices"),
                    json!({}),
                    Call::user(Source::Menu),
                    w,
                    cx,
                ))
            })??;
            let mut received = query.wait().await?.as_array().unwrap().clone();
            for _ in 0..30 {
                if received
                    .iter()
                    .any(|item| item["notice"]["subscription"] == "save")
                {
                    break;
                }
                app.background_executor()
                    .timer(Duration::from_millis(20))
                    .await;
                received.extend(
                    notices(handle, app, &owner)
                        .await?
                        .as_array()
                        .unwrap()
                        .iter()
                        .cloned(),
                );
            }
            ensure!(
                received
                    .iter()
                    .filter(|item| item["notice"]["subscription"] == "save")
                    .count()
                    == 1,
                "save notice lost among {} notifications",
                received.len()
            );
            ensure!(
                received
                    .iter()
                    .all(|item| item["notice"]["subscription"] == "save"
                        || item["notice"]["status"] == "failed"),
                "callback started another command"
            );
            handle.update(app, |ws, _, _| -> Result<()> {
                let logs = ws.plugins.view.logs.get(&owner);
                ensure!(
                    logs.is_some_and(|lines| lines
                        .iter()
                        .any(|line| line.contains("notification queue full"))),
                    "no overload diagnostic: {logs:?}"
                );
                Ok(())
            })??;
            Ok(())
        },
    )
}

#[test]
#[ignore = "requires Windows GPUI, matching runtime and NANOBUG_COMMAND_BRIDGE_WASM"]
fn native_command_save_checks_run_in_order_veto_before_format_and_close_after_one_write()
-> Result<()> {
    let (folder, options) = fixture()?;
    let profile = folder.path().join("plugins");
    let root = folder.path().join("project");
    let path = root.join("README.md");
    fs::write(&path, "before")?;
    let actor = install(
        &profile,
        "Checker",
        "permissions=['observe_commands','before_save','read_document','edit_document']\nexperiments.commands='commands-1'",
        &format!("provides=['format']\n{COMMANDS}"),
    )?;
    native_test::run_async_visible(
        root,
        options,
        |ws| {
            ws.projects
                .active_mut()
                .focus_pane(crate::grid::workspace::layout::Focus::Editor)
        },
        async move |handle, app| {
            native_test::prepare_project_layout(handle, app).await?;
            let scope = ConfigScope::AllProjects;
            wait(handle, app, |ws| {
                ws.plugins
                    .view
                    .modules
                    .values()
                    .any(|state| *state == State::Ready)
            })
            .await?;
            handle.update(app, |ws, _, _| -> Result<()> {
                let session = ws.plugins.session.as_ref().unwrap();
                session.send(Action::EditConfig(
                    scope,
                    ConfigEdit::ToggleFormatOnSave("md".into()),
                ))?;
                session.send(Action::ApplyConfig(scope))
            })??;
            wait(handle, app, |ws| {
                ws.plugins
                    .view
                    .configurations
                    .get(&scope)
                    .and_then(|item| item.applied.formatters.get("md"))
                    .is_some_and(|f| f.on_save == Some(true))
            })
            .await?;
            for request in [
                check("later", 10, 1000),
                check("veto", 0, 1000),
                check("first", -10, 1000),
                json!({"kind":"subscribe","id":"written","filter":{"event":"completed","command":"file.save"}}),
            ] {
                let result = listen(handle, app, &actor, request).await?;
                ensure!(result["status"] == "success", "{result}");
            }
            let (opening, generation) = handle.update(app, |ws, w, cx| -> Result<_> {
                ws.activate_input_mappings();
                for line in [
                    "vsplit",
                    "let g:writes = 0",
                    "autocmd BufWritePre * %s/before/prepared/e",
                    "autocmd BufWritePost * let g:writes = g:writes + 1",
                ] {
                    ws.run_vim(|vim, register| vim.execute_ex_line(line, register), w, cx);
                }
                ensure!(ws.projects.active().split_count() == 2);
                let doc = &ws.projects.active().editor.vim().doc;
                Ok((doc.opening, doc.save_generation()))
            })??;
            let start = |app: &mut AsyncApp| {
                handle.update(app, |ws, w, cx| {
                    ws.execute_command(
                        "file.save",
                        json!({"close":true}),
                        Call::user(Source::Vim),
                        w,
                        cx,
                    )
                })
            };
            let first = start(app)?;
            ensure!(first.status() == Status::Running);
            let rejection = first.wait().await.unwrap_err();
            ensure!(
                rejection.status == Status::Denied && rejection.code == "save_vetoed",
                "{rejection:?}"
            );
            ensure!(fs::read_to_string(&path)? == "before");
            handle.update(app, |ws, _, _| -> Result<()> {
                let doc = &ws.projects.active().editor.vim().doc;
                ensure!(
                    doc.text == "prepared" && doc.modified() && doc.save_generation() == generation
                );
                ensure!(ws.projects.active().split_count() == 2);
                Ok(())
            })??;
            let observed = notices(handle, app, &actor).await?;
            let checked = |id: &str| json!({"check":id,"text":"prepared","has_path":false});
            let finished = |status: &str| {
                json!({"notice":{"event":"command_completed","subscription":"written",
                "command":"file.save","status":status,"opening":opening},"document":null,"other":[]})
            };
            ensure!(
                observed == json!([checked("first"), checked("veto"), finished("denied")]),
                "{observed}"
            );
            ensure!(
                listen(
                    handle,
                    app,
                    &actor,
                    json!({"kind":"unsubscribe","id":"veto"})
                )
                .await?["status"]
                    == "success"
            );
            let second = start(app)?;
            ensure!(second.status() == Status::Running);
            second.wait().await?;
            ensure!(fs::read_to_string(&path)? == "formatted prepared");
            handle.update(app, |ws, w, cx| -> Result<()> {
                ensure!(ws.projects.active().split_count() == 1);
                ensure!(ws.projects.active().editor.vim().doc.save_generation() == generation + 1);
                ws.run_vim(
                    |vim, register| vim.execute_ex_line("echo g:writes", register),
                    w,
                    cx,
                );
                ensure!(ws.projects.active().editor.vim().message == "1");
                Ok(())
            })??;
            let observed = notices(handle, app, &actor).await?;
            ensure!(
                observed
                    == json!([
                        checked("first"),
                        checked("later"),
                        "format",
                        finished("success")
                    ]),
                "{observed}"
            );
            Ok(())
        },
    )
}

#[test]
#[ignore = "requires Windows GPUI, matching runtime and NANOBUG_COMMAND_BRIDGE_WASM"]
fn native_command_events_filter_redact_unsubscribe_and_do_not_repeat_from_callbacks() -> Result<()>
{
    let (folder, options) = fixture()?;
    let profile = folder.path().join("plugins");
    let root = folder.path().join("project");
    fs::write(root.join("README.md"), "private text")?;
    let commands = format!(
        "{COMMANDS}\n[[commands]]\nid='echo'\ntitle='Public'\nmodule='main'\napi={{access='user',public=true,aliases=['alias'],result='json'}}"
    );
    let actor = install(
        &profile,
        "Observer",
        "permissions=['observe_commands','execute_commands']\nexperiments.commands='commands-1'",
        &commands,
    )?;
    let peer = install(
        &profile,
        "Collaborator",
        "permissions=['observe_commands','collaborate']\nexperiments.commands='commands-1'",
        &commands,
    )?;
    let denied = install(
        &profile,
        "Unapproved",
        "permissions=['read_document','execute_commands']\nexperiments.commands='commands-1'",
        COMMANDS,
    )?;
    native_test::run_async_visible(
        root,
        options,
        |ws| {
            ws.projects
                .active_mut()
                .focus_pane(crate::grid::workspace::layout::Focus::Editor)
        },
        async move |handle, app| {
            native_test::prepare_project_layout(handle, app).await?;
            wait(handle, app, |ws| {
                ws.plugins
                    .view
                    .modules
                    .values()
                    .filter(|state| **state == State::Ready)
                    .count()
                    == 3
            })
            .await?;
            let request = json!({"kind":"subscribe","id":"ok","filter":{"event":"completed","command":"file.save","status":"success"}});
            ensure!(listen(handle, app, &denied, request.clone()).await?["status"] == "denied");
            ensure!(
                listen(handle, app, &actor, check("veto", 0, 200)).await?["status"] == "denied"
            );
            ensure!(listen(handle, app, &actor, request.clone()).await?["status"] == "success");
            ensure!(listen(handle, app, &actor, request).await?["status"] == "failed");
            let request = json!({"kind":"subscribe","id":"all","filter":{"event":"completed","command":"file.save"}});
            ensure!(listen(handle, app, &actor, request).await?["status"] == "success");
            run(handle, app, "buffer.pin", json!({})).await??;
            run(handle, app, "file.save", json!({})).await??;
            let bad = run(
                handle,
                app,
                "file.save",
                json!({"unknown":"private argument"}),
            )
            .await?;
            ensure!(bad.is_err());
            let observed = notices(handle, app, &actor).await?;
            let notice = |id: &str, status: &str| {
                json!({"notice":{"event":"command_completed","subscription":id,
                "command":"file.save","status":status},"document":null,"other":[]})
            };
            ensure!(
                observed
                    == json!([
                        notice("all", "success"),
                        notice("ok", "success"),
                        notice("all", "failed")
                    ]),
                "{observed}"
            );
            for id in ["all", "ok"] {
                ensure!(
                    listen(handle, app, &actor, json!({"kind":"unsubscribe","id":id})).await?["status"]
                        == "success"
                );
            }
            run(handle, app, "file.save", json!({})).await??;
            ensure!(notices(handle, app, &actor).await? == json!([]));
            ensure!(notices(handle, app, &denied).await? == json!([]));
            for (listener, id, publisher, command) in [
                (&actor, "other", &peer, "echo"),
                (&peer, "own", &peer, "echo"),
                (&peer, "other", &actor, "echo"),
                (&peer, "local", &actor, "notices"),
            ] {
                let name = command_id(publisher, command);
                let request = json!({"kind":"subscribe","id":id,"filter":{"event":"completed","command":name}});
                ensure!(listen(handle, app, listener, request).await?["status"] == "success");
            }
            for publisher in [&actor, &peer] {
                run(handle, app, &command_id(publisher, "alias"), json!({})).await??;
            }
            // No collaboration grant, even though the target exports a public command.
            ensure!(notices(handle, app, &actor).await? == json!([]));
            let observed = notices(handle, app, &peer).await?;
            ensure!(
                observed
                    == json!([{
                        "notice": {
                            "event":"command_completed","subscription":"other",
                            "command":command_id(&actor, "echo"),"status":"success"
                        },
                        "document":null,"other":[]
                    }]),
                "{observed}"
            );
            Ok(())
        },
    )
}
