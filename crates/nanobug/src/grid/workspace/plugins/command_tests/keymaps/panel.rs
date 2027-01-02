//! Native panel interactions witnessed by a compiled SDK guest.
mod menu_close;
mod wheel;
use super::*;

fn panel_fixture() -> Result<(tempfile::TempDir, Options, String)> {
    let (folder, options) = fixture()?;
    let ns = install_panel(folder.path(), "Native")?;
    Ok((folder, options, ns))
}

fn install_panel(folder: &Path, name: &str) -> Result<String> {
    install(
        &folder.join("plugins"),
        name,
        &format!(
            "permissions=['read_project']\nexperiments.commands='commands-1'\nexperiments.native_panel='{}'",
            nanobug_plugin_sdk::panel::CONTRACT
        ),
        r#"
interactive = true

[[commands]]
id = "panel-comparison"
title = "Compare three files"
module = "main"
api = { access = "user" }

[[commands]]
id = "panel-menu"
title = "Open menu"
module = "main"
api = { access = "user" }

[[commands]]
id = "publish-panel"
title = "Publish a native panel"
module = "main"
api = { access = "user", result = "bool", parameters = [{name = "panel", kind = "json"}] }

[[commands]]
id = "panel-list"
title = "Open list"
module = "main"
api = { access = "user" }

[[commands]]
id = "panel"
title = "Open native panel"
module = "main"
api = { access = "user" }

[[commands]]
id = "panel-replace"
title = "Replace matching text"
module = "main"
api = { access = "user" }

[[commands]]
id = "panel-sync"
title = "Acknowledge matching text with stale revision"
module = "main"
api = { access = "user" }

[[commands]]
id = "panel-stale"
title = "Attempt a stale replacement"
module = "main"
api = { access = "user" }

[[commands]]
id = "notices"
title = "Read results"
module = "main"
api = { access = "user", result = "json" }
"#,
    )
}

async fn run_reviewed(
    handle: WindowHandle<Workspace>,
    app: &mut AsyncApp,
    id: &str,
    args: Value,
) -> Result<Value> {
    let result = handle.update(app, |ws, w, cx| -> Result<_> {
        let task = ws.execute_command(id, args, Call::user(Source::Menu), w, cx);
        if ws.command_prompt.is_some() {
            key(ws, "y", w, cx)?;
        }
        Ok(task)
    })??;
    wait(handle, app, |_| {
        result.status() != nanobug::commands::Status::Running
    })
    .await
    .context("reviewed plugin command")?;
    Ok(result.wait().await?)
}

#[test]
#[ignore = "requires Windows GPUI, matching runtime and NANOBUG_COMMAND_BRIDGE_WASM"]
fn native_plain_comparison_keeps_read_only_sources_and_editable_result_separate() -> Result<()> {
    use gpui::EntityInputHandler;
    let (folder, options, ns) = panel_fixture()?;
    let project = folder.path().join("project");
    fs::write(project.join("README.md"), "source")?;
    native_test::run_async_visible(
        project,
        options,
        |_| {},
        async move |handle, app| {
            native_test::prepare_project_layout(handle, app).await?;
            run(handle, app, "keymap.set_vim", json!({"enabled":false})).await??;
            let open = command_id(&ns, "panel-comparison");
            wait(handle, app, |ws| {
                ws.command_registry().definition(&open).is_some()
            })
            .await?;
            run(handle, app, &open, json!({})).await??;
            wait(handle, app, |ws| ws.plugins.surface.native().is_some()).await?;
            handle.update(app, |ws, window, cx| -> Result<()> {
                let panel = ws.native_overlay().unwrap();
                ensure!(panel.focus() == "left" && !panel.accepts_text());
                let original = panel.editor().unwrap().vim().doc.text.clone();
                for stroke in ["ctrl-a", "ctrl-c", "delete", "ctrl-x"] {
                    key(ws, stroke, window, cx)?;
                }
                ensure!(
                    cx.read_from_clipboard()
                        .and_then(|item| item.text())
                        .as_deref()
                        == Some(original.as_str())
                );
                ensure!(
                    ws.native_overlay()
                        .unwrap()
                        .editor()
                        .unwrap()
                        .vim()
                        .doc
                        .text
                        == original
                );
                key(ws, "ctrl-l", window, cx)?;
                let panel = ws.native_overlay().unwrap();
                ensure!(panel.focus() == "result" && panel.accepts_text());
                key(ws, "ctrl-a", window, cx)?;
                ws.replace_and_mark_text_in_range(None, "中文", Some(2..2), window, cx);
                ws.replace_text_in_range(None, "中🤝文", window, cx);
                let result = |ws: &Workspace| {
                    ws.native_overlay()
                        .unwrap()
                        .editor()
                        .unwrap()
                        .vim()
                        .doc
                        .text
                        .clone()
                };
                ensure!(result(ws) == "中🤝文");
                for stroke in ["shift-left", "ctrl-x", "ctrl-home", "ctrl-v"] {
                    key(ws, stroke, window, cx)?;
                }
                ensure!(result(ws) == "文中🤝");
                key(ws, "ctrl-z", window, cx)?;
                ensure!(result(ws) == "中🤝");
                key(ws, "ctrl-y", window, cx)?;
                ensure!(result(ws) == "文中🤝");
                ws.execute_command(
                    "keymap.set_vim",
                    serde_json::json!({"enabled":true}),
                    Call::user(Source::Menu),
                    window,
                    cx,
                )
                .into_ready()
                .unwrap()?;
                ensure!(!ws.accepts_native_text() && result(ws) == "文中🤝");
                key(ws, "u", window, cx)?;
                ensure!(result(ws) == "中🤝");
                key(ws, "ctrl-h", window, cx)?;
                ensure!(ws.native_overlay().unwrap().focus() == "left");
                ws.execute_command(
                    "keymap.edit",
                    json!({"scope":"session","bindings":[
                        {"keys":"Ctrl+l","focus":"native","unbind":true},
                        {"keys":"F8","focus":"native","command":"panel.focus_right","primary":true}
                    ]}),
                    Call::user(Source::Menu),
                    window,
                    cx,
                )
                .into_ready()
                .unwrap()?;
                for (stroke, pane) in [
                    ("ctrl-l", "left"),
                    ("f8", "result"),
                    ("ctrl-l", "result"),
                    ("f8", "right"),
                ] {
                    key(ws, stroke, window, cx)?;
                    ensure!(
                        ws.native_overlay().unwrap().focus() == pane,
                        "{stroke} expected {pane}"
                    );
                }
                let right = result(ws);
                key(ws, "x", window, cx)?;
                ws.replace_text_in_range(None, "readonly", window, cx);
                ensure!(result(ws) == right && !ws.accepts_native_text());
                key(ws, "ctrl-h", window, cx)?;
                ensure!(ws.native_overlay().unwrap().focus() == "result" && result(ws) == "中🤝");
                ensure!(ws.projects.active().editor.vim().doc.text == "source");
                Ok(())
            })?
        },
    )
}

