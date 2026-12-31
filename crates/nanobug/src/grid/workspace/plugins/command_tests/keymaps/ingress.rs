//! The keyboard, Ex and menu all call the same installed module.
use super::*;
use crate::grid::workspace::layout::Focus;
use nanobug::commands::Status;

#[test]
#[ignore = "requires Windows GPUI, matching runtime and NANOBUG_COMMAND_BRIDGE_WASM"]
fn native_plugin_ex_and_f8_playbacks_cannot_claim_user_authority() -> Result<()> {
    let (folder, options) = fixture()?;
    let project = folder.path().join("project");
    fs::write(project.join("README.md"), "fixture")?;
    let ns = install(
        &folder.path().join("plugins"),
        "Restricted",
        "permissions=['read_document','execute_commands']\nexperiments.commands='commands-1'",
        "[[commands]]\nid='pin'\ntitle='Pin tab'\nmodule='main'\napi={access='user',result='json'}",
    )?;
    let pin = command_id(&ns, "pin");
    native_test::run_async_visible(
        project,
        options,
        |ws| ws.projects.active_mut().focus_pane(Focus::Editor),
        async move |handle, app| {
            native_test::prepare_project_layout(handle, app).await?;
            wait(handle, app, |ws| {
                ws.command_registry().definition(&pin).is_some()
            })
            .await?;
            run(
                handle,
                app,
                "keymap.edit",
                json!({"binding":{"keys":"F8","command":pin}}),
            )
            .await??;
            for register in ["a", "b", "c"] {
                handle.update(app, |ws, w, cx| -> Result<()> {
                    let sent = ws.plugins.request_id;
                    key(ws, "q", w, cx)?;
                    key(ws, register, w, cx)?;
                    if register == "a" {
                        key(ws, "f8", w, cx)?;
                    } else {
                        key(ws, "shift-;", w, cx)?;
                        let prefix = if register == "c" { "echo 1 | " } else { "" };
                        ws.commit_text(&format!("{prefix}plugin {pin}"), w, cx);
                        key(ws, "enter", w, cx)?;
                    }
                    let project = ws.projects.active();
                    ensure!(
                        ws.plugins.request_id == sent + 1,
                        "register {register}: plugin never dispatched, {:?}",
                        (&project.status, &project.editor.vim().message)
                    );
                    Ok(())
                })??;
                wait(handle, app, |ws| {
                    ws.projects.active().editor.buffer().pinned()
                        && ws.plugins.view.runtime_status[&ns].pending == 0
                })
                .await?;
                handle.update(app, |ws, w, cx| -> Result<()> {
                    key(ws, "l", w, cx)?;
                    key(ws, "q", w, cx)?;
                    ensure!(ws.projects.active().editor.vim().doc.cursor == 1);
                    key(ws, "h", w, cx)
                })??;
                run(handle, app, "buffer.unpin", json!({})).await??;
                let result =
                    run(handle, app, "vim.macro.play", json!({"register":register})).await?;
                ensure!(
                    result.as_ref().is_err_and(|e| e.status == Status::Denied),
                    "register {register} must refuse the user-only command, got {result:?}"
                );
                handle.update(app, |ws, _, _| -> Result<()> {
                    ensure!(!ws.projects.active().editor.buffer().pinned());
                    ensure!(ws.projects.active().editor.vim().doc.cursor == 0);
                    Ok(())
                })??;
            }
            Ok(())
        },
    )
}

#[test]
#[ignore = "requires Windows GPUI, matching runtime and NANOBUG_COMMAND_BRIDGE_WASM"]
fn native_manager_activation_waits_for_real_plugin_failure() -> Result<()> {
    let (folder, options) = fixture()?;
    let ns = install(
        &folder.path().join("plugins"),
        "Invalid",
        "experiments.commands='commands-1'",
        "[[commands]]\nid='bad-result'\ntitle='Fails'\nmodule='main'\napi={access='user',result='bool'}",
    )?;
    let guest = command_id(&ns, "bad-result");
    native_test::run_async_visible(
        folder.path().join("project"),
        options,
        |_| {},
        async move |handle, app| {
            native_test::prepare_project_layout(handle, app).await?;
            wait(handle, app, |ws| {
                ws.command_registry().definition(&guest).is_some()
            })
            .await?;
            run(handle, app, "plugins.open_manager", json!({})).await??;
            run(handle, app, "plugins.commands", json!({})).await??;
            let call = Call::user(Source::Keyboard);
            let task = handle.update(app, |ws, w, cx| {
                ws.execute_command("plugins.activate", json!({}), call, w, cx)
            })?;
            ensure!(
                task.status() == Status::Running,
                "early result {:?}",
                task.status()
            );
            ensure!(task.wait().await == Err(Failure::failed("invalid_result")));
            Ok(())
        },
    )
}

