//! Keep deferred writes tied to a live caller through the last save check.
mod repository;
mod sensitive;

use super::super::keymaps::key;
use super::*;
use crate::grid::workspace::{plugins::TrustPrompt, projects::WorkspaceTabs};
use nanobug::plugins::session::View;

const RELAY: &str = "[[commands]]\nid='relay'\ntitle='Relay'\nmodule='main'\napi={access='background',public=true,parameters=[{name='destination',kind='json'},{name='args',kind='json'}],result='json'}";
const WRITER: &str = "permissions=['read_document','edit_document','change_files','execute_commands']\nexperiments.commands='commands-1'";

fn existing_tabs(first: &Path, second: &Path) -> WorkspaceTabs {
    // Match native_test::run_async_visible for both already-open projects.
    let mut tabs = WorkspaceTabs::new(vec![first.to_owned(), second.to_owned()]);
    for index in 0..2 {
        tabs.project_mut(index).trust_prompt = TrustPrompt::OnRequest;
    }
    tabs
}

fn checker(profile: &Path) -> Result<String> {
    install(
        profile,
        "Checker",
        "permissions=['observe_commands','before_save']\nexperiments.commands='commands-1'",
        COMMANDS,
    )
}

fn draft(ws: &mut Workspace) {
    ws.projects.active_mut().editor.edit(|vim, _| {
        vim.doc.replace(0..vim.doc.text.len(), "draft", true);
        nanobug::vim::Action::None
    });
}

pub(in super::super) fn watch_writes(
    ws: &mut Workspace,
    window: &mut gpui::Window,
    cx: &mut gpui::Context<Workspace>,
) {
    ws.activate_input_mappings();
    for line in [
        "let g:writes = 0",
        "autocmd BufWritePre * let g:writes = g:writes + 1",
        "autocmd BufWritePost * let g:writes = g:writes + 10",
    ] {
        ws.run_vim(|vim, reg| vim.execute_ex_line(line, reg), window, cx);
    }
}

pub(in super::super) fn check_writes(
    ws: &mut Workspace,
    window: &mut gpui::Window,
    cx: &mut gpui::Context<Workspace>,
    expected: &str,
) -> Result<()> {
    ws.run_vim(
        |vim, reg| vim.execute_ex_line("echo g:writes", reg),
        window,
        cx,
    );
    ensure!(ws.projects.active().editor.vim().message == expected);
    Ok(())
}

