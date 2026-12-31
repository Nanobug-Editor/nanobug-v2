//! The manager must acknowledge the actual operation against its original owner.
use super::super::{Input, Prompt, Target};
use super::*;
mod recovery;
mod retained;

async fn select(
    handle: WindowHandle<Workspace>,
    app: &mut AsyncApp,
    accepts: impl Fn(&Target) -> bool,
) -> Result<()> {
    let index = handle
        .update(app, |ws, _, _| {
            ws.plugin_manager_view()
                .into_action_rows()
                .iter()
                .position(|row| !row.disabled && accepts(&row.target))
        })?
        .context("missing settings action")?;
    let pane = handle.update(app, |ws, _, _| match ws.plugin_manager_mode() {
        "detail" => "detail",
        "list" => "source",
        _ => "list",
    })?;
    run(
        handle,
        app,
        "plugins.select",
        json!({"pane":pane,"index": index}),
    )
    .await?
    .context("select settings row")?;
    Ok(())
}

fn settings_fixture() -> Result<(tempfile::TempDir, Options, String)> {
    let (folder, options) = fixture()?;
    let owner = install(
        &folder.path().join("plugins"),
        "SettingsGuest",
        "[settings.sample]\ntitle='Sample'\ndefault=true\nproject=true",
        "",
    )?;
    Ok((folder, options, owner))
}

async fn open_settings(
    handle: WindowHandle<Workspace>,
    app: &mut AsyncApp,
    owner: &str,
) -> Result<()> {
    native_test::prepare_project_layout(handle, app).await?;
    wait(handle, app, |ws| {
        ws.plugins
            .view
            .installed
            .iter()
            .any(|record| record.release.manifest.identity().namespace() == owner)
    })
    .await?;
    run(handle, app, "plugins.open_manager", json!({})).await??;
    run(handle, app, "plugins.settings", json!({"namespace":owner})).await??;
    wait(handle, app, |ws| {
        ws.plugins
            .scope()
            .is_some_and(|scope| ws.plugins.view.configurations.contains_key(&scope))
    })
    .await?;
    Ok(())
}

async fn edit_sample(
    handle: WindowHandle<Workspace>,
    app: &mut AsyncApp,
    value: &str,
) -> Result<()> {
    select(handle, app, |row| matches!(row, Target::Prompt(Input {kind: Prompt::Setting{id,..},..}) if id == "sample")).await?;
    run(handle, app, "plugins.activate", json!({}))
        .await?
        .context("edit settings row")?;
    ensure!(handle.update(app, |ws, win, cx| ws.plugin_commit(value, win, cx))?);
    Ok(())
}

#[test]
#[ignore = "requires native Windows and command-bridge SDK example"]
fn native_manager_invalid_setting_keeps_input_and_reports_failure() -> Result<()> {
    check_invalid_setting(true)
}

#[test]
#[ignore = "requires offscreen Windows GPUI and command-bridge SDK example"]
fn offscreen_manager_invalid_setting() -> Result<()> {
    check_invalid_setting(false)
}

fn check_invalid_setting(visible: bool) -> Result<()> {
    use crate::grid::render::MessageLevel;
    use gpui::AppContext as _;
    let (folder, options, owner) = settings_fixture()?;
    run_manager_test(
        folder.path().join("project"),
        options,
        visible,
        async move |handle, app| {
            open_settings(handle, app, &owner).await?;
            edit_sample(handle, app, "{").await?;
            let layout = |ws: &Workspace| {
                let area = ws.plugin_manager_area();
                let view = ws.plugin_manager_view();
                (area, view.entries_area(area), view.caret(area))
            };
            let before = handle.update(app, |ws, _, _| layout(ws))?;
            let result = run(handle, app, "plugins.finish_input", json!({})).await?;
            ensure!(
                result.is_err(),
                "invalid JSON acknowledged as success: {result:?}"
            );
            ensure!(handle.update(app, |ws, _, _| {
                ws.plugins
                    .manager
                    .prompt
                    .as_ref()
                    .is_some_and(|input| input.value == "{")
            })?);
            let panel = handle.update(app, |ws, win, cx| -> Result<_> {
                let warning = nanobug::i18n::text("plugin_manager.invalid_json");
                let toast = ws.notifications.latest().context("no invalid JSON toast")?;
                ensure!(toast.matches_message(MessageLevel::Warning, warning));
                let (area, entries, _) = before;
                let layers = ws.notification_layers(cx);
                ensure!(layers.len() == 1 && layers[0].1 == area);
                let bounds = layers[0].0.bounds;
                let viewport = area.pixels(ws.metrics);
                ensure!(bounds.top() > viewport.top() && bounds.right() < viewport.right());
                ensure!(bounds.top() <= viewport.top() + gpui::px(ws.metrics.lh + 0.1));
                ensure!(bounds.right() >= viewport.right() - gpui::px(3. * ws.metrics.cw + 0.1));
                ensure!(ws.accepts_native_text() && layout(ws) == before);
                let (frame, _) = ws.plugin_manager_view().manager_frame(area);
                ensure!(frame.label_ink(warning).is_none());
                ensure!(entries.y == 3, "feedback reserved a row below the tabs");
                ws.run_user_command(
                    "plugins.finish_input",
                    json!({}),
                    Call::user(Source::Keyboard),
                    win,
                    cx,
                );
                ensure!(
                    ws.notification_layers(cx).len() == 1,
                    "generic failure duplicated the warning"
                );
                Ok(layers[0].0.panel.clone())
            })??;
            app.update_window(handle.into(), |_, w, cx| w.draw(cx).clear(cx))?;
            app.background_executor()
                .timer(Duration::from_millis(240))
                .await;
            app.update_window(handle.into(), |_, w, cx| w.draw(cx).clear(cx))?;
            handle.update(app, |_, _, cx| -> Result<()> {
                ensure!(
                    panel.read(cx).presented_at().is_some(),
                    "the modal manager hid its toast"
                );
                ensure!(panel.read(cx).row_labels(1).join("").contains("JSON"));
                Ok(())
            })??;
            app.background_executor()
                .timer(Duration::from_millis(2010))
                .await;
            ensure!(handle.update(app, |ws, _, cx| {
                ws.notification_layers(cx).is_empty()
                    && ws.accepts_native_text()
                    && layout(ws) == before
            })?);
            run(handle, app, "plugins.cancel_input", json!({})).await??;
            Ok(())
        },
    )
}