#[test]
#[ignore = "requires Windows GPUI, matching runtime and NANOBUG_COMMAND_BRIDGE_WASM"]
fn native_palette_reports_a_deferred_guest_failure_to_the_original_editor() -> Result<()> {
    use crate::grid::render::MessageLevel;
    let (folder, options) = fixture()?;
    let other = folder.path().join("other");
    fs::create_dir(&other)?;
    let ns = install(
        &folder.path().join("plugins"),
        "Invalid",
        "experiments.commands='commands-1'",
        "[[commands]]\nid='bad-result'\ntitle='Fails'\nmodule='main'\napi={access='user',result='bool'}\n[[commands]]\nid='echo'\ntitle='Echo'\nmodule='main'\napi={access='user',result='json'}",
    )?;
    let guest = command_id(&ns, "bad-result");
    let echo = command_id(&ns, "echo");
    native_test::run_async_visible(
        folder.path().join("project"),
        options,
        |ws| ws.projects.active_mut().focus_pane(Focus::Editor),
        async move |handle, app| {
            native_test::prepare_project_layout(handle, app).await?;
            let ready = |ws: &Workspace| {
                ws.command_registry().definition(&guest).is_some()
                    && ws.plugins.registrations.get(&guest).is_some_and(|entry| {
                        entry.key().instance.project == ws.projects.active().plugin_scope
                            && entry.is_current(&ws.plugins.view)
                    })
            };
            wait(handle, app, ready).await?;
            let launch = |ws: &mut Workspace,
                          w: &mut gpui::Window,
                          cx: &mut gpui::Context<Workspace>|
             -> Result<_> {
                let owner = ws.shortcut_context();
                let sent = ws.plugins.request_id;
                key(ws, "ctrl-shift-p", w, cx)?;
                ensure!(
                    ws.palette.is_some(),
                    "palette did not open from {:?}/{:?}",
                    owner.focus,
                    owner.modal
                );
                ws.commit_text(&guest, w, cx);
                let row = ws
                    .palette
                    .as_ref()
                    .and_then(|palette| palette.selected())
                    .context("plugin row missing")?;
                ensure!(
                    row.id == guest && row.disabled.is_none(),
                    "project {:?} selected {} {:?}",
                    owner.project,
                    row.id,
                    row.disabled
                );
                key(ws, "enter", w, cx)?;
                ensure!(
                    ws.palette.is_none() && ws.plugins.request_id == sent + 1,
                    "project {:?} palette {} request {sent} -> {}",
                    owner.project,
                    ws.palette.is_some(),
                    ws.plugins.request_id
                );
                ensure!(ws.notifications.latest().is_none());
                Ok(owner)
            };
            let expected = nanobug::i18n::text("shortcut_feedback.failed");
            let failed = |ws: &Workspace| {
                ws.notifications
                    .latest()
                    .is_some_and(|toast| toast.matches_message(MessageLevel::Warning, expected))
            };
            // Leave in the same event, before the first guest can answer.
            handle.update(app, |ws, w, cx| -> Result<()> {
                let owner = launch(ws, w, cx).context("initial project")?;
                ws.open_project(&other, w, cx);
                ws.sync(w, cx);
                ensure!(owner.project != ws.shortcut_context().project);
                Ok(())
            })??;
            wait(handle, app, |ws| {
                ready(ws)
                    && ws.command_registry().definition(&echo).is_some()
                    && ws.plugins.view.runtime_status[&ns].pending == 0
                    && ws.project_trust_area().is_some()
            })
            .await?;
            run(handle, app, &echo, json!({})).await??;
            handle.update(app, |ws, w, cx| -> Result<()> {
                ensure!(
                    !failed(ws),
                    "an old palette failure reached a different project"
                );
                ensure!(ws.select_tab(0, w, cx));
                ws.sync(w, cx);
                ensure!(
                    ws.project_trust_area().is_none(),
                    "the previous tab still owns input"
                );
                Ok(())
            })??;
            wait(handle, app, ready).await?;
            let owner = handle
                .update(app, launch)?
                .context("returned to original project")?;
            wait(handle, app, failed).await?;
            handle.update(app, |ws, w, cx| -> Result<()> {
                ensure!(ws.shortcut_context().same_target(&owner));
                ensure!(ws.select_tab(1, w, cx));
                ws.sync(w, cx);
                Ok(())
            })??;
            wait(handle, app, |ws| ws.project_trust_area().is_some()).await?;
            handle.update(app, |ws, w, cx| -> Result<()> {
                key(ws, "ctrl-shift-p", w, cx)?;
                ensure!(ws.palette.is_none() && ws.project_trust_area().is_some());
                key(ws, "r", w, cx)
            })??;
            wait(handle, app, |ws| {
                ws.project_trust_area().is_none()
                    && ws.plugins.view.project_trust[&ws.projects.active().plugin_scope].decided
            })
            .await
        },
    )
}

