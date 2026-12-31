//! Uninstall, inspect the retained release and remove only the selected data.
use super::super::super::Detail;
use super::*;
use nanobug::commands::Status;
use nanobug::plugins::session::{Action, ConfigScope};

#[test]
#[ignore = "requires native Windows and command-bridge SDK example, no credential writes"]
fn native_manager_cleanup_reviews_the_retained_release_before_cleaning_settings() -> Result<()> {
    let (folder, options, owner) = settings_fixture()?;
    let profile = folder.path().join("plugins");
    native_test::run_async_visible(
        folder.path().join("project"),
        options,
        |_| {},
        async move |handle, app| {
            open_settings(handle, app, &owner).await?;
            all_projects(handle, app).await?;
            edit_sample(handle, app, "false").await?;
            run(handle, app, "plugins.finish_input", json!({})).await??;
            select_apply(handle, app).await?;
            run(handle, app, "plugins.apply", json!({})).await??;
            run(handle, app, "plugins.back", json!({})).await??;
            run(handle, app, "plugins.back", json!({})).await??;
            open_removed(handle, app, &owner).await?;
            select(handle, app, |target| {
                matches!(target, Target::Detail(Detail::Cleanup))
            })
            .await
            .context("cleanup page")?;
            run(handle, app, "plugins.activate", json!({})).await??;
            select(handle, app, |target| matches!(target, Target::CleanLocal)).await?;
            run(handle, app, "plugins.activate", json!({})).await??;
            ensure!(handle.update(app, |ws, _, _| {
                !ws.plugin_manager_view()
                    .into_action_rows()
                    .iter()
                    .any(|row| matches!(row.target, Target::Action(Action::CleanLocalData { .. })))
            })?);
            run(handle, app, "plugins.activate", json!({})).await??;
            select(handle, app, |target| {
                matches!(
                    target,
                    Target::Action(Action::CleanLocalData {
                        local: true,
                        credentials: false,
                        ..
                    })
                )
            })
            .await
            .context("cleanup apply")?;
            let has_setting = |app: &mut AsyncApp| {
                handle.update(app, |ws, _, _| {
                    ws.plugins.view.configurations[&ConfigScope::AllProjects]
                        .applied
                        .plugin(&owner)
                        .is_some_and(|state| state.settings.contains_key("sample"))
                })
            };
            ensure!(has_setting(app)?);
            only(handle, app, "plugins.activate").await?;
            let clean = |app: &mut AsyncApp| {
                handle.update(app, |ws, win, cx| {
                    ws.execute_command(
                        "plugins.activate",
                        json!({}),
                        Call::user(Source::Keyboard),
                        win,
                        cx,
                    )
                })
            };
            let first = clean(app)?;
            ensure!(first.status() == Status::Running);
            run(handle, app, "plugins.cancel_review", json!({})).await??;
            ensure!(first.wait().await.unwrap_err().status == Status::Cancelled);
            ensure!(has_setting(app)?);
            let second = clean(app)?;
            run(handle, app, "plugins.accept_review", json!({})).await??;
            second.wait().await?;
            ensure!(!has_setting(app)?, "cleanup receipt preceded persistence");
            let third = clean(app)?;
            ensure!(third.status() == Status::Running);
            install(
                &profile,
                "SettingsGuest",
                "[settings.sample]\ntitle='Sample'\ndefault=true\nproject=true",
                "",
            )?;
            ensure!(
                run(handle, app, "plugins.accept_review", json!({}))
                    .await?
                    .is_err()
            );
            ensure!(
                third.wait().await.is_err(),
                "reinstalled release accepted stale cleanup"
            );
            Ok(())
        },
    )
}

async fn open_removed(
    handle: WindowHandle<Workspace>,
    app: &mut AsyncApp,
    owner: &str,
) -> Result<()> {
    let remove = handle.update(app, |ws, win, cx| {
        ws.execute_command(
            "plugins.uninstall",
            json!({"namespace":owner}),
            Call::user(Source::Menu),
            win,
            cx,
        )
    })?;
    ensure!(
        remove.status() == Status::Running,
        "uninstall missing review"
    );
    run(handle, app, "plugins.accept_review", json!({})).await??;
    remove.wait().await?;
    ensure!(handle.update(app, |ws, _, _| {
        ws.plugins.view.retained.contains_key(owner)
    })?);
    if handle.update(app, |ws, _, _| ws.plugin_manager_mode() == "detail")? {
        run(handle, app, "plugins.toggle_pane", json!({})).await??;
    }
    select(handle, app, |target| matches!(target, Target::Retained))
        .await
        .context("retained list")?;
    run(handle, app, "plugins.activate", json!({})).await??;
    select(
        handle,
        app,
        |target| matches!(target,Target::Details(ns) if ns==owner),
    )
    .await
    .context("retained package")?;
    run(handle, app, "plugins.activate", json!({})).await??;

    Ok(())
}

#[test]
#[ignore = "requires native Windows and command-bridge SDK example"]
fn native_manager_reinstall_waits_for_the_review_and_rejects_activation_only() -> Result<()> {
    let (folder, options, owner) = settings_fixture()?;
    native_test::run_async_visible(
        folder.path().join("project"),
        options,
        |_| {},
        async move |handle, app| {
            native_test::prepare_project_layout(handle, app).await?;
            wait(handle, app, |ws| ws.plugins.view.installed.len() == 1).await?;
            run(handle, app, "plugins.open_manager", json!({})).await??;
            open_removed(handle, app, &owner).await?;
            select(handle, app, |target| {
                matches!(target, Target::Action(Action::InspectZip(_)))
            })
            .await?;
            only(handle, app, "plugins.activate").await?;
            let job = handle.update(app, |ws, win, cx| {
                ws.execute_command(
                    "plugins.activate",
                    json!({}),
                    Call::user(Source::Keyboard),
                    win,
                    cx,
                )
            })?;
            ensure!(job.status() == Status::Running);
            wait(handle, app, |ws| ws.plugins.view.review.is_some()).await?;
            ensure!(job.status() == Status::Running);
            run(handle, app, "plugins.cancel_review", json!({})).await??;
            ensure!(job.wait().await.unwrap_err().status == Status::Cancelled);
            ensure!(handle.update(app, |ws, _, _| ws.plugins.view.installed.is_empty())?);
            Ok(())
        },
    )
}