#[test]
#[ignore = "requires Windows GPUI, matching runtime and NANOBUG_COMMAND_BRIDGE_WASM"]
fn native_plugin_workspace_requests_wait_cancel_and_open_only_the_selected_project() -> Result<()> {
    let (folder, options) = fixture()?;
    let ns = install(
        &folder.path().join("plugins"),
        "Work",
        &format!(
            "permissions=['read_project','change_files']\nexperiments.commands='commands-1'\nexperiments.native_panel='{}'",
            nanobug_plugin_sdk::panel::CONTRACT
        ),
        r#"
interactive = true
[[commands]]
id = "workspace"
title = "Request a directory or project"
module = "main"
api = { access = "user", parameters = [{name = "request", kind = "json"}] }
[[commands]]
id = "notices"
title = "Read results"
module = "main"
api = { access = "user", result = "json" }
"#,
    )?;
    let target = folder.path().join("created");
    fs::create_dir(&target)?;
    let target = target.canonicalize()?;
    native_test::run_async_visible(
        folder.path().join("project"),
        options,
        |_| {},
        async move |handle, app| {
            native_test::prepare_project_layout(handle, app).await?;
            let command = command_id(&ns, "workspace");
            wait(handle, app, |ws| {
                ws.command_registry().definition(&command).is_some()
            })
            .await?;
            for name in ["escape", "enter"] {
                run_reviewed(
                    handle,
                    app,
                    &command,
                    json!({"request":{"kind":"choose_directory","initial":target}}),
                )
                .await?;
                wait(handle, app, |ws| {
                    ws.file_picker.as_ref().is_some_and(|p| !p.state.busy)
                })
                .await
                .context("opening picker")?;
                handle.update(app, |ws, w, cx| key(ws, name, w, cx))??;
                wait(handle, app, |ws| {
                    ws.plugins.view.workspace_requests.is_empty()
                })
                .await
                .context("consuming selection")?;
                let notices = command_id(&ns, "notices");
                let until = Instant::now() + Duration::from_secs(5);
                let reply = loop {
                    let replies = run_reviewed(handle, app, &notices, json!({})).await?;
                    if let Some(result) = replies.get(0) {
                        break result["Ok"].clone();
                    }
                    ensure!(Instant::now() < until, "missing chooser reply");
                    app.background_executor()
                        .timer(Duration::from_millis(15))
                        .await;
                };
                if name == "escape" {
                    ensure!(reply == json!({"path":null}), "{reply}");
                } else {
                    ensure!(
                        reply == json!({"path":target}),
                        "chooser did not return its displayed directory"
                    );
                }
            }
            handle.update(app, |ws, w, cx| -> Result<()> {
                let direct = Call::background(["project.open"]);
                ensure!(
                    ws.execute_command("project.open", json!({"path":target}), direct, w, cx)
                        .into_ready()
                        .unwrap()
                        .is_err()
                );
                ensure!(ws.projects.active().root != target);
                Ok(())
            })??;
            run_reviewed(
                handle,
                app,
                &command,
                json!({"request":{"kind":"open_project","path":target}}),
            )
            .await?;
            wait(handle, app, |ws| {
                ws.plugins.view.workspace_requests.is_empty() && ws.projects.len() == 2
            })
            .await
            .context("opening project")?;
            handle.update(app, |ws, _, _| -> Result<()> {
                ensure!(
                    ws.projects.active().root.canonicalize()? == target && ws.projects.len() == 2
                );
                Ok(())
            })??;
            let document = target.join("workspace_probe.txt");
            let copy = target.join("unrequested_copy.txt");
            fs::write(&document, "original")?;
            handle.update(app, |ws, w, cx| -> Result<()> {
                if ws.plugins.trust_dialog.is_some() {
                    ws.cancel_project_trust(Source::Keyboard, w, cx);
                }
                Ok(())
            })??;
            wait(handle, app, |ws| ws.plugins.trust_dialog.is_none()).await?;
            handle.update(app, |ws, w, cx| -> Result<()> {
                if ws.plugins.open {
                    key(ws, "escape", w, cx)?;
                }
                ensure!(
                    !ws.modal_open(),
                    "new project modal {:?}",
                    ws.shortcut_modal()
                );
                Ok(())
            })??;
            run(
                handle,
                app,
                "file.open",
                json!({"mode":"workspace","path":document}),
            )
            .await?
            .context("open the project probe")?;
            handle.update(app, |ws, w, cx| -> Result<()> {
                ensure!(ws.projects.active().editor.vim().doc.text == "original");
                ws.execute_ex_input(
                    "autocmd BufEnter workspace_probe.txt write unrequested_copy.txt",
                    "test",
                    1,
                    false,
                    w,
                    cx,
                );
                ensure!(ws.select_tab(0, w, cx));
                ws.sync(w, cx);
                Ok(())
            })??;
            wait(handle, app, |ws| {
                ws.command_registry().definition(&command).is_some()
            })
            .await?;
            run_reviewed(
                handle,
                app,
                &command,
                json!({"request":{"kind":"open_project","path":target}}),
            )
            .await?;
            wait(handle, app, |ws| {
                ws.plugins.view.workspace_requests.is_empty()
                    && ws.projects.active().root.canonicalize().ok().as_ref() == Some(&target)
            })
            .await?;
            ensure!(
                !copy.exists(),
                "project.open allowed a plugin to write via BufEnter"
            );
            // The command is still registered for the next genuine tab switch.
            handle.update(app, |ws, w, cx| -> Result<()> {
                ensure!(ws.select_tab(0, w, cx));
                ws.sync(w, cx);
                ensure!(ws.select_tab(1, w, cx));
                ws.sync(w, cx);
                Ok(())
            })??;
            wait(handle, app, |_| copy.exists()).await?;
            ensure!(fs::read_to_string(&copy)?.trim() == "original");
            Ok(())
        },
    )
}