#[test]
#[ignore = "requires Windows GPUI, matching runtime and NANOBUG_COMMAND_BRIDGE_WASM"]
fn native_plugin_context_menu_keeps_original_path_through_argument_prompt() -> Result<()> {
    let (folder, options) = fixture()?;
    let project = folder.path().join("project");
    let other = project.join("menu-b.txt");
    fs::write(project.join("menu-a.txt"), "A")?;
    fs::write(&other, "B")?;
    let ns = install(
        &folder.path().join("plugins"),
        "Menu",
        "permissions=['read_project']\nexperiments.commands='commands-1'",
        &menu_with_argument(),
    )?;
    let read = command_id(&ns, "notices");
    native_test::run_async_visible(
        project,
        options,
        |ws| ws.projects.active_mut().focus_pane(Focus::Manager),
        async move |handle, app| {
            native_test::prepare_project_layout(handle, app).await?;
            wait(handle, app, |ws| {
                ws.command_registry().definition(&read).is_some()
            })
            .await?;
            handle.update(app, select_guest_menu)??;
            handle.update(app, |ws, w, cx| -> Result<()> {
                key(ws, "enter", w, cx)?;
                ensure!(ws.command_prompt.is_some(), "no argument prompt");
                let second = ws.projects.active().root.join("menu-b.txt");
                ensure!(
                    ws.projects
                        .active_mut()
                        .manager
                        .as_mut()
                        .unwrap()
                        .select_path(&second)
                );
                ws.commit_text("value", w, cx);
                key(ws, "enter", w, cx)?;
                ensure!(ws.command_prompt.is_none());
                Ok(())
            })??;
            let observed = run(handle, app, &read, json!({})).await??;
            ensure!(
                observed == json!([true]),
                "the original menu selection was lost {observed}"
            );
            Ok(())
        },
    )
}

const MENU_COMMANDS: &str = r#"
[[commands]]
id = "notices"
title = "Read observations"
module = "main"
api = { access = "user", result = "json" }

[[commands]]
id = "menu-capture"
title = "Record the menu target"
module = "main"
context_menu = true
api = { access = "user" }
"#;

fn menu_with_argument() -> String {
    MENU_COMMANDS.replace(
        "api = { access = \"user\" }",
        "api = { access = \"user\", parameters = [{name='answer',kind='string'}] }",
    )
}

