use super::*;

const COMPETING: &str = "[[bindings]]\nkeys='F8'\ncommand='buffer.pin'\n[[bindings]]\nkeys='f8'\ncommand='buffer.unpin'\n";

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_transfer_prefix_stops_between_preview_and_conflict_decisions() -> Result<()> {
    use nanobug::i18n::text;
    use std::time::{Duration, Instant};

    let temp = tempfile::tempdir()?;
    let file = exported(
        temp.path(),
        "",
        "[[bindings]]\nkeys='F10'\ncommand='buffer.unpin'\n",
    )?;
    let keys = temp.path().join("profile/data/keymaps/user.toml");
    let original = "[[bindings]]\nkeys='F10'\ncommand='buffer.pin'\n";
    fs::create_dir_all(keys.parent().unwrap())?;
    fs::write(&keys, original)?;
    run_config_test(temp.path(), async move |handle, app| {
        let conflict = handle.update(app, |ws, w, cx| -> Result<_> {
            super::super::super::fields::session_keys(
                ws,
                json!([
                    {"keys":"F8","modal":"keymap","command":"keymap.control","args":{"action":"save"}},
                    {"keys":"F8 F9","modal":"keymap","command":"palette.execute"}
                ]),
                w,
                cx,
            )?;
            preview(ws, &file, w, cx)?;
            input(ws, "f8", w, cx)?;
            ensure!(ws.registered_hint().is_some());
            let area = ws.palette_area().unwrap();
            Ok(ws.metrics.at((area.x + 5) as f32, area.y as f32 + 4.5))
        })??;
        native_test::click(handle, app, conflict)?;
        let replace = handle.update(app, |ws, w, cx| -> Result<_> {
            input(ws, "f9", w, cx)?;
            ensure!(visible_palette(ws, cx).contains(text("transfer.compare")));
            input(ws, "down f8", w, cx)?;
            ensure!(ws.registered_hint().is_some());
            let area = ws.palette_area().unwrap();
            Ok(ws.metrics.at((area.x + 5) as f32, area.y as f32 + 5.5))
        })??;
        native_test::click(handle, app, replace)?;
        handle.update(app, |ws, w, cx| -> Result<()> {
            ws.expire_registered_prefix(Instant::now() + Duration::from_secs(5), w, cx);
            ensure!(visible_palette(ws, cx).contains(text("transfer.preview")));
            ensure!(
                fs::read_to_string(&keys)? == original,
                "stale save applied the import"
            );
            input(ws, "ctrl-s", w, cx)?;
            ensure!(fs::read_to_string(&keys)?.contains("buffer.unpin"));
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_transfer_competing_keys_preview_the_source_winner_and_identify_the_skipped_row()
-> Result<()> {
    let temp = tempfile::tempdir()?;
    let file = exported(temp.path(), "", COMPETING)?;
    run_config_test(&temp.path().join("source"), async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            input(ws, "f8", w, cx)?;
            ensure!(ws.projects.active().editor.buffer().pinned());
            Ok(())
        })?
    })?;
    let keys = temp.path().join("profile/data/keymaps/user.toml");
    run_config_test(temp.path(), async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            preview(ws, &file, w, cx)?;
            let shown = visible_palette(ws, cx);
            ensure!(
                shown.contains(nanobug::i18n::text("transfer.skip"))
                    && shown.contains(nanobug::i18n::text("diagnosis.conflict"))
                    && shown.contains("#1")
                    && shown.contains("buffer.unpin"),
                "skipped competitor has no reason: {shown}"
            );
            ensure!(!keys.exists() && !ws.projects.active().editor.buffer().pinned());
            input(ws, "ctrl-s escape f8", w, cx)?;
            ensure!(ws.projects.active().editor.buffer().pinned());
            let saved: toml::Value = toml::from_str(&fs::read_to_string(keys)?)?;
            ensure!(saved["bindings"].as_array().unwrap().len() == 1);
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_transfer_competing_batch_requires_resolution_and_preserves_manual_keys() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let file = exported(temp.path(), "", COMPETING)?;
    let keys = temp.path().join("profile/data/keymaps/user.toml");
    run_config_test(temp.path(), async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            preview(ws, &file, w, cx)?;
            for batch in ["m down enter", "m down down enter"] {
                input(ws, batch, w, cx)?;
                ensure!(
                    latest_warning(ws, "transfer.occupied") && !keys.exists(),
                    "batch accepted two actions on F8: {}",
                    visible_palette(ws, cx)
                );
                input(ws, "escape", w, cx)?;
                ensure!(visible_palette(ws, cx).contains(nanobug::i18n::text("transfer.skip")));
            }
            input(ws, "down enter down down enter", w, cx)?;
            ensure!(ws.accepts_native_text());
            ws.replace_text_in_range(None, "F9", w, cx);
            input(ws, "enter m down enter ctrl-s escape f8", w, cx)?;
            ensure!(ws.projects.active().editor.buffer().pinned());
            input(ws, "f9", w, cx)?;
            ensure!(!ws.projects.active().editor.buffer().pinned());
            let saved: toml::Value = toml::from_str(&fs::read_to_string(keys)?)?;
            ensure!(saved["bindings"].as_array().unwrap().len() == 2);
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_transfer_competing_plugin_defaults_keep_their_warning_and_disabled_alternatives()
-> Result<()> {
    let temp = tempfile::tempdir()?;
    let plugin = format!("{}.run", "a".repeat(64));
    let file = exported(
        temp.path(),
        "",
        &format!(
            r#"
[[bindings]]
keys=''
command='{plugin}'
replace_default=true
unbind=true
[[bindings]]
keys='F8'
command='{plugin}'
replace_default=true
[[bindings]]
keys='F8'
command='{plugin}'
replace_default=true
enabled=false
[[bindings]]
keys='F9'
unbind=true
[[bindings]]
keys='F9'
command='buffer.pin'
enabled=false
"#
        ),
    )?;
    let keys = temp.path().join("profile/data/keymaps/user.toml");
    fs::create_dir_all(keys.parent().unwrap())?;
    fs::write(&keys, "[[bindings]]\nkeys='f8'\ncommand='buffer.pin'\n")?;
    run_config_test(temp.path(), async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            preview(ws, &file, w, cx)?;
            let shown = visible_palette(ws, cx);
            ensure!(
                shown.contains(nanobug::i18n::text("transfer.keep"))
                    && shown.contains(nanobug::i18n::text("transfer.unknown"))
                    && shown.contains(nanobug::i18n::text("diagnosis.conflict"))
                    && shown.contains("#1"),
                "long plugin ID hid the conflict or the pending review: {shown}"
            );
            input(
                ws,
                "enter enter down enter down enter ctrl-s escape f8 f9",
                w,
                cx,
            )?;
            ensure!(!ws.modal_open() && !ws.projects.active().editor.buffer().pinned());
            let saved: toml::Value = toml::from_str(&fs::read_to_string(keys)?)?;
            let rows = saved["bindings"].as_array().unwrap();
            ensure!(rows.len() == 4);
            ensure!(rows[0]["command"].as_str() == Some(plugin.as_str()));
            ensure!(rows[0]["replace_default"].as_bool() == Some(true));
            ensure!(rows[1]["enabled"].as_bool() == Some(false));
            ensure!(rows[2]["unbind"].as_bool() == Some(true));
            ensure!(rows[3]["enabled"].as_bool() == Some(false));
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_transfer_keeps_disabled_bindings_beside_the_active_key_in_either_order() -> Result<()> {
    let active = "[[bindings]]\nkeys='F8'\ncommand='buffer.pin'\n";
    let disabled = "[[bindings]]\nkeys='F8'\ncommand='buffer.unpin'\nenabled=false\n";
    for bindings in [[active, disabled], [disabled, active]] {
        let temp = tempfile::tempdir()?;
        let file = exported(temp.path(), "", &bindings.concat())?;
        let original = fs::read(&file)?;
        let exported: serde_json::Value = serde_json::from_slice(&original)?;
        ensure!(exported["global"]["bindings"].as_array().unwrap().len() == 2);
        let destination = temp.path().join("destination");
        run_config_test(&destination, async move |handle, app| {
            handle.update(app, |ws, w, cx| -> Result<()> {
                preview(ws, &file, w, cx)?;
                let shown = visible_palette(ws, cx);
                ensure!(
                    shown
                        .matches(nanobug::i18n::text("diagnosis.disabled"))
                        .count()
                        == 1,
                    "cannot identify the disabled binding: {shown}"
                );
                input(ws, "ctrl-s escape", w, cx)?;
                ensure!(!ws.modal_open(), "{}", last_notice(ws));
                ensure!(!ws.projects.active().editor.buffer().pinned());
                Ok(())
            })?
        })?;
        let second = temp.path().join("second.json");
        run_config_test(&destination, async move |handle, app| {
            handle.update(app, |ws, w, cx| -> Result<()> {
                input(ws, "f8", w, cx)?;
                ensure!(ws.projects.active().editor.buffer().pinned());
                open(ws, json!({}), w, cx)?;
                input(ws, "tab 1", w, cx)?;
                ensure!(
                    visible_palette(ws, cx).contains(nanobug::i18n::text("diagnosis.disabled"))
                );
                ws.replace_text_in_range(None, second.to_str().unwrap(), w, cx);
                input(ws, "ctrl-s", w, cx)?;
                ensure!(
                    fs::read(second)? == original,
                    "re-export lost binding state or order"
                );
                Ok(())
            })?
        })?;
    }
    Ok(())
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_transfer_repeated_import_keeps_local_disabled_rows_and_the_previous_backup() -> Result<()>
{
    let temp = tempfile::tempdir()?;
    let disabled = "[[bindings]]\nkeys='F8'\ncommand='buffer.unpin'\nenabled=false\n";
    let file = exported(
        temp.path(),
        "",
        &format!("[[bindings]]\nkeys='F8'\ncommand='buffer.pin'\n{disabled}"),
    )?;
    let keys = temp.path().join("profile/data/keymaps/user.toml");
    fs::create_dir_all(keys.parent().unwrap())?;
    let original = format!("# reviewed locally\n{disabled}import_review='local-review'\n");
    fs::write(&keys, &original)?;
    run_config_test(temp.path(), async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            preview(ws, &file, w, cx)?;
            input(ws, "ctrl-s escape f8", w, cx)?;
            ensure!(ws.projects.active().editor.buffer().pinned());
            let first = fs::read_to_string(&keys)?;
            let doc: toml::Value = toml::from_str(&first)?;
            ensure!(
                first.starts_with(&original) && doc["bindings"].as_array().unwrap().len() == 2,
                "lost local history or duplicated disabled binding: {first}"
            );
            preview(ws, &file, w, cx)?;
            input(ws, "ctrl-s escape", w, cx)?;
            ensure!(fs::read_to_string(&keys)? == first);
            preview(ws, &file, w, cx)?;
            input(ws, "m down enter ctrl-s escape", w, cx)?;
            ensure!(
                fs::read_to_string(&keys)? == first,
                "batch lost the local review"
            );
            open(ws, json!({}), w, cx)?;
            input(ws, "tab 4 ctrl-s escape", w, cx)?;
            ensure!(fs::read_to_string(keys)? == original);
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_transfer_does_not_silently_reactivate_a_locally_disabled_binding() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let file = exported(
        temp.path(),
        "",
        "[[bindings]]\nkeys='F8'\ncommand='buffer.pin'\n",
    )?;
    let keys = temp.path().join("profile/data/keymaps/user.toml");
    fs::create_dir_all(keys.parent().unwrap())?;
    let history = "[[bindings]]\nkeys='f8'\ncommand='buffer.pin'\nenabled=false\n";
    fs::write(&keys, history)?;
    run_config_test(temp.path(), async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            preview(ws, &file, w, cx)?;
            input(ws, "ctrl-s escape f8", w, cx)?;
            ensure!(
                !ws.projects.active().editor.buffer().pinned(),
                "silently reactivated F8"
            );
            ensure!(fs::read_to_string(&keys)? == history);
            preview(ws, &file, w, cx)?;
            input(ws, "enter down enter ctrl-s escape f8", w, cx)?;
            ensure!(ws.projects.active().editor.buffer().pinned());
            ensure!(fs::read_to_string(keys)?.starts_with(history));
            Ok(())
        })?
    })
}
