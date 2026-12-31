use super::*;

#[test]
#[ignore = "requires Windows GPUI, matching runtime and NANOBUG_COMMAND_BRIDGE_WASM"]
fn native_activity_cannot_pin_a_buffer_without_the_guest_grants() -> Result<()> {
    use nanobug::commands::{Origin, Status};
    let (folder, options) = fixture()?;
    let ns = install(
        &folder.path().join("plugins"),
        "Pin",
        "permissions=['read_document','execute_commands']\nexperiments.commands='commands-1'",
        r#"
[[commands]]
id = "pin"
title = "Pin tab"
module = "main"
activity_icon = "branch"
api = { access = "user", result = "json" }
[[commands]]
id = "bad-result"
title = "Invalid result"
module = "main"
activity_icon = "branch"
api = { access = "user", result = "bool" }
"#,
    )?;
    let guest = command_id(&ns, "pin");
    let args = json!({"id":format!("{ns}/pin")});
    native_test::run_async_visible(
        folder.path().join("project"),
        options,
        |ws| {
            ws.projects
                .active_mut()
                .focus_pane(crate::grid::workspace::layout::Focus::Editor)
        },
        async move |handle, app| {
            native_test::prepare_project_layout(handle, app).await?;
            wait(handle, app, |ws| {
                ws.command_registry().definition(&guest).is_some()
            })
            .await?;
            handle.update(app, |ws, w, cx| -> Result<()> {
                let sent = ws.plugins.request_id;
                for (id, arguments) in [
                    (guest.as_str(), json!({})),
                    ("activity.activate", args.clone()),
                ] {
                    let limited =
                        Call::restricted(Origin::User(Source::Keyboard), ["activity.activate"]);
                    let task = ws.execute_command(id, arguments, limited, w, cx);
                    ensure!(task.status() == Status::Denied, "{id}: {:?}", task.status());
                    ensure!(
                        ws.plugins.request_id == sent
                            && !ws.projects.active().editor.buffer().pinned()
                    );
                }
                Ok(())
            })??;
            run(handle, app, "activity.activate", args).await??;
            ensure!(handle.update(app, |ws, _, _| {
                ws.projects.active().editor.buffer().pinned()
            })?);
            let bad = json!({"id":format!("{ns}/bad-result")});
            ensure!(
                run(handle, app, "activity.activate", bad).await?
                    == Err(Failure::failed("invalid_result"))
            );
            Ok(())
        },
    )
}

#[test]
#[ignore = "requires Windows GPUI, matching runtime and NANOBUG_COMMAND_BRIDGE_WASM"]
fn native_activity_waits_for_guest_and_preserves_authority_and_cancellation() -> Result<()> {
    use nanobug::commands::{Origin, Status};
    let (folder, options) = fixture()?;
    let ns = install(
        &folder.path().join("plugins"),
        "Activity",
        "permissions=['read_document']",
        "[[commands]]\nid='choose'\ntitle='Open activity'\nmodule='main'\nactivity_icon='branch'",
    )?;
    let id = command_id(&ns, "choose");
    let args = json!({"id":format!("{ns}/choose")});
    native_test::run_async_visible(
        folder.path().join("project"),
        options,
        |_| {},
        async move |handle, app| {
            native_test::prepare_project_layout(handle, app).await?;
            wait(handle, app, |ws| {
                ws.command_registry().definition(&id).is_some()
            })
            .await?;
            let limited = Call::restricted(Origin::User(Source::Pointer), ["activity.activate"]);
            let call = Call::user(Source::Pointer);
            let token = call.cancellation().clone();
            let (task, duplicate) = handle.update(app, |ws, w, cx| -> Result<_> {
                key(ws, "alt-s", w, cx)?;
                ensure!(ws.settings.is_some());
                let before = ws.plugins.request_id;
                let denied = ws.execute_command("activity.activate", args.clone(), limited, w, cx);
                ensure!(
                    denied.status() == Status::Denied,
                    "limited request: {:?}",
                    denied.status()
                );
                ensure!(ws.settings.is_some() && before == ws.plugins.request_id);
                let pending = ws.execute_command("activity.activate", args.clone(), call, w, cx);
                ensure!(ws.settings.is_none() && ws.plugins.request_id == before + 1);
                let duplicate = ws.execute_command(
                    "activity.activate",
                    args.clone(),
                    Call::user(Source::Pointer),
                    w,
                    cx,
                );
                ensure!(
                    before + 1 == ws.plugins.request_id,
                    "a duplicate toggled the guest"
                );
                Ok((pending, duplicate))
            })??;
            ensure!(task.status() == Status::Running);
            ensure!(
                duplicate.status() == Status::Running,
                "duplicate reported early success"
            );
            ensure!(task.cancel() && token.is_cancelled());
            ensure!(task.wait().await.unwrap_err().status == Status::Cancelled);
            ensure!(duplicate.wait().await.unwrap_err().status == Status::Cancelled);
            wait(handle, app, |ws| {
                ws.plugins.view.runtime_status[&ns].pending == 0
            })
            .await?;
            let (retry, observer) = handle.update(app, |ws, w, cx| -> Result<_> {
                ensure!(ws.plugins.pending_native_open.is_none());
                let retry = ws.execute_command(
                    "activity.activate",
                    args.clone(),
                    Call::user(Source::Keyboard),
                    w,
                    cx,
                );
                let observer = ws.execute_command(
                    "activity.activate",
                    args,
                    Call::user(Source::Pointer),
                    w,
                    cx,
                );
                Ok((retry, observer))
            })??;
            ensure!(retry.status() == Status::Running);
            ensure!(observer.cancel());
            retry.wait().await?;
            ensure!(observer.wait().await.unwrap_err().status == Status::Cancelled);
            Ok(())
        },
    )
}

