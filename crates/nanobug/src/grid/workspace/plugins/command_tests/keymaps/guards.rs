//! Real plugin publication while a user command is awaiting a decision.
use super::super::events::guards::{check_writes, watch_writes};
use super::*;
use gpui::EntityInputHandler;
use nanobug::commands::Status;

fn with_publisher(
    test: impl AsyncFnOnce(
        WindowHandle<Workspace>,
        &mut AsyncApp,
        String,
        std::path::PathBuf,
    ) -> Result<()>
    + 'static,
) -> Result<()> {
    let (folder, options) = fixture()?;
    let profile = folder.path().join("plugins");
    let root = folder.path().join("project");
    let file = root.join("README.md");
    fs::write(&file, "before")?;
    let owner = install(
        &profile,
        "Publisher",
        "experiments.commands='commands-1'\n[settings.publish]\ntitle='publish'\ndefault=true",
        "",
    )?;
    let alias = command_id(&owner, "runtime-alias");
    fs::create_dir_all(profile.join("data/commands"))?;
    fs::write(
        profile.join("data/commands/user.toml"),
        format!(
            r#"
[[commands]]
id='user.write'
name='Save and call guest'
steps=[
    {{command='user.force'}},
    {{command='{alias}'}},
    {{command='buffer.pin'}}
]
[[commands]]
id='user.force'
name='Save'
steps=[{{command='file.save',args={{force={{value=true}}}}}}]
[[commands]]
id='user.local'
name='Local'
steps=[{{command='user.input'}},{{command='buffer.pin'}}]
[[commands]]
id='user.input'
name='Input'
steps=[{{command='edit.replace_selection'}}]
[[commands]]
id='user.saved'
name='Save then edit'
steps=[{{command='user.force'}},{{command='user.input'}},{{command='{alias}'}},{{command='buffer.pin'}}]
"#
        ),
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
                ws.command_registry().definition("user.write").is_some()
            })
            .await?;
            test(handle, app, owner, file).await
        },
    )
}

#[test]
#[ignore = "requires Windows GPUI, matching runtime and NANOBUG_COMMAND_BRIDGE_WASM"]
fn native_composite_revocation_before_approval_cannot_authorize_a_write() -> Result<()> {
    with_publisher(async |handle, app, owner, file| {
        let alias = command_id(&owner, "runtime-alias");
        let (save, generation) = handle.update(app, |ws, w, cx| -> Result<_> {
            ws.projects.active_mut().editor.edit(|vim, _| {
                vim.doc.replace(0..6, "draft", true);
                nanobug::vim::Action::None
            });
            let generation = ws.projects.active().editor.vim().doc.save_generation();
            let save = ws.execute_command("user.write", json!({}), Call::user(Source::Menu), w, cx);
            ensure!(save.status() == Status::Running && ws.command_prompt.is_some());
            ws.plugins
                .session
                .as_ref()
                .unwrap()
                .send(Action::SetEnabled(owner.clone(), false))?;
            Ok((save, generation))
        })??;
        wait(handle, app, |ws| {
            ws.command_registry().definition(&alias).is_none()
                && ws.command_registry().definition("user.write").is_none()
        })
        .await?;
        handle.update(app, |ws, w, cx| -> Result<()> {
            if ws.command_prompt.is_some() {
                key(ws, "y", w, cx)?;
            }
            ensure!(ws.command_prompt.is_none());
            Ok(())
        })??;
        let result = save.wait().await;
        ensure!(
            fs::read_to_string(&file)? == "before",
            "late approval wrote the draft"
        );
        ensure!(
            result.is_err_and(|e| e.code == "changed_command" || e.status == Status::Cancelled)
        );
        handle.update(app, |ws, _, _| -> Result<()> {
            let editor = &ws.projects.active().editor;
            ensure!(editor.vim().doc.save_generation() == generation);
            ensure!(editor.vim().doc.modified() && editor.vim().doc.text == "draft");
            ensure!(!editor.buffer().pinned());
            Ok(())
        })?
    })
}

