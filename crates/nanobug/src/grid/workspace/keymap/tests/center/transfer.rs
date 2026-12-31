//! Real shortcut settings, two local profiles and an untrusted exchange file.
use super::super::palette::visible_palette;
use super::*;

fn latest_warning(ws: &Workspace, key: &'static str) -> bool {
    ws.notifications.latest().is_some_and(|toast| {
        toast.matches_message(
            crate::grid::render::MessageLevel::Warning,
            nanobug::i18n::text(key),
        )
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_transfer_exports_only_bindings_and_their_transitive_dependencies() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let data = temp.path().join("profile/data");
    fs::create_dir_all(data.join("commands"))?;
    fs::create_dir_all(data.join("keymaps"))?;
    fs::write(data.join("commands/user.toml"), sequences::GRAPH)?;
    fs::write(
        data.join("keymaps/user.toml"),
        r#"# not-for-export
[[bindings]]
keys='F8'
command='user.caller'
primary=true
when='vim.enabled'
[[bindings]]
keys='F9'
command='user.old'
args={lock=false}
"#,
    )?;
    let file = temp.path().join("设置.json");
    run_config_test(temp.path(), async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            open(ws, json!({}), w, cx)?;
            input(ws, "tab 1", w, cx)?;
            ensure!(
                ws.accepts_native_text(),
                "no export path in {}",
                visible_palette(ws, cx)
            );
            ws.replace_text_in_range(None, file.to_str().unwrap(), w, cx);
            input(ws, "ctrl-s", w, cx)?;
            ensure!(file.is_file(), "export failed: {}", last_notice(ws));
            let text = fs::read_to_string(file)?;
            let bundle: serde_json::Value = serde_json::from_str(&text)?;
            let commands = bundle["global"]["commands"].as_array().unwrap();
            ensure!(
                commands.len() == 2
                    && commands.iter().any(|c| c["id"] == "user.old")
                    && commands.iter().any(|c| c["id"] == "user.caller")
            );
            ensure!(
                !text.contains("not-for-export")
                    && !text.contains("user.cycle")
                    && bundle.get("project").is_none()
            );
            let bindings = &bundle["global"]["bindings"];
            ensure!(
                bindings[0]["primary"] == true
                    && bindings[0]["when"] == "vim.enabled"
                    && bindings[1]["args"]["lock"] == false
            );
            ensure!(!ws.projects.active().editor.buffer().pinned());
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_transfer_selects_rows_scopes_and_keeps_migrated_plugin_unbinds() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let data = temp.path().join("profile/data");
    fs::create_dir_all(data.join("commands/projects"))?;
    fs::create_dir_all(data.join("keymaps/projects"))?;
    fs::create_dir_all(temp.path().join("project"))?;
    let owner = sequences::project_key(&temp.path().join("project"));
    fs::write(data.join("commands/user.toml"), sequences::GRAPH)?;
    fs::write(
        data.join("commands/projects").join(&owner),
        "[[commands]]\nid='user.local'\nname='Local'\nsteps=[{command='user.caller'}]\n",
    )?;
    fs::write(
        data.join("commands/projects/other.toml"),
        "never disclose this",
    )?;
    fs::write(
        data.join("keymaps/projects").join(&owner),
        "[[bindings]]\nkeys='F10'\ncommand='user.local'\n",
    )?;
    let plugin = format!("{}.run", "a".repeat(64));
    fs::write(
        data.join("keymaps/user.toml"),
        format!(
            "{}\n[[bindings]]\nkeys=''\ncommand='{plugin}'\nreplace_default=true\nunbind=true\n",
            sequences::DIRECT
        ),
    )?;
    let folder = temp.path().to_owned();
    run_config_test(temp.path(), async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            open(ws, json!({}), w, cx)?;
            input(ws, "tab", w, cx)?;
            for (n, keys) in [
                "down enter down enter down down enter ctrl-s",
                "down enter enter ctrl-s",
                "down down enter down down enter ctrl-s",
            ]
            .into_iter()
            .enumerate()
            {
                let path = folder.join(format!("out{n}.json"));
                input(ws, "1", w, cx)?;
                ws.replace_text_in_range(None, path.to_str().unwrap(), w, cx);
                input(ws, keys, w, cx)?;
                let raw = fs::read_to_string(path)?;
                ensure!(!raw.contains(&owner) && !raw.contains("never disclose"));
                let value: serde_json::Value = serde_json::from_str(&raw)?;
                let entries = value["global"]["bindings"].as_array().unwrap();
                let masked = entries.last().unwrap();
                ensure!(
                    masked["replace_default"] == true
                        && masked["keys"] == ""
                        && masked["unbind"] == true
                        && masked["command"] == plugin
                );
                ensure!(
                    entries.len() == if n == 1 { 2 } else { 1 },
                    "deselected F8 leaked"
                );
                ensure!(value["global"]["commands"].as_array().unwrap().len() == [0, 5, 2][n]);
                if n == 1 {
                    ensure!(value.get("project").is_none())
                } else {
                    ensure!(value["project"]["bindings"][0]["keys"] == "F10");
                    ensure!(
                        value["project"]["commands"].as_array().unwrap().len()
                            == usize::from(n == 2)
                    );
                }
            }
            Ok(())
        })?
    })
}

