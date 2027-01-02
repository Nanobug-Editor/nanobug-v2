//! Legacy UI events cross the actual plugin runtime after their native paint.
use super::*;
use gpui::EntityInputHandler;

fn legacy_fixture() -> Result<(tempfile::TempDir, Options, String)> {
    let (folder, options) = fixture()?;
    let ns = install(
        &folder.path().join("plugins"),
        "Legacy",
        &format!(
            "experiments.commands='commands-1'\nexperiments.native_panel='{}'",
            nanobug_plugin_sdk::panel::CONTRACT
        ),
        r#"
interactive = true
[[commands]]
id = "legacy"
title = "Show field"
module = "main"
api = { access = "user" }
[[commands]]
id = "legacy-canvas"
title = "Show canvas"
module = "main"
api = { access = "user" }
[[commands]]
id = "notices"
title = "Read results"
module = "main"
api = { access = "user", result = "json" }
"#,
    )?;
    Ok((folder, options, ns))
}

async fn open_legacy_field(
    handle: WindowHandle<Workspace>,
    app: &mut AsyncApp,
    ns: &str,
    command: &str,
) -> Result<()> {
    native_test::prepare_project_layout(handle, app).await?;
    let id = command_id(ns, command);
    wait(handle, app, |ws| {
        ws.command_registry().definition(&id).is_some()
    })
    .await?;
    run(handle, app, &id, json!({})).await??;
    wait(handle, app, |ws| {
        ws.plugins.view.surfaces.keys().any(|k| k.namespace == ns)
    })
    .await?;
    handle.update(app, |ws, w, cx| {
        let (owner, surface) = ws
            .plugins
            .view
            .surfaces
            .iter()
            .find(|(k, _)| k.namespace == ns)
            .unwrap();
        ws.plugins.surface.attach(owner.clone(), surface, true);
        ws.sync(w, cx);
    })?;
    // A hidden window has no compositor-driven draw after attachment.
    gpui::AppContext::update_window(app, handle.into(), |_, w, cx| w.draw(cx).clear(cx))?;
    wait(handle, app, |ws| {
        ws.plugins.surface.painted_legacy().is_some()
    })
    .await?;
    Ok(())
}

#[test]
#[ignore = "requires Windows GPUI, matching runtime and NANOBUG_COMMAND_BRIDGE_WASM"]
fn native_legacy_submit_and_close_respect_masks_holds_and_preedit() -> Result<()> {
    let (folder, options, ns) = legacy_fixture()?;
    native_test::run_async_visible(
        folder.path().join("project"),
        options,
        |_| {},
        async move |handle, app| {
            open_legacy_field(handle, app, &ns, "legacy").await?;
            let notices = command_id(&ns, "notices");
            handle.update(app, |ws, w, cx| -> Result<()> {
                ws.replace_and_mark_text_in_range(None, "ni", Some(2..2), w, cx);
                key(ws, "enter", w, cx)?;
                ws.replace_text_in_range(None, "你", w, cx);
                Ok(())
            })??;
            wait(handle, app, |ws| {
                ws.plugins.view.surfaces.values().any(|s| s.draft == "你")
            })
            .await?;
            handle.update(app, |ws,w,cx| -> Result<()> {
                ensure!(ws.command_hints().keys("surface.submit", &json!({})) == ["Enter"], "missing legacy submit");
                for binding in [
                    json!({"keys":"Enter","focus":"surface","text":true,"unbind":true}),
                    json!({"keys":"Escape","focus":"surface","text":true,"unbind":true}),
                    json!({"keys":"F10","focus":"surface","text":true,"command":"surface.submit","primary":true}),
                    json!({"keys":"F11","focus":"surface","text":true,"command":"surface.close","primary":true}),
                ] {
                    ws.execute_command("keymap.edit",json!({"binding":binding}),Call::user(Source::Menu),w,cx)
                        .into_ready().unwrap()?;
                }
                key(ws, "enter",w,cx)?;
                key(ws, "escape",w,cx)?;
                ensure!(ws.plugins.surface.focused && ws.plugins.surface.key.is_some());
                ensure!(ws.command_hints().keys("surface.submit",&json!({})) == ["F10"]);
                key(ws, "f10", w,cx)?;
                ws.key_down(&KeyDownEvent{keystroke:Keystroke::parse("f10")?,is_held:true,prefer_character_input:false}, w, cx);
                key(ws, "f10",w,cx)?;
                Ok(())
            })??;
            let replies = run(handle, app, &notices, json!({})).await??;
            ensure!(
                replies == json!([["submit", null, "你"], ["submit", null, "你"]]),
                "{replies}"
            );
            handle.update(app, |ws, w, cx| -> Result<()> {
                key(ws, "f11", w, cx)?;
                ensure!(!ws.plugins.surface.focused && ws.plugins.surface.key.is_none());
                Ok(())
            })??;
            Ok(())
        },
    )
}

