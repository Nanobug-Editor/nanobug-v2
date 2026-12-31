//! Installed WASM guests drive the same keymap, context and dispatch as the main window.
mod activity;
mod cross;
mod git;
mod groups;
mod guards;
mod ingress;
mod legacy;
mod order;
mod panel;
mod profiles;
use super::*;
use gpui::{KeyDownEvent, Keystroke};
use nanobug::{plugins::session::Action, shortcuts::bindings::When};

async fn install_zip(
    handle: WindowHandle<Workspace>,
    app: &mut AsyncApp,
    zip: &Path,
) -> Result<String> {
    let results = handle.update(app, |ws, _, _| {
        ws.plugins
            .session
            .as_ref()
            .unwrap()
            .install_zips(vec![zip.into()])
    })??;
    let mut receipts = results.recv().await?;
    ensure!(receipts.len() == 1);
    let record = receipts.remove(0).result.map_err(anyhow::Error::msg)?;
    Ok(record.release.digest)
}

pub(super) fn key(
    ws: &mut Workspace,
    name: &'static str,
    w: &mut gpui::Window,
    cx: &mut gpui::Context<Workspace>,
) -> Result<()> {
    ws.key_down(
        &KeyDownEvent {
            keystroke: Keystroke::parse(name)?,
            is_held: false,
            prefer_character_input: false,
        },
        w,
        cx,
    );
    Ok(())
}

#[test]
#[ignore = "requires Windows GPUI, matching runtime and NANOBUG_COMMAND_BRIDGE_WASM"]
fn native_plugin_dynamic_alias_follows_unbind_rebind_and_restore() -> Result<()> {
    let (folder, options) = fixture()?;
    let profile = folder.path().join("plugins");
    let ns = install(
        &profile,
        "Publisher",
        "experiments.commands='commands-1'\n[settings.publish]\ntitle='publish'\ndefault=true",
        "",
    )?;
    let id = command_id(&ns, "runtime");
    let alias = command_id(&ns, "runtime-alias");
    native_test::run_async_visible(
        folder.path().join("project"),
        options,
        |_| {},
        async move |handle, app| {
            native_test::prepare_project_layout(handle, app).await?;
            wait(handle, app, |ws| {
                ws.command_registry().definition(&alias).is_some()
            })
            .await?;
            handle.update(app, |ws, w, cx| -> Result<()> {
                let check = |ws: &Workspace, expected: Option<&str>| -> Result<()> {
                    for name in [&id, &alias] {
                        ensure!(
                            ws.command_hints().primary(name).as_deref() == expected,
                            "expected {expected:?} for {name}, got {:?}",
                            ws.command_hints().primary(name)
                        );
                    }
                    Ok(())
                };
                check(ws, Some("F12"))?;
                let count = ws.plugins.request_id;
                key(ws, "f12", w, cx)?;
                ensure!(ws.plugins.request_id == count + 1);
                Ok(())
            })??;
            wait(handle, app, |ws| {
                ws.plugins.view.runtime_status[&ns].pending == 0
            })
            .await?;
            handle.update(app, |ws, w, cx| -> Result<()> {
                let edit = |ws: &mut Workspace,
                            args: Value,
                            w: &mut gpui::Window,
                            cx: &mut gpui::Context<Workspace>| {
                    ws.execute_command("keymap.edit", args, Call::user(Source::Menu), w, cx)
                        .into_ready()
                        .unwrap()
                };
                edit(ws, json!({"binding":{"keys":"F12","unbind":true}}), w, cx)?;
                ensure!(ws.command_hints().primary(&alias).is_none());
                let count = ws.plugins.request_id;
                key(ws, "f12", w, cx)?;
                ensure!(
                    ws.plugins.request_id == count,
                    "old handler swallowed explicit mask"
                );
                edit(
                    ws,
                    json!({"binding":{"keys":"F11","command":alias,"primary":true}}),
                    w,
                    cx,
                )?;
                ensure!(ws.command_hints().primary(&id).as_deref() == Some("F11"));
                key(ws, "f11", w, cx)?;
                ensure!(ws.plugins.request_id == count + 1);
                for index in [1, 0] {
                    edit(ws, json!({"index":index}), w, cx)?;
                }
                ensure!(ws.command_hints().primary(&alias).as_deref() == Some("F12"));
                Ok(())
            })?
        },
    )
}