#[test]
#[ignore = "requires Windows GPUI, matching runtime and NANOBUG_COMMAND_BRIDGE_WASM"]
fn native_plugin_directory_request_retires_only_its_own_chooser() -> Result<()> {
    use nanobug::plugins::session::Action;
    let (folder, options, ns) = panel_fixture()?;
    native_test::run_async_visible(
        folder.path().join("project"),
        options,
        |_| {},
        async move |handle, app| {
            open_panel(&ns, handle, app).await?;
            handle.update(app, |ws, w, cx| key(ws, "m", w, cx))??;
            wait(handle, app, |ws| {
                ws.file_picker.is_some() && !ws.plugins.view.workspace_requests.is_empty()
            })
            .await?;
            handle.update(app, |ws, _, _| {
                ws.plugins
                    .session
                    .as_ref()
                    .unwrap()
                    .send(Action::SetEnabled(ns.clone(), false))
            })??;
            wait(handle, app, |ws| {
                ws.plugins.view.workspace_requests.is_empty()
                    && ws.plugins.view.installed.iter().all(|p| !p.enabled)
            })
            .await?;
            handle.update(app, |ws, _, _| -> Result<()> {
                ensure!(
                    ws.file_picker.is_none(),
                    "retired instance left a live directory chooser"
                );
                Ok(())
            })??;
            Ok(())
        },
    )
}

#[test]
#[ignore = "requires Windows GPUI, matching runtime and NANOBUG_COMMAND_BRIDGE_WASM"]
fn native_panel_title_assignments_distinguish_two_instances_of_one_callback() -> Result<()> {
    let (folder, options, ns) = panel_fixture()?;
    native_test::run_async_visible(
        folder.path().join("project"),
        options,
        |_| {},
        async move |handle, app| {
            open_list(&ns, handle, app).await?;
            let body = handle.update(app, |ws, _, _| -> Result<_> {
                let get = |key: &str| -> Result<String> {
                    ws.keymap
                        .resolver
                        .map()
                        .resolve(&key.parse()?, &ws.shortcut_context())
                        .and_then(|b| b.command.clone())
                        .context("title shortcut")
                };
                ensure!(get("d")? != get("e")?);
                get("d")
            })??;
            for binding in [
                json!({"keys":"d","focus":"native","unbind":true}),
                json!({"keys":"D","focus":"native","unbind":true}),
                json!({"keys":"F8","focus":"native","command":body,"primary":true}),
            ] {
                run(handle, app, "keymap.edit", json!({"binding":binding})).await??;
            }
            handle.update(app, |ws, w, cx| -> Result<()> {
                key(ws, "d", w, cx)?;
                let panel = ws.plugins.surface.native().unwrap();
                ensure!(panel.focus() == "list");
                let labels = |id| {
                    panel
                        .rendered_title_labels(id, cx)
                        .unwrap_or_default()
                        .join("")
                };
                ensure!(
                    labels("body").contains("F8") && !labels("list").contains("F8"),
                    "list={} body={}",
                    labels("list"),
                    labels("body")
                );
                key(ws, "f8", w, cx)?;
                ensure!(ws.plugins.surface.native().unwrap().focus() == "body");
                key(ws, "e", w, cx)?;
                ensure!(ws.plugins.surface.native().unwrap().focus() == "list");
                Ok(())
            })??;
            Ok(())
        },
    )
}