#[test]
#[ignore = "requires Windows GPUI, matching runtime and NANOBUG_COMMAND_BRIDGE_WASM"]
fn native_composite_republished_alias_cannot_inherit_the_old_approval_or_confirmation_cache()
-> Result<()> {
    with_publisher(async |handle, app, owner, file| {
        let alias = command_id(&owner, "runtime-alias");
        let (task, before, history) = handle.update(app, |ws,w,cx| -> Result<_> {
            let invalid: nanobug::commands::composites::Catalog = toml::from_str(&format!(
                "[[commands]]\nid='user.rollback'\nname='Rollback'\nrollback=true\nsteps=[{{command='edit.replace_selection'}},{{command='{alias}'}}]"
            ))?;
            ensure!(ws.replace_composites(&invalid).unwrap_err().code == "unsafe_rollback");
            watch_writes(ws,w,cx);
            ws.projects.active_mut().editor.edit(|vim,_| {
                vim.doc.replace(0..6, "draft", true);
                nanobug::vim::Action::None
            });
            let doc = &ws.projects.active().editor.vim().doc;
            let before = (doc.opening,doc.revision,doc.save_generation());
            let history = doc.undo_branches();
            let task = ws.execute_command("user.write",json!({}),Call::user(Source::Menu),w,cx);
            ensure!(task.status() == Status::Running && ws.command_prompt.is_some());
            ws.plugins.session.as_ref().unwrap().send(Action::SetEnabled(owner.clone(),false))?;
            Ok((task,before,history))
        })??;
        wait(handle, app, |ws| {
            ws.command_registry().definition("user.write").is_none()
        })
        .await?;
        handle.update(app, |ws, _, _| {
            ws.plugins
                .session
                .as_ref()
                .unwrap()
                .send(Action::SetEnabled(owner.clone(), true))
        })??;
        wait(handle, app, |ws| {
            ws.command_registry().definition("user.write").is_some()
        })
        .await?;
        handle.update(app, |ws, w, cx| -> Result<()> {
            if ws.command_prompt.is_some() {
                key(ws, "y", w, cx)?;
            }
            Ok(())
        })??;
        ensure!(
            task.wait()
                .await
                .is_err_and(|e| e.code == "changed_command" || e.status == Status::Cancelled)
        );
        ensure!(fs::read_to_string(&file)? == "before");
        let fresh = handle.update(app, |ws, w, cx| -> Result<_> {
            let editor = &ws.projects.active().editor;
            let doc = &editor.vim().doc;
            ensure!((doc.opening, doc.revision, doc.save_generation()) == before);
            ensure!(
                doc.undo_branches() == history
                    && doc.text == "draft"
                    && doc.modified()
                    && !editor.buffer().pinned()
            );
            check_writes(ws, w, cx, "0")?;
            let task = ws.execute_command("user.write", json!({}), Call::user(Source::Menu), w, cx);
            ensure!(
                task.status() == Status::Running && ws.command_prompt.is_some(),
                "fresh approval required"
            );
            key(ws, "y", w, cx)?;
            Ok(task)
        })??;
        fresh.wait().await?;
        ensure!(fs::read_to_string(file)? == "draft");
        handle.update(app, |ws, w, cx| -> Result<()> {
            let editor = &ws.projects.active().editor;
            ensure!(editor.buffer().pinned() && editor.vim().doc.save_generation() == before.2 + 1);
            check_writes(ws, w, cx, "11")
        })?
    })
}

#[test]
#[ignore = "requires Windows GPUI, matching runtime and NANOBUG_COMMAND_BRIDGE_WASM"]
fn native_composite_retirement_keeps_the_approved_write_but_stops_late_input() -> Result<()> {
    with_publisher(async |handle, app, owner, file| {
        let (task, generation) = handle.update(app, |ws, w, cx| -> Result<_> {
            watch_writes(ws, w, cx);
            ws.projects.active_mut().editor.edit(|vim, _| {
                vim.doc.replace(0..6, "draft", true);
                nanobug::vim::Action::None
            });
            let generation = ws.projects.active().editor.vim().doc.save_generation();
            let task = ws.execute_command("user.saved", json!({}), Call::user(Source::Menu), w, cx);
            ensure!(task.status() == Status::Running && ws.command_prompt.is_some());
            key(ws, "y", w, cx)?;
            Ok((task, generation))
        })??;
        wait(handle, app, |ws| {
            ws.command_prompt.is_some()
                && ws.projects.active().editor.vim().doc.save_generation() == generation + 1
        })
        .await?;
        ensure!(fs::read_to_string(&file)? == "draft");
        handle.update(app, |ws, w, cx| {
            ws.replace_text_in_range(None, "late edit", w, cx);
            ws.plugins
                .session
                .as_ref()
                .unwrap()
                .send(Action::SetEnabled(owner.clone(), false))
        })??;
        wait(handle, app, |ws| {
            ws.command_registry().definition("user.saved").is_none()
        })
        .await?;
        handle.update(app, |ws, w, cx| -> Result<()> {
            if ws.command_prompt.is_some() {
                key(ws, "enter", w, cx)?;
            }
            Ok(())
        })??;
        ensure!(
            task.wait()
                .await
                .is_err_and(|e| e.code == "changed_command" || e.status == Status::Cancelled)
        );
        handle.update(app, |ws, w, cx| -> Result<()> {
            let editor = &ws.projects.active().editor;
            ensure!(
                editor.vim().doc.save_generation() == generation + 1 && !editor.buffer().pinned()
            );
            ensure!(editor.vim().doc.text == "draft" && !editor.vim().doc.modified());
            check_writes(ws, w, cx, "11")?;
            key(ws, "u", w, cx)?;
            ensure!(ws.projects.active().editor.vim().doc.text == "before");
            Ok(())
        })??;
        ensure!(fs::read_to_string(file)? == "draft");
        Ok(())
    })
}

