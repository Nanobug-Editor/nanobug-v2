//! Run a real, read-only findstr over synthetic stdin in the temporary project.
use super::*;
use nanobug::commands::Execution;

fn repository_tool(profile: &Path) -> Result<String> {
    let executable = Path::new(&std::env::var_os("SystemRoot").context("Windows directory")?)
        .join("System32/findstr.exe");
    install(
        profile,
        "Repository",
        &format!(
            r#"
permissions=['run_tool','change_files','read_document']
experiments.commands='commands-1'
[settings.executable]
title='Executable'
default={}
[tools.fixture]
path_setting='executable'
[tools.fixture.repository]
marker='.sample'
missing_marker='No root'
save_failure='Save cancelled: '"#,
            serde_json::to_string(&executable)?
        ),
        "[[commands]]\nid='repository'\ntitle='Repository'\nmodule='main'\napi={access='user',parameters=[{name='root',kind='string'}]}",
    )
}

fn launch(
    ws: &mut Workspace,
    w: &mut gpui::Window,
    cx: &mut gpui::Context<Workspace>,
    id: &str,
    root: &Path,
) -> Result<Execution<Value>> {
    ws.command_confirmations = Default::default();
    let command = ws.execute_command(id, json!({"root":root}), Call::user(Source::Menu), w, cx);
    ensure!(command.status() == Status::Running && ws.command_prompt.is_some());
    key(ws, "y", w, cx)?;
    ensure!(ws.command_prompt.is_none());
    Ok(command)
}

fn request(
    ws: &mut Workspace,
    w: &mut gpui::Window,
    cx: &mut gpui::Context<Workspace>,
    id: &str,
    root: &Path,
) -> Result<(u64, Execution<Value>)> {
    let command = launch(ws, w, cx, id, root)?;
    wait_for_session(ws, |view| !view.repository_tools.is_empty()).context("tool requested")?;
    let previous = ws.plugins.view.clone();
    ws.plugins.update_view(&ws.input_mappings);
    let (&id, tool) = ws.plugins.view.repository_tools.first_key_value().unwrap();
    ensure!(tool.project == ws.projects.active().plugin_scope && tool.root == root.canonicalize()?);
    ws.prepare_repository_tools(&previous, w, cx);
    ensure!(ws.command_prompt.is_none());
    Ok((id, command))
}

