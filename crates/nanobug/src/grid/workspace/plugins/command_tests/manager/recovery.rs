//! Startup recovery and package retries require an explicit grant for their actual command.
use super::*;
use nanobug::plugins::session::Action;

#[test]
#[ignore = "requires native Windows and command-bridge SDK example"]
fn native_manager_resume_requires_its_own_grant_after_interrupted_startup() -> Result<()> {
    let (folder, options, owner) = settings_fixture()?;
    let recovery = folder.path().join("plugins/startup.json");
    fs::write(&recovery, r#"{"attempts":2,"running":true}"#)?;
    native_test::run_async_visible(
        folder.path().join("project"),
        options,
        |_| {},
        async move |handle, app| {
            native_test::prepare_project_layout(handle, app).await?;
            wait(handle, app, |ws| ws.plugins.view.core_only).await?;
            run(handle, app, "plugins.open_manager", json!({})).await??;
            select(handle, app, |target| {
                matches!(target, Target::Action(Action::ResumePlugins))
            })
            .await?;
            only(handle, app, "plugins.activate").await?;
            ensure!(handle.update(app, |ws, _, _| ws.plugins.view.core_only)?);
            run(handle, app, "plugins.activate", json!({})).await??;
            ensure!(!handle.update(app, |ws, _, _| ws.plugins.view.core_only)?);
            ensure!(serde_json::from_slice::<Value>(&fs::read(recovery)?)?["running"] == false);
            wait(handle, app, |ws| {
                ws.plugins.view.runtime_status.contains_key(&owner)
            })
            .await?;
            ensure!(
                run(handle, app, "plugins.resume", json!({}))
                    .await?
                    .is_err()
            );
            Ok(())
        },
    )
}

#[test]
#[ignore = "requires native Windows and command-bridge SDK example"]
fn native_manager_shortcut_link_preserves_the_call_and_reports_denial() -> Result<()> {
    let (folder, options) = fixture()?;
    let owner = install(
        &folder.path().join("plugins"),
        "ShortcutGuest",
        "experiments.commands='commands-1'",
        "[[commands]]\nid='legacy'\ntitle='Legacy'\nmodule='main'\napi={access='user'}",
    )?;
    native_test::run_async_visible(
        folder.path().join("project"),
        options,
        |_| {},
        async move |handle, app| {
            open_settings(handle, app, &owner).await?;
            let id = nanobug::plugins::package::command_id(&owner, "legacy");
            wait(handle, app, |ws| {
                ws.command_registry().definition(&id).is_some()
            })
            .await?;
            select(
                handle,
                app,
                |target| matches!(target,Target::ConfigureShortcut(command) if command==&id),
            )
            .await?;
            use nanobug::commands::{Origin, Status};
            let open = |app: &mut AsyncApp, grant: &str| {
                handle.update(app, |ws, w, cx| {
                    let user = Call::restricted(Origin::User(Source::Menu), [grant]);
                    ws.execute_command("plugins.activate", json!({}), user, w, cx)
                })
            };
            ensure!(open(app, "keymap.open")?.wait().await.unwrap_err().status == Status::Denied);
            ensure!(handle.update(app, |ws, _, _| ws.plugins.open && ws.palette.is_none())?);
            // Opening the settings page requires user origin. Changing a key also needs keymap.write.
            open(app, "plugins.activate")?.wait().await?;
            ensure!(handle.update(app, |ws, _, _| {
                !ws.plugins.open
                    && ws
                        .palette
                        .as_ref()
                        .and_then(|p| p.selected())
                        .is_some_and(|item| item.id == id)
            })?);
            let change = handle.update(app, |ws, w, cx| {
                let user = Call::restricted(Origin::User(Source::Menu), ["plugins.activate"]);
                ws.execute_command(
                    "keymap.edit",
                    json!({"scope":"session","bindings":[
                        {"keys":"F12","command":id}
                    ]}),
                    user,
                    w,
                    cx,
                )
            })?;
            ensure!(change.wait().await.unwrap_err().status == Status::Denied);
            Ok(())
        },
    )
}

#[test]
#[ignore = "requires native Windows and command-bridge SDK example"]
fn native_manager_cancel_pending_uninstall_keeps_the_busy_generation() -> Result<()> {
    use nanobug::commands::Status;
    let (folder, options) = fixture()?;
    let owner = install(
        &folder.path().join("plugins"),
        "BusyGuest",
        "permissions=['change_files']",
        "",
    )?;
    native_test::run_async_visible(
        folder.path().join("project"),
        options,
        |_| {},
        async move |handle, app| {
            native_test::prepare_project_layout(handle, app).await?;
            wait(handle, app, |ws| {
                ws.plugins
                    .view
                    .modules
                    .values()
                    .any(|state| *state == State::Ready)
            })
            .await?;
            let (lease, ended) = async_channel::bounded(1);
            let (reply, admitted) = async_channel::bounded(1);
            let generation = handle.update(app, |ws, _, _| -> Result<u64> {
                let view = &ws.plugins.view;
                let key = view
                    .modules
                    .keys()
                    .find(|key| key.namespace == owner)
                    .unwrap()
                    .clone();
                let generation = view.runtime_status[&owner].generation;
                ws.plugins
                    .session
                    .as_ref()
                    .unwrap()
                    .send(Action::BeginFileWrite {
                        owner: key,
                        digest: view.installed[0].release.digest.clone(),
                        generation,
                        ended,
                        reply,
                    })?;
                Ok(generation)
            })??;
            admitted.recv().await?.map_err(anyhow::Error::msg)?;
            run(handle, app, "plugins.open_manager", json!({})).await??;
            for cancel in ["plugins.activate", "plugins.escape"] {
                let execute = |app: &mut AsyncApp, id: &str| {
                    handle.update(app, |ws, win, cx| {
                        ws.execute_command(id, json!({}), Call::user(Source::Keyboard), win, cx)
                    })
                };
                let remove = execute(app, "plugins.uninstall")?;
                ensure!(remove.status() == Status::Running);
                let approval = execute(app, "plugins.accept_review")?;
                wait(handle, app, |ws| ws.plugins.view.waiting_for_operations).await?;
                only(handle, app, cancel).await?;
                ensure!(remove.status() == Status::Running && approval.status() == Status::Running);
                run(handle, app, cancel, json!({})).await??;
                ensure!(remove.wait().await.unwrap_err().status == Status::Cancelled);
                ensure!(approval.wait().await.unwrap_err().status == Status::Cancelled);
                ensure!(
                    handle.update(app, |ws, _, _| !ws.plugins.view.waiting_for_operations
                        && ws.plugins.view.runtime_status[&owner].generation == generation)?
                );
                ensure!(
                    run(handle, app, "plugins.cancel_install", json!({}))
                        .await?
                        .is_err()
                );
            }
            drop(lease);
            Ok(())
        },
    )
}

#[test]
#[ignore = "requires native Windows and command-bridge SDK example"]
fn native_manager_retry_settings_returns_the_current_modules_rejection() -> Result<()> {
    let (folder, options) = fixture()?;
    let owner = install(
        &folder.path().join("plugins"),
        "RejectedGuest",
        "[settings.reject]\ntitle='Reject updates'\ndefault=true",
        "",
    )?;
    native_test::run_async_visible(
        folder.path().join("project"),
        options,
        |_| {},
        async move |handle, app| {
            open_settings(handle, app, &owner).await?;
            let initial = |ws: &Workspace| {
                ws.plugins
                    .view
                    .settings_errors
                    .values()
                    .any(|error| error == "Initial settings rejected")
            };
            wait(handle, app, initial).await?;
            select(handle, app, |target| {
                matches!(target, Target::Action(Action::RetrySettings(_)))
            })
            .await?;
            only(handle, app, "plugins.activate").await?;
            ensure!(handle.update(app, |ws, _, _| initial(ws))?);
            let result = run(handle, app, "plugins.activate", json!({})).await?;
            ensure!(result.is_err(), "retry reported success before rejection");
            ensure!(
                handle.update(app, |ws, _, _| ws
                    .plugins
                    .view
                    .settings_errors
                    .values()
                    .any(|error| error == "Retried settings rejected"))?,
                "the new rejection was not published, result {result:?}"
            );
            Ok(())
        },
    )
}