#[test]
#[ignore = "requires Windows GPUI, matching runtime and NANOBUG_COMMAND_BRIDGE_WASM"]
fn native_composite_unrelated_guest_refresh_preserves_pending_local_input() -> Result<()> {
    with_publisher(async |handle, app, owner, _| {
        let task = handle.update(app, |ws, w, cx| -> Result<_> {
            let task = ws.execute_command("user.local", json!({}), Call::user(Source::Menu), w, cx);
            ensure!(task.status() == Status::Running && ws.command_prompt.is_some());
            ws.plugins
                .session
                .as_ref()
                .unwrap()
                .send(Action::SetEnabled(owner, false))?;
            Ok(task)
        })??;
        wait(handle, app, |ws| {
            ws.command_registry().definition("user.write").is_none()
        })
        .await?;
        handle.update(app, |ws, w, cx| -> Result<()> {
            ensure!(ws.command_prompt.is_some());
            ws.replace_text_in_range(None, "local ", w, cx);
            key(ws, "enter", w, cx)
        })??;
        task.wait().await?;
        handle.update(app, |ws, _, _| -> Result<()> {
            let editor = &ws.projects.active().editor;
            ensure!(editor.vim().doc.text == "local before" && editor.buffer().pinned());
            Ok(())
        })?
    })
}

#[test]
#[ignore = "requires Windows GPUI, matching runtime and NANOBUG_COMMAND_BRIDGE_WASM"]
fn native_composite_incompatible_guest_refresh_disables_callers_before_any_step() -> Result<()> {
    let (folder, options) = fixture()?;
    let profile = folder.path().join("plugins");
    let flags = "experiments.commands='commands-1'";
    let first = "[[commands]]\nid='echo'\ntitle='Echo'\nmodule='main'\napi={aliases=['say'],access='user',parameters=[{name='flag',kind='bool'}],result='json'}";
    let owner = install(&profile, "Publisher", flags, first)?;
    let update = archive(
        &profile,
        "Publisher",
        "2.0.0",
        flags,
        &first.replace("'bool'", "'string'"),
    )?;
    let alias = command_id(&owner, "say");
    fs::create_dir_all(profile.join("data/commands"))?;
    fs::write(
        profile.join("data/commands/user.toml"),
        format!(
            r#"
[[commands]]
id='user.before'
name='Pin then ask'
steps=[{{command='buffer.pin'}},{{command='user.ask'}}]
[[commands]]
id='user.ask'
name='Ask'
steps=[{{command='{alias}',args={{flag={{value=true}}}}}}]
[[commands]]
id='user.local'
name='Local'
steps=[{{command='buffer.pin'}}]
"#
        ),
    )?;
    native_test::run_async_visible(
        folder.path().join("project"),
        options,
        |_| {},
        async move |handle, app| {
            native_test::prepare_project_layout(handle, app).await?;
            wait(handle, app, |ws| {
                ws.command_registry().definition("user.before").is_some()
            })
            .await?;
            run(handle, app, "user.before", json!({})).await??;
            run(handle, app, "buffer.unpin", json!({})).await??;
            handle.update(app, |ws, _, _| -> Result<()> {
                let session = ws.plugins.session.as_ref().unwrap();
                let scope = ws.projects.active().plugin_scope;
                // Hold one UI turn until the supervisor has the new instance ready.
                // This reproduces a busy editor seeing both publications in one update.
                let installed = session.install_zips(vec![update])?;
                wait_for_session(ws, |current| {
                    current
                        .installed
                        .iter()
                        .any(|r| r.release.manifest.version.major == 2)
                        && current
                            .registered_commands(scope)
                            .any(|c| c.id() == command_id(&owner, "echo"))
                })?;
                ensure!(installed.recv_blocking()?[0].result.is_ok());
                Ok(())
            })??;
            wait(handle, app, |ws| {
                ws.command_registry()
                    .definition(&alias)
                    .is_some_and(|def| def.parameters[0].kind == nanobug::commands::Type::String)
            })
            .await?;
            let result = run(handle, app, "user.before", json!({})).await?;
            handle.update(app, |ws, _, _| -> Result<()> {
                ensure!(
                    !ws.projects.active().editor.buffer().pinned(),
                    "invalid plan executed an earlier step"
                );
                ensure!(result.is_err() && ws.command_registry().definition("user.ask").is_none());
                ensure!(ws.command_registry().definition("user.before").is_none());
                Ok(())
            })??;
            run(handle, app, "user.local", json!({})).await??;
            ensure!(handle.update(app, |ws, _, _| {
                ws.projects.active().editor.buffer().pinned()
            })?);
            Ok(())
        },
    )
}