#[test]
#[ignore = "requires Windows GPUI, matching runtime and NANOBUG_COMMAND_BRIDGE_WASM"]
fn native_manager_draft_retry_and_export_wait_for_the_real_writer() -> Result<()> {
    check_draft_export(true)
}

#[test]
#[ignore = "requires offscreen Windows GPUI, matching runtime and NANOBUG_COMMAND_BRIDGE_WASM"]
fn offscreen_manager_draft_export() -> Result<()> {
    check_draft_export(false)
}

fn check_draft_export(visible: bool) -> Result<()> {
    use crate::grid::render::MessageLevel;
    use crate::grid::workspace::editor_close::CloseTarget;
    let (folder, options, ns) = legacy_fixture()?;
    run_manager_test(
        folder.path().join("project"),
        options,
        visible,
        async move |handle, app| {
            let profile = folder.path().join("plugins");
            // Let startup read the clean profile, then block writes before the field
            // publishes its initial empty draft, which can be saved before typing.
            wait(handle, app, |ws| ws.plugins.view.installations_loaded).await?;
            fs::create_dir(profile.join("drafts.json"))?;
            open_legacy_field(handle, app, &ns, "legacy").await?;
            handle.update(app, |ws, w, cx| {
                ws.replace_text_in_range(None, "unsaved sample", w, cx)
            })?;
            wait(handle, app, |ws| {
                ws.plugins
                    .view
                    .surfaces
                    .values()
                    .any(|s| s.draft == "unsaved sample")
            })
            .await?;
            ensure!(handle.update(app, |ws, w, cx| ws.prepare_plugin_close(
                CloseTarget::Tab,
                w,
                cx
            ))?);
            wait(handle, app, |ws| {
                ws.plugins
                    .close_draft
                    .as_ref()
                    .is_some_and(|d| !d.draining && !d.waiting)
            })
            .await?;
            let result = run(handle, app, "plugins.activate", json!({})).await?;
            ensure!(
                result == Err(Failure::failed("plugin_draft_write_failed")),
                "unexpected draft retry result: {result:?}"
            );
            let choose = |app: &mut AsyncApp, index: usize| {
                handle.update(app, |ws, w, cx| {
                    ws.execute_command(
                        "plugins.select",
                        json!({"pane":"list", "index":index}),
                        Call::user(Source::Menu),
                        w,
                        cx,
                    )
                })
            };
            choose(app, 3)?.wait().await?;
            let restricted = Call::restricted(
                nanobug::commands::Origin::User(Source::Menu),
                ["plugins.activate"],
            );
            let limited = handle.update(app, |ws, w, cx| {
                ws.execute_command("plugins.activate", json!({}), restricted, w, cx)
            })?;
            let discard = limited.wait().await;
            ensure!(
                discard == Err(Failure::denied("permission_denied")),
                "unexpected result without discard permission: {discard:?}"
            );
            choose(app, 1)?.wait().await?;
            run(handle, app, "plugins.activate", json!({})).await??;
            handle.update(app, |ws, w, cx| -> Result<()> {
                let area = ws.plugin_manager_area();
                let before = ws.plugin_manager_view().entries_area(area);
                ws.replace_text_in_range(None, "draft.json", w, cx);
                ws.run_user_command(
                    "plugins.finish_input",
                    json!({}),
                    Call::user(Source::Keyboard),
                    w,
                    cx,
                );
                let warning = nanobug::i18n::text("plugin_manager.invalid_export_path");
                ensure!(
                    ws.notifications
                        .latest()
                        .is_some_and(|toast| toast.matches_message(MessageLevel::Warning, warning)),
                    "the export prompt lost its specific warning"
                );
                let layers = ws.notification_layers(cx);
                ensure!(
                    layers.len() == 1 && layers[0].1 == area,
                    "the export prompt inherited the retry warning"
                );
                ensure!(
                    ws.accepts_native_text()
                        && ws.plugin_manager_view().entries_area(area) == before
                );
                ensure!(
                    ws.plugins
                        .manager
                        .prompt
                        .as_ref()
                        .is_some_and(|input| input.value == "draft.json")
                );
                Ok(())
            })??;
            run(handle, app, "plugins.cancel_input", json!({})).await??;
            ensure!(
                handle.update(app, |ws, _, cx| ws.notification_layer(cx).is_none())?,
                "the cancelled prompt kept its warning on the retry list"
            );
            choose(app, 1)?.wait().await?;
            run(handle, app, "plugins.activate", json!({})).await??;
            let invalid = profile.join("missing").join("draft.json");
            handle.update(app, |ws, w, cx| {
                ws.replace_text_in_range(None, &invalid.to_string_lossy(), w, cx)
            })?;
            let result = run(handle, app, "plugins.finish_input", json!({})).await?;
            ensure!(
                result == Err(Failure::failed("plugin_draft_write_failed")),
                "unexpected export result for a missing directory: {result:?}"
            );
            ensure!(handle.update(app, |ws, _, _| ws.plugins.manager.prompt.is_some())?);
            run(handle, app, "plugins.cancel_input", json!({})).await??;
            choose(app, 1)?.wait().await?;
            run(handle, app, "plugins.activate", json!({})).await??;
            let export = profile.join("saved.json");
            handle.update(app, |ws, w, cx| {
                ws.replace_text_in_range(None, &export.to_string_lossy(), w, cx)
            })?;
            run(handle, app, "plugins.finish_input", json!({})).await??;
            ensure!(std::fs::read_to_string(export)?.contains("unsaved sample"));
            ensure!(
                handle.update(app, |ws, _, cx| ws.notification_layer(cx).is_none())?,
                "an old export warning outlived the close dialog"
            );
            Ok(())
        },
    )
}