async fn open_guest_menu(
    ns: &str,
    handle: WindowHandle<Workspace>,
    app: &mut AsyncApp,
) -> Result<u64> {
    native_test::prepare_project_layout(handle, app).await?;
    let open = command_id(ns, "panel-menu");
    wait(handle, app, |ws| {
        ws.command_registry().definition(&open).is_some()
    })
    .await?;
    run(handle, app, &open, json!({})).await??;
    wait(handle, app, |ws| {
        ws.plugins
            .surface
            .native()
            .is_some_and(|panel| panel.menu_open())
    })
    .await?;
    handle.update(app, |ws, _, _| {
        ws.plugins.surface.native().unwrap().frame().revision
    })
}

#[test]
#[ignore = "requires Windows GPUI, matching runtime and NANOBUG_COMMAND_BRIDGE_WASM"]
fn native_panel_menu_close_is_validated_by_the_publishing_guest() -> Result<()> {
    let (folder, options, ns) = panel_fixture()?;
    native_test::run_async_visible(
        folder.path().join("project"),
        options,
        |_| {},
        async move |handle, app| {
            let revision = open_guest_menu(&ns, handle, app).await?;
            handle.update(app, |ws, w, cx| key(ws, "escape", w, cx))??;
            let observed = run(handle, app, &command_id(&ns, "notices"), json!({})).await??;
            let expected = json!([["menu-close", {
                "menu_instance":7, "menu_source":"list", "menu_target":{"pinned":"b"},
                "menu_entry":null, "menu_payload":null, "pane":"@menu", "panel_revision":revision
            }, true]]);
            ensure!(observed == expected, "{observed}");
            Ok(())
        },
    )
}

#[test]
#[ignore = "requires Windows GPUI, matching runtime and NANOBUG_COMMAND_BRIDGE_WASM"]
fn native_panel_menu_uses_active_level_keys_and_exact_frozen_payload() -> Result<()> {
    let (folder, options, ns) = panel_fixture()?;
    native_test::run_async_visible(
        folder.path().join("project"),
        options,
        |_| {},
        async move |handle, app| {
            let revision = open_guest_menu(&ns, handle, app).await?;
            let mnemonic = |ws: &Workspace| -> Result<String> {
                ws.keymap
                    .resolver
                    .map()
                    .resolve(&"m".parse()?, &ws.shortcut_context())
                    .and_then(|b| b.command.clone())
                    .context("no native menu command")
            };
            let parent = handle.update(app, |ws, _, _| mnemonic(ws))??;
            run(handle, app, "panel.menu", json!({"to":"expand"})).await??;
            handle.update(app, |ws, w, cx| -> Result<()> {
                use nanobug::commands::{Call, Origin, Source};
                let limited = Call::restricted(Origin::User(Source::Menu), ["panel.menu"]);
                ensure!(
                    ws.execute_command("panel.menu", json!({"to":"accept"}), limited, w, cx)
                        .into_ready()
                        .unwrap()
                        .is_err(),
                    "menu navigation alone cannot activate any guest command"
                );
                ensure!(ws.plugins.surface.native().unwrap().menu_open());
                Ok(())
            })??;
            let child = handle.update(app, |ws, _, _| mnemonic(ws))??;
            ensure!(child != parent);
            ensure!(run(handle, app, &parent, json!({})).await?.is_err());
            for binding in [
                json!({"keys":"m","focus":"native","unbind":true}),
                json!({"keys":"F8","focus":"native","command":child,"primary":true}),
            ] {
                run(handle, app, "keymap.edit", json!({"binding":binding})).await??;
            }
            handle.update(app, |ws, w, cx| -> Result<()> {
                for name in ["m", "u"] {
                    key(ws, name, w, cx)?;
                    ensure!(ws.plugins.surface.native().unwrap().menu_open());
                }
                key(ws, "f8", w, cx)?;
                ensure!(!ws.plugins.surface.native().unwrap().menu_open());
                Ok(())
            })??;
            ensure!(run(handle, app, &child, json!({})).await?.is_err());
            let observed = run(handle, app, &command_id(&ns, "notices"), json!({})).await??;
            ensure!(
                observed.as_array().unwrap().len() == 1 && observed[0][0] == "menu-use",
                "{observed}"
            );
            let arg = &observed[0][1];
            ensure!(
                arg["menu_target"] == json!({"pinned":"b"})
                    && arg["menu_source"] == "list"
                    && arg["menu_instance"] == 7
                    && arg["menu_entry"] == "child"
                    && arg["menu_payload"] == json!({"slot":2})
                    && arg["pane"] == "@menu"
                    && arg["panel_revision"] == revision
                    && observed[0][2] == true,
                "{observed}"
            );
            Ok(())
        },
    )
}