#[test]
#[ignore = "requires Windows GPUI, matching runtime and NANOBUG_COMMAND_BRIDGE_WASM"]
fn native_activity_without_a_panel_does_not_capture_a_later_background_publication() -> Result<()> {
    use gpui::EntityInputHandler;
    let (folder, options) = fixture()?;
    let ns = install(
        &folder.path().join("plugins"),
        "NoPanel",
        &format!(
            "permissions=['read_document']\nexperiments.commands='commands-1'\nexperiments.native_panel='{}'",
            nanobug_plugin_sdk::panel::CONTRACT
        ),
        r#"
interactive = true
[[commands]]
id = "choose"
title = "Open activity"
module = "main"
activity_icon = "branch"
api = { access = "user", result = "json" }
[[commands]]
id = "panel"
title = "Publish"
module = "main"
activity_icon = "branch"
api = { access = "user" }
"#,
    )?;
    native_test::run_async_visible(
        folder.path().join("project"),
        options,
        |ws| {
            ws.projects
                .active_mut()
                .focus_pane(crate::grid::workspace::layout::Focus::Editor)
        },
        async move |handle, app| {
            native_test::prepare_project_layout(handle, app).await?;
            let guest = command_id(&ns, "choose");
            let publish = command_id(&ns, "panel");
            wait(handle, app, |ws| {
                ws.command_registry().definition(&guest).is_some()
            })
            .await?;
            let args = json!({"id":format!("{ns}/choose")});
            run(handle, app, "activity.activate", args).await??;
            handle.update(app, |ws, w, cx| -> Result<()> {
                key(ws, "i", w, cx)?;
                ws.replace_text_in_range(None, "publish", w, cx);
                key(ws, "escape", w, cx)?;
                ensure!(ws.projects.active().editor.vim().doc.text == "publish");
                Ok(())
            })??;
            wait(handle, app, |ws| {
                ws.plugins
                    .view
                    .surfaces
                    .values()
                    .any(|s| s.frame.panel.is_some())
            })
            .await?;
            handle.update(app, |ws, _, _| -> Result<()> {
                ensure!(
                    ws.plugins.surface.key.is_none(),
                    "data-only activity stole focus from a later background publication"
                );
                ensure!(ws.plugins.pending_native_open.is_none());
                Ok(())
            })??;
            run(handle, app, &publish, json!({})).await??;
            wait(handle, app, |ws| ws.plugins.surface.native().is_some()).await?;
            run(handle, app, "activity.activate", json!({"id":"files"})).await??;
            let sent = handle.update(app, |ws, _, _| -> Result<_> {
                ensure!(ws.plugins.surface.key.is_none());
                Ok(ws.plugins.request_id)
            })??;
            run(
                handle,
                app,
                "activity.activate",
                json!({"id":format!("{ns}/panel")}),
            )
            .await??;
            handle.update(app, |ws, _, _| -> Result<()> {
                ensure!(ws.plugins.surface.native().is_some() && ws.plugins.request_id == sent);
                Ok(())
            })??;
            Ok(())
        },
    )
}

#[test]
#[ignore = "requires Windows GPUI, matching runtime and NANOBUG_COMMAND_BRIDGE_WASM"]
fn native_activity_key_is_a_real_binding_and_respects_an_alt_alias_and_explicit_mask() -> Result<()>
{
    let (folder, options) = fixture()?;
    let ns = install(
        &folder.path().join("plugins"),
        "Activity",
        "",
        "[[commands]]\nid='choose'\ntitle='Open activity'\nmodule='main'\nkey='F12'\nactivity_icon='branch'",
    )?;
    let id = command_id(&ns, "choose");
    let args = json!({"id":format!("{ns}/choose")});
    native_test::run_async_visible(
        folder.path().join("project"),
        options,
        |_| {},
        async move |handle, app| {
            native_test::prepare_project_layout(handle, app).await?;
            wait(handle, app, |ws| {
                ws.command_registry().definition(&id).is_some()
            })
            .await?;
            handle.update(app, |ws, w, cx| -> Result<()> {
                let labels = |ws: &Workspace| ws.command_hints().keys("activity.activate", &args);
                ensure!(
                    labels(ws) == ["Alt+C"],
                    "activity key absent: {:?}",
                    labels(ws)
                );
                for row in [
                    json!({"keys":"Alt+C","unbind":true}),
                    json!({"keys":"F11","command":"activity.activate","args":args,"primary":true}),
                    json!({"keys":"Alt+B","command":"activity.activate","args":args}),
                ] {
                    ws.execute_command(
                        "keymap.edit",
                        json!({"binding":row}),
                        Call::user(Source::Menu),
                        w,
                        cx,
                    )
                    .into_ready()
                    .unwrap()?;
                }
                ensure!(labels(ws) == ["F11", "Alt+B"], "{:?}", labels(ws));
                let (tooltip, legend) = ws
                    .activity_key_for_test(&format!("{ns}/choose"))
                    .context("activity legend")?;
                ensure!(
                    tooltip.contains("F11 / Alt+B") && legend == "B",
                    "{tooltip} {legend}"
                );
                let before = ws.plugins.request_id;
                key(ws, "alt-c", w, cx)?;
                ensure!(ws.plugins.request_id == before);
                key(ws, "alt-b", w, cx)?;
                ensure!(ws.plugins.request_id == before + 1);
                Ok(())
            })?
        },
    )
}