#[test]
#[ignore = "requires native Windows and command-bridge SDK example"]
fn native_manager_receipts_do_not_follow_package_switches_or_reopened_windows() -> Result<()> {
    use crate::grid::render::MessageLevel;

    fn invoke(
        ws: &mut Workspace,
        id: &str,
        args: Value,
        window: &mut gpui::Window,
        cx: &mut gpui::Context<Workspace>,
    ) -> nanobug::commands::Execution {
        ws.execute_command(id, args, Call::user(Source::Menu), window, cx)
    }

    let (folder, options, owner) = settings_fixture()?;
    let other = install(&folder.path().join("plugins"), "ZOtherGuest", "", "")?;
    let second = folder.path().join("second");
    fs::create_dir(&second)?;
    native_test::run_async(
        folder.path().join("project"),
        options,
        |_| {},
        async move |handle, app| {
            start_session(handle, app).await?;
            native_test::prepare_project_layout(handle, app).await?;
            run(handle, app, "plugins.open_manager", json!({})).await??;
            select(
                handle,
                app,
                |row| matches!(row, Target::Details(ns) if ns == &owner),
            )
            .await?;
            let before = handle.update(app, |ws, _, _| {
                ws.plugin_manager_view()
                    .entries_area(ws.plugin_manager_area())
            })?;
            // The next supervisor operation publishes a different message before the UI
            // consumes the disable receipt. Only the package's own feedback may be shown.
            let disabled = handle.update(app, |ws, w, cx| -> Result<_> {
                use nanobug::plugins::session::{Action, ConfigEdit, ConfigScope};
                let task = invoke(ws, "plugins.disable", json!({"namespace":owner}), w, cx);
                let session = ws.plugins.session.as_ref().context("no supervisor")?;
                session.send(Action::EditConfig(
                    ConfigScope::AllProjects,
                    ConfigEdit::ToggleFormatOnSave("md".into()),
                ))?;
                wait_for_session(ws, |view| {
                    view.message == nanobug::i18n::text("plugin_feedback.draft_saved")
                })?;
                Ok(task)
            })??;
            disabled.wait().await?;
            handle.update(app, |ws, _, cx| -> Result<()> {
                ensure!(
                    ws.plugins.view.installed.iter().any(|record| {
                        record.release.manifest.identity().namespace() == owner && !record.enabled
                    }),
                    "receipt arrived before the disabled package was published"
                );
                let notice = ws
                    .notifications
                    .latest()
                    .context("missing disable receipt")?;
                let message = nanobug::i18n::text("plugin_feedback.disabled");
                ensure!(
                    notice.matches_message(MessageLevel::Info, message),
                    "unrelated supervisor message in package receipt: {}",
                    notice.message()
                );
                ensure!(ws.notification_layers(cx).len() == 1);
                let (frame, list) = ws
                    .plugin_manager_view()
                    .manager_frame(ws.plugin_manager_area());
                ensure!(list.context("no package list")?.0 == before);
                ensure!(frame.label_ink(message).is_none());
                Ok(())
            })??;
            select(
                handle,
                app,
                |row| matches!(row, Target::Details(ns) if ns == &other),
            )
            .await?;
            ensure!(
                handle.update(app, |ws, _, cx| ws.notification_layer(cx).is_none())?,
                "the other package inherited the previous receipt"
            );
            select(
                handle,
                app,
                |row| matches!(row, Target::Details(ns) if ns == &owner),
            )
            .await?;
            ensure!(
                handle.update(app, |ws, _, cx| ws.notification_layer(cx).is_none())?,
                "returning to a package replayed an old receipt"
            );
            // Keep the UI turn open so each real supervisor reply arrives after navigation.
            for (action, switch) in [
                ("plugins.enable", "reopen"),
                ("plugins.disable", "package"),
                ("plugins.enable", "revisit"),
                ("plugins.disable", "project"),
            ] {
                let task = handle.update(app, |ws, w, cx| -> Result<_> {
                    let task = invoke(ws, action, json!({"namespace":owner}), w, cx);
                    ensure!(task.status() == nanobug::commands::Status::Running);
                    match switch {
                        "reopen" => {
                            invoke(ws, "plugins.back", json!({}), w, cx).into_ready().unwrap()?;
                            invoke(ws, "plugins.open_manager", json!({}), w, cx).into_ready().unwrap()?;
                        }
                        "package" | "revisit" => {
                            for selected in [&other, &owner] {
                                let index = ws.plugin_manager_view().into_action_rows().iter()
                                    .position(|row| matches!(&row.target, Target::Details(ns) if ns == selected))
                                    .context("no matching package")?;
                                invoke(ws, "plugins.select", json!({"pane":"source","index":index}), w, cx)
                                    .into_ready().unwrap()?;
                                ensure!(ws.plugin_manager_view().browser_namespace().as_ref() == Some(selected));
                                if switch == "package" {
                                    break;
                                }
                            }
                        }
                        _ => {
                            let (index, _) = ws.projects.add(second.clone(), None);
                            ws.projects.select(index);
                            ws.sync(w, cx);
                            invoke(ws, "plugins.open_manager", json!({}), w, cx).into_ready().unwrap()?;
                        }
                    }
                    Ok(task)
                })??;
                task.wait().await?;
                ensure!(
                    handle.update(app, |ws, _, cx| ws.notification_layer(cx).is_none())?,
                    "late receipt leaked after {switch}"
                );
                if switch == "package" {
                    select(
                        handle,
                        app,
                        |row| matches!(row, Target::Details(ns) if ns == &owner),
                    )
                    .await?;
                }
            }
            Ok(())
        },
    )
}