#[test]
#[ignore = "requires Windows GPUI, matching runtime and NANOBUG_COMMAND_BRIDGE_WASM"]
fn native_panel_vim_motions_and_insertion_share_profile_without_touching_the_editor() -> Result<()>
{
    let (folder, options, ns) = panel_fixture()?;
    native_test::run_async_visible(
        folder.path().join("project"),
        options,
        |_| {},
        async move |handle, app| {
            open_panel(&ns, handle, app).await?;
            for binding in [
                json!({"keys":"l","focus":"native","unbind":true}),
                json!({"keys":"F8","focus":"native","command":"panel.vim.motion.right","primary":true}),
            ] {
                run(handle, app, "keymap.edit", json!({"binding":binding})).await??;
            }
            handle.update(app, |ws, w, cx| -> Result<()> {
                let cursor = |ws: &Workspace| {
                    ws.plugins
                        .surface
                        .native()
                        .unwrap()
                        .editor()
                        .unwrap()
                        .vim()
                        .doc
                        .cursor
                };
                let main = ws.projects.active().editor.vim().doc.cursor;
                let mut navigate = |id: &str, args| {
                    ws.execute_command(id, args, Call::user(Source::Pointer), w, cx)
                        .into_ready()
                        .unwrap()
                };
                navigate("panel.scroll", json!({"rows":2,"columns":1}))?;
                ensure!(navigate("panel.scroll", json!({"pane":"missing","columns":1})).is_err());
                ensure!(navigate("history.scroll_panel", json!({"rows":1})).is_err());
                navigate("panel.select_range", json!({"anchor":0,"cursor":1}))?;
                ensure!(cursor(ws) == 1);
                key(ws, "escape", w, cx)?;
                ws.execute_command(
                    "panel.select_range",
                    json!({"cursor":0}),
                    Call::user(Source::Pointer),
                    w,
                    cx,
                )
                .into_ready()
                .unwrap()?;
                key(ws, "l", w, cx)?;
                ensure!(cursor(ws) == 0);
                key(ws, "f8", w, cx)?;
                ensure!(
                    cursor(ws) == 1,
                    "remapped motion must move only the native editor"
                );
                key(ws, "2", w, cx)?;
                key(ws, "f8", w, cx)?;
                ensure!(cursor(ws) == 3);
                key(ws, "i", w, cx)?;
                ensure!(ws.native_overlay().unwrap().accepts_text());
                ws.commit_text("你好", w, cx);
                key(ws, "escape", w, cx)?;
                let native = ws.native_overlay().context("native")?;
                ensure!(native.editor().unwrap().vim().doc.text == "ori你好ginal");
                ensure!(!native.accepts_text());
                ensure!(ws.projects.active().editor.vim().doc.cursor == main);
                Ok(())
            })??;
            wait(handle, app, |ws| ws.file_picker.is_some()).await?;
            handle.update(app, |ws, w, cx| key(ws, "escape", w, cx))??;
            wait(handle, app, |ws| {
                ws.file_picker.is_none() && ws.plugins.view.workspace_requests.is_empty()
            })
            .await?;
            let notices = run(handle, app, &command_id(&ns, "notices"), json!({})).await??;
            ensure!(
                notices == json!([{"action":"change","text":"ori你好ginal","revision":1}]),
                "{notices}"
            );
            Ok(())
        },
    )
}

#[test]
#[ignore = "requires Windows GPUI, matching runtime and NANOBUG_COMMAND_BRIDGE_WASM"]
fn native_panel_declared_controls_resolve_distinct_case_and_drop_retired_ids() -> Result<()> {
    let (folder, options, ns) = panel_fixture()?;
    native_test::run_async_visible(
        folder.path().join("project"),
        options,
        |_| {},
        async move |handle, app| {
            open_list(&ns, handle, app).await?;
            let (first, second) = handle.update(app, |ws, _, _| -> Result<_> {
                let binding = |key: &str| -> Result<String> {
                    ws.keymap
                        .resolver
                        .map()
                        .resolve(&key.parse()?, &ws.shortcut_context())
                        .and_then(|b| b.command.clone())
                        .with_context(|| format!("unregistered native control {key}"))
                };
                Ok((binding("s")?, binding("S")?))
            })??;
            ensure!(first != second && first.starts_with("panel.control."));
            for binding in [
                json!({"keys":"s", "focus":"native","unbind":true}),
                json!({"keys":"F8","focus":"native","command":first,"primary":true}),
                json!({"keys":"F9 F10","focus":"native","command":first}),
            ] {
                run(handle, app, "keymap.edit", json!({"binding":binding})).await??;
            }
            handle.update(app, |ws, w, cx| -> Result<()> {
                ensure!(ws.command_hints().primary(&first).as_deref() == Some("F8"));
                for name in ["s", "shift-s", "f8"] {
                    key(ws, name, w, cx)?;
                }
                Ok(())
            })??;
            let observed = run(handle, app, &command_id(&ns, "notices"), json!({})).await??;
            ensure!(
                observed == json!([["two", "a", null], ["one", "a", null]]),
                "{observed}"
            );
            let retained = handle.update(app, |ws, w, cx| -> Result<_> {
                let registration = ws
                    .command_registry()
                    .registration(&first)
                    .context("registered action")?;
                let owner = ws.panel_shortcut_target().context("active panel")?;
                key(ws, "f9", w, cx)?;
                ensure!(ws.keymap.resolver.prefix().is_some());
                for _ in 0..3 {
                    ws.sync(w, cx);
                    ensure!(registration.current(ws.command_registry(), &first));
                    ensure!(std::sync::Arc::ptr_eq(
                        &owner,
                        &ws.panel_shortcut_target().unwrap()
                    ));
                    ensure!(
                        ws.keymap.resolver.prefix().is_some(),
                        "repaint lost a partial shortcut"
                    );
                }
                key(ws, "f10", w, cx)?;
                Ok(registration)
            })??;
            ensure!(
                run(handle, app, &command_id(&ns, "notices"), json!({})).await??
                    == json!([["one", "a", null]])
            );
            run(handle, app, "panel.focus", json!({"to":"right"})).await??;
            ensure!(!handle.update(app, |ws, _, _| {
                retained.current(ws.command_registry(), &first)
            })?);
            ensure!(run(handle, app, &first, json!({})).await?.is_err());
            run(handle, app, "panel.focus", json!({"to":"left"})).await??;
            run(handle, app, &first, json!({})).await??;
            ensure!(
                run(handle, app, &command_id(&ns, "notices"), json!({})).await??
                    == json!([["one", "a", null]])
            );
            run(handle, app, "panel.close", json!({})).await??;
            handle.update(app, |ws, _, _| -> Result<()> {
                ensure!(ws.plugins.surface.key.is_none());
                ensure!(ws.command_registry().definition(&first).is_none());
                Ok(())
            })??;
            Ok(())
        },
    )
}