#[test]
#[ignore = "requires Windows GPUI, matching runtime and NANOBUG_COMMAND_BRIDGE_WASM"]
fn native_canvas_binds_declared_keys_and_delivers_each_painted_gesture_once() -> Result<()> {
    use gpui::{MouseDownEvent, MouseUpEvent, point, px};
    let (folder, options, ns) = legacy_fixture()?;
    native_test::run_async_visible(
        folder.path().join("project"),
        options,
        |_| {},
        async move |handle, app| {
            open_legacy_field(handle, app, &ns, "legacy-canvas").await?;
            wait(handle, app, |ws| ws.plugins.surface.viewport.is_some()).await?;
            let command = format!("surface.control.{ns}.main.key.invoke");
            handle.update(app, |ws, w, cx| -> Result<()> {
                let origin = ws.plugins.surface.painted_legacy().unwrap().bounds.origin;
                let position = origin + point(px(30.), px(40.));
                ensure!(ws.plugin_click(
                    &MouseDownEvent {
                        position,
                        ..Default::default()
                    },
                    w,
                    cx
                ));
                ws.plugin_canvas_up(
                    &MouseUpEvent {
                        position,
                        ..Default::default()
                    },
                    w,
                    cx,
                );
                ensure!(
                    ws.command_hints().keys(&command, &json!({})) == ["F2"],
                    "missing focused canvas binding"
                );
                ensure!(
                    ws.execute_command(
                        "surface.activate",
                        json!({}),
                        Call::user(Source::Pointer),
                        w,
                        cx
                    )
                    .into_ready()
                    .unwrap()
                    .is_err()
                );
                for binding in [
                    json!({"keys":"F2","unbind":true}),
                    json!({"keys":"F10","command":command,"primary":true}),
                ] {
                    ws.execute_command(
                        "keymap.edit",
                        json!({"binding":binding}),
                        Call::user(Source::Menu),
                        w,
                        cx,
                    )
                    .into_ready()
                    .unwrap()?;
                }
                key(ws, "f2", w, cx)?;
                key(ws, "f10", w, cx)?;
                let position = origin + point(px(80.), px(40.));
                ensure!(ws.plugin_click(
                    &MouseDownEvent {
                        position,
                        ..Default::default()
                    },
                    w,
                    cx
                ));
                Ok(())
            })??;
            let replies = run(handle, app, &command_id(&ns, "notices"), json!({})).await??;
            ensure!(replies.as_array().map(Vec::len) == Some(4), "{replies}");
            ensure!(replies[0][0] == "pressed" && replies[0][1]["event"] == "mouse_down");
            ensure!(replies[1][0] == "released" && replies[1][1]["event"] == "mouse_up");
            ensure!(
                replies[2][0] == "invoke"
                    && replies[2][1]["key"] == "f10"
                    && replies[2][1]["held"] == false,
                "{replies}"
            );
            ensure!(
                replies[3] == json!(["button",{"x":80.0,"y":40.0}]),
                "{replies}"
            );
            handle.update(app, |ws, w, cx| -> Result<()> {
                key(ws, "escape", w, cx)?;
                ensure!(ws.command_hints().keys(&command, &json!({})).is_empty());
                ws.close_plugin_surface();
                ensure!(ws.command_registry().definition(&command).is_none());
                Ok(())
            })??;
            Ok(())
        },
    )
}