#[test]
#[ignore = "requires native Windows and command-bridge SDK example"]
fn native_manager_sampling_and_history_use_the_live_package_and_publish_once() -> Result<()> {
    check_sampling_and_history(true)
}

#[test]
#[ignore = "requires offscreen Windows GPUI and command-bridge SDK example"]
fn offscreen_manager_sampling_and_history() -> Result<()> {
    check_sampling_and_history(false)
}

fn check_sampling_and_history(visible: bool) -> Result<()> {
    use super::super::Detail;
    use nanobug::plugins::session::Action;
    let (folder, options) = fixture()?;
    let owner = install(
        &folder.path().join("plugins"),
        "InspectorGuest",
        "permissions=['change_files']",
        "",
    )?;
    run_manager_test(
        folder.path().join("project"),
        options,
        visible,
        async move |handle, app| {
            open_settings(handle, app, &owner).await?;
            wait(handle, app, |ws| {
                ws.plugins.view.runtime_status.contains_key(&owner)
            })
            .await?;
            run(handle, app, "plugins.detail", json!({"index":3})).await??;
            select(handle, app, |row| {
                matches!(row, Target::Action(Action::SampleRuntime(_, true)))
            })
            .await?;
            only(handle, app, "plugins.activate").await?;
            run(handle, app, "plugins.activate", json!({})).await??;
            ensure!(handle.update(app, |ws, _, _| ws.plugins.view.sampling.contains(&owner))?);
            select(handle, app, |row| {
                matches!(row, Target::Action(Action::SampleRuntime(_, false)))
            })
            .await?;
            run(handle, app, "plugins.sample_runtime", json!({})).await??;
            ensure!(handle.update(app, |ws, _, _| !ws.plugins.view.sampling.contains(&owner))?);
            select(handle, app, |row| {
                matches!(row, Target::Detail(Detail::Operations))
            })
            .await?;
            only(handle, app, "plugins.activate").await?;
            run(handle, app, "plugins.activate", json!({})).await??;
            ensure!(
                handle.update(app, |ws, _, _| {
                    ws.plugins.manager.detail_page == Detail::Operations
                        && ws.plugins.manager.selection == 0
                        && ws.plugins.manager.offset == 0
                        && ws
                            .plugins
                            .view
                            .tool_operations
                            .as_ref()
                            .is_some_and(|(ns, _)| ns == &owner)
                        && ws
                            .plugins
                            .view
                            .file_operations
                            .as_ref()
                            .is_some_and(|(ns, _)| ns == &owner)
                })?,
                "receipt returned before the operation history was published"
            );
            select(handle, app, |row| {
                matches!(row, Target::Action(Action::ReviewToolOperations(_)))
            })
            .await?;
            let position =
                |ws: &Workspace| (ws.plugins.manager.selection, ws.plugins.manager.offset);
            let before = handle.update(app, |ws, _, _| position(ws))?;
            run(handle, app, "plugins.review_operations", json!({})).await??;
            ensure!(handle.update(app, |ws, _, _| position(ws) == before)?);
            run(handle, app, "plugins.back", json!({})).await??;
            ensure!(handle.update(app, |ws, _, _| {
                ws.plugins.manager.detail_page == Detail::Overview
                    && ws.plugins.manager.selection == 0
            })?);
            Ok(())
        },
    )
}