#[test]
#[ignore = "requires Windows GPUI, matching runtime and NANOBUG_COMMAND_BRIDGE_WASM"]
fn native_plugin_context_is_event_driven_and_isolated_per_instance_and_project() -> Result<()> {
    let (folder, options) = fixture()?;
    let profile = folder.path().join("plugins");
    let second = folder.path().join("second");
    fs::create_dir(&second)?;
    let namespace = install(
        &profile,
        "Switcher",
        "experiments.commands='commands-1'",
        "[[commands]]\nid='context'\ntitle='Set flag'\nmodule='main'\napi={access='user',parameters=[{name='name',kind='string'},{name='value',kind='json'}],result='json'}",
    )?;
    let context = command_id(&namespace, "context");
    let flag = format!("plugin.{namespace}.main.ready");
    let condition: When = flag.parse()?;
    let keys = profile.join("data/keymaps");
    fs::create_dir_all(&keys)?;
    fs::write(
        keys.join("user.toml"),
        format!(
            "[[bindings]]\nkeys='F10'\ncommand='buffer.pin'\nwhen='{flag}'\n[[bindings]]\nkeys='F10'\ncommand='buffer.unpin'\nwhen='!{flag}'\n"
        ),
    )?;
    native_test::run_async_visible(
        folder.path().join("project"),
        options,
        |_| {},
        async move |handle, app| {
            native_test::prepare_project_layout(handle, app).await?;
            let live = |ws: &Workspace| ws.command_registry().definition(&context).is_some();
            wait(handle, app, live).await?;
            let check = |ws: &Workspace, expected: Option<bool>| -> Result<()> {
                ensure!(
                    condition.evaluate(&ws.shortcut_context()) == expected,
                    "wrong active instance"
                );
                let hints = ws.command_hints();
                for (id, state) in [("buffer.pin", true), ("buffer.unpin", false)] {
                    ensure!(
                        hints.keys(id, &json!({})).iter().any(|key| key == "F10")
                            == (expected == Some(state)),
                        "wrong {id} binding for {expected:?}"
                    );
                }
                Ok(())
            };
            handle.update(app, |ws, _, _| check(ws, None))??;
            for name in ["other.ready", "Other", "host.modal", ""] {
                let result = run(handle, app, &context, json!({"name":name,"value":true}))
                    .await?
                    .context("invalid name")?;
                ensure!(result["code"] == "invalid_variable", "{result}");
            }
            let publish = |value: Value| json!({"name":"ready","value":value});
            let result = run(handle, app, &context, publish(json!(true)))
                .await?
                .context("project one")?;
            ensure!(result["status"] == "success", "{result}");
            wait(handle, app, |ws| {
                condition.evaluate(&ws.shortcut_context()) == Some(true)
                    && ws.plugins.view.runtime_status[&namespace].pending == 0
            })
            .await?;
            let counters = |ws: &Workspace| {
                let status = &ws.plugins.view.runtime_status[&namespace];
                (status.completed, status.service_requests)
            };
            let (first, before) = handle.update(app, |ws, _, _| -> Result<_> {
                for _ in 0..256 {
                    check(ws, Some(true))?;
                }
                Ok((ws.projects.selected, counters(ws)))
            })??;
            app.background_executor()
                .timer(Duration::from_millis(150))
                .await;
            handle.update(app, |ws, w, cx| -> Result<()> {
                ensure!(counters(ws) == before, "key queries contacted the worker");
                key(ws, "f10", w, cx)?;
                ensure!(ws.projects.active().editor.buffer().pinned());
                let (index, _) = ws.projects.add(second, None);
                ensure!(ws.select_tab(index, w, cx));
                check(ws, None)
            })??;
            wait(handle, app, live).await?;
            if handle.update(app, |ws, _, _| ws.plugins.trust_dialog.is_some())? {
                handle.update(app, |ws, w, cx| {
                    ws.cancel_project_trust(Source::Keyboard, w, cx)
                })?;
            }
            wait(handle, app, |ws| !ws.modal_open()).await?;
            ensure!(
                run(handle, app, &context, publish(json!(false)))
                    .await?
                    .context("project two")?["status"]
                    == "success"
            );
            handle.update(app, |ws, w, cx| -> Result<()> {
                check(ws, Some(false))?;
                ensure!(ws.select_tab(first, w, cx));
                check(ws, Some(true))
            })??;
            ensure!(
                run(handle, app, &context, publish(Value::Null))
                    .await?
                    .context("return to project one")?["status"]
                    == "success"
            );
            handle.update(app, |ws, _, _| check(ws, None))??;
            ensure!(
                run(handle, app, &context, publish(json!(true)))
                    .await?
                    .context("project one")?["status"]
                    == "success"
            );
            for enabled in [false, true] {
                handle.update(app, |ws, _, _| {
                    ws.plugins
                        .session
                        .as_ref()
                        .unwrap()
                        .send(Action::SetEnabled(namespace.clone(), enabled))
                })??;
                wait(handle, app, |ws| live(ws) == enabled).await?;
                handle.update(app, |ws, _, _| check(ws, None))??;
            }
            Ok(())
        },
    )
}