async fn open_list(ns: &str, handle: WindowHandle<Workspace>, app: &mut AsyncApp) -> Result<()> {
    native_test::prepare_project_layout(handle, app).await?;
    let open = command_id(ns, "panel-list");
    wait(handle, app, |ws| {
        ws.command_registry().definition(&open).is_some()
    })
    .await?;
    run(handle, app, &open, json!({})).await??;
    wait(handle, app, |ws| ws.plugins.surface.native().is_some()).await
}

#[test]
#[ignore = "requires Windows GPUI, matching runtime and NANOBUG_COMMAND_BRIDGE_WASM"]
fn native_panel_list_rebinds_preserve_visual_selection_and_skip_locked_entries() -> Result<()> {
    let (folder, options, ns) = panel_fixture()?;
    native_test::run_async_visible(
        folder.path().join("project"),
        options,
        |_| {},
        async move |handle, app| {
            open_list(&ns, handle, app).await?;
            for binding in [
                json!({"keys":"j","focus":"native","unbind":true}),
                json!({"keys":"F8","focus":"native","command":"panel.select","args":{"to":"down"},"primary":true}),
            ] {
                run(handle, app, "keymap.edit", json!({"binding":binding})).await??;
            }
            handle.update(app, |ws, w, cx| -> Result<()> {
                let selected = |ws: &Workspace| {
                    ws.plugins.surface.native().unwrap().selection_context()["id"].clone()
                };
                key(ws, "shift-v", w, cx)?;
                key(ws, "j", w, cx)?;
                ensure!(selected(ws) == "a");
                key(ws, "f8", w, cx)?;
                ensure!(
                    selected(ws) == "b",
                    "panel down must follow the effective binding"
                );
                let upper = ws
                    .keymap
                    .resolver
                    .map()
                    .resolve(&"G".parse()?, &ws.shortcut_context())
                    .context("G declaration")?;
                ensure!(
                    upper.command.is_none(),
                    "G should be ignored, got {:?}",
                    upper.command
                );
                key(ws, "shift-g", w, cx)?;
                ensure!(selected(ws) == "b", "ignored G moved to {}", selected(ws));
                key(ws, "m", w, cx)
            })??;
            let observed = run(handle, app, &command_id(&ns, "notices"), json!({})).await??;
            ensure!(
                observed == json!([["inspect", "b", ["a", "b"]]]),
                "{observed}"
            );
            run(handle, app, "panel.focus", json!({"to":"right"})).await??;
            handle.update(app, |ws, w, cx| -> Result<()> {
                ensure!(ws.plugins.surface.native().unwrap().focus() == "body");
                key(ws, "tab", w, cx)?;
                ensure!(ws.plugins.surface.native().unwrap().focus() == "list");
                key(ws, "enter", w, cx)
            })??;
            ensure!(
                run(handle, app, &command_id(&ns, "notices"), json!({})).await??
                    == json!([["enter", "b", null]])
            );
            run(
                handle,
                app,
                "keymap.edit",
                json!({"index":1, "binding":{"keys":"F8","focus":"native","unbind":true}}),
            )
            .await??;
            handle.update(app, |ws, w, cx| -> Result<()> {
                key(ws, "f8", w, cx)?;
                ensure!(ws.plugins.surface.native().unwrap().selection_context()["id"] == "b");
                Ok(())
            })??;
            Ok(())
        },
    )
}

#[test]
#[ignore = "requires Windows GPUI, matching runtime and NANOBUG_COMMAND_BRIDGE_WASM"]
fn native_deferred_navigation_does_not_close_another_module_or_grant_arbitrary_file_open()
-> Result<()> {
    let (folder, options, first) = panel_fixture()?;
    let second = install_panel(folder.path(), "Another")?;
    let project = folder.path().join("project");
    fs::write(project.join("open.txt"), "from A")?;
    native_test::run_async_visible(
        project,
        options,
        |_| {},
        async move |handle, app| {
            open_panel(&first, handle, app).await?;
            let opening = handle.update(app, |ws, w, cx| -> Result<_> {
                let project = ws.projects.active();
                let opening = project.editor.vim().doc.opening;
                let path = project.root.join("open.txt");
                let denied = ws.execute_command(
                    "file.open",
                    json!({"path":path,"mode":"workspace"}),
                    Call::background(["file.open"]),
                    w,
                    cx,
                );
                ensure!(denied.into_ready().is_some_and(|r| r.is_err()));
                key(ws, "o", w, cx)?;
                ws.open_plugin_manager(w, cx);
                Ok(opening)
            })??;
            wait(handle, app, |ws| !ws.plugins.view.open_files.is_empty()).await?;
            run(handle, app, &command_id(&second, "panel"), json!({})).await??;
            wait(handle, app, |ws| {
                ws.plugins
                    .surface
                    .key
                    .as_ref()
                    .is_some_and(|key| key.namespace == second)
                    && ws.plugins.view.open_files.is_empty()
            })
            .await
            .context("retirement of the previous panel's intent")?;
            handle.update(app, |ws, _, _| -> Result<()> {
                ensure!(ws.plugins.surface.focused && ws.plugins.surface.native().is_some());
                ensure!(ws.projects.active().editor.vim().doc.opening == opening);
                Ok(())
            })??;
            Ok(())
        },
    )
}