#[test]
#[ignore = "requires native Windows and command-bridge SDK example"]
fn native_manager_restore_then_resolve_stages_only_the_reviewed_revision() -> Result<()> {
    use super::super::Detail;
    use nanobug::plugins::session::{Action, ConfigEdit};
    let (folder, options, owner) = settings_fixture()?;
    let root = folder.path().join("project");
    let config = root.join(".nb/plugins.json");
    native_test::run_async_visible(
        root,
        options,
        |_| {},
        async move |handle, app| {
            open_settings(handle, app, &owner).await?;
            edit_sample(handle, app, "false").await?;
            run(handle, app, "plugins.finish_input", json!({})).await??;
            select_apply(handle, app).await?;
            run(handle, app, "plugins.apply", json!({})).await??;
            select(handle, app, |row| {
                matches!(
                    row,
                    Target::Action(Action::EditConfig(_, ConfigEdit::Restore { .. }))
                )
            })
            .await?;
            only(handle, app, "plugins.activate").await?;
            run(handle, app, "plugins.activate", json!({})).await??;
            ensure!(handle.update(app, |ws, _, _| {
                ws.plugins.view.configurations[&ws.plugins.scope().unwrap()]
                    .draft
                    .as_ref()
                    .is_some_and(|draft| {
                        draft
                            .plugin(&owner)
                            .is_none_or(|values| !values.settings.contains_key("sample"))
                    })
            })?);
            let original = fs::read_to_string(&config)?;
            let updated = original.replace("false", "true");
            ensure!(updated != original);
            fs::write(&config, &updated)?;
            wait(handle, app, |ws| {
                ws.plugins.view.configurations[&ws.plugins.scope().unwrap()]
                    .external
                    .is_some()
            })
            .await?;
            select(handle, app, |row| {
                matches!(row, Target::Detail(Detail::Compare))
            })
            .await?;
            run(handle, app, "plugins.activate", json!({})).await??;
            select(handle, app, |row| {
                matches!(row, Target::Action(Action::ResolveConfig(_, _, true)))
            })
            .await?;
            only(handle, app, "plugins.activate").await?;
            run(handle, app, "plugins.activate", json!({})).await??;
            ensure!(handle.update(app, |ws, _, _| {
                let view = &ws.plugins.view.configurations[&ws.plugins.scope().unwrap()];
                ws.plugins.manager.detail_page == Detail::Settings
                    && view.external.is_none()
                    && view
                        .draft
                        .as_ref()
                        .unwrap()
                        .plugin(&owner)
                        .unwrap()
                        .settings["sample"]
                        == true
                    && view.applied.plugin(&owner).unwrap().settings["sample"] == false
            })?);
            Ok(())
        },
    )
}

fn development_fixture() -> Result<(tempfile::TempDir, Options, String)> {
    let folder = tempfile::tempdir()?;
    let project = folder.path().join("project");
    fs::create_dir(&project)?;
    let profile = folder.path().join("devprofile");
    let options = Options::take(
        &mut vec![
            "--plugin-dev-profile".into(),
            profile.clone().into_os_string(),
        ],
        folder.path(),
    )?;
    let store = options.clone().store()?;
    let package = archive(folder.path(), "DevelopmentGuest", "1.0.0", "", "")?;
    let output = folder.path().join("output");
    zip::ZipArchive::new(fs::File::open(package)?)?.extract(&output)?;
    let prepared = store.prepare_directory(&output)?;
    let grants = prepared.release.manifest.permissions.clone();
    let owner = store
        .install(prepared, &grants)?
        .release
        .manifest
        .identity()
        .namespace();
    Ok((folder, options, owner))
}

#[test]
#[ignore = "requires native Windows and command-bridge SDK example"]
fn native_manager_invalid_development_path_warns_without_leaving_the_prompt() -> Result<()> {
    let (folder, options, owner) = development_fixture()?;
    native_test::run_async(
        folder.path().join("project"),
        options,
        |_| {},
        async move |handle, app| {
            start_session(handle, app).await?;
            open_settings(handle, app, &owner).await?;
            all_projects(handle, app).await?;
            select(handle, app, |row| {
                matches!(
                    row,
                    Target::Prompt(Input {
                        kind: Prompt::DevSource { .. },
                        ..
                    })
                )
            })
            .await?;
            run(handle, app, "plugins.activate", json!({})).await??;
            handle.update(app, |ws, window, cx| -> Result<()> {
                ensure!(ws.plugin_commit("folder", window, cx));
                let area = ws.plugin_manager_area();
                let before = ws.plugin_manager_view().caret(area);
                ws.run_user_command(
                    "plugins.finish_input",
                    json!({}),
                    Call::user(Source::Keyboard),
                    window,
                    cx,
                );
                ensure!(
                    ws.notifications
                        .latest()
                        .is_some_and(|toast| toast.matches_message(
                            crate::grid::render::MessageLevel::Warning,
                            nanobug::i18n::text("plugin_manager.invalid_cargo_path"),
                        ))
                );
                ensure!(ws.accepts_native_text() && ws.plugin_manager_view().caret(area) == before);
                ensure!(
                    ws.plugins
                        .manager
                        .prompt
                        .as_ref()
                        .is_some_and(|input| input.value == "folder")
                );
                ensure!(ws.notification_layers(cx).len() == 1);
                Ok(())
            })?
        },
    )
}

