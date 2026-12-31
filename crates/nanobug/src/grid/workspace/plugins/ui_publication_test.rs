//! A compiled SDK guest uses the real supervisor, native components and actual paint completion.
use super::{
    Workspace,
    native_editing_tests::{step, until},
};
use crate::grid::workspace::native_test;
use anyhow::{Context as _, Result, ensure};
use gpui::{AppContext, KeyDownEvent, Keystroke};
use nanobug::plugins::{
    package::InstallStore,
    session::{Action, Options},
};
use nanobug_plugin_sdk::{PluginEvent, panel::Content};
use std::{
    fs::{self, File},
    io::Write,
    path::{Path, PathBuf},
    time::Duration,
};
use zip::{ZipWriter, write::SimpleFileOptions};

fn install_scene(temp: &Path, profile: &Path, example: &str, permissions: &str) -> Result<String> {
    let target = std::env::var_os("CARGO_TARGET_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(env!("NANOBUG_WORKSPACE_DIR")).join("target"));
    let wasm = fs::read(target.join(format!(
        "wasm32-unknown-unknown/release/examples/{example}.wasm"
    )))?;
    let id = example.replace('_', "-");
    let manifest = format!(
        "name='UI Publication Fixture'\nid='{id}'\nversion='1.0.0'\npermissions=[{permissions}]\n[engines]\nnanobug='>=0.1.0'\n[experiments]\nui_update={:?}\n[[modules]]\nid='workspace'\nwasm='main.wasm'\nrule='detect.js'\ninteractive=true\n",
        nanobug_plugin_sdk::ui::CONTRACT
    );
    let archive = temp.join("ui.zip");
    let mut zip = ZipWriter::new(File::create(&archive)?);
    for (name, bytes) in [
        ("nanobug-plugin.toml", manifest.as_bytes()),
        ("main.wasm", wasm.as_slice()),
        ("detect.js", b"return true;".as_slice()),
    ] {
        zip.start_file(name, SimpleFileOptions::default())?;
        zip.write_all(bytes)?;
    }
    zip.finish()?;
    let store = InstallStore::new(profile.to_path_buf());
    let package = store.prepare(&archive)?;
    let grants = package.release.manifest.permissions.clone();
    let installed = store.install(package, &grants)?;
    Ok(installed.release.manifest.identity().namespace())
}

#[test]
#[ignore = "requires Windows, matching runtime and SDK ui-publication wasm32 release example"]
fn sdk_scene_receipts_follow_actual_native_paint_and_button_activation() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let project = temp.path().join("project");
    fs::create_dir(&project)?;
    let profile = temp.path().join("profile");
    let namespace = install_scene(temp.path(), &profile, "ui_publication", "")?;
    let options = Options::take(
        &mut vec!["--plugin-profile".into(), profile.into_os_string()],
        temp.path(),
    )?;
    native_test::run_async_visible(
        project,
        options,
        |_| {},
        async move |handle, app| {
            let _keep = temp;
            until(app, handle, "acknowledged SDK patch", |workspace| {
                Ok(workspace
                    .plugins
                    .view
                    .surfaces
                    .iter()
                    .any(|(key, surface)| key.namespace == namespace && surface.revision == 2))
            })
            .await?;
            let key = step(app, handle, |workspace, window, cx| {
                let (key, surface) = workspace
                    .plugins
                    .view
                    .surfaces
                    .iter()
                    .find(|(key, _)| key.namespace == namespace)
                    .context("new publisher")?;
                ensure!(
                    !surface.publication.as_ref().unwrap().is_presented(),
                    "unattached source incorrectly acknowledged as painted"
                );
                let key = key.clone();
                workspace.plugins.surface.attach(key.clone(), surface, true);
                workspace.plugins.open = false;
                workspace.sync(window, cx);
                Ok(key)
            })?;
            until(app, handle, "SDK actual paint", |workspace| {
                Ok(painted(workspace))
            })
            .await?;
            let before =
                app.update_window(handle.into(), |_, window, _| window.render_to_image())??;
            let output = native_test::unified_ui_output()?;
            before.save(output.join("07-sdk-native-before.png"))?;
            let publication_started = std::time::Instant::now();
            step(app, handle, |workspace, window, cx| {
                for key in ["tab", "tab", "enter"] {
                    workspace.key_down(
                        &KeyDownEvent {
                            keystroke: Keystroke::parse(key)?,
                            is_held: false,
                            prefer_character_input: false,
                        },
                        window,
                        cx,
                    );
                }
                Ok(())
            })?;
            until(app, handle, "SDK button patch pixels", |workspace| Ok(painted(workspace) && workspace.plugins.view.surfaces[&key].frame.panel.as_ref().unwrap().panes.iter().any(|pane| matches!(&pane.content, Content::Buttons { items } if items[0].label == "Clicked 1")))).await?;
            let after =
                app.update_window(handle.into(), |_, window, _| window.render_to_image())??;
            after.save(output.join("07-sdk-native-after.png"))?;
            eprintln!(
                "SDK action through guest to observed native paint/readback: {:?} (not GPU presentation timing)",
                publication_started.elapsed()
            );
            ensure!(
                before
                    .pixels()
                    .zip(after.pixels())
                    .filter(|(a, b)| a != b)
                    .count()
                    > 100,
                "accepted button state failed to repaint"
            );
            // The presentation acknowledgement returns through the same real WASM channel.
            app.background_executor()
                .timer(Duration::from_millis(100))
                .await;
            let answer = step(app, handle, |workspace, _, _| {
                let (reply, answer) = async_channel::bounded(1);
                workspace
                    .plugins
                    .session
                    .as_ref()
                    .context("session")?
                    .send(Action::Invoke {
                        key: key.clone(),
                        event: PluginEvent::Command {
                            id: "state".into(),
                            argument: serde_json::Value::Null,
                        },
                        reply: Some(reply),
                        timeout: Duration::from_secs(5),
                    })?;
                Ok(answer)
            })?;
            let result = answer.recv().await?.map_err(anyhow::Error::msg)?;
            let state = result
                .output
                .service_value
                .context("guest diagnostic state")?;
            ensure!(
                state["presented"]
                    .as_array()
                    .is_some_and(|ids| ids.contains(&serde_json::json!(2))),
                "missing real-paint receipt: {state}"
            );
            Ok(())
        },
    )
}

