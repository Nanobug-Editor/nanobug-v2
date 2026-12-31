//! Check a packaged provider through the native Ex, session and document-edit paths.
use super::super::native_editing_tests::{options, step, until, use_session};
use crate::grid::workspace::native_test;
use anyhow::{Context, Result, ensure};
use nanobug::plugins::package::InstallStore;
use std::{fs, path::Path};

#[test]
#[ignore = "requires Windows GPUI, worker and NANOBUG_SQL_PREVIEW_PACKAGE"]
fn native_sql_profile_commands_and_offline_format() -> Result<()> {
    let archive = std::env::var_os("NANOBUG_SQL_PREVIEW_PACKAGE").context("SQL package ZIP")?;
    let temp = tempfile::tempdir()?;
    let project = temp.path().join("workspace");
    let profile = temp.path().join("profile");
    let path = project.join("example.sql");
    fs::create_dir(&project)?;
    let source = "select account,amount from ledger where amount>1;";
    fs::write(&path, source)?;
    let store = InstallStore::new(profile.clone());
    let pending = store.prepare(Path::new(&archive))?;
    let grants = pending.release.manifest.permissions.clone();
    store.install(pending, &grants)?;
    let session = nanobug::plugins::session::Session::start(options(&project, &profile)?).0;
    native_test::run_async(
        project.clone(),
        options(&project, &profile)?,
        move |workspace| use_session(workspace, session),
        async move |window, app| {
            until(app, window, "installed package", |w| {
                Ok(w.plugins.view.profile_definitions.contains_key("sql"))
            })
            .await?;
            step(app, window, |workspace, native, cx| {
                workspace.open(path.clone(), native, cx);
                Ok(())
            })?;
            until(app, window, "generic SQL profile", |w| {
                Ok(w.active_language_profile()
                    .is_some_and(|p| p.id == "generic"))
            })
            .await?;
            let selected = step(app, window, |ws, native, cx| {
                use nanobug::commands::{Call, Origin, Source, Status};
                let args = serde_json::json!({"command":"sqldialect","name":"sqlite"});
                let denied = ws.execute_command(
                    "language.profile",
                    args.clone(),
                    Call::restricted(Origin::User(Source::Menu), ["edit.input"]),
                    native,
                    cx,
                );
                ensure!(
                    denied.status() == Status::Denied,
                    "editing text cannot change project profiles"
                );
                let selected = ws.execute_command(
                    "language.profile",
                    args,
                    Call::user(Source::Menu),
                    native,
                    cx,
                );
                ensure!(
                    selected.status() == Status::Running,
                    "project selection needs a Session receipt"
                );
                Ok(selected)
            })?;
            selected.wait().await?;
            until(app, window, "project dialect acknowledged", |w| {
                Ok(w.active_language_profile()
                    .is_some_and(|p| p.id == "sqlite"))
            })
            .await?;
            for (line, expected) in [
                (":sqldialect access-sql", "access-sql"),
                (":sqldialect! sqlite", "sqlite"),
                (":sqldialect! auto", "access-sql"),
                (":sqldialect auto", "generic"),
            ] {
                step(app, window, |workspace, native, cx| {
                    workspace.run_vim(
                        |vim, register| vim.execute_ex_line(line, register),
                        native,
                        cx,
                    );
                    workspace.sync(native, cx);
                    Ok(())
                })?;
                until(app, window, line, |workspace| {
                    Ok(workspace
                        .active_language_profile()
                        .is_some_and(|p| p.id == expected))
                })
                .await?;
            }
            until(app, window, "formatter", |w| {
                Ok(w.plugins.view.modules.iter().any(|(k, state)| {
                    k.instance.module == "format"
                        && *state == nanobug::plugins::session::State::Ready
                }))
            })
            .await?;
            step(app, window, |workspace, native, cx| {
                workspace.run_vim(
                    |vim, register| vim.execute_ex_line(":format", register),
                    native,
                    cx,
                );
                workspace.sync(native, cx);
                Ok(())
            })?;
            until(app, window, "formatted buffer", |w| {
                Ok(w.projects.active().editor.vim().doc.text.contains('\n'))
            })
            .await?;
            ensure!(fs::read_to_string(&path)? == source);
            Ok(())
        },
    )
}