#[test]
#[ignore = "requires native Windows, command-bridge SDK example and Cargo with wasm32-unknown-unknown"]
fn native_manager_development_paths_and_rebuild_opt_in_are_separate_writes() -> Result<()> {
    use nanobug::plugins::session::Action;
    let (folder, options, owner) = development_fixture()?;
    let project = folder.path().join("project");
    let store = options.clone().store()?;
    native_test::run_async_visible(
        project,
        options,
        |_| {},
        async move |handle, app| {
            open_settings(handle, app, &owner).await?;
            all_projects(handle, app).await?;
            select(handle, app, |row| {
                matches!(
                    row,
                    Target::Prompt(Input {
                        kind: Prompt::DevSource { .. },
                        ..
                    })
                )
            })
            .await?;
            run(handle, app, "plugins.activate", json!({})).await??;
            let path = folder.path().join("source");
            fs::create_dir(&path)?;
            ensure!(handle.update(app, |ws, win, cx| ws.plugin_commit(
                &path.to_string_lossy(),
                win,
                cx
            ))?);
            only(handle, app, "plugins.finish_input").await?;
            run(handle, app, "plugins.finish_input", json!({})).await??;
            ensure!(handle.update(app, |ws, _, _| {
                ws.plugins
                    .view
                    .developer_settings
                    .get(&owner)
                    .is_some_and(|settings| {
                        settings.source.as_ref() == Some(&path) && !settings.automatic
                    })
            })?);
            select(handle, app, |row| {
                matches!(row, Target::Action(Action::SetDeveloperSettings(..)))
            })
            .await?;
            only(handle, app, "plugins.activate").await?;
            ensure!(handle.update(app, |ws, _, _| {
                !ws.plugins.view.developer_settings[&owner].automatic
            })?);
            select(handle, app, |row| {
                matches!(row, Target::Action(Action::BuildDevelopment(..)))
            })
            .await?;
            // This empty source directory cannot be compiled by Cargo.
            let result = run(handle, app, "plugins.activate", json!({})).await?;
            ensure!(result.is_err(), "failed build was acknowledged as success");
            ensure!(handle.update(app, |ws, _, _| {
                !ws.plugins.view.installing
                    && ws.plugins.view.installed[0]
                        .release
                        .manifest
                        .version
                        .to_string()
                        == "1.0.0"
            })?);
            fs::create_dir(path.join("src"))?;
            fs::write(
                path.join("Cargo.toml"),
                "[package]\nname='main'\nversion='1.0.0'\nedition='2024'\n[lib]\ncrate-type=['cdylib']",
            )?;
            fs::write(
                path.join("src/lib.rs"),
                r#"#![no_std]
#[panic_handler] fn panic(_: &core::panic::PanicInfo) -> ! {loop {}}
static mut INPUT: [u8;262144] = [0;262144];
#[unsafe(no_mangle)] pub extern "C" fn nb_alloc(_:u32) -> u32 {(&raw mut INPUT) as u32}
#[unsafe(no_mangle)] pub extern "C" fn nb_run(_:u32, _:u32) -> u64 {
    let response = b"{}";
    ((response.as_ptr() as u64) << 32) | (response.len() as u64)
}
#[unsafe(no_mangle)] pub extern "C" fn nb_free(_:u32, _:u32) {}
"#,
            )?;
            let previous = store.list()?[0].release.digest.clone();
            select(handle, app, |row| {
                matches!(row, Target::Action(Action::BuildDevelopment(..)))
            })
            .await?;
            run(handle, app, "plugins.build_development", json!({})).await??;
            let current = store.list()?[0].release.digest.clone();
            ensure!(current != previous, "build receipt preceded installation");
            ensure!(handle.update(app, |ws, _, _| !ws.plugins.view.installing
                && ws.plugins.view.installed[0].release.digest == current)?);
            select(handle, app, |row| {
                matches!(row, Target::Action(Action::BuildDevelopment(..)))
            })
            .await?;
            run(handle, app, "plugins.activate", json!({})).await??;
            ensure!(store.list()?[0].release.digest == current);
            Ok(())
        },
    )
}