async fn open_panel(ns: &str, handle: WindowHandle<Workspace>, app: &mut AsyncApp) -> Result<()> {
    native_test::prepare_project_layout(handle, app).await?;
    let open = command_id(ns, "panel");
    wait(handle, app, |ws| {
        ws.command_registry().definition(&open).is_some()
    })
    .await?;
    run(handle, app, &open, json!({})).await??;
    wait(handle, app, |ws| ws.plugins.surface.native().is_some()).await
}

#[test]
#[ignore = "requires Windows GPUI, matching runtime and NANOBUG_COMMAND_BRIDGE_WASM"]
fn native_plugin_navigation_queries_follow_the_live_intent_but_execution_rechecks_disk()
-> Result<()> {
    use nanobug::commands::{Status, Target};
    let (folder, options, ns) = panel_fixture()?;
    let project = folder.path().join("project");
    fs::write(project.join("README.md"), "original")?;
    fs::write(project.join("open.txt"), "approved navigation")?;
    native_test::run_async(
        project,
        options,
        |_| {},
        async move |handle, app| {
            start_session(handle, app).await?;
            open_panel(&ns, handle, app).await?;
            // Keep this UI turn while the live supervisor queues the panel's action.
            // The normal workspace consumer resumes on the next turn.
            let (call, args) = handle.update(app, |ws, w, cx| -> Result<_> {
                let opening = ws.projects.active().editor.vim().doc.opening;
                key(ws, "o", w, cx)?;
                wait_for_session(ws, |view| !view.open_files.is_empty())?;
                let view = ws.plugins.session.as_ref().context("session")?.view();
                let [intent] = view.open_files.as_slice() else {
                    anyhow::bail!("expected a single panel request");
                };
                let target = Target {
                    project: Some(intent.key.instance.project),
                    ..Default::default()
                };
                let call = Call::background([
                    "file.open".to_owned(),
                    format!("file.open.navigation.{}", intent.token),
                ])
                .with_target(target.clone());
                let args = json!({"path":intent.path,"mode":"workspace"});
                let registry = ws.command_registry();
                registry.available("file.open", &args, &call, ws)?;
                let other =
                    json!({"path":ws.projects.active().root.join("README.md"),"mode":"workspace"});
                let missing_token = Call::background(["file.open"]).with_target(target);
                for (input, caller) in [(&args, &missing_token), (&other, &call)] {
                    ensure!(
                        registry
                            .available("file.open", input, caller, ws)
                            .is_err_and(
                                |e| e.status == Status::Denied && e.code == "navigation_denied"
                            )
                    );
                }

                let backup = intent.path.with_extension("backup");
                fs::rename(&intent.path, &backup)?;
                registry
                    .review("file.open", &args, &call, ws)
                    .context("review followed a removed file")?;
                fs::create_dir(&intent.path)?;
                registry
                    .available("file.open", &args, &call, ws)
                    .context("availability followed a directory replacement")?;
                let result = ws.execute_command("file.open", args.clone(), call.clone(), w, cx);
                ensure!(result.into_ready().context("directory must be rejected synchronously")?
                    .is_err_and(|e| e.status == Status::Denied && e.code == "navigation_denied"));
                ensure!(ws.projects.active().editor.vim().doc.opening == opening);
                fs::remove_dir(&intent.path)?;
                fs::rename(backup, &intent.path)?;
                Ok((call, args))
            })??;
            wait(handle, app, |ws| {
                ws.plugins.view.open_files.is_empty()
                    && ws.plugins.surface.key.is_none()
                    && ws.projects.active().editor.vim().doc.text == "approved navigation"
            })
            .await?;
            handle.update(app, |ws, _, _| -> Result<()> {
                ensure!(ws.command_registry().available("file.open", &args, &call, ws)
                    .is_err_and(|e| e.status == Status::Denied && e.code == "navigation_denied"));
                Ok(())
            })?
        },
    )
}

#[test]
#[ignore = "requires Windows GPUI, matching runtime and NANOBUG_COMMAND_BRIDGE_WASM"]
fn native_panel_auto_ack_has_no_user_gesture_but_declared_action_does() -> Result<()> {
    let (folder, options, ns) = panel_fixture()?;
    native_test::run_async_visible(
        folder.path().join("project"),
        options,
        |_| {},
        async move |handle, app| {
            open_panel(&ns, handle, app).await?;
            for (name, revision) in [("panel-replace", 2), ("panel-sync", 3)] {
                run(handle, app, &command_id(&ns, name), json!({})).await??;
                wait(handle, app, |ws| {
                    ws.plugins.surface.native().is_some_and(|p| {
                        matches!(&p.frame().panes[0].content, nanobug_plugin_sdk::panel::Content::Text { document }
                            if document.revision == revision)
                    })
                }).await.with_context(|| format!("publication {name}"))?;
                // The observation command is behind the host acknowledgement in the same worker.
                let notices = run(handle, app, &command_id(&ns, "notices"), json!({})).await??;
                ensure!(
                    notices == json!([{"action":"change", "text":"replacement", "revision":1}]),
                    "{notices}"
                );
                handle.update(app, |ws, _, _| -> Result<()> {
                    ensure!(
                        ws.plugins.view.workspace_requests.is_empty() && ws.file_picker.is_none(),
                        "automatic text acknowledgement opened a directory chooser"
                    );
                    Ok(())
                })??;
            }
            handle.update(app, |ws, w, cx| key(ws, "m", w, cx))??;
            wait(handle, app, |ws| ws.file_picker.is_some())
                .await
                .context("open from declared action")?;
            handle.update(app, |ws, w, cx| key(ws, "escape", w, cx))??;
            wait(handle, app, |ws| {
                ws.plugins.view.workspace_requests.is_empty() && ws.file_picker.is_none()
            })
            .await
            .context("cancel directory chooser")?;
            let read = command_id(&ns, "notices");
            let notices = run(handle, app, &read, json!({})).await??;
            ensure!(notices[0]["action"] == "choose", "{notices}");
            // A stale, conflicting publication is rejected before host reconciliation.
            run(handle, app, &command_id(&ns, "panel-stale"), json!({})).await??;
            wait(handle, app, |ws| {
                ws.plugins
                    .view
                    .surfaces
                    .values()
                    .any(|s| s.frame.panel.as_ref().is_some_and(|p| p.revision == 4))
            })
            .await?;
            ensure!(run(handle, app, &read, json!({})).await?? == json!([]));
            handle.update(app, |ws, _, _| -> Result<()> {
                let native = ws.plugins.surface.native().context("native panel")?;
                ensure!(native.editor().context("editor")?.vim().doc.text == "replacement");
                ensure!(ws.file_picker.is_none());
                Ok(())
            })??;
            Ok(())
        },
    )
}