#[test]
#[ignore = "requires Windows GPUI, matching runtime and NANOBUG_COMMAND_BRIDGE_WASM"]
fn native_plugin_context_menu_and_prompt_are_retired_when_switching_projects() -> Result<()> {
    let (folder, options) = fixture()?;
    let project = folder.path().join("project");
    let other = folder.path().join("other");
    fs::create_dir(&other)?;
    fs::write(project.join("menu-a.txt"), "A")?;
    fs::write(other.join("menu-b.txt"), "B")?;
    let ns = install(
        &folder.path().join("plugins"),
        "Menu",
        "permissions=['read_project']\nexperiments.commands='commands-1'",
        &menu_with_argument(),
    )?;
    let read = command_id(&ns, "notices");
    native_test::run_async_visible(
        project,
        options,
        |ws| ws.projects.active_mut().focus_pane(Focus::Manager),
        async move |handle, app| {
            native_test::prepare_project_layout(handle, app).await?;
            let ready = |ws: &Workspace| {
                ws.plugins.active == Some(ws.projects.active().plugin_scope)
                    && ws.command_registry().definition(&read).is_some()
            };
            wait(handle, app, ready).await?;
            for prompt in [false, true] {
                handle.update(app, select_guest_menu)??;
                let (original, sent) = handle.update(app, |ws, w, cx| -> Result<_> {
                    let original = ws.projects.active().plugin_scope;
                    let sent = ws.plugins.request_id;
                    if prompt {
                        key(ws, "enter", w, cx)?;
                        ensure!(ws.command_prompt.is_some());
                        ws.commit_text("pending", w, cx);
                        ensure!(ws.select_tab(1, w, cx));
                    } else {
                        ws.open_project(&other, w, cx);
                    }
                    ws.sync(w, cx);
                    ensure!(ws.projects.active().plugin_scope != original);
                    Ok((original, sent))
                })??;
                wait(handle, app, ready).await?;
                handle.update(app, |ws, _, _| -> Result<()> {
                    ensure!(ws.vim_menu.is_none() && ws.command_prompt.is_none());
                    ensure!(ws.plugins.request_id == sent);
                    Ok(())
                })??;
                ensure!(run(handle, app, &read, json!({})).await?? == json!([]));
                handle.update(app, |ws, w, cx| -> Result<()> {
                    ensure!(ws.select_tab(0, w, cx));
                    ws.sync(w, cx);
                    ensure!(ws.projects.active().plugin_scope == original);
                    ensure!(ws.vim_menu.is_none() && ws.command_prompt.is_none());
                    Ok(())
                })??;
                wait(handle, app, ready).await?;
                ensure!(run(handle, app, &read, json!({})).await?? == json!([]));
            }
            handle.update(app, select_guest_menu)??;
            handle.update(app, |ws, w, cx| {
                key(ws, "enter", w, cx)?;
                ws.commit_text("fresh", w, cx);
                key(ws, "enter", w, cx)
            })??;
            ensure!(run(handle, app, &read, json!({})).await?? == json!([true]));
            Ok(())
        },
    )
}

fn select_guest_menu(
    ws: &mut Workspace,
    window: &mut gpui::Window,
    cx: &mut gpui::Context<Workspace>,
) -> Result<()> {
    let target = ws.projects.active().root.join("menu-a.txt");
    ensure!(
        ws.projects
            .active_mut()
            .manager
            .as_mut()
            .unwrap()
            .select_path(&target)
    );
    ws.open_manager_menu(None, window, cx);
    key(ws, "end", window, cx)?;
    ensure!(
        ws.vim_menu
            .as_ref()
            .and_then(|m| m.selected_command())
            .is_some_and(|c| c.id == "menu-capture"),
        "missing menu item"
    );
    Ok(())
}