#[test]
#[ignore = "requires Windows GPUI, matching runtime and NANOBUG_COMMAND_BRIDGE_WASM"]
fn native_guest_save_permission_expires_with_the_actual_requester() -> Result<()> {
    let (folder, options) = fixture()?;
    let profile = folder.path().join("plugins");
    let root = folder.path().join("project");
    let path = root.join("README.md");
    fs::write(&path, "before")?;
    let other = folder.path().join("second");
    fs::create_dir(&other)?;
    fs::write(other.join("README.md"), "untouched")?;
    let writer = install(&profile, "Writer", WRITER, RELAY)?;
    let relay = command_id(&writer, "relay");
    let checker = checker(&profile)?;
    fs::create_dir_all(profile.join("data/commands"))?;
    fs::write(
        profile.join("data/commands/user.toml"),
        format!(
            r#"
[[commands]]
id="user.write"
name="Save from guest"
steps=[
    {{command="{relay}", name="ack", args={{destination={{value={{scope="host",id="file.save"}}}},args={{value={{}}}}}}}},
    {{command="buffer.pin"}}
]
output={{reply={{from="steps.ack"}}}}
"#
        ),
    )?;
    native_test::run_async_with_tabs(
        existing_tabs(&root, &other),
        options,
        true,
        |ws| {
            ws.projects
                .active_mut()
                .focus_pane(crate::grid::workspace::layout::Focus::Editor)
        },
        async move |handle, app| {
            native_test::prepare_project_layout(handle, app).await?;
            let ready = |ws: &Workspace| {
                ws.command_registry().definition("user.write").is_some()
                    && ws
                        .command_registry()
                        .definition(&command_id(&checker, "listen"))
                        .is_some()
            };
            wait(handle, app, ready).await?;
            ensure!(
                listen(handle, app, &checker, check("allow", 0, 1000))
                    .await
                    .context("install checker")?["status"]
                    == "success"
            );
            let generation = handle.update(app, |ws, w, cx| {
                watch_writes(ws, w, cx);
                draft(ws);
                ws.projects.active().editor.vim().doc.save_generation()
            })?;
            for case in ["reject", "cancel", "edit", "switch", "reinstall", "success"] {
                wait(handle, app, ready).await?;
                let task = handle.update(app, |ws, w, cx| -> Result<_> {
                    ws.command_confirmations = Default::default();
                    let task = ws.execute_command(
                        "user.write",
                        json!({}),
                        Call::user(Source::Menu),
                        w,
                        cx,
                    );
                    ensure!(
                        task.status() == Status::Running && ws.command_prompt.is_some(),
                        "{case} expected real approval"
                    );
                    key(ws, if case == "reject" { "n" } else { "y" }, w, cx)?;
                    ensure!(ws.command_prompt.is_none());
                    if case == "reject" {
                        return Ok(task);
                    }
                    // Drive a single publication through the same workspace ingress while
                    // retaining this UI turn. Neither the checker nor its reply is simulated.
                    wait_for_session(ws, |view| !view.command_requests.is_empty())?;
                    let previous = ws.plugins.view.clone();
                    ws.plugins.update_view(&ws.input_mappings);
                    let before = ws.plugins.view.runtime_status[&checker].completed;
                    ws.process_plugin_commands(&previous, w, cx);
                    ensure!(!ws.saving.is_empty() && ws.command_prompt.is_none());
                    wait_for_session(ws, |view| view.runtime_status[&checker].completed > before)?;
                    ensure!(
                        !ws.plugins
                            .session
                            .as_ref()
                            .unwrap()
                            .view()
                            .command_requests
                            .is_empty()
                    );
                    match case {
                        "cancel" => ensure!(task.cancel()),
                        "edit" => {
                            ws.projects.active_mut().editor.edit(|vim, _| {
                                vim.doc.replace(0..5, "manual", true);
                                nanobug::vim::Action::None
                            });
                        }
                        "switch" => {
                            ws.execute_command(
                                "project.select",
                                json!({"index":1}),
                                Call::user(Source::Menu),
                                w,
                                cx,
                            )
                            .into_ready()
                            .unwrap()?;
                            ensure!(ws.projects.active().editor.vim().doc.text == "untouched");
                        }
                        "reinstall" => {
                            let session = ws.plugins.session.as_ref().unwrap();
                            let scope = ws.projects.active().plugin_scope;
                            let present = |view: &View| {
                                view.registered_commands(scope).any(|cmd| cmd.id() == relay)
                            };
                            session.send(Action::Uninstall(writer.clone()))?;
                            wait_for_session(ws, |view| {
                                !present(view)
                                    && view.installed.len() == 1
                                    && view.command_requests.is_empty()
                            })?;
                            let install = session.install_zips(vec![profile.join("Writer.zip")])?;
                            wait_for_session(ws, present)?;
                            ensure!(install.recv_blocking()?[0].result.is_ok());
                        }
                        _ => {}
                    }
                    Ok(task)
                })??;
                let outcome = task.wait().await;
                wait(handle, app, |ws| {
                    ws.saving.is_empty() && ws.plugins.view.command_requests.is_empty()
                })
                .await?;
                if case == "switch" {
                    handle.update(app, |ws, _, _| -> Result<()> {
                        ensure!(
                            ws.caption_enabled(),
                            "unexpected modal after project switch: {:?}",
                            ws.shortcut_modal()
                        );
                        Ok(())
                    })??;
                    run(handle, app, "project.select", json!({"index":0}))
                        .await?
                        .context("return to project")?;
                    wait(handle, app, ready).await?;
                }
                let success = case == "success";
                match case {
                    "reject" | "cancel" => ensure!(
                        outcome.is_err_and(|e| e.status == Status::Cancelled),
                        "{case}"
                    ),
                    "success" => {
                        ensure!(
                            outcome.context("fresh save")?["reply"]
                                == json!({"status":"success","value":null})
                        )
                    }
                    _ => ensure!(
                        outcome.is_err_and(|e| e.status == Status::Unavailable),
                        "{case}"
                    ),
                }
                ensure!(
                    fs::read_to_string(&path)? == if success { "draft" } else { "before" },
                    "{case} wrote unexpectedly"
                );
                ensure!(fs::read_to_string(other.join("README.md"))? == "untouched");
                handle.update(app, |ws, w, cx| -> Result<()> {
                    let editor = &ws.projects.active().editor;
                    ensure!(
                        editor.buffer().pinned() == success
                            && editor.vim().doc.modified() != success,
                        "{case}"
                    );
                    ensure!(
                        editor.vim().doc.text == if case == "edit" { "manual" } else { "draft" }
                    );
                    ensure!(editor.vim().doc.save_generation() == generation + u64::from(success));
                    check_writes(ws, w, cx, "0")?;
                    if case == "edit" {
                        draft(ws);
                    }
                    Ok(())
                })??;
                let seen = notices(handle, app, &checker)
                    .await
                    .with_context(|| format!("{case} notices"))?;
                ensure!(
                    seen.as_array()
                        .is_some_and(|v| v.len() == usize::from(case != "reject")),
                    "{case} wrong number of checks"
                );
            }
            run(handle, app, "file.save", json!({})).await??;
            handle.update(app, |ws, w, cx| check_writes(ws, w, cx, "11"))?
        },
    )
}