#[test]
#[ignore = "requires Windows, matching runtime and SDK ui-recovery wasm32 release example"]
fn native_sdk_navigation_does_not_grant_the_read_guest_a_user_write() -> Result<()> {
    use super::native_editing_tests::{options, use_session};
    use crate::grid::workspace::layout::Focus;
    use nanobug::commands::{Call, Status};
    use nanobug::plugins::session::Session;
    let temp = tempfile::tempdir()?;
    let project = temp.path().join("project");
    fs::create_dir(&project)?;
    fs::write(project.join("README.md"), "original")?;
    fs::write(project.join("target.txt"), "target")?;
    let profile = temp.path().join("profile");
    let namespace = install_scene(temp.path(), &profile, "ui_recovery", "'read_project'")?;
    let (session, _updates) = Session::start(options(temp.path(), &profile)?);
    native_test::run_async(
        project.clone(),
        options(temp.path(), &profile)?,
        move |ws| {
            ws.projects.active_mut().focus_pane(Focus::Editor);
            use_session(ws, session);
        },
        async move |handle, app| {
            let _keep = temp;
            native_test::prepare_project_layout(handle, app).await?;
            until(app, handle, "SDK publisher", |ws| {
                Ok(ws
                    .plugins
                    .view
                    .surfaces
                    .keys()
                    .any(|key| key.namespace == namespace))
            })
            .await?;
            step(app, handle, |ws, window, cx| {
                ws.open(project.join("README.md"), window, cx);
                ws.sync(window, cx);
                ws.execute_ex_input(
                    "autocmd BufReadPost target.txt write leaked.txt",
                    "test",
                    1,
                    false,
                    window,
                    cx,
                );
                let (key, surface) = ws
                    .plugins
                    .view
                    .surfaces
                    .iter()
                    .find(|(key, _)| key.namespace == namespace)
                    .context("SDK publisher")?;
                ws.plugins.surface.attach(key.clone(), surface, true);
                ws.plugins
                    .session
                    .as_ref()
                    .context("session")?
                    .send(Action::Invoke {
                        key: key.clone(),
                        event: PluginEvent::Command {
                            id: "navigate".into(),
                            argument: serde_json::Value::Null,
                        },
                        reply: None,
                        timeout: Duration::from_secs(5),
                    })?;
                Ok(())
            })?;
            until(app, handle, "file navigation", |ws| {
                Ok(!ws.plugins.view.open_files.is_empty()
                    || ws.projects.active().editor.vim().doc.text == "target")
            })
            .await?;
            step(app, handle, |ws, window, cx| {
                ws.flush_plugin_open_files(window, cx);
                ws.sync(window, cx);
                ensure!(ws.projects.active().editor.vim().doc.text == "target");
                ensure!(ws.plugins.surface.key.is_none());
                ensure!(
                    !project.join("leaked.txt").exists(),
                    "project read permission became a write"
                );
                let replay = ws.execute_command(
                    "file.open",
                    serde_json::json!({"path": project.join("README.md"), "mode": "workspace"}),
                    Call::plugin(namespace, ["file.open"]),
                    window,
                    cx,
                );
                ensure!(replay.status() == Status::Denied);
                ensure!(ws.projects.active().editor.vim().doc.text == "target");
                Ok(())
            })
        },
    )
}

fn painted(workspace: &Workspace) -> bool {
    workspace
        .plugins
        .surface
        .accepted_surface()
        .and_then(|source| source.publication.as_ref())
        .is_some_and(|publication| publication.is_presented())
}