#[test]
#[ignore = "requires Windows GPUI, matching runtime and NANOBUG_COMMAND_BRIDGE_WASM"]
fn native_plugin_context_menu_never_sends_an_old_path_to_a_replacement_guest() -> Result<()> {
    let (folder, options) = fixture()?;
    let profile = folder.path().join("plugins");
    let project = folder.path().join("project");
    fs::write(project.join("menu-a.txt"), "A")?;
    let ns = install(
        &profile,
        "Menu",
        "permissions=['read_project']\nexperiments.commands='commands-1'",
        MENU_COMMANDS,
    )?;
    let update = archive(
        &profile,
        "Menu",
        "2.0.0",
        "experiments.commands='commands-1'",
        MENU_COMMANDS,
    )?;
    let read = command_id(&ns, "notices");
    native_test::run_async_visible(
        project,
        options,
        |ws| ws.projects.active_mut().focus_pane(Focus::Manager),
        async move |handle, app| {
            native_test::prepare_project_layout(handle, app).await?;
            wait(handle, app, |ws| {
                ws.command_registry().definition(&read).is_some()
            })
            .await?;
            handle.update(app, select_guest_menu)??;
            let task = handle.update(app, |ws, _, _| {
                ws.plugins
                    .session
                    .as_ref()
                    .unwrap()
                    .install_zips(vec![update])
            })??;
            ensure!(task.recv().await?.remove(0).result.is_ok());
            wait(handle, app, |ws| {
                ws.plugins
                    .view
                    .installed
                    .iter()
                    .any(|r| r.release.manifest.version.major == 2)
                    && ws.command_registry().definition(&read).is_some()
            })
            .await?;
            handle.update(app, |ws, w, cx| -> Result<()> {
                if ws.vim_menu.is_some() {
                    key(ws, "enter", w, cx)?;
                }
                Ok(())
            })??;
            let receipt = run(handle, app, &read, json!({})).await??;
            ensure!(
                receipt == json!([]),
                "replacement received old menu action {receipt}"
            );
            handle.update(app, select_guest_menu)??;
            handle.update(app, |ws, w, cx| key(ws, "enter", w, cx))??;
            ensure!(run(handle, app, &read, json!({})).await?? == json!([false]));
            Ok(())
        },
    )
}

