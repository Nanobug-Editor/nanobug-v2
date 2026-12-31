//! Confirm an actual SDK document-edit proposal and use both Ex and host history commands.
use super::{
    Workspace,
    native_editing_tests::{options, step, until, use_session},
};
use crate::grid::workspace::{layout::Focus, native_test};
use anyhow::{Result, ensure};
use nanobug::{
    commands::{Call, Origin, Source, Status},
    plugins::{
        package::InstallStore,
        session::{Session, State},
    },
};
use std::{fs, io::Write, path::PathBuf};
use zip::{ZipWriter, write::SimpleFileOptions};

#[test]
#[ignore = "requires Windows, matching runtime and SDK edit-group wasm32 example"]
fn native_sdk_edit_group_shares_plugin_undo_and_workspace_redo() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path().join("project");
    let profile = temp.path().join("profile");
    fs::create_dir(&root)?;
    fs::write(root.join("README.md"), "one")?;
    fs::write(root.join("two.txt"), "two")?;
    let target = std::env::var_os("CARGO_TARGET_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(env!("NANOBUG_WORKSPACE_DIR")).join("target"));
    let wasm = fs::read(target.join("wasm32-unknown-unknown/release/examples/edit_group.wasm"))?;
    let manifest = br#"
name = "Edit Group"
id = "edit-group"
version = "1.0.0"
permissions = ["read_document", "edit_document"]
[engines]
nanobug = "^0.1.0"
[[modules]]
id = "main"
wasm = "main.wasm"
rule = "detect.js"
[[commands]]
id = "prefix"
title = "Prefix open documents"
module = "main"
contexts = ["editor_normal"]
"#;
    let archive = temp.path().join("edits.zip");
    let mut zip = ZipWriter::new(fs::File::create(&archive)?);
    for (file, bytes) in [
        ("nanobug-plugin.toml", manifest.as_slice()),
        ("main.wasm", wasm.as_slice()),
        ("detect.js", b"return true;".as_slice()),
    ] {
        zip.start_file(file, SimpleFileOptions::default())?;
        zip.write_all(bytes)?;
    }
    zip.finish()?;
    let store = InstallStore::new(profile.clone());
    let package = store.prepare(&archive)?;
    let grants = package.release.manifest.permissions.clone();
    let installed = store.install(package, &grants)?;
    let namespace = installed.release.manifest.identity().namespace();
    let (session, _updates) = Session::start(options(temp.path(), &profile)?);
    native_test::run_async(
        root.clone(),
        options(temp.path(), &profile)?,
        move |workspace| {
            workspace.projects.active_mut().focus_pane(Focus::Editor);
            use_session(workspace, session);
        },
        async move |handle, app| {
            let _temp = temp;
            native_test::prepare_project_layout(handle, app).await?;
            step(app, handle, |ws, w, cx| {
                ws.open(root.join("two.txt"), w, cx);
                ws.sync(w, cx);
                Ok(())
            })?;
            until(app, handle, "edit-group module", |ws| {
                Ok(ws
                    .plugins
                    .view
                    .modules
                    .iter()
                    .any(|(key, state)| key.namespace == namespace && *state == State::Ready))
            })
            .await?;
            step(app, handle, |ws, w, cx| {
                ws.execute_ex_input("plugin prefix", "test", 1, false, w, cx);
                Ok(())
            })?;
            until(app, handle, "edit confirmation", |ws| {
                Ok(ws.plugins.edit_plan.is_some())
            })
            .await?;
            step(app, handle, |ws, w, cx| {
                let contents = |ws: &Workspace| {
                    ws.projects
                        .active()
                        .editor
                        .buffers()
                        .iter()
                        .map(|buffer| buffer.vim.doc.text.clone())
                        .collect::<Vec<_>>()
                };
                ensure!(contents(ws) == ["one", "two"]);
                for call in [
                    Call::restricted(Origin::User(Source::Pointer), ["plugins.activate"]),
                    Call::user(Source::Direct),
                    Call::user(Source::Keyboard).macro_playback(),
                ] {
                    let result =
                        ws.execute_command("plugins.activate", serde_json::json!({}), call, w, cx);
                    ensure!(
                        result.status() == Status::Denied,
                        "a delegated approval was accepted"
                    );
                    ensure!(contents(ws) == ["one", "two"]);
                }
                ws.execute_command(
                    "plugins.activate",
                    serde_json::json!({}),
                    Call::user(Source::Keyboard),
                    w,
                    cx,
                )
                .into_ready()
                .unwrap()?;
                ensure!(contents(ws) == ["prefix one", "prefix two"]);
                ws.execute_ex_input("undo-plugin", "test", 1, false, w, cx);
                ensure!(contents(ws) == ["one", "two"]);
                ws.execute_command(
                    "workspace.redo_group",
                    serde_json::json!({}),
                    Call::user(Source::Palette),
                    w,
                    cx,
                )
                .into_ready()
                .unwrap()?;
                ensure!(contents(ws) == ["prefix one", "prefix two"]);
                ws.execute_command(
                    "workspace.undo_plugin",
                    serde_json::json!({}),
                    Call::user(Source::Palette),
                    w,
                    cx,
                )
                .into_ready()
                .unwrap()?;
                ensure!(contents(ws) == ["one", "two"]);
                ensure!(fs::read_to_string(root.join("README.md"))? == "one");
                ensure!(fs::read_to_string(root.join("two.txt"))? == "two");
                Ok(())
            })
        },
    )
}