#[test]
#[ignore = "requires native Windows and command-bridge SDK example, no credential writes"]
fn native_manager_credential_deletion_requires_its_own_review_and_rechecks_the_slot() -> Result<()>
{
    use nanobug::{commands::Status, plugins::session::Action};
    let (folder, options) = fixture()?;
    let profile = folder.path().join("plugins");
    let owner = install(&profile, "SecretGuest", CREDENTIAL_MANIFEST, "")?;
    native_test::run_async_visible(
        folder.path().join("project"),
        options,
        |_| {},
        async move |handle, app| {
            open_settings(handle, app, &owner).await?;
            all_projects(handle, app).await?;
            select(handle, app, |row| {
                matches!(
                    row,
                    Target::Action(Action::DeleteCredential { slot: Some(_), .. })
                )
            })
            .await?;
            ensure!(
                handle.update(app, |ws, _, _| ws
                    .command_registry
                    .available(
                        "plugins.delete_credential",
                        &json!({}),
                        &Call::user(Source::Menu),
                        ws
                    )
                    .is_ok())?,
                "missing separate credential deletion command"
            );
            only(handle, app, "plugins.activate").await?;
            let remove = |app: &mut AsyncApp| {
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
            let job = remove(app)?;
            ensure!(job.status() == Status::Running);
            run(handle, app, "plugins.cancel_review", json!({})).await??;
            ensure!(job.wait().await.unwrap_err().status == Status::Cancelled);
            let job = remove(app)?;
            ensure!(job.status() == Status::Running);
            let replacement = archive(
                &profile,
                "SecretGuest",
                "2.0.0",
                "[settings.login]\ntitle='Login'\ndefault=''",
                "",
            )?;
            let store = InstallStore::new(profile);
            let prepared = store.prepare(&replacement)?;
            let grants = prepared.release.manifest.permissions.clone();
            store.install(prepared, &grants)?;
            ensure!(
                run(handle, app, "plugins.accept_review", json!({}))
                    .await?
                    .is_err()
            );
            ensure!(
                job.wait().await.is_err(),
                "removed slot accepted old review"
            );
            Ok(())
        },
    )
}

const CREDENTIAL_MANIFEST: &str =
    "permissions=['credentials']\n[settings.login]\ntitle='Login'\nsecret=true";

async fn all_projects(handle: WindowHandle<Workspace>, app: &mut AsyncApp) -> Result<()> {
    for _ in 0..2 {
        if handle.update(app, |ws, _, _| ws.plugins.manager.all_projects)? {
            return Ok(());
        }
        select(handle, app, |row| matches!(row, Target::Scope)).await?;
        run(handle, app, "plugins.activate", json!({})).await??;
    }
    ensure!(handle.update(app, |ws, _, _| ws.plugins.manager.all_projects)?);
    Ok(())
}

#[test]
#[ignore = "requires native Windows and command-bridge SDK example, no credential writes"]
fn native_manager_credential_review_cannot_cross_a_package_replacement() -> Result<()> {
    use nanobug::plugins::session::Action;
    let (folder, options) = fixture()?;
    let profile = folder.path().join("plugins");
    let owner = install(&profile, "SecretGuest", CREDENTIAL_MANIFEST, "")?;
    native_test::run_async_visible(
        folder.path().join("project"),
        options,
        |_| {},
        async move |handle, app| {
            open_settings(handle, app, &owner).await?;
            all_projects(handle, app).await?;
            select(handle, app, |row| {
                matches!(
                    row,
                    Target::Prompt(Input {
                        kind: Prompt::Credential { .. },
                        ..
                    })
                )
            })
            .await?;
            run(handle, app, "plugins.activate", json!({})).await??;
            let allowed = |ws: &Workspace| {
                ws.command_registry
                    .available(
                        "plugins.update_credential",
                        &json!({}),
                        &Call::user(Source::Menu),
                        ws,
                    )
                    .is_ok()
            };
            handle.update(app, |ws, win, cx| -> Result<()> {
                protected_field(ws, win, cx)?;
                ensure!(ws.plugin_commit("synthetic field", win, cx));
                ws.key_down(
                    &gpui::KeyDownEvent {
                        keystroke: gpui::Keystroke::parse("enter")?,
                        is_held: false,
                        prefer_character_input: false,
                    },
                    win,
                    cx,
                );
                ensure!(
                    ws.plugins.protects_input() && allowed(ws),
                    "review must work for the original package"
                );
                Ok(())
            })??;
            let replacement = archive(&profile, "SecretGuest", "2.0.0", CREDENTIAL_MANIFEST, "")?;
            let store = InstallStore::new(profile);
            let prepared = store.prepare(&replacement)?;
            let grants = prepared.release.manifest.permissions.clone();
            store.install(prepared, &grants)?;
            ensure!(handle.update(app, |ws, _, _| {
                ws.plugins.send(Action::SetEnabled(owner.clone(), true))
            })?);
            wait(handle, app, |ws| {
                ws.plugins
                    .view
                    .installed
                    .iter()
                    .any(|entry| entry.release.manifest.version.to_string() == "2.0.0")
            })
            .await?;
            handle.update(app, |ws, _, _| -> Result<()> {
                ensure!(ws.plugins.protects_input());
                ensure!(
                    !allowed(ws),
                    "stale credential review permitted a replacement"
                );
                Ok(())
            })??;
            Ok(())
        },
    )
}

/// Exercise editing before the existing approval test. No credential is written.
fn protected_field(
    ws: &mut Workspace,
    win: &mut gpui::Window,
    cx: &mut gpui::Context<Workspace>,
) -> Result<()> {
    use gpui::{EntityInputHandler, KeyDownEvent, Keystroke};
    use nanobug::{commands::Origin, shortcuts::bindings::Keymap};

    let press = |ws: &mut Workspace,
                 name: &'static str,
                 win: &mut gpui::Window,
                 cx: &mut gpui::Context<Workspace>|
     -> Result<()> {
        ws.key_down(
            &KeyDownEvent {
                keystroke: Keystroke::parse(name)?,
                is_held: false,
                prefer_character_input: false,
            },
            win,
            cx,
        );
        Ok(())
    };
    let masked = |ws: &Workspace| ws.plugin_manager_view().plugin_prompt_text(80).1;
    ws.replace_text_in_range(None, "甲👩‍💻", win, cx);
    ensure!(masked(ws) == "••" && ws.shortcut_modal() == Some("credential"));
    ws.replace_keymap(Keymap::new([]), cx);
    press(ws, "backspace", win, cx)?;
    ensure!(
        masked(ws) == "••",
        "an unbound key deleted a credential grapheme"
    );
    cx.write_to_clipboard(gpui::ClipboardItem::new_string("乙".into()));
    press(ws, "ctrl-v", win, cx)?;
    ensure!(
        masked(ws) == "••",
        "the credential read the clipboard without a binding"
    );
    ws.execute_command(
        "keymap.edit",
        json!({"scope":"session","bindings":[
            {"keys":"Backspace","modal":"credential","unbind":true},
            {"keys":"Ctrl+v","modal":"credential","unbind":true},
            {"keys":"F7","modal":"credential","command":"credential.backspace"},
            {"keys":"F8","modal":"credential","command":"credential.paste"},
            {"keys":"F9","modal":"credential","command":"plugins.finish_input"},
            {"keys":"x","text":true,"modal":"credential","command":"credential.backspace"}
        ]}),
        Call::user(Source::Menu),
        win,
        cx,
    )
    .into_ready()
    .unwrap()?;
    for call in [
        Call::restricted(Origin::User(Source::Keyboard), ["credential.paste"]),
        Call::restricted(Origin::Macro, ["credential.paste", "clipboard.read"]),
        Call::user(Source::Direct),
    ] {
        ensure!(
            ws.execute_command("credential.paste", json!({}), call, win, cx)
                .into_ready()
                .unwrap()
                .is_err()
        );
    }
    for name in ["backspace", "ctrl-v", "f9", "x"] {
        press(ws, name, win, cx)?;
        ensure!(masked(ws) == "••");
    }
    press(ws, "f7", win, cx)?;
    ensure!(masked(ws) == "•");
    press(ws, "f8", win, cx)?;
    ensure!(masked(ws) == "••");
    ws.replace_and_mark_text_in_range(None, "zhong", Some(5..5), win, cx);
    press(ws, "f7", win, cx)?;
    press(ws, "f8", win, cx)?;
    ensure!(ws.marked_text_range(win, cx) == Some(0..5));
    ws.replace_text_in_range(None, "中", win, cx);
    ensure!(masked(ws) == "•••");
    ws.execute_command(
        "keymap.edit",
        json!({"scope":"session","bindings":[]}),
        Call::user(Source::Menu),
        win,
        cx,
    )
    .into_ready()
    .unwrap()?;
    for _ in 0..3 {
        press(ws, "backspace", win, cx)?;
    }
    ensure!(masked(ws).is_empty() && ws.accepts_native_text());
    Ok(())
}

#[test]
#[ignore = "requires native Windows and command-bridge SDK example"]
fn native_manager_rejects_an_external_package_replacement_before_staging_settings() -> Result<()> {
    let (folder, options, owner) = settings_fixture()?;
    let profile = folder.path().join("plugins");
    native_test::run_async_visible(
        folder.path().join("project"),
        options,
        |_| {},
        async move |handle, app| {
            open_settings(handle, app, &owner).await?;
            edit_sample(handle, app, "false").await?;
            let replacement = archive(
                &profile,
                "SettingsGuest",
                "2.0.0",
                "[settings.sample]\ntitle='Replacement'\ndefault=true\nproject=true",
                "",
            )?;
            let store = InstallStore::new(profile);
            let prepared = store.prepare(&replacement)?;
            let grants = prepared.release.manifest.permissions.clone();
            store.install(prepared, &grants)?;
            let result = run(handle, app, "plugins.finish_input", json!({})).await?;
            ensure!(result.is_err(), "old draft crossed the package replacement");
            ensure!(handle.update(app, |ws, _, _| {
                let view = &ws.plugins.view.configurations[&ws.plugins.scope().unwrap()];
                view.draft.is_none()
                    && ws
                        .plugins
                        .manager
                        .prompt
                        .as_ref()
                        .is_some_and(|input| input.value == "false")
            })?);
            Ok(())
        },
    )
}

pub(super) async fn select_apply(
    handle: WindowHandle<Workspace>,
    app: &mut AsyncApp,
) -> Result<()> {
    use nanobug::plugins::session::Action;
    select(handle, app, |row| {
        matches!(row, Target::Action(Action::ApplyConfig(_)))
    })
    .await
}

#[test]
#[ignore = "requires native Windows and command-bridge SDK example"]
fn native_manager_apply_rejects_a_bad_type_and_only_acks_the_saved_version() -> Result<()> {
    check_apply_receipts(true)
}

#[test]
#[ignore = "requires offscreen Windows GPUI and command-bridge SDK example"]
fn offscreen_manager_apply_receipts() -> Result<()> {
    check_apply_receipts(false)
}

fn check_apply_receipts(visible: bool) -> Result<()> {
    use crate::grid::render::MessageLevel;
    let (folder, options, owner) = settings_fixture()?;
    run_manager_test(
        folder.path().join("project"),
        options,
        visible,
        async move |handle, app| {
            open_settings(handle, app, &owner).await?;
            edit_sample(handle, app, "7").await?;
            run(handle, app, "plugins.finish_input", json!({})).await??;
            select_apply(handle, app).await?;
            let result = run(handle, app, "plugins.activate", json!({})).await?;
            ensure!(
                result.is_err(),
                "boolean setting accepted a number: {result:?}"
            );
            ensure!(handle.update(app, |ws, _, _| {
                let view = &ws.plugins.view.configurations[&ws.plugins.scope().unwrap()];
                view.apply_issue.is_some()
                    && view.draft.is_some()
                    && view.applied.plugin(&owner).is_none()
                    && ws
                        .notifications
                        .latest()
                        .is_some_and(|toast| toast.level == MessageLevel::Warning)
            })?);
            select(handle, app, |row| matches!(row, Target::Prompt(Input {kind: Prompt::Setting{id,..},..}) if id=="sample")).await?;
            run(handle, app, "plugins.activate", json!({})).await??;
            run(handle, app, "plugins.text", json!({"action":"backspace"})).await??;
            ensure!(handle.update(app, |ws, win, cx| ws.plugin_commit("false", win, cx))?);
            run(handle, app, "plugins.edit_setting", json!({})).await??;
            select_apply(handle, app).await?;
            only(handle, app, "plugins.activate").await?;
            run(handle, app, "plugins.activate", json!({})).await??;
            ensure!(
                handle.update(app, |ws, _, _| {
                    let view = &ws.plugins.view.configurations[&ws.plugins.scope().unwrap()];
                    view.draft.is_none()
                        && ws.notifications.latest().is_some_and(|toast| {
                            toast.matches_message(
                                MessageLevel::Info,
                                nanobug::i18n::text("plugin_feedback.config_applied"),
                            )
                        })
                        && view
                            .applied
                            .plugin(&owner)
                            .is_some_and(|values| values.settings["sample"] == false)
                })?,
                "successful receipt preceded commit"
            );
            Ok(())
        },
    )
}

async fn only(handle: WindowHandle<Workspace>, app: &mut AsyncApp, id: &'static str) -> Result<()> {
    use nanobug::commands::Origin;
    let result = handle
        .update(app, |ws, win, cx| {
            let call = Call::restricted(Origin::User(Source::Menu), [id]);
            ws.execute_command(id, json!({}), call, win, cx)
        })?
        .wait()
        .await;
    ensure!(
        result.is_err(),
        "permission for {id} allowed a separate write"
    );
    Ok(())
}

#[test]
#[ignore = "requires native Windows and command-bridge SDK example"]
fn native_manager_setting_requires_its_own_grant_and_waits_for_the_draft() -> Result<()> {
    let (folder, options, owner) = settings_fixture()?;
    native_test::run_async_visible(
        folder.path().join("project"),
        options,
        |_| {},
        async move |handle, app| {
            open_settings(handle, app, &owner).await?;
            edit_sample(handle, app, "false").await?;
            only(handle, app, "plugins.finish_input").await?;
            let command = handle.update(app, |ws, win, cx| {
                ws.execute_command(
                    "plugins.finish_input",
                    json!({}),
                    Call::user(Source::Keyboard),
                    win,
                    cx,
                )
            })?;
            command.wait().await?;
            handle.update(app, |ws, _, _| -> Result<()> {
                ensure!(ws.plugins.manager.prompt.is_none());
                let config = &ws.plugins.view.configurations[&ws.plugins.scope().unwrap()];
                let draft = config
                    .draft
                    .as_ref()
                    .context("receipt before publication")?;
                ensure!(draft.plugin(&owner).unwrap().settings["sample"] == false);
                ensure!(config.applied.plugin(&owner).is_none());
                Ok(())
            })??;
            Ok(())
        },
    )
}