#[test]
#[ignore = "requires Windows GPUI, matching runtime and NANOBUG_COMMAND_BRIDGE_WASM"]
fn native_legacy_field_rebinds_grapheme_edits_and_keeps_document_history() -> Result<()> {
    use crate::grid::workspace::layout::Focus;
    use nanobug::{commands::Origin, shortcuts::bindings::Keymap};

    let (folder, options, ns) = legacy_fixture()?;
    let project = folder.path().join("project");
    let file = project.join("sample.txt");
    fs::write(&file, "original")?;
    native_test::run_async_visible(
        project,
        options,
        |ws| ws.projects.active_mut().focus_pane(Focus::Editor),
        async move |handle, app| {
            native_test::prepare_project_layout(handle, app).await?;
            let original = handle.update(app, |ws, w, cx| -> Result<_> {
                ws.open(file, w, cx);
                key(ws, "i", w, cx)?;
                ws.replace_text_in_range(None, "改", w, cx);
                key(ws, "escape", w, cx)?;
                let doc = &ws.projects.active().editor.vim().doc;
                ensure!(doc.can_undo(false));
                Ok((doc.revision, doc.text.to_string()))
            })??;
            open_legacy_field(handle, app, &ns, "legacy").await?;
            handle.update(app, |ws, w, cx| -> Result<()> {
                ws.replace_text_in_range(None, "甲👩‍💻", w, cx);
                for (cursor, extend) in [(0, false), ("甲".len(), true), ("甲👩‍💻".len(), false)]
                {
                    ws.execute_command(
                        "surface.place",
                        json!({"cursor":cursor,"extend":extend}),
                        Call::user(Source::Pointer),
                        w,
                        cx,
                    )
                    .into_ready()
                    .unwrap()?;
                }
                ensure!(
                    ws.execute_command(
                        "surface.place",
                        json!({"cursor":1}),
                        Call::user(Source::Pointer),
                        w,
                        cx
                    )
                    .into_ready()
                    .unwrap()
                    .is_err()
                );
                cx.write_to_clipboard(gpui::ClipboardItem::new_string("乙\n".into()));
                ws.replace_keymap(Keymap::new([]), cx);
                key(ws, "backspace", w, cx)?;
                ensure!(
                    ws.plugins.surface.draft == "甲👩‍💻",
                    "legacy field edited with an empty keymap"
                );
                key(ws, "ctrl-v", w, cx)?;
                ensure!(
                    ws.plugins.surface.draft == "甲👩‍💻",
                    "legacy field pasted with an empty keymap"
                );
                ws.execute_command(
                    "keymap.edit",
                    json!({"scope":"session","bindings":[
                        {"keys":"Backspace","focus":"surface","text":true,"unbind":true},
                        {"keys":"Ctrl+v","focus":"surface","text":true,"unbind":true},
                        {"keys":"F7","focus":"surface","text":true,"command":"surface.text",
                         "args":{"action":"left","extend":true}},
                        {"keys":"F8","focus":"surface","text":true,"command":"surface.paste"},
                        {"keys":"F9","focus":"surface","text":true,"command":"edit.undo"}
                    ]}),
                    Call::user(Source::Menu),
                    w,
                    cx,
                )
                .into_ready()
                .unwrap()?;
                for call in [
                    Call::restricted(Origin::User(Source::Keyboard), ["surface.paste"]),
                    Call::restricted(Origin::Macro, ["surface.paste", "clipboard.read"]),
                    Call::user(Source::Direct),
                ] {
                    ensure!(
                        ws.execute_command("surface.paste", json!({}), call, w, cx)
                            .into_ready()
                            .unwrap()
                            .is_err()
                    );
                }
                for name in ["backspace", "ctrl-v", "f9"] {
                    key(ws, name, w, cx)?;
                }
                ensure!(
                    ws.execute_command("edit.undo", json!({}), Call::user(Source::Menu), w, cx)
                        .into_ready()
                        .unwrap()
                        .is_err()
                );
                let doc = &ws.projects.active().editor.vim().doc;
                ensure!(doc.can_undo(false) && original == (doc.revision, doc.text.to_string()));
                ensure!(ws.plugins.surface.draft == "甲👩‍💻");
                key(ws, "f7", w, cx)?;
                key(ws, "f8", w, cx)?;
                ensure!(ws.plugins.surface.draft == "甲乙");
                key(ws, "ctrl-a", w, cx)?;
                cx.write_to_clipboard(gpui::ClipboardItem::new_string("\r\n".into()));
                key(ws, "f8", w, cx)?;
                ensure!(
                    ws.plugins.surface.draft == "甲乙",
                    "filtered input erased selected text"
                );
                ws.replace_text_in_range(None, "提交", w, cx);
                ensure!(ws.plugins.surface.draft == "提交");
                Ok(())
            })??;
            wait(handle, app, |ws| {
                ws.plugins.view.surfaces.values().any(|s| s.draft == "提交")
            })
            .await
        },
    )
}