#[test]
#[ignore = "requires Windows GPUI, matching runtime and NANOBUG_COMMAND_BRIDGE_WASM"]
fn native_plugin_ex_waits_for_guest_result_and_stops_failed_or_cancelled_macro() -> Result<()> {
    let (folder, options) = fixture()?;
    let project = folder.path().join("project");
    fs::write(project.join("README.md"), "fixture")?;
    let ns = install(
        &folder.path().join("plugins"),
        "Results",
        "experiments.commands='commands-1'",
        "[[commands]]\nid='echo'\ntitle='Echo'\nmodule='main'\napi={access='background',aliases=['ambiguous'],result='json'}\n[[commands]]\nid='bad-result'\ntitle='Fails'\nmodule='main'\napi={access='background',result='bool'}",
    )?;
    let other = install(
        &folder.path().join("plugins"),
        "Other",
        "experiments.commands='commands-1'",
        "[[commands]]\nid='other'\ntitle='Other'\nmodule='main'\napi={access='background',aliases=['ambiguous'],result='json'}",
    )?;
    let echo = command_id(&ns, "echo");
    let alias = command_id(&ns, "ambiguous");
    let bad = command_id(&ns, "bad-result");
    let second = command_id(&other, "other");
    native_test::run_async_visible(
        project,
        options,
        |ws| ws.projects.active_mut().focus_pane(Focus::Editor),
        async move |handle, app| {
            native_test::prepare_project_layout(handle, app).await?;
            wait(handle, app, |ws| {
                ws.command_registry().definition(&echo).is_some()
                    && ws.command_registry().definition(&bad).is_some()
                    && ws.command_registry().definition(&second).is_some()
            })
            .await?;
            for (keys, command) in [
                ("F8", "buffer.pin"),
                ("F9", echo.as_str()),
                ("F10", bad.as_str()),
            ] {
                run(
                    handle,
                    app,
                    "keymap.edit",
                    json!({"binding":{"keys":keys,"command":command}}),
                )
                .await??;
            }
            handle.update(app, |ws, w, cx| -> Result<()> {
                for input in [
                    "if 0 || 0 | plugin echo | endif",
                    "try | throw 'stop' | plugin echo | catch | endtry",
                    "if 1 | echo 'a | plugin echo' | endif",
                ] {
                    let sent = ws.plugins.request_id;
                    key(ws, "shift-;", w, cx)?;
                    ws.commit_text(input, w, cx);
                    key(ws, "enter", w, cx)?;
                    let vim = ws.projects.active().editor.vim();
                    ensure!(
                        !vim.ex_failed() && ws.plugins.request_id == sent,
                        "{input}: {}",
                        vim.message
                    );
                }
                Ok(())
            })??;
            for (register, input, calls, failure) in [
                ("a", "plugin echo", 1, None),
                ("b", "plugin bad-result", 1, Some("invalid_result")),
                ("c", "plugin missing", 0, Some("unknown_plugin_command")),
                ("d", "plugin ambiguous", 0, Some("ambiguous_plugin_command")),
                ("e", &format!("plugin {alias}"), 1, None),
                ("f", "f9", 1, None),
                ("g", "f10", 1, Some("invalid_result")),
                // The program frame reports a failed script after the guest failed.
                ("h", "plugin bad-result | normal! l", 1, Some("ex_failed")),
                ("i", "echo 1 | plugin echo", 1, None),
                ("j", "if 0 || 1 | plugin echo | endif", 1, None),
                ("k", "echo 1 | plugin echo | plugin echo", 2, None),
                (
                    "l",
                    "try | plugin bad-result | plugin echo | finally | endtry",
                    1,
                    Some("ex_failed"),
                ),
            ] {
                let first = handle.update(app, |ws, w, cx| -> Result<_> {
                    let sent = ws.plugins.request_id;
                    key(ws, "q", w, cx)?;
                    key(ws, register, w, cx)?;
                    match input {
                        "f9" => key(ws, "f9", w, cx)?,
                        "f10" => key(ws, "f10", w, cx)?,
                        _ => {
                            key(ws, "shift-;", w, cx)?;
                            ws.commit_text(input, w, cx);
                            key(ws, "enter", w, cx)?;
                        }
                    }
                    Ok(sent)
                })??;
                wait(handle, app, |ws| {
                    ws.plugins.request_id == first + calls
                        && ws.plugins.pending_native_open.is_none()
                        && ws.plugins.view.runtime_status[&ns].pending == 0
                })
                .await?;
                handle.update(app, |ws, w, cx| -> Result<()> {
                    ensure!(
                        ws.projects.active().editor.vim().doc.cursor == 0,
                        "pipeline continued after {input}"
                    );
                    key(ws, "f8", w, cx)?;
                    key(ws, "q", w, cx)?;
                    ensure!(ws.projects.active().editor.buffer().pinned());
                    Ok(())
                })??;
                run(handle, app, "buffer.unpin", json!({})).await??;
                for cancel in [false, true]
                    .into_iter()
                    .take(if failure.is_none() { 2 } else { 1 })
                {
                    let (task, sent) = handle.update(app, |ws, w, cx| -> Result<_> {
                        let sent = ws.plugins.request_id;
                        let task = ws.execute_command(
                            "vim.macro.play",
                            json!({"register":register}),
                            Call::user(Source::Keyboard),
                            w,
                            cx,
                        );
                        ensure!(!ws.projects.active().editor.buffer().pinned());
                        if calls != 0 {
                            ensure!(
                                task.status() == Status::Running,
                                "{input}: {:?}",
                                task.status()
                            );
                            // The first request was sent, but the UI has not yet
                            // processed its reply, including in the cancellation cases.
                            ensure!(
                                ws.plugins.request_id == sent + 1
                                    && ws.plugins.pending_native_open.is_some(),
                                "{input} did not start its first request"
                            );
                        }
                        if cancel {
                            ensure!(task.cancel());
                        }
                        Ok((task, sent))
                    })??;
                    let result = task.wait().await;
                    if cancel {
                        ensure!(result.is_err_and(|e| e.status == Status::Cancelled));
                    } else if let Some(code) = failure {
                        ensure!(
                            result.as_ref().is_err_and(|e| e.code == code),
                            "{input}: {result:?}"
                        );
                    } else {
                        result?;
                    }
                    wait(handle, app, |ws| {
                        ws.plugins.pending_native_open.is_none()
                            && ws.plugins.view.runtime_status[&ns].pending == 0
                    })
                    .await?;
                    let pinned = handle.update(app, |ws, _, _| -> Result<_> {
                        ensure!(ws.projects.active().editor.vim().doc.cursor == 0);
                        let expected = if cancel { 1 } else { calls };
                        ensure!(
                            ws.plugins.request_id == sent + expected,
                            "{input} sent the wrong number of requests"
                        );
                        Ok(ws.projects.active().editor.buffer().pinned())
                    })??;
                    ensure!(
                        pinned == (failure.is_none() && !cancel),
                        "tail of {input} ran at the wrong time"
                    );
                    if pinned {
                        run(handle, app, "buffer.unpin", json!({})).await??;
                    }
                }
            }
            Ok(())
        },
    )
}