#[test]
#[ignore = "requires Windows GPUI, matching runtime and NANOBUG_COMMAND_BRIDGE_WASM"]
fn native_sequences_activate_saved_commands_when_a_dynamic_guest_appears() -> Result<()> {
    let (folder, options) = fixture()?;
    let profile = folder.path().join("plugins");
    let ns = install(
        &profile,
        "Publisher",
        "experiments.commands='commands-1'\n[settings.publish]\ntitle='publish'\ndefault=true",
        "",
    )?;
    let alias = command_id(&ns, "runtime-alias");
    fs::create_dir_all(profile.join("data/commands"))?;
    let file = profile.join("data/commands/user.toml");
    let source = format!(
        r#"
[[commands]]
id='user.guest'
name='Call guest'
steps=[{{command='{alias}',name='response'}}]
output={{response={{from='steps.response'}}}}
[[commands]]
id='user.independent'
name='Local edit'
steps=[{{command='buffer.pin'}}]
"#
    );
    fs::write(&file, &source)?;
    native_test::run_async_visible(
        folder.path().join("project"),
        options,
        |_| {},
        async move |handle, app| {
            native_test::prepare_project_layout(handle, app).await?;
            wait(handle, app, |ws| {
                ws.command_registry().definition(&alias).is_some()
            })
            .await?;
            app.background_executor()
                .timer(Duration::from_millis(300))
                .await;
            handle.update(app, |ws, _, _| -> Result<()> {
                ensure!(
                    ws.command_registry()
                        .definition("user.independent")
                        .is_some(),
                    "local command was suppressed by early guest startup"
                );
                ensure!(
                    ws.command_registry().definition("user.guest").is_some(),
                    "late command registration did not activate saved reference"
                );
                Ok(())
            })??;
            let response = run(handle, app, "user.guest", json!({})).await??;
            ensure!(response["response"]["id"] == "runtime", "{response}");
            ensure!(fs::read_to_string(&file)? == source);
            Ok(())
        },
    )
}

#[test]
#[ignore = "requires Windows GPUI, matching runtime and NANOBUG_COMMAND_BRIDGE_WASM"]
fn native_transfer_rechecks_published_plugin_alias_before_any_parent_step() -> Result<()> {
    use gpui::EntityInputHandler;
    let (folder, options) = fixture()?;
    let profile = folder.path().join("plugins");
    let settings =
        "experiments.commands='commands-1'\n[settings.publish]\ntitle='publish'\ndefault=true";
    let commands = ["register", "remove"]
        .map(|id| format!(
            "[[commands]]\nid='{id}'\ntitle='{id}'\nmodule='main'\napi={{access='user',result='json'}}"
        ))
        .join("\n");
    let ns = install(&profile, "Imported", settings, &commands)?;
    let alias = command_id(&ns, "runtime-alias");
    let path = folder.path().join("exchange.json");
    fs::write(
        &path,
        serde_json::to_vec(&json!({
            "version":1,
            "global":{
                "bindings":[{"keys":"F8","command":alias,"primary":true},{"keys":"F9","command":"user.guest"}],
                "commands":[{"id":"user.guest","name":"Call guest","steps":[
                    {"command":"buffer.pin","args":{"pinned":{"value":true}}},
                    {"command":alias,"name":"guest"}
                ],"output":{"reply":{"from":"steps.guest"}}}]
            }
        }))?,
    )?;
    native_test::run_async_visible(
        folder.path().join("project"),
        options,
        |_| {},
        async move |handle, app| {
            native_test::prepare_project_layout(handle, app).await?;
            let id = |local: &str| command_id(&ns, local);
            wait(handle, app, |ws| {
                ws.command_registry().definition(&alias).is_some()
            })
            .await?;
            for first in [true, false] {
                ensure!(run(handle, app, &id("remove"), json!({})).await??["status"] == "success");
                wait(handle, app, |ws| {
                    ws.command_registry().definition(&alias).is_none()
                })
                .await?;
                handle.update(app, |ws, w, cx| -> Result<()> {
                    let requests = ws.plugins.request_id;
                    if first {
                        ws.execute_command(
                            "keymap.open",
                            json!({}),
                            Call::user(Source::Menu),
                            w,
                            cx,
                        )
                        .into_ready()
                        .unwrap()?;
                        for k in ["tab", "2"] {
                            key(ws, k, w, cx)?;
                        }
                        ws.replace_text_in_range(None, path.to_str().unwrap(), w, cx);
                        for k in ["ctrl-s", "ctrl-s", "escape"] {
                            key(ws, k, w, cx)?;
                        }
                        ensure!(profile.join("data/commands/user.toml").is_file());
                    }
                    for k in ["f8", "f9"] {
                        key(ws, k, w, cx)?;
                    }
                    ensure!(
                        ws.plugins.request_id == requests
                            && !ws.projects.active().editor.buffer().pinned(),
                        "unavailable import ran a partial chain"
                    );
                    ensure!(
                        ws.command_registry().definition("user.guest").is_none(),
                        "unloaded dependency retained a runnable registration"
                    );
                    Ok(())
                })??;
                ensure!(
                    run(handle, app, &id("register"), json!({})).await??["status"] == "success"
                );
                wait(handle, app, |ws| {
                    ws.command_registry().definition(&alias).is_some()
                })
                .await?;
                handle.update(app, |ws, _, _| -> Result<()> {
                    ensure!(ws.command_hints().primary(&alias).as_deref() == Some("F8"));
                    ensure!(!ws.projects.active().editor.buffer().pinned());
                    Ok(())
                })??;
                let answer = run(handle, app, "user.guest", json!({})).await??;
                ensure!(answer["reply"]["id"] == "runtime");
                run(handle, app, "buffer.unpin", json!({})).await??;
            }
            Ok(())
        },
    )
}