#[test]
#[ignore = "requires Windows GPUI, matching runtime and NANOBUG_COMMAND_BRIDGE_WASM"]
fn native_repository_grant_is_single_use_and_cannot_follow_the_active_tab() -> Result<()> {
    let (folder, options) = fixture()?;
    let profile = folder.path().join("plugins");
    let root = folder.path().join("project");
    let path = root.join("README.md");
    let outside = folder.path().join("outside.txt");
    let other = folder.path().join("second");
    fs::create_dir(&other)?;
    fs::write(root.join(".sample"), "workspace")?;
    fs::write(other.join(".sample"), "workspace")?;
    for file in [&path, &outside, &other.join("README.md")] {
        fs::write(file, "before")?;
    }
    let owner = repository_tool(&profile)?;
    let id = command_id(&owner, "repository");
    let checker = checker(&profile)?;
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
                ws.command_registry().definition(&id).is_some()
                    && ws
                        .command_registry()
                        .definition(&command_id(&checker, "listen"))
                        .is_some()
            };
            wait(handle, app, ready).await?;
            let (scope, neighbor, generation, outside_id) =
                handle.update(app, |ws, w, cx| -> Result<_> {
                    let scope = ws.projects.active().plugin_scope;
                    let neighbor = ws.projects.project(1).plugin_scope;
                    ws.plugins
                        .session
                        .as_ref()
                        .unwrap()
                        .send(Action::SetProjectExecution(scope, true))?;
                    ws.plugins
                        .session
                        .as_ref()
                        .unwrap()
                        .send(Action::SetProjectExecution(neighbor, true))?;
                    let first = ws.projects.active().editor.buffer().id;
                    let generation = ws.projects.active().editor.vim().doc.save_generation();
                    draft(ws);
                    ws.projects.active_mut().editor.open(outside.clone(), 0.)?;
                    draft(ws);
                    let outside_id = ws.projects.active().editor.buffer().id;
                    ensure!(ws.projects.active_mut().editor.select_buffer(first, 0.));
                    watch_writes(ws, w, cx);
                    let second = &mut ws.projects.project_mut(1).editor;
                    second.open(other.join("README.md"), 0.)?;
                    second.edit(|vim, _| {
                        vim.doc.replace(0..6, "second", true);
                        nanobug::vim::Action::None
                    });
                    Ok((scope, neighbor, generation, outside_id))
                })??;
            let allowed = |ws: &Workspace| {
                ready(ws) && ws.plugins.view.project_execution.get(&scope) == Some(&true)
            };
            wait(handle, app, allowed).await?;
            ensure!(
                listen(handle, app, &checker, check("allow", 0, 1000)).await?["status"]
                    == "success"
            );
            for case in ["trust", "replace", "switch"] {
                let mut replacement = None;
                let commands = handle.update(app, |ws, w, cx| -> Result<_> {
                    let before = ws.plugins.session.as_ref().unwrap().view().runtime_status
                        [&checker]
                        .completed;
                    let (ticket, command) = request(ws, w, cx, &id, &root)?;
                    let mut commands = vec![command];
                    ensure!(!ws.saving.is_empty(), "{case} waiting for save");
                    wait_for_session(ws, |view| view.runtime_status[&checker].completed > before)?;
                    let session = ws.plugins.session.as_ref().unwrap();
                    ensure!(session.view().repository_tools.contains_key(&ticket));
                    match case {
                        "trust" => {
                            session.send(Action::SetProjectExecution(scope, false))?;
                            wait_for_session(ws, |view| {
                                view.project_execution.get(&scope) == Some(&false)
                            })?;
                            session.send(Action::SetProjectExecution(scope, true))?;
                            wait_for_session(ws, |view| {
                                view.project_execution.get(&scope) == Some(&true)
                            })?;
                        }
                        "replace" => {
                            session
                                .send(Action::RepositorySaved(ticket, Err("cancelled".into())))?;
                            wait_for_session(ws, |view| view.repository_tools.is_empty())?;
                            // Retain the second publication without starting another save.
                            // Its grant must still be live when the first write resumes.
                            let next = launch(ws, w, cx, &id, &root)?;
                            wait_for_session(ws, |view| !view.repository_tools.is_empty())?;
                            ws.plugins.update_view(&ws.input_mappings);
                            let (&new, tool) =
                                ws.plugins.view.repository_tools.first_key_value().unwrap();
                            ensure!(ticket != new && tool.project == scope);
                            replacement = Some(new);
                            commands.push(next);
                        }
                        _ => {
                            ws.execute_command(
                                "project.select",
                                json!({"index":1}),
                                Call::user(Source::Menu),
                                w,
                                cx,
                            )
                            .into_ready()
                            .unwrap()?;
                            ensure!(ws.projects.active().editor.vim().doc.text == "second");
                            let next =
                                launch(ws, w, cx, &id, &other).context("launch in neighbor")?;
                            wait_for_session(ws, |view| view.repository_tools.len() == 2)
                                .context("concurrent tools")?;
                            let session = ws.plugins.session.as_ref().unwrap();
                            session.send(Action::SetProjectExecution(neighbor, false))?;
                            wait_for_session(ws, |view| {
                                view.project_execution.get(&neighbor) == Some(&false)
                            })?;
                            let live = session.view();
                            ensure!(
                                live.repository_tools.len() == 1
                                    && live.repository_tools.contains_key(&ticket)
                            );
                            commands.push(next);
                        }
                    }
                    Ok(commands)
                })??;
                for (index, command) in commands.into_iter().enumerate() {
                    let outcome = command.wait().await;
                    if case == "switch" && index == 0 {
                        ensure!(outcome.is_err_and(|error| error.status == Status::Unavailable));
                    } else if case == "replace" && index == 0 {
                        ensure!(outcome == Err(Failure::unavailable("superseded")));
                    } else {
                        outcome.with_context(|| format!("{case} command {index}"))?;
                    }
                }
                wait(handle, app, |ws| {
                    ws.saving.is_empty()
                        && (replacement.is_some() || ws.plugins.view.repository_tools.is_empty())
                })
                .await?;
                if let Some(new) = replacement {
                    handle.update(app, |ws, _, _| -> Result<()> {
                        let session = ws.plugins.session.as_ref().unwrap();
                        ensure!(session.view().repository_tools.contains_key(&new));
                        session.send(Action::RepositorySaved(new, Err("cancelled".into())))?;
                        Ok(())
                    })??;
                    wait(handle, app, |ws| {
                        ws.plugins.view.repository_tools.is_empty()
                    })
                    .await?;
                }
                let saved = case == "switch";
                ensure!(
                    fs::read_to_string(&path)? == if saved { "draft" } else { "before" },
                    "{case} wrote under an expired grant"
                );
                ensure!(fs::read_to_string(&outside)? == "before");
                ensure!(fs::read_to_string(other.join("README.md"))? == "before");
                if saved {
                    run(handle, app, "project.select", json!({"index":0})).await??;
                    wait(handle, app, allowed).await?;
                }
                handle.update(app, |ws, w, cx| -> Result<()> {
                    let editor = &ws.projects.active().editor;
                    ensure!(editor.vim().doc.save_generation() == generation + u64::from(saved));
                    ensure!(
                        editor.vim().doc.modified() != saved
                            && ws.projects.project(1).editor.vim().doc.modified()
                    );
                    ensure!(
                        editor
                            .buffers()
                            .iter()
                            .any(|buffer| buffer.id == outside_id && buffer.vim.doc.modified())
                    );
                    check_writes(ws, w, cx, "0")
                })??;
                let received = notices(handle, app, &checker).await?;
                ensure!(
                    received.as_array().is_some_and(|v| v.len() == 1)
                        && received[0]["check"] == "allow"
                );
            }
            handle.update(app, |ws, _, _| {
                ws.plugins
                    .session
                    .as_ref()
                    .unwrap()
                    .send(Action::ReviewToolOperations(owner.clone()))
            })??;
            wait(handle, app, |ws| {
                ws.plugins
                    .view
                    .tool_operations
                    .as_ref()
                    .is_some_and(|(plugin, receipts)| {
                        plugin == &owner && receipts.len() == 1 && receipts[0].code == Some(0)
                    })
            })
            .await?;
            run(handle, app, "file.save", json!({})).await??;
            handle.update(app, |ws, w, cx| check_writes(ws, w, cx, "11"))?
        },
    )
}