#[test]
#[ignore = "requires Windows GPUI, matching runtime and NANOBUG_COMMAND_BRIDGE_WASM"]
fn native_navigation_waits_for_modal_and_consumes_only_one_intent_per_click() -> Result<()> {
    let (folder, options, ns) = panel_fixture()?;
    let project = folder.path().join("project");
    for name in ["open.txt", "view.txt", "both.txt"] {
        fs::write(project.join(name), name)?;
    }
    native_test::run_async_visible(
        project,
        options,
        |_| {},
        async move |handle, app| {
            open_panel(&ns, handle, app).await?;
            let mut previous = None;
            for (key_name, name) in [
                ("o", "open.txt"),
                ("v", "view.txt"),
                ("b", "both.txt"),
                ("o", "open.txt"),
            ] {
                if previous.is_some() {
                    run(handle, app, &command_id(&ns, "panel"), json!({})).await??;
                    wait(handle, app, |ws| {
                        ws.plugins
                            .surface
                            .native()
                            .is_some_and(|p| p.editor().is_some())
                    })
                    .await?;
                }
                let opening = handle.update(app, |ws, w, cx| -> Result<_> {
                    let opening = ws.projects.active().editor.vim().doc.opening;
                    key(ws, key_name, w, cx)?;
                    ws.open_plugin_manager(w, cx);
                    Ok(opening)
                })??;
                wait(handle, app, |ws| {
                    !ws.plugins.view.open_files.is_empty()
                        || ws.projects.active().editor.vim().doc.opening != opening
                        || ws.plugins.view.surfaces.values().any(|s| {
                            s.frame
                                .panel
                                .as_ref()
                                .is_some_and(|p| p.open_file.is_some())
                        })
                })
                .await
                .with_context(|| format!("waiting for {name}"))?;
                previous = Some(handle.update(app, |ws, w, cx| -> Result<_> {
                    ensure!(
                        ws.plugins.open && ws.projects.active().editor.vim().doc.opening == opening,
                        "{name} bypassed the manager"
                    );
                    ensure!(
                        ws.plugins.surface.key.is_some(),
                        "{name} dismissed a modal's underlying surface"
                    );
                    let [request] = ws.plugins.view.open_files.as_slice() else {
                        anyhow::bail!(
                            "{name} expected one deferred intent, got {}",
                            ws.plugins.view.open_files.len()
                        )
                    };
                    let token = request.token;
                    ensure!(Some(token) != previous);
                    key(ws, "escape", w, cx)?;
                    Ok(token)
                })??);
                wait(handle, app, |ws| {
                    !ws.plugins.open
                        && ws.plugins.view.open_files.is_empty()
                        && ws.plugins.surface.key.is_none()
                        && ws.projects.active().editor.vim().doc.text == name
                })
                .await
                .with_context(|| format!("resuming {name}"))?;
            }
            Ok(())
        },
    )
}

#[test]
#[ignore = "requires Windows GPUI, matching runtime and NANOBUG_COMMAND_BRIDGE_WASM"]
fn native_deferred_navigation_preserves_a_newer_panel_from_the_same_instance() -> Result<()> {
    let (folder, options, ns) = panel_fixture()?;
    let project = folder.path().join("project");
    fs::write(project.join("open.txt"), "queued")?;
    native_test::run_async_visible(
        project,
        options,
        |_| {},
        async move |handle, app| {
            open_panel(&ns, handle, app).await?;
            let previous = handle.update(app, |ws, w, cx| -> Result<_> {
                let published = ws.plugins.surface.accepted_surface().unwrap().revision;
                key(ws, "o", w, cx)?;
                ws.open_plugin_manager(w, cx);
                Ok(published)
            })??;
            wait(handle, app, |ws| !ws.plugins.view.open_files.is_empty()).await?;
            run(handle, app, &command_id(&ns, "panel-replace"), json!({})).await??;
            wait(handle, app, |ws| ws.plugins.view.open_files.is_empty()).await?;
            ensure!(
                handle.update(app, |ws, _, _| {
                    ws.plugins.surface.focused
                        && ws.plugins.surface.native().is_some()
                        && ws
                            .plugins
                            .surface
                            .accepted_surface()
                            .is_some_and(|s| s.revision > previous)
                })?,
                "old navigation closed a newer publication from the same instance"
            );
            Ok(())
        },
    )
}