fn exported(
    folder: &std::path::Path,
    commands: &str,
    bindings: &str,
) -> Result<std::path::PathBuf> {
    let source = folder.join("source");
    let data = source.join("profile/data");
    fs::create_dir_all(data.join("commands"))?;
    fs::create_dir_all(data.join("keymaps"))?;
    fs::write(data.join("commands/user.toml"), commands)?;
    fs::write(data.join("keymaps/user.toml"), bindings)?;
    let path = folder.join("keys.json");
    let file = path.clone();
    run_config_test(&source, async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            open(ws, json!({}), w, cx)?;
            input(ws, "tab 1", w, cx)?;
            ws.replace_text_in_range(None, file.to_str().unwrap(), w, cx);
            input(ws, "ctrl-s", w, cx)?;
            ensure!(file.is_file(), "{}", last_notice(ws));
            Ok(())
        })?
    })?;
    Ok(path)
}

fn preview(
    ws: &mut Workspace,
    file: &std::path::Path,
    w: &mut Window,
    cx: &mut Context<Workspace>,
) -> Result<()> {
    open(ws, json!({}), w, cx)?;
    input(ws, "tab 2", w, cx)?;
    ensure!(ws.accepts_native_text(), "import path input missing");
    ws.replace_text_in_range(None, file.to_str().unwrap(), w, cx);
    input(ws, "ctrl-s", w, cx)?;
    ensure!(
        ws.popup_panel
            .read(cx)
            .row_labels(1)
            .concat()
            .contains(nanobug::i18n::text("transfer.preview")),
        "no preview: {}",
        last_notice(ws)
    );
    Ok(())
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_transfer_long_paths_refuse_overwrite_and_reload_imported_bindings() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let folder = long_profile_root(&temp);
    let file = exported(&folder, sequences::GRAPH, sequences::DIRECT)?;
    let original = fs::read(&file)?;
    let destination = folder.join("destination");
    run_config_test(&destination, async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            open(ws, json!({}), w, cx)?;
            input(ws, "tab 1", w, cx)?;
            ws.replace_text_in_range(None, file.to_str().unwrap(), w, cx);
            input(ws, "ctrl-s", w, cx)?;
            ensure!(latest_warning(ws, "transfer.export_failed"));
            ensure!(
                fs::read(&file)? == original,
                "overwrote the previous export"
            );
            input(ws, "escape escape", w, cx)?;

            preview(ws, &file, w, cx)?;
            input(ws, "ctrl-s escape", w, cx)?;
            ensure!(!ws.modal_open(), "import failed: {}", last_notice(ws));
            ensure!(!ws.projects.active().editor.buffer().pinned());
            Ok(())
        })?
    })?;
    run_config_test(&destination, async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            input(ws, "f8", w, cx)?;
            ensure!(ws.projects.active().editor.buffer().pinned());
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_transfer_preview_cancel_keep_conflicts_and_apply_new_rows_on_restart() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let file = exported(
        temp.path(),
        sequences::GRAPH,
        "[[bindings]]\nkeys='F8'\ncommand='user.caller'\n[[bindings]]\nkeys='F9'\ncommand='buffer.unpin'\n",
    )?;
    let data = temp.path().join("profile/data");
    fs::create_dir_all(data.join("commands"))?;
    fs::create_dir_all(data.join("keymaps"))?;
    const LOCAL: &str = "# local\n[[commands]]\nid='user.old'\nname='Local'\ninputs=[{name='lock',kind='bool',required=true}]\nsteps=[{command='buffer.pin',name='change',args={pinned={value=false}}}]\noutput={state={from='steps.change'}}\n";
    const BINDINGS: &str = "# keep my key\n[[bindings]]\nkeys='f9'\ncommand='buffer.pin'\n";
    fs::write(data.join("commands/user.toml"), LOCAL)?;
    fs::write(data.join("keymaps/user.toml"), BINDINGS)?;
    for first in [true, false] {
        let file = file.clone();
        let data = data.clone();
        run_config_test(temp.path(), async move |handle, app| {
            if first {
                handle.update(app, |ws, w, cx| -> Result<()> {
                    preview(ws, &file, w, cx)?;
                    let shown = visible_palette(ws, cx);
                    ensure!(
                        shown.contains("user.old")
                            && shown.contains("user.caller")
                            && shown.contains("F9"),
                        "{shown}"
                    );
                    input(ws, "escape escape", w, cx)?;
                    ensure!(!ws.modal_open());
                    ensure!(fs::read_to_string(data.join("commands/user.toml"))? == LOCAL);
                    ensure!(fs::read_to_string(data.join("keymaps/user.toml"))? == BINDINGS);
                    preview(ws, &file, w, cx)?;
                    Ok(())
                })??;
                super::super::palette::capture(handle, app, "transfer-preview").await?;
            }
            handle.update(app, |ws, w, cx| -> Result<()> {
                if first {
                    input(ws, "ctrl-s escape", w, cx)?;
                    ensure!(!ws.modal_open(), "{}", last_notice(ws));
                    ensure!(!ws.projects.active().editor.buffer().pinned());
                }
                ensure!(fs::read_to_string(data.join("commands/user.toml"))?.starts_with(LOCAL));
                ensure!(fs::read_to_string(data.join("keymaps/user.toml"))?.starts_with(BINDINGS));
                input(ws, "f9", w, cx)?;
                ensure!(
                    ws.projects.active().editor.buffer().pinned(),
                    "local F9 lost"
                );
                input(ws, "f8", w, cx)?;
                ensure!(
                    !ws.projects.active().editor.buffer().pinned(),
                    "imported F8 not mapped to local definition: {}",
                    last_notice(ws)
                );
                Ok(())
            })?
        })?;
    }
    Ok(())
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_transfer_batch_copies_nested_commands_and_manually_resolves_the_conflicting_key()
-> Result<()> {
    let temp = tempfile::tempdir()?;
    let file = exported(
        temp.path(),
        sequences::GRAPH,
        "[[bindings]]\nkeys='F8'\ncommand='user.caller'\n[[bindings]]\nkeys='F10'\ncommand='user.old'\nargs={lock=false}\n",
    )?;
    let data = temp.path().join("profile/data");
    fs::create_dir_all(data.join("commands"))?;
    fs::create_dir_all(data.join("keymaps"))?;
    fs::write(
        data.join("commands/user.toml"),
        format!(
            "{}\n[[commands]]\nid='user.old_copy'\nname='Already used'\nsteps=[{{command='buffer.unpin'}}]\n",
            sequences::GRAPH.replace("pinned={from='input.lock'}", "pinned={value=false}")
        ),
    )?;
    fs::write(
        data.join("keymaps/user.toml"),
        "[[bindings]]\nkeys='F8'\ncommand='buffer.unpin'\n",
    )?;
    let mut exchange: serde_json::Value = serde_json::from_str(&fs::read_to_string(&file)?)?;
    for key in ["commands", "bindings"] {
        let values = exchange["global"][key].as_array_mut().unwrap();
        values.push(values[0].clone());
    }
    fs::write(&file, serde_json::to_vec(&exchange)?)?;
    run_config_test(temp.path(), async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            preview(ws, &file, w, cx)?;
            input(ws, "m down down enter", w, cx)?;
            ensure!(
                visible_palette(ws, cx).contains("user.old_copy2"),
                "batch copy did not allocate unique IDs: {}",
                visible_palette(ws, cx)
            );
            input(ws, "down down enter", w, cx)?;
            Ok(())
        })??;
        super::super::palette::capture(handle, app, "transfer-conflict").await?;
        handle.update(app, |ws, w, cx| -> Result<()> {
            let shown = visible_palette(ws, cx);
            ensure!(
                shown.contains("buffer.unpin") && shown.contains("user.caller"),
                "{shown}"
            );
            input(ws, "down down enter", w, cx)?;
            ensure!(ws.accepts_native_text());
            ws.replace_text_in_range(None, "F8", w, cx);
            input(ws, "enter", w, cx)?;
            ensure!(
                ws.accepts_native_text(),
                "manual conflict silently overwrote F8"
            );
            input(ws, "ctrl-a", w, cx)?;
            ws.replace_text_in_range(None, "F9", w, cx);
            input(ws, "enter ctrl-s escape", w, cx)?;
            ensure!(!ws.modal_open(), "{}", last_notice(ws));
            let defs: toml::Value =
                toml::from_str(&fs::read_to_string(data.join("commands/user.toml"))?)?;
            let defs = defs["commands"].as_array().unwrap();
            ensure!(defs.len() == 8, "duplicate commands were not coalesced");
            let copied = defs
                .iter()
                .find(|c| c["id"].as_str() == Some("user.caller_copy"))
                .unwrap();
            ensure!(copied["steps"][0]["command"].as_str() == Some("user.old_copy2"));
            input(ws, "f9", w, cx)?;
            ensure!(ws.projects.active().editor.buffer().pinned());
            input(ws, "f10", w, cx)?;
            ensure!(!ws.projects.active().editor.buffer().pinned());
            input(ws, "f9 f8", w, cx)?;
            ensure!(
                !ws.projects.active().editor.buffer().pinned(),
                "local F8 lost"
            );
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses native Windows file sharing and an offscreen workspace"]
fn native_transfer_second_write_fails_then_restores_original_files_after_restart() -> Result<()> {
    use std::os::windows::fs::OpenOptionsExt;
    let temp = tempfile::tempdir()?;
    let file = exported(
        temp.path(),
        sequences::GRAPH,
        "[[bindings]]\nkeys='F8'\ncommand='user.caller'\n",
    )?;
    let data = temp.path().join("profile/data");
    fs::create_dir_all(data.join("keymaps"))?;
    let original = "# local\r\n[[bindings]]\r\nkeys='F8'\r\ncommand='buffer.unpin'\r\n";
    fs::write(data.join("keymaps/user.toml"), original)?;
    for n in 0..3 {
        let file = file.clone();
        let data = data.clone();
        run_config_test(temp.path(), async move |handle, app| {
            let keys = data.join("keymaps/user.toml");
            let commands = data.join("commands/user.toml");
            if n == 0 {
                let lock = fs::OpenOptions::new()
                    .read(true)
                    .share_mode(1)
                    .open(&keys)?;
                handle.update(app, |ws, w, cx| -> Result<()> {
                    preview(ws, &file, w, cx)?;
                    input(ws, "m down enter ctrl-s", w, cx)?;
                    ensure!(
                        visible_palette(ws, cx).contains(nanobug::i18n::text("transfer.preview"))
                    );
                    ensure!(
                        fs::read_to_string(&keys)? == original && !commands.exists(),
                        "partial disk write"
                    );
                    ensure!(
                        ws.command_registry().definition("user.caller").is_none(),
                        "partial activation"
                    );
                    Ok(())
                })??;
                drop(lock);
                handle.update(app, |ws, w, cx| -> Result<()> {
                    input(ws, "ctrl-s escape f8", w, cx)?;
                    ensure!(
                        ws.projects.active().editor.buffer().pinned(),
                        "retry failed: {}",
                        last_notice(ws)
                    );
                    Ok(())
                })??;
            }
            if n == 1 {
                handle.update(app, |ws, w, cx| -> Result<()> {
                    input(ws, "f8", w, cx)?;
                    ensure!(ws.projects.active().editor.buffer().pinned());
                    open(ws, json!({}), w, cx)?;
                    input(ws, "tab 4", w, cx)?;
                    ensure!(
                        visible_palette(ws, cx).contains("commands/user.toml")
                            && visible_palette(ws, cx).contains("keymaps/user.toml"),
                        "restore preview missing: {}",
                        last_notice(ws)
                    );
                    input(ws, "escape 4", w, cx)?;
                    ensure!(commands.exists(), "cancel changed disk");
                    Ok(())
                })??;
                super::super::palette::capture(handle, app, "transfer-restore").await?;
                handle.update(app, |ws, w, cx| input(ws, "ctrl-s escape", w, cx))??;
            }
            if n > 0 {
                handle.update(app, |ws, w, cx| -> Result<()> {
                    ensure!(
                        fs::read_to_string(&keys)? == original && !commands.exists(),
                        "backup differed from prior bytes: {}",
                        last_notice(ws)
                    );
                    ensure!(ws.command_registry().definition("user.caller").is_none());
                    input(ws, "f8", w, cx)?;
                    ensure!(!ws.projects.active().editor.buffer().pinned());
                    Ok(())
                })??;
            }
            Ok(())
        })?;
    }
    Ok(())
}

mod bindings;
mod dependencies;
mod safety;

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_transfer_reinstating_a_skipped_key_never_overwrites_a_manual_decision() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let file = exported(
        temp.path(),
        "",
        "[[bindings]]\nkeys='F8'\ncommand='buffer.pin'\n[[bindings]]\nkeys='F9'\ncommand='buffer.unpin'\n",
    )?;
    let keys = temp.path().join("profile/data/keymaps/user.toml");
    run_config_test(temp.path(), async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            preview(ws, &file, w, cx)?;
            input(ws, "m enter enter down down enter", w, cx)?;
            ws.replace_text_in_range(None, "F9", w, cx);
            input(ws, "enter down enter down enter", w, cx)?;
            ensure!(
                latest_warning(ws, "transfer.occupied"),
                "conflict with an earlier decision was not reported: {}",
                visible_palette(ws, cx)
            );
            ensure!(!keys.exists());
            input(ws, "down enter", w, cx)?;
            ws.replace_text_in_range(None, "F10", w, cx);
            input(ws, "enter ctrl-s escape f9", w, cx)?;
            ensure!(
                ws.projects.active().editor.buffer().pinned(),
                "{}",
                last_notice(ws)
            );
            input(ws, "f10", w, cx)?;
            ensure!(!ws.projects.active().editor.buffer().pinned());
            let doc: toml::Value = toml::from_str(&fs::read_to_string(keys)?)?;
            ensure!(doc["bindings"].as_array().unwrap().len() == 2);
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_transfer_compares_long_identical_captions_arguments_and_conditions_in_a_narrow_view()
-> Result<()> {
    use super::super::palette::capture;
    use gpui::{AppContext, px, size};
    let temp = tempfile::tempdir()?;
    let id = format!("user.{}tail", "long_id_".repeat(8));
    let graph = format!(
        r#"
[[commands]]
id="{id}"
name="Same caption"
steps=[
    {{command="buffer.pin",when="false",args={{pinned={{value=true}}}}}},
    {{command="buffer.pin",when="false",args={{pinned={{value=true}}}}}},
    {{command="buffer.pin",when="false",args={{pinned={{value=true}}}}}},
    {{command="buffer.pin",when="true",args={{pinned={{value=false}}}}}},
]
"#
    );
    let keys = format!("[[bindings]]\nkeys='F8'\ncommand='{id}'\n");
    let file = exported(temp.path(), &graph, &keys)?;
    let data = temp.path().join("profile/data/commands");
    fs::create_dir_all(&data)?;
    fs::write(
        data.join("user.toml"),
        graph
            .replace("when=\"true\"", "when=\"false\"")
            .replace("value=false", "value=true"),
    )?;
    run_config_test(temp.path(), async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            preview(ws, &file, w, cx)?;
            click(ws, 6, 4, w, cx)?;
            let shown = visible_palette(ws, cx);
            ensure!(
                shown.contains("pinned")
                    && shown.contains("when")
                    && shown.contains("false")
                    && shown.contains("true"),
                "invisible difference: {shown}"
            );
            Ok(())
        })??;
        capture(handle, app, "transfer-comparison").await?;
        app.update_window(handle.into(), |_, w, _| w.resize(size(px(570.), px(365.))))?;
        app.background_executor()
            .timer(std::time::Duration::from_millis(150))
            .await;
        app.update_window(handle.into(), |_, w, cx| w.draw(cx).clear(cx))?;
        handle.update(app, |ws, w, cx| -> Result<()> {
            let header = ws.popup_panel.read(cx).row_labels(1).concat();
            ensure!(
                header.contains("1/"),
                "missing overflow indicator: {header}"
            );
            input(
                ws,
                "pagedown pagedown pagedown pagedown pagedown pagedown",
                w,
                cx,
            )?;
            Ok(())
        })??;
        navigation::wheel(handle, app, -100.).await?;
        capture(handle, app, "transfer-comparison-end-small").await?;
        handle.update(app, |ws, w, cx| -> Result<()> {
            let shown = visible_palette(ws, cx);
            ensure!(
                !shown.contains("…tail") && shown.contains("pinned"),
                "last step hidden: {shown}"
            );
            input(ws, "escape enter", w, cx)?;
            Ok(())
        })??;
        navigation::wheel(handle, app, -100.).await?;
        navigation::wheel(handle, app, 100.).await?;
        capture(handle, app, "transfer-comparison-small").await?;
        handle.update(app, |ws, w, cx| -> Result<()> {
            click(ws, 4, 6, w, cx)?;
            input(ws, "ctrl-s", w, cx)?;
            let saved = fs::read_to_string(data.join("user.toml"))?;
            ensure!(saved.contains(&format!("{id}_copy")));
            Ok(())
        })?
    })
}