#[test]
#[ignore = "requires Windows GPUI, matching runtime and NANOBUG_COMMAND_BRIDGE_WASM"]
fn native_retired_save_checker_cannot_veto_an_independent_user_write() -> Result<()> {
    with_save_guest(async |handle, app, owner, path| {
        ensure!(listen(handle, app, &owner, check("veto", 0, 1000)).await?["status"] == "success");
        let (task, generation) = handle.update(app, |ws, w, cx| -> Result<_> {
            let generation = ws.projects.active().editor.vim().doc.save_generation();
            let session = ws.plugins.session.as_ref().unwrap();
            let before = session.view().runtime_status[&owner].completed;
            let task = ws.execute_command("file.save", json!({}), Call::user(Source::Menu), w, cx);
            ensure!(task.status() == Status::Running && !ws.saving.is_empty());
            wait_for_session(ws, |view| view.runtime_status[&owner].completed > before)?;
            ws.plugins
                .session
                .as_ref()
                .unwrap()
                .send(Action::SetEnabled(owner.clone(), false))?;
            let scope = ws.projects.active().plugin_scope;
            wait_for_session(ws, |view| view.save_hooks(scope).is_empty())?;
            Ok((task, generation))
        })??;
        task.wait().await?;
        ensure!(fs::read_to_string(path)? == "draft");
        handle.update(app, |ws, _, _| -> Result<()> {
            ensure!(
                ws.saving.is_empty()
                    && ws.projects.active().editor.vim().doc.save_generation() == generation + 1
            );
            Ok(())
        })?
    })
}

#[test]
#[ignore = "requires Windows GPUI, matching runtime and NANOBUG_COMMAND_BRIDGE_WASM"]
fn native_composite_replaced_while_a_save_check_is_pending_cannot_commit() -> Result<()> {
    with_save_guest(async |handle, app, owner, path| {
        ensure!(listen(handle, app, &owner, check("allow", 0, 1000)).await?["status"] == "success");
        let (save, generation) = handle.update(app, |ws, w, cx| -> Result<_> {
            let mut catalog: nanobug::commands::composites::Catalog = toml::from_str(
                r#"
[[commands]]
id='user.store'
name='Save and update tab'
steps=[{command='file.save'},{command='user.update'}]
[[commands]]
id='user.update'
name='Update'
steps=[{command='buffer.pin'}]
"#,
            )?;
            ws.replace_composites(&catalog)?;
            let generation = ws.projects.active().editor.vim().doc.save_generation();
            let save = ws.execute_command("user.store", json!({}), Call::user(Source::Menu), w, cx);
            ensure!(save.status() == Status::Running && !ws.saving.is_empty());
            // Same public IDs, same signatures, different child. The supervisor runs the
            // real Allow callback, but the UI cannot commit its result during this turn.
            catalog.commands[1].steps[0].command = "buffer.unpin".into();
            ws.replace_composites(&catalog)?;
            Ok((save, generation))
        })??;
        let result = save.wait().await;
        ensure!(
            fs::read_to_string(&path)? == "before",
            "revoked sequence wrote after the save check"
        );
        ensure!(result == Err(Failure::unavailable("changed_command")));
        handle.update(app, |ws, _, _| -> Result<()> {
            let editor = &ws.projects.active().editor;
            ensure!(editor.vim().doc.save_generation() == generation);
            ensure!(
                editor.vim().doc.modified() && !editor.buffer().pinned() && ws.saving.is_empty()
            );
            Ok(())
        })??;
        let received = notices(handle, app, &owner).await?;
        ensure!(
            received.as_array().is_some_and(|v| v.len() == 1) && received[0]["check"] == "allow"
        );
        run(handle, app, "user.store", json!({})).await??;
        ensure!(fs::read_to_string(path)? == "draft");
        ensure!(
            handle.update(app, |ws, _, _| ws
                .projects
                .active()
                .editor
                .vim()
                .doc
                .save_generation())?
                == generation + 1
        );
        Ok(())
    })
}
