//! Real WASM guests, a live supervisor, and the same registry the keyboard uses.
mod events;
mod keymaps;
mod manager;
use super::Workspace;
use crate::grid::workspace::native_test;
use anyhow::{Context as _, Result, ensure};
use gpui::{AsyncApp, WindowHandle};
use nanobug::commands::{Call, Failure, Source};
use nanobug::plugins::{
    package::{InstallStore, command_id},
    session::{Options, State},
};
use serde_json::{Value, json};
use std::{
    fs,
    io::Write,
    path::Path,
    time::{Duration, Instant},
};

fn archive(
    profile: &Path,
    name: &str,
    version: &str,
    options: &str,
    commands: &str,
) -> Result<std::path::PathBuf> {
    archive_with_keymaps(profile, name, version, options, commands, None)
}

fn archive_with_keymaps(
    profile: &Path,
    name: &str,
    version: &str,
    options: &str,
    commands: &str,
    keymaps: Option<&str>,
) -> Result<std::path::PathBuf> {
    let manifest = format!(
        "name='{name}'\nid='bridge'\nversion='{version}'\n{options}\n[engines]\nnanobug='*'\n[[modules]]\nid='main'\nwasm='main.wasm'\n{commands}"
    );
    archive_guest(profile, name, &manifest, keymaps)
}

fn archive_guest(
    profile: &Path,
    name: &str,
    manifest: &str,
    keymaps: Option<&str>,
) -> Result<std::path::PathBuf> {
    let archive = profile.join(format!("{name}.zip"));
    let mut zip = zip::ZipWriter::new(fs::File::create(&archive)?);
    zip.start_file(
        "nanobug-plugin.toml",
        zip::write::SimpleFileOptions::default(),
    )?;
    zip.write_all(manifest.as_bytes())?;
    zip.start_file("main.wasm", zip::write::SimpleFileOptions::default())?;
    zip.write_all(&fs::read(
        std::env::var_os("NANOBUG_COMMAND_BRIDGE_WASM")
            .context("build the command-bridge SDK example")?,
    )?)?;
    if let Some(content) = keymaps {
        zip.start_file("keymaps.toml", zip::write::SimpleFileOptions::default())?;
        zip.write_all(content.as_bytes())?;
    }
    zip.finish()?;
    Ok(archive)
}

pub(super) fn install(profile: &Path, name: &str, options: &str, commands: &str) -> Result<String> {
    let archive = archive(profile, name, "1.0.0", options, commands)?;
    let store = InstallStore::new(profile.to_owned());
    let prepared = store.prepare(&archive)?;
    let grants = prepared.release.manifest.permissions.clone();
    let installed = store.install(prepared, &grants)?;
    Ok(installed.release.manifest.identity().namespace())
}

pub(super) async fn wait(
    handle: WindowHandle<Workspace>,
    app: &mut AsyncApp,
    ready: impl Fn(&Workspace) -> bool,
) -> Result<()> {
    let until = Instant::now() + Duration::from_secs(45);
    loop {
        if handle.update(app, |ws, _, _| ready(ws))? {
            return Ok(());
        }
        if Instant::now() >= until {
            anyhow::bail!(
                "command fixture timed out: {:?}",
                handle.update(app, |ws, _, _| (
                    ws.plugins.session.is_some(),
                    ws.plugins.view.message.clone(),
                    ws.plugins.view.modules.clone(),
                    ws.plugins.view.logs.clone()
                ))?
            );
        }
        app.background_executor()
            .timer(Duration::from_millis(20))
            .await;
    }
}

/// Keep the visible Windows coverage and run the same assertions on an isolated hidden window.
pub(super) fn run_manager_test(
    project: std::path::PathBuf,
    options: Options,
    visible: bool,
    test: impl AsyncFnOnce(WindowHandle<Workspace>, &mut AsyncApp) -> Result<()> + 'static,
) -> Result<()> {
    if visible {
        native_test::run_async_visible(project, options, |_| {}, test)
    } else {
        native_test::run_async(
            project,
            options,
            |_| {},
            async move |handle, app| {
                start_session(handle, app).await?;
                test(handle, app).await
            },
        )
    }
}

/// Hidden windows can draw a document without reaching the next native frame callback.
pub(super) async fn start_session(
    handle: WindowHandle<Workspace>,
    app: &mut AsyncApp,
) -> Result<()> {
    use gpui::AppContext as _;
    use raw_window_handle::{HasWindowHandle as _, RawWindowHandle};
    use windows_sys::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_PAINT};

    app.update_window(handle.into(), |_, window, cx| window.draw(cx).clear(cx))?;
    handle.update(app, |_, window, _| -> Result<()> {
        let RawWindowHandle::Win32(raw) =
            window.window_handle().ok().context("test HWND")?.as_raw()
        else {
            anyhow::bail!("not a Win32 window")
        };
        ensure!(unsafe { PostMessageW(raw.hwnd.get() as _, WM_PAINT, 0, 0) } != 0);
        Ok(())
    })??;
    wait(handle, app, |ws| ws.plugins.view.installations_loaded).await
}

/// Keep the current UI turn open while the real supervisor processes a request.
/// Only use a condition that the supervisor can reach without a workspace reply.
fn wait_for_session(
    ws: &Workspace,
    ready: impl Fn(&nanobug::plugins::session::View) -> bool,
) -> Result<()> {
    let session = ws.plugins.session.as_ref().context("plugin session")?;
    let limit = Instant::now() + Duration::from_secs(30);
    while !ready(&session.view()) {
        ensure!(Instant::now() < limit, "plugin publication timed out");
        std::thread::sleep(Duration::from_millis(5));
    }
    Ok(())
}

pub(super) async fn run(
    handle: WindowHandle<Workspace>,
    app: &mut AsyncApp,
    id: &str,
    args: Value,
) -> Result<Result<Value, Failure>> {
    let result = handle.update(app, |ws, window, cx| {
        ws.execute_command(id, args, Call::user(Source::Menu), window, cx)
    })?;
    Ok(result.wait().await)
}

pub(super) fn fixture() -> Result<(tempfile::TempDir, Options)> {
    let folder = tempfile::tempdir()?;
    fs::create_dir(folder.path().join("project"))?;
    let profile = folder.path().join("plugins");
    fs::create_dir(&profile)?;
    let options = Options::take(
        &mut vec!["--plugin-profile".into(), profile.into_os_string()],
        folder.path(),
    )?;
    options.clone().store()?;
    Ok((folder, options))
}

#[test]
#[ignore = "requires Windows GPUI, matching runtime and NANOBUG_COMMAND_BRIDGE_WASM"]
fn native_guest_plain_editing_rejects_vim_and_preserves_authorized_host_calls() -> Result<()> {
    let (folder, options) = fixture()?;
    let profile = folder.path().join("plugins");
    let root = folder.path().join("project");
    fs::write(root.join("README.md"), "abcd")?;
    let grants =
        "permissions=['read_document','execute_commands']\nexperiments.commands='commands-1'";
    let relay = "[[commands]]\nid='relay'\ntitle='Relay'\nmodule='main'\napi={access='background',public=true,parameters=[{name='destination',kind='json'},{name='args',kind='json'}],result='json'}";
    let caller = install(&profile, "PlainCommands", grants, relay)?;
    native_test::run_async_visible(
        root,
        options,
        |ws| {
            ws.projects
                .active_mut()
                .focus_pane(crate::grid::workspace::layout::Focus::Editor)
        },
        async move |handle, app| {
            native_test::prepare_project_layout(handle, app).await?;
            wait(handle, app, |ws| {
                ws.plugins
                    .view
                    .modules
                    .values()
                    .any(|state| *state == State::Ready)
            })
            .await?;
            let relay = command_id(&caller, "relay");
            let host = |id: &str| json!({"destination":{"scope":"host","id":id},"args":{}});
            for enabled in [false, true] {
                run(
                    handle,
                    app,
                    "keymap.set_vim",
                    json!({"scope":"project","enabled":enabled}),
                )
                .await??;
                for id in ["vim.delete_char", "vim.repeat", "vim.literal_input"] {
                    let result = run(handle, app, &relay, host(id)).await??;
                    if enabled {
                        ensure!(result["status"] == "denied", "{id} {result}");
                    } else {
                        ensure!(
                            result["status"] == "unavailable"
                                && result["code"] == "vim_unavailable",
                            "{id} {result}"
                        );
                    }
                }
                for id in ["keymap.set_vim", "edit.paste", "edit.copy", "file.save"] {
                    let result = run(handle, app, &relay, host(id)).await??;
                    ensure!(result["status"] == "denied", "{id} {result}");
                }
                let result = run(handle, app, &relay, host("buffer.pin")).await??;
                ensure!(result["status"] == "success", "{result}");
                handle.update(app, |ws, _, _| -> Result<()> {
                    ensure!(ws.keymap.vim_enabled == enabled);
                    let vim = ws.projects.active().editor.vim();
                    ensure!(vim.doc.text == "abcd" && !vim.doc.modified());
                    Ok(())
                })??;
            }
            Ok(())
        },
    )
}

#[test]
#[ignore = "requires Windows GPUI, matching runtime and NANOBUG_COMMAND_BRIDGE_WASM"]
fn native_command_peers_intersect_grants_route_nested_results_and_stop_cycles() -> Result<()> {
    let (folder, options) = fixture()?;
    let profile = folder.path().join("plugins");
    let grants = "permissions=['read_document','execute_commands','collaborate']\nexperiments.commands='commands-1'";
    let relay = "[[commands]]\nid='relay'\ntitle='Relay'\nmodule='main'\napi={access='background',public=true,parameters=[{name='destination',kind='json'},{name='args',kind='json'}],result='json'}";
    let caller = install(
        &profile,
        "Caller",
        grants,
        &format!(
            "{relay}\n[[commands]]\nid='helper'\ntitle='Helper'\nmodule='main'\napi={{result='json'}}"
        ),
    )?;
    let restricted = install(
        &profile,
        "Restricted",
        &grants.replace(",'collaborate'", ""),
        relay,
    )?;
    install(
        &profile,
        "Peer",
        grants,
        &format!(
            r#"{relay}
[[commands]]
id='echo'
title='Echo'
module='main'
api={{access='user',public=true,aliases=['show'],result='json'}}
[[commands]]
id='private'
title='User only'
module='main'
api={{access='user',result='json'}}
[[commands]]
id='public-background'
title='Can run while idle'
module='main'
api={{access='background',public=true,result='json'}}
[[commands]]
id='private-background'
title='Not exported'
module='main'
api={{access='background',result='json'}}
[[commands]]
id='bad-result'
title='Wrong result type'
module='main'
api={{access='user',public=true,result='bool'}}
[[commands]]
id='register'
title='Should not publish when called through a peer'
module='main'
api={{access='user',public=true,result='json'}}
[[commands]]
id='hidden'
title='Internal'
module='main'
api={{result='json'}}
"#
        ),
    )?;
    native_test::run_async_visible(
        folder.path().join("project"),
        options,
        |_| {},
        async move |handle, app| {
            native_test::prepare_project_layout(handle, app).await?;
            wait(handle, app, |ws| {
                ws.plugins
                    .view
                    .modules
                    .values()
                    .filter(|state| **state == State::Ready)
                    .count()
                    == 3
            })
            .await?;
            let relay = command_id(&caller, "relay");
            let peer = |id: &str, args: Value| json!({"destination":{"scope":"peer","name":"Peer","plugin":"bridge","id":id},"args":args});
            let helper = run(
                handle,
                app,
                &relay,
                json!({"destination":{"scope":"local","id":"helper"},"args":{}}),
            )
            .await??;
            ensure!(
                helper["status"] == "success" && helper["value"]["id"] == "helper",
                "{helper}"
            );
            let bad = run(handle, app, &relay, peer("bad-result", json!({}))).await??;
            ensure!(
                bad["status"] == "failed" && bad["code"] == "invalid_result",
                "{bad}"
            );
            let automatic = handle.update(app, |ws, w, cx| {
                ws.execute_command(
                    &relay,
                    peer("echo", json!({})),
                    Call::background(["read_document", "execute_commands", "collaborate"]),
                    w,
                    cx,
                )
            })?;
            let refused = automatic.wait().await?;
            ensure!(
                refused["status"] == "denied" && refused["code"] == "source_denied",
                "{refused}"
            );
            let background = handle.update(app, |ws, w, cx| {
                ws.execute_command(
                    &relay,
                    peer("public-background", json!({})),
                    Call::background(["read_document", "execute_commands", "collaborate"]),
                    w,
                    cx,
                )
            })?;
            let reply = background.wait().await?;
            ensure!(
                reply["status"] == "success" && reply["value"]["id"] == "public-background",
                "{reply}"
            );
            let reduced = handle.update(app, |ws, w, cx| {
                ws.execute_command(
                    &relay,
                    peer("echo", json!({})),
                    Call::background(["execute_commands"]),
                    w,
                    cx,
                )
            })?;
            ensure!(reduced.wait().await == Err(Failure::denied("permission_denied")));
            let response = run(handle, app, &relay, peer("show", json!({}))).await??;
            ensure!(
                response == json!({"status":"success","value":{"id":"echo","argument":{}}}),
                "peer: {response}"
            );
            for method in ["private", "private-background", "hidden"] {
                let denied = run(handle, app, &relay, peer(method, json!({}))).await??;
                ensure!(
                    denied["status"] == "denied" && denied["code"] == "not_visible",
                    "{denied}"
                );
            }
            let redirected = run(handle, app, &relay, peer("register", json!({}))).await??;
            ensure!(
                redirected["status"] == "denied" && redirected["code"] == "permission_denied",
                "{redirected}"
            );
            let missing = run(handle, app, &relay, peer("absent", json!({}))).await??;
            ensure!(
                missing["status"] == "unavailable" && missing["code"] == "unknown_command",
                "{missing}"
            );
            let denied = run(
                handle,
                app,
                &command_id(&restricted, "relay"),
                peer("echo", json!({})),
            )
            .await??;
            ensure!(
                denied["status"] == "denied" && denied["code"] == "permission_denied",
                "{denied}"
            );
            let inner = json!({"destination":{"scope":"host","id":"buffer.pin"},"args":{}});
            let response = run(handle, app, &relay, peer("relay", inner)).await??;
            ensure!(
                response == json!({"status":"success","value":{"status":"success","value":true}}),
                "nested: {response}"
            );
            ensure!(handle.update(app, |ws, _, _| {
                ws.projects.active().editor.buffer().pinned()
            })?);
            let recursive = json!({"destination":{"scope":"peer","name":"Caller","plugin":"bridge","id":"relay"},"args":{}});
            let cycle = run(handle, app, &relay, peer("relay", recursive)).await??;
            ensure!(cycle["value"]["code"] == "command_cycle", "{cycle}");
            let bad_args =
                run(handle, app, &relay, peer("echo", json!({"origin":"user"}))).await??;
            ensure!(
                bad_args["status"] == "failed" && bad_args["code"] == "unknown_parameter",
                "{bad_args}"
            );
            Ok(())
        },
    )
}

#[test]
#[ignore = "requires Windows GPUI, matching runtime and NANOBUG_COMMAND_BRIDGE_WASM"]
fn native_manager_commands_rebind_filter_toggle_guest_and_restore_editor() -> Result<()> {
    use gpui::{EntityInputHandler, KeyDownEvent, Keystroke};
    let (folder, options) = fixture()?;
    let root = folder.path().join("project");
    fs::write(root.join("README.md"), "unmodified")?;
    let owner = install(
        &folder.path().join("plugins"),
        "ToggleGuest",
        "experiments.commands='commands-1'",
        "[[commands]]\nid='relay'\ntitle='Relay'\nmodule='main'",
    )?;
    native_test::run_async_visible(
        root,
        options,
        |ws| {
            ws.projects
                .active_mut()
                .focus_pane(crate::grid::workspace::layout::Focus::Editor)
        },
        async move |handle, app| {
            native_test::prepare_project_layout(handle, app).await?;
            wait(handle, app, |ws| {
                ws.plugins
                    .view
                    .installed
                    .iter()
                    .any(|record| record.release.manifest.identity().namespace() == owner)
            })
            .await
            .context("manager did not publish the installed guest")?;
            run(handle, app, "plugins.open_manager", json!({})).await??;
            let press = |ws: &mut Workspace,
                         key: &'static str,
                         win: &mut gpui::Window,
                         cx: &mut gpui::Context<Workspace>|
             -> Result<()> {
                ws.key_down(
                    &KeyDownEvent {
                        keystroke: Keystroke::parse(key)?,
                        is_held: false,
                        prefer_character_input: false,
                    },
                    win,
                    cx,
                );
                Ok(())
            };
            handle.update(app,|ws,win,cx|->Result<()>{
            ws.execute_command("keymap.edit",json!({"scope":"session","bindings":[
                {"keys":"/","unbind":true,"modal":"plugins"},
                {"keys":"F8","command":"plugins.filter","modal":"plugins","primary":true},
                {"keys":"F9","command":"plugins.disable","modal":"plugins","primary":true},
                {"keys":"F10","command":"plugins.enable","modal":"plugins","primary":true},
                {"keys":"F11","command":"plugins.finish_input","modal":"plugins","mode":"input","primary":true},
                {"keys":"F12","command":"plugins.detail","args":{"index":0},"modal":"plugins","primary":true}
            ]}),Call::user(Source::Menu),win,cx).into_ready().unwrap()?;
            ensure!(ws.plugins.open);
            press(ws,"/",win,cx)?;
            ensure!(!ws.accepts_native_text());
            press(ws,"f8",win,cx)?;
            ensure!(ws.accepts_native_text());
            let (frame,_)=ws.plugin_manager_view().manager_frame(ws.plugin_manager_area());
            ensure!(frame.label_ink("F11").is_some(),"rebound apply button missing in filter mode");
            cx.write_to_clipboard(gpui::ClipboardItem::new_string("替".into()));
            let denied = Call::restricted(
                nanobug::commands::Origin::User(Source::Keyboard), ["plugins.paste"]);
            ensure!(ws.execute_command("plugins.paste",json!({}),denied,win,cx)
                .into_ready().unwrap().is_err(), "manager pasted without clipboard.read");
            for binding in [
                json!({"keys":"Backspace","modal":"plugins","mode":"input","unbind":true}),
                json!({"keys":"Ctrl+v","modal":"plugins","mode":"input","unbind":true}),
                json!({"keys":"F5","modal":"plugins","mode":"input","command":"plugins.text",
                    "args":{"action":"left","extend":true}}),
                json!({"keys":"F6","modal":"plugins","mode":"input","command":"plugins.paste"}),
            ] {
                ws.execute_command("keymap.edit",json!({"binding":binding}),Call::user(Source::Menu),win,cx)
                    .into_ready().unwrap()?;
            }
            ws.replace_text_in_range(None,"甲👩‍💻",win,cx);
            for name in ["backspace","ctrl-v","f5","f6"] {
                press(ws,name,win,cx)?;
            }
            ensure!(ws.plugins.manager.prompt.as_ref().unwrap().value=="甲替");
            press(ws,"ctrl-a",win,cx)?;
            cx.write_to_clipboard(gpui::ClipboardItem::new_string("\n".into()));
            press(ws,"f6",win,cx)?;
            ensure!(ws.plugins.manager.prompt.as_ref().unwrap().value=="甲替",
                "filtered clipboard cleared the selected search");
            ws.replace_text_in_range(None,"ToggleGuest",win,cx);
            press(ws,"f9",win,cx)?;
            ensure!(ws.accepts_native_text() && ws.plugins.view.installed.iter().all(|r|r.enabled));
            press(ws,"enter",win,cx)?;
            ensure!(!ws.accepts_native_text() && ws.plugins.manager.search=="ToggleGuest");
            ensure!(ws.plugin_manager_view().browser_namespace().as_deref()==Some(&*owner));
            let area=ws.plugin_manager_area();
            let (frame,_)=ws.plugin_manager_view().manager_frame(area);
            ensure!(frame.label_ink("F9").is_some(),"rebound disable action missing from package summary");
            ensure!(frame.label_ink("F12").is_some(),"rebound tab missing");
            ensure!(ws.footer_panel.read(cx).row_labels(0).join("").contains("F8"),"footer did not track filter binding");
            press(ws,"?",win,cx)?;
            let (help,_)=ws.plugin_manager_view().manager_frame(area);
            ensure!(help.label_ink("F8").is_some(),"manager help did not track filter binding");
            press(ws,"escape",win,cx)?;
            press(ws,"f9",win,cx)
        })??;
            wait(handle, app, |ws| {
                ws.plugins
                    .view
                    .installed
                    .iter()
                    .any(|record| !record.enabled)
            })
            .await
            .context("disable did not reach session")?;
            ensure!(
                run(handle, app, "plugins.disable", json!({}))
                    .await?
                    .is_err()
            );
            ensure!(
                run(
                    handle,
                    app,
                    "plugins.enable",
                    json!({"namespace":"different"})
                )
                .await?
                .is_err()
            );
            let enable = handle.update(app, |ws, w, cx| {
                ws.execute_command(
                    "plugins.enable",
                    json!({"namespace":owner}),
                    Call::user(Source::Menu),
                    w,
                    cx,
                )
            })?;
            ensure!(
                enable.status() == nanobug::commands::Status::Running,
                "an enqueued change was reported complete"
            );
            enable.wait().await?;
            wait(handle, app, |ws| {
                ws.plugins
                    .view
                    .installed
                    .iter()
                    .any(|record| record.enabled)
            })
            .await?;
            run(handle, app, "plugins.disable", json!({})).await??;
            wait(handle, app, |ws| {
                ws.plugins
                    .view
                    .installed
                    .iter()
                    .any(|record| !record.enabled)
            })
            .await?;
            handle.update(app, |ws, w, cx| press(ws, "f10", w, cx))??;
            wait(handle, app, |ws| {
                ws.plugins
                    .view
                    .installed
                    .iter()
                    .any(|record| record.enabled)
            })
            .await
            .context("enable did not reach session")?;
            handle.update(app, |ws, w, cx| -> Result<()> {
                press(ws, "escape", w, cx)?;
                ensure!(ws.plugins.open && ws.plugins.manager.search.is_empty());
                press(ws, "u", w, cx)?;
                ensure!(ws.plugins.manager.confirm_remove.is_some());
                press(ws, "escape", w, cx)?;
                ensure!(ws.plugins.manager.confirm_remove.is_none() && ws.plugins.open);
                press(ws, "q", w, cx)?;
                ensure!(!ws.plugins.open && ws.shortcut_context().focus == "editor");
                ensure!(ws.projects.active().editor.vim().doc.text == "unmodified");
                Ok(())
            })??;
            Ok(())
        },
    )
}

#[test]
#[ignore = "requires Windows GPUI, matching runtime and NANOBUG_COMMAND_BRIDGE_WASM"]
fn native_manager_uninstall_waits_for_owner_confirmation_and_rejects_replaced_packages()
-> Result<()> {
    use nanobug::commands::Status;
    let (folder, options) = fixture()?;
    let profile = folder.path().join("plugins");
    let owner = install(
        &profile,
        "RemoveGuest",
        "experiments.commands='commands-1'",
        "",
    )?;
    let store = InstallStore::new(profile.clone());
    native_test::run_async_visible(
        folder.path().join("project"),
        options,
        |_| {},
        async move |handle, app| {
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
            run(handle,app,"keymap.edit",json!({"scope":"session","bindings":[
            {"keys":"Ctrl+Shift+F10 Ctrl+Shift+F11","command":"plugins.accept_review","modal":"plugins","mode":"remove","primary":true},
            {"keys":"F12","command":"plugins.cancel_review","modal":"plugins","mode":"remove","primary":true}
        ]})).await??;
            let remove = |app: &mut AsyncApp| {
                handle.update(app, |ws, w, cx| {
                    ws.execute_command(
                        "plugins.uninstall",
                        json!({"namespace":owner}),
                        Call::user(Source::Menu),
                        w,
                        cx,
                    )
                })
            };
            let job = remove(app)?;
            ensure!(
                job.status() == Status::Running,
                "uninstall succeeded before the user answered"
            );
            ensure!(
                handle.update(app, |ws, w, cx| ws
                    .execute_command(
                        "plugins.accept_review",
                        json!({}),
                        Call::user(Source::Direct),
                        w,
                        cx
                    )
                    .status())?
                    != Status::Success
            );
            handle.update(app, |ws, w, cx| -> Result<()> {
                let (frame, _) = ws
                    .plugin_manager_view()
                    .manager_frame(ws.plugin_manager_area());
                ensure!(
                    frame.label_ink("F12").is_some(),
                    "a long accept sequence clipped the cancel key"
                );
                ws.key_down(
                    &gpui::KeyDownEvent {
                        keystroke: gpui::Keystroke::parse("f12")?,
                        is_held: false,
                        prefer_character_input: false,
                    },
                    w,
                    cx,
                );
                Ok(())
            })??;
            ensure!(job.wait().await.unwrap_err().status == Status::Cancelled);
            ensure!(store.list()?.len() == 1);
            let job = remove(app)?;
            let replacement = archive(
                &profile,
                "RemoveGuest",
                "2.0.0",
                "experiments.commands='commands-1'",
                "",
            )?;
            let prepared = store.prepare(&replacement)?;
            let grants = prepared.release.manifest.permissions.clone();
            store.install(prepared, &grants)?;
            ensure!(
                run(handle, app, "plugins.accept_review", json!({}))
                    .await?
                    .is_err()
            );
            ensure!(job.wait().await.is_err());
            ensure!(store.list()?[0].release.manifest.version.to_string() == "2.0.0");
            let job = remove(app)?;
            run(handle, app, "plugins.accept_review", json!({})).await??;
            job.wait().await?;
            ensure!(store.list()?.is_empty());
            Ok(())
        },
    )
}

fn switch_from_ordinary_picker(key: &'static str, owner: &'static str) -> Result<()> {
    let (folder, options) = fixture()?;
    let project = folder.path().join("project");
    native_test::run_async_visible(
        project.clone(),
        options,
        |_| {},
        async move |handle, app| {
            native_test::prepare_project_layout(handle, app).await?;
            wait(handle, app, |ws| ws.plugins.view.installations_loaded).await?;
            run(handle, app, "picker.open", json!({"path":project})).await??;
            let picker = handle.update(app, |ws, window, cx| -> Result<_> {
                ensure!(ws.shortcut_modal() == Some("picker"));
                let picker = ws.file_picker.as_ref().unwrap().panel.entity_id();
                let missing = ws.execute_command(
                    "settings.open",
                    json!({"page":"unknown.page"}),
                    Call::user(Source::Menu),
                    window,
                    cx,
                );
                ensure!(missing.into_ready().is_some_and(|r| r.is_err()));
                ensure!(ws.file_picker.is_some() && ws.settings.is_none());
                for key in ["space", key] {
                    ws.key_down(
                        &gpui::KeyDownEvent {
                            keystroke: gpui::Keystroke::parse(key)?,
                            is_held: false,
                            prefer_character_input: false,
                        },
                        window,
                        cx,
                    );
                }
                ensure!(
                    ws.shortcut_modal() == Some(owner),
                    "ordinary picker Leader must transfer control to {owner}, got {:?}",
                    ws.shortcut_modal()
                );
                let hidden = ws.execute_command(
                    "picker.close",
                    json!({}),
                    Call::user(Source::Menu),
                    window,
                    cx,
                );
                ensure!(
                    hidden.into_ready().is_some_and(|r| r.is_err()),
                    "covered picker still received commands"
                );
                Ok(picker)
            })??;
            let close = if owner == "plugins" {
                "plugins.back"
            } else {
                "settings.cancel"
            };
            run(handle, app, close, json!({})).await??;
            handle.update(app, |ws, _, _| -> Result<()> {
                ensure!(ws.shortcut_modal() == Some("picker"));
                let restored = ws.file_picker.as_ref().unwrap();
                ensure!(
                    restored.panel.entity_id() == picker
                        && restored
                            .state
                            .directory()
                            .is_some_and(|path| nanobug::filesystem::normalized_path(path)
                                == nanobug::filesystem::normalized_path(&project))
                );
                Ok(())
            })?
        },
    )
}

#[test]
#[ignore = "requires Windows GPUI and an isolated plugin session"]
fn native_ordinary_picker_leader_opens_settings() -> Result<()> {
    switch_from_ordinary_picker(",", "settings")
}

#[test]
#[ignore = "requires Windows GPUI and an isolated plugin session"]
fn native_ordinary_picker_leader_opens_manager() -> Result<()> {
    switch_from_ordinary_picker("shift-p", "plugins")
}

#[test]
#[ignore = "requires Windows GPUI, matching runtime and NANOBUG_COMMAND_BRIDGE_WASM"]
fn native_manager_zip_command_tracks_real_review_rejection_and_installation() -> Result<()> {
    use nanobug::commands::Status;
    let (folder, options) = fixture()?;
    let project = folder.path().join("project");
    let archive = archive(
        &project,
        "ZipGuest",
        "1.0.0",
        "experiments.commands='commands-1'",
        "",
    )?;
    let store = InstallStore::new(folder.path().join("plugins"));
    native_test::run_async_visible(
        project,
        options,
        |_| {},
        async move |handle, app| {
            native_test::prepare_project_layout(handle, app).await?;
            wait(handle, app, |ws| ws.plugins.view.installations_loaded).await?;
            run(handle, app, "plugins.open_manager", json!({})).await??;
            for accept in [false, true] {
                let job = handle.update(app, |ws, w, cx| {
                    ws.execute_command(
                        "plugins.choose_zip",
                        json!({}),
                        Call::user(Source::Menu),
                        w,
                        cx,
                    )
                })?;
                ensure!(
                    job.status() == Status::Running,
                    "choosing a ZIP returned before a file was selected"
                );
                wait(handle, app, |ws| {
                    ws.file_picker
                        .as_ref()
                        .and_then(|picker| picker.state.entry())
                        .is_some_and(|entry| {
                            nanobug::filesystem::normalized_path(&entry.path)
                                == nanobug::filesystem::normalized_path(&archive)
                        })
                })
                .await
                .with_context(|| {
                    format!(
                        "File selection did not reach the ZIP, {:?}",
                        handle.update(app, |ws, _, _| ws.file_picker.as_ref().map(|s| (
                            s.state.directory().map(Path::to_owned),
                            s.state.entry().map(|e| e.path.clone())
                        )))
                    )
                })?;
                handle.update(app, |ws, w, cx| -> Result<()> {
                    let nested = ws.execute_command(
                        "plugins.open_manager",
                        json!({}),
                        Call::user(Source::Menu),
                        w,
                        cx,
                    );
                    ensure!(
                        nested.status() == Status::Unavailable
                            && !ws.plugins.open
                            && ws.file_picker.is_some(),
                        "a nested manager must not take over the ZIP picker"
                    );
                    ws.key_down(
                        &gpui::KeyDownEvent {
                            keystroke: gpui::Keystroke::parse("enter").unwrap(),
                            is_held: false,
                            prefer_character_input: false,
                        },
                        w,
                        cx,
                    );
                    Ok(())
                })??;
                wait(handle, app, |ws| ws.plugins.view.review.is_some())
                    .await
                    .with_context(|| {
                        format!("No review after ZIP selection, status {:?}", job.status())
                    })?;
                ensure!(job.status() == Status::Running && store.list()?.is_empty());
                if !accept {
                    run(handle, app, "plugins.cancel_review", json!({})).await??;
                    ensure!(
                        job.wait().await.unwrap_err().status == Status::Cancelled
                            && store.list()?.is_empty()
                    );
                } else {
                    run(handle, app, "plugins.accept_review", json!({})).await??;
                    job.wait().await?;
                    ensure!(store.list()?.len() == 1);
                }
            }
            Ok(())
        },
    )
}

#[test]
#[ignore = "requires Windows GPUI, matching runtime and NANOBUG_COMMAND_BRIDGE_WASM"]
fn native_commands_require_explicit_authorization_before_mutating_the_host() -> Result<()> {
    let (folder, options) = fixture()?;
    let profile = folder.path().join("plugins");
    let command =
        "[[commands]]\nid='pin'\ntitle='Pin tab'\nmodule='main'\napi={access='user',result='json'}";
    let denied = install(
        &profile,
        "Reader",
        "permissions=['read_document']\nexperiments.commands='commands-1'",
        command,
    )?;
    let risky = install(
        &profile,
        "External",
        "permissions=['change_files','execute_commands']\nexperiments.commands='commands-1'",
        "[[commands]]\nid='external'\ntitle='Ordinary operation'\nmodule='main'\napi={access='background',public=true,result='json'}",
    )?;
    let authorized = install(
        &profile,
        "Writer",
        "permissions=['read_document','execute_commands']\nexperiments.commands='commands-1'",
        command,
    )?;
    native_test::run_async_visible(
        folder.path().join("project"),
        options,
        |_| {},
        async move |handle, app| {
            native_test::prepare_project_layout(handle, app).await?;
            wait(handle, app, |ws| {
                ws.plugins
                    .view
                    .modules
                    .values()
                    .filter(|state| **state == State::Ready)
                    .count()
                    == 3
            })
            .await?;
            let blocked = handle.update(app, |ws, w, cx| -> Result<_> {
                let command = command_id(&risky, "external");
                let preview = ws.command_registry().review(
                    &command,
                    &json!({}),
                    &Call::user(Source::Palette),
                    ws,
                )?;
                ensure!(
                    preview.risk == nanobug::commands::Risk::High
                        && preview.permissions.contains(&"change_files".into())
                );
                Ok(ws.execute_command(
                    &command,
                    json!({}),
                    Call::background(["change_files", "execute_commands"]),
                    w,
                    cx,
                ))
            })??;
            ensure!(blocked.wait().await == Err(Failure::denied("confirmation_required")));
            let response = run(handle, app, &command_id(&denied, "pin"), json!({})).await??;
            ensure!(
                response == json!({"status":"denied","code":"permission_denied"}),
                "{response}"
            );
            ensure!(!handle.update(app, |ws, _, _| {
                ws.projects.active().editor.buffer().pinned()
            })?);
            let response = run(handle, app, &command_id(&authorized, "pin"), json!({})).await??;
            ensure!(
                response == json!({"status":"success","value":true}),
                "{response}"
            );
            ensure!(handle.update(app, |ws, _, _| {
                ws.projects.active().editor.buffer().pinned()
            })?);
            Ok(())
        },
    )
}

#[test]
#[ignore = "requires Windows GPUI, matching runtime and NANOBUG_COMMAND_BRIDGE_WASM"]
fn native_commands_keep_legacy_arguments_and_resolve_new_aliases_in_their_own_namespace()
-> Result<()> {
    let (folder, options) = fixture()?;
    let profile = folder.path().join("plugins");
    let command = "[[commands]]\nid='echo'\ntitle='Echo'\nmodule='main'";
    let legacy = install(
        &profile,
        "Older",
        "",
        &format!("{command}\n[[commands]]\nid='pin'\ntitle='Pin'\nmodule='main'"),
    )?;
    let upgrade = archive(
        &profile,
        "Older",
        "2.0.0",
        "permissions=['execute_commands']\nexperiments.commands='commands-1'",
        &format!("{command}\napi={{access='user',result='json'}}"),
    )?;
    let modern = install(
        &profile,
        "Newer",
        "experiments.commands='commands-1'",
        &format!(
            "{command}\napi={{ access='user', aliases=['say'], parameters=[{{name='lines',kind='integer',default=3}}], result='json' }}\n[[commands]]\nid='secret'\ntitle='Internal'\nmodule='main'"
        ),
    )?;
    native_test::run_async_visible(
        folder.path().join("project"),
        options,
        |_| {},
        async move |handle, app| {
            native_test::prepare_project_layout(handle, app).await?;
            wait(handle, app, |ws| {
                ws.plugins
                    .view
                    .modules
                    .values()
                    .filter(|s| **s == State::Ready)
                    .count()
                    == 2
            })
            .await?;
            use nanobug::plugins::session::Action;
            let original = handle.update(app, |ws, _, _| ws.plugins.view.workers[&legacy])?;
            handle.update(app, |ws, _, _| {
                ws.plugins
                    .session
                    .as_ref()
                    .unwrap()
                    .send(Action::InspectZip(upgrade))
            })??;
            wait(handle, app, |ws| ws.plugins.view.review.is_some()).await?;
            handle.update(app, |ws, _, _| -> Result<()> {
                let review = ws
                    .plugins
                    .view
                    .review
                    .as_ref()
                    .context("no update review")?;
                ensure!(
                    review.additional == [nanobug_plugin_sdk::Permission::ExecuteCommands].into()
                );
                ws.plugins
                    .session
                    .as_ref()
                    .unwrap()
                    .send(Action::CancelInstall)
            })??;
            wait(handle, app, |ws| ws.plugins.view.review.is_none()).await?;
            ensure!(handle.update(app, |ws, _, _| ws.plugins.view.workers[&legacy] == original)?);
            let old = run(handle, app, &command_id(&legacy, "echo"), json!({})).await??;
            ensure!(old == json!({"id":"echo","argument":null}), "old: {old}");
            for origin in [
                Call::background(["execute_commands", "collaborate"]),
                Call::plugin(&modern, ["execute_commands", "collaborate"]),
                Call::user(Source::Menu).child(
                    nanobug::commands::Origin::Plugin(modern.clone()),
                    ["execute_commands", "collaborate"],
                ),
            ] {
                let task = handle.update(app, |ws, w, cx| {
                    ws.execute_command(&command_id(&legacy, "echo"), json!({}), origin, w, cx)
                })?;
                ensure!(task.wait().await == Err(Failure::denied("source_denied")));
            }
            let new = run(handle, app, &command_id(&modern, "say"), json!({})).await??;
            ensure!(
                new == json!({"id":"echo","argument":{"lines":3}}),
                "new: {new}"
            );
            ensure!(
                run(handle, app, &command_id(&legacy, "say"), json!({})).await?
                    == Err(Failure::unavailable("unknown_command"))
            );
            ensure!(
                run(handle, app, &command_id(&modern, "secret"), json!({}))
                    .await?
                    .is_err_and(|e| e.status == nanobug::commands::Status::Denied)
            );
            ensure!(
                run(
                    handle,
                    app,
                    &command_id(&modern, "say"),
                    json!({"context":{"source":"editor"}})
                )
                .await?
                    == Err(Failure::failed("unknown_parameter"))
            );
            // A legacy executable can emit the JSON shape of a new SDK service, but has
            // never negotiated that service or received command execution permission.
            let pin = command_id(&legacy, "pin");
            ensure!(handle.update(app, |ws, _, _| {
                ws.command_registry().definition(&pin).is_some()
            })?);
            let attempt = run(handle, app, &pin, json!({})).await?;
            ensure!(attempt.is_err_and(|failure| matches!(
                failure.code.as_str(),
                "plugin_command_failed" | "stale_plugin_command"
            )));
            ensure!(!handle.update(app, |ws, _, _| {
                ws.projects.active().editor.buffer().pinned()
            })?);
            Ok(())
        },
    )
}

#[test]
#[ignore = "requires Windows GPUI, matching runtime and NANOBUG_COMMAND_BRIDGE_WASM"]
fn native_command_registrations_end_with_the_owning_instance_and_recover_on_reactivation()
-> Result<()> {
    use nanobug::plugins::session::Action;
    let (folder, options) = fixture()?;
    let profile = folder.path().join("plugins");
    let settings =
        "experiments.commands='commands-1'\n[settings.publish]\ntitle='publish'\ndefault=true";
    let commands= ["register","remove","replace","forge","erase"].map(|id|
        format!("[[commands]]\nid='{id}'\ntitle='{id}'\nmodule='main'\napi={{access='user',result='json'}}")
    ).join("\n");
    let commands =
        format!("{commands}\n[[commands]]\nid='hidden'\ntitle='Internal helper'\nmodule='main'");
    let namespace = install(&profile, "Dynamic", settings, &commands)?;
    let update = archive(
        &profile,
        "Dynamic",
        "2.0.0",
        &settings.replace("default=true", "default=false"),
        &commands,
    )?;
    native_test::run_async_visible(
        folder.path().join("project"),
        options,
        |_| {},
        async move |handle, app| {
            native_test::prepare_project_layout(handle, app).await?;
            let id = |local: &str| command_id(&namespace, local);
            wait(handle, app, |ws| {
                ws.command_registry().definition(&id("register")).is_some()
            })
            .await?;
            let answer = run(handle, app, &id("runtime-alias"), json!({})).await??;
            ensure!(answer["id"] == "runtime", "{answer}");
            let (obsolete, menu) = handle.update(app, |ws, _, _| -> Result<_> {
                let mut menu = crate::grid::windows::plugin_manager::ManagerWindow::default();
                menu.open_commands(
                    &ws.plugins.view,
                    ws.plugins.active,
                    ws.plugin_command_context(),
                );
                // Five visible static actions, then one dynamic action. The helper is private.
                menu.move_list_selection(5, 6);
                ensure!(
                    menu.selected_command(&ws.plugins.view, ws.plugins.active)
                        .is_some_and(|(_, id)| id == "runtime")
                );
                Ok((ws.command_registry().clone(), menu))
            })??;
            for (method, expected) in [
                ("register", "duplicate_id"),
                ("replace", "duplicate_id"),
                ("forge", "invalid_declaration"),
                ("erase", "not_dynamic"),
            ] {
                let reply = run(handle, app, &id(method), json!({})).await??;
                ensure!(reply["code"] == expected, "{method} {reply}");
            }
            ensure!(run(handle, app, &id("remove"), json!({})).await??["status"] == "success");
            wait(handle, app, |ws| {
                ws.command_registry()
                    .definition(&id("runtime-alias"))
                    .is_none()
            })
            .await?;
            ensure!(run(handle, app, &id("register"), json!({})).await??["status"] == "success");
            wait(handle, app, |ws| {
                ws.command_registry()
                    .definition(&id("runtime-alias"))
                    .is_some()
            })
            .await?;
            ensure!(handle.update(app, |ws, _, _| {
                menu.selected_command(&ws.plugins.view, ws.plugins.active)
                    .is_none()
            })?);
            ensure!(
                handle.update(app, |ws, _, _| obsolete.available(
                    &id("runtime"),
                    &json!({}),
                    &Call::user(Source::Menu),
                    ws
                ))? == Err(Failure::unavailable("stale_plugin_command"))
            );
            handle.update(app, |ws, _, _| {
                ws.plugins
                    .session
                    .as_ref()
                    .unwrap()
                    .send(Action::SetEnabled(namespace.clone(), false))
            })??;
            wait(handle, app, |ws| {
                ws.command_registry().definition(&id("runtime")).is_none()
                    && ws.command_registry().definition(&id("register")).is_none()
            })
            .await?;
            handle.update(app, |ws, _, _| {
                ws.plugins
                    .session
                    .as_ref()
                    .unwrap()
                    .send(Action::SetEnabled(namespace.clone(), true))
            })??;
            wait(handle, app, |ws| {
                ws.command_registry().definition(&id("runtime")).is_some()
            })
            .await?;
            let result = handle.update(app, |ws, _, _| {
                ws.plugins
                    .session
                    .as_ref()
                    .unwrap()
                    .install_zips(vec![update])
            })??;
            let package = result.recv().await?.remove(0);
            ensure!(
                package.result.is_ok(),
                "update failed: {:?}",
                package.result.err()
            );
            wait(handle, app, |ws| {
                ws.plugins
                    .view
                    .installed
                    .iter()
                    .any(|record| record.release.manifest.version.major == 2)
                    && ws.command_registry().definition(&id("register")).is_some()
                    && ws.command_registry().definition(&id("runtime")).is_none()
            })
            .await?;
            handle.update(app, |ws, _, _| {
                ws.plugins
                    .session
                    .as_ref()
                    .unwrap()
                    .send(Action::Uninstall(namespace.clone()))
            })??;
            wait(handle, app, |ws| {
                ws.plugins.view.installed.is_empty()
                    && ws.command_registry().definition(&id("register")).is_none()
            })
            .await?;
            Ok(())
        },
    )
}

#[test]
#[ignore = "requires Windows GPUI, matching runtime and NANOBUG_COMMAND_BRIDGE_WASM"]
fn native_guest_cancellation_and_project_switch_never_pin_the_replacement_document() -> Result<()> {
    let (folder, options) = fixture()?;
    let profile = folder.path().join("plugins");
    let second = folder.path().join("second");
    fs::create_dir(&second)?;
    let namespace = install(
        &profile,
        "Activity",
        "permissions=['read_document','execute_commands']\nexperiments.commands='commands-1'",
        "[[commands]]\nid='pin'\ntitle='Pin'\nmodule='main'\napi={access='user', aliases=['sticky'],result='json'}",
    )?;
    let pin = command_id(&namespace, "sticky");
    native_test::run_async_visible(
        folder.path().join("project"),
        options,
        |_| {},
        async move |handle, app| {
            native_test::prepare_project_layout(handle, app).await?;
            wait(handle, app, |ws| {
                ws.command_registry().definition(&pin).is_some()
            })
            .await?;
            let cancelled = handle.update(app, |ws, w, cx| {
                let task = ws.execute_command(&pin, json!({}), Call::user(Source::Palette), w, cx);
                task.cancel();
                task
            })?;
            ensure!(cancelled.wait().await == Err(Failure::cancelled()));
            let stale = handle.update(app, |ws, w, cx| -> Result<_> {
                ensure!(!ws.projects.active().editor.buffer().pinned());
                let task = ws.execute_command(&pin, json!({}), Call::user(Source::Palette), w, cx);
                let (index, _) = ws.projects.add(second, None);
                ensure!(ws.select_tab(index, w, cx));
                Ok(task)
            })??;
            let result = stale.wait().await;
            ensure!(result.is_err_and(|e| e.status == nanobug::commands::Status::Unavailable));
            wait(handle, app, |ws| {
                ws.command_registry().definition(&pin).is_some()
            })
            .await?;
            wait(handle, app, |ws| ws.plugins.trust_dialog.is_some()).await?;
            ensure!(run(handle, app, &pin, json!({})).await??["code"] == "plugin_context");
            handle.update(app, |ws, w, cx| {
                ws.cancel_project_trust(Source::Keyboard, w, cx)
            })?;
            wait(handle, app, |ws| !ws.modal_open()).await?;
            handle.update(app, |ws, w, cx| -> Result<()> {
                ensure!(!ws.projects.active().editor.buffer().pinned());
                ws.execute_ex_input(&format!("plugin {pin}"), "test", 1, false, w, cx);
                Ok(())
            })??;
            wait(handle, app, |ws| {
                ws.projects.active().editor.buffer().pinned()
            })
            .await?;
            Ok(())
        },
    )
}

/// A real worker is suspended while the consuming UI is unavailable. A late response
/// for an expired request must not resume a new one that reuses the same guest token.
#[test]
#[ignore = "requires matching runtime and NANOBUG_COMMAND_BRIDGE_WASM"]
fn native_command_timeout_and_late_receipt_cannot_resume_the_next_request() -> Result<()> {
    use nanobug::commands::Target;
    use nanobug::plugins::session::{Action, Project, Session};

    let (folder, options) = fixture()?;
    let profile = folder.path().join("plugins");
    let namespace = install(
        &profile,
        "Deadline",
        "permissions=['read_document','execute_commands']\nexperiments.commands='commands-1'",
        "[[commands]]\nid='pin'\ntitle='Pin'\nmodule='main'\napi={access='user',result='json'}",
    )?;
    let (session, _updates) = Session::start(options);
    session.projects(
        Some(7),
        vec![Project {
            id: 7,
            root: folder.path().join("project"),
            document: None,
            open_documents: vec![],
        }],
    );
    let until = Instant::now() + Duration::from_secs(45);
    let yield_worker = || -> Result<()> {
        ensure!(Instant::now() < until, "worker did not finish command");
        std::thread::sleep(Duration::from_millis(20));
        Ok(())
    };
    let command = loop {
        if let Some(command) = session
            .view()
            .registered_commands(7)
            .find(|entry| entry.id() == command_id(&namespace, "pin"))
        {
            break command;
        }
        yield_worker()?;
    };
    let mut expired = None;
    for expected in ["command_timeout", "cancelled"] {
        let call = Call::user(Source::Menu).with_target(Target {
            project: Some(7),
            ..Default::default()
        });
        let (reply, received) = async_channel::bounded(1);
        session.send(command.invoke(call.clone(), json!({}), Value::Null, reply))?;
        let request = loop {
            if let Some(id) = session
                .view()
                .command_requests
                .keys()
                .find(|id| Some(**id) != expired)
            {
                break *id;
            }
            yield_worker()?;
        };
        if let Some(previous) = expired {
            session.send(Action::CommandResult(previous, Ok(json!(true))))?;
            call.cancellation().cancel();
        }
        let result = loop {
            match received.try_recv() {
                Ok(reply) => break reply,
                Err(async_channel::TryRecvError::Empty) => yield_worker()?,
                Err(async_channel::TryRecvError::Closed) => {
                    anyhow::bail!("call ended without a result")
                }
            }
        };
        ensure!(
            result.err().as_deref() == Some(expected),
            "expected {expected}"
        );
        while session.view().command_requests.contains_key(&request) {
            yield_worker()?;
        }
        expired = Some(request);
    }
    Ok(())
}

#[test]
#[ignore = "requires Windows GPUI, matching runtime and NANOBUG_COMMAND_BRIDGE_WASM"]
fn native_file_save_guests_need_write_and_document_permissions_and_cannot_retarget() -> Result<()> {
    let (folder, options) = fixture()?;
    let profile = folder.path().join("plugins");
    let command = "[[commands]]\nid='relay'\ntitle='Relay'\nmodule='main'\napi={access='background',public=true,parameters=[{name='destination',kind='json'},{name='args',kind='json'}],result='json'}";
    let denied = install(
        &profile,
        "Editor",
        "permissions=['read_document','edit_document','execute_commands']\nexperiments.commands='commands-1'",
        command,
    )?;
    let authorized = install(
        &profile,
        "Writer",
        "permissions=['read_document','edit_document','change_files','execute_commands']\nexperiments.commands='commands-1'",
        command,
    )?;
    let root = folder.path().join("project");
    let path = root.join("README.md");
    fs::write(&path, "before")?;
    native_test::run_async_visible(
        root,
        options,
        |_| {},
        async move |handle, app| {
            native_test::prepare_project_layout(handle, app).await?;
            wait(handle, app, |ws| {
                ws.plugins
                    .view
                    .modules
                    .values()
                    .filter(|s| **s == State::Ready)
                    .count()
                    == 2
            })
            .await?;
            let generation = handle.update(app, |ws, _, _| -> Result<_> {
                let editor = &mut ws.projects.active_mut().editor;
                editor.open(path.clone(), 0.)?;
                editor.edit(|vim, _| {
                    vim.doc.replace(0..6, "after", true);
                    nanobug::vim::Action::None
                });
                Ok(editor.vim().doc.save_generation())
            })??;
            for (actor, args, allowed) in [
                (&denied, json!({}), false),
                (&authorized, json!({"path":"other.md"}), false),
                (&authorized, json!({}), true),
            ] {
                let command = command_id(actor, "relay");
                let result = handle.update(app, |ws, window, cx| -> Result<_> {
                    let result = ws.execute_command(
                        &command,
                        json!({
                            "destination":{"scope":"host","id":"file.save"},
                            "args": args,
                        }),
                        Call::user(Source::Menu),
                        window,
                        cx,
                    );
                    if ws.command_prompt.is_some() {
                        ws.key_down(
                            &gpui::KeyDownEvent {
                                keystroke: gpui::Keystroke::parse("y")?,
                                is_held: false,
                                prefer_character_input: false,
                            },
                            window,
                            cx,
                        );
                    }
                    Ok(result)
                })??;
                let response = result.wait().await?;
                if allowed {
                    ensure!(
                        response == json!({"status":"success","value":null}),
                        "{response}"
                    );
                    ensure!(fs::read_to_string(&path)? == "after");
                } else {
                    ensure!(response["status"] == "denied", "{response}");
                    ensure!(fs::read_to_string(&path)? == "before");
                    ensure!(!path.with_file_name("other.md").exists());
                }
            }
            ensure!(
                handle.update(app, |ws, _, _| ws
                    .projects
                    .active()
                    .editor
                    .vim()
                    .doc
                    .save_generation())?
                    == generation + 1
            );
            Ok(())
        },
    )
}

#[test]
#[ignore = "requires Windows GPUI, matching runtime and NANOBUG_COMMAND_BRIDGE_WASM"]
fn native_guest_palette_finds_live_aliases_hides_internal_and_executes_plugin_actions() -> Result<()>
{
    use gpui::{EntityInputHandler, KeyDownEvent, Keystroke};
    let (folder, options) = fixture()?;
    let settings =
        "experiments.commands='commands-1'\n[settings.publish]\ntitle='publish'\ndefault=true";
    let commands = "[[commands]]\nid='remove'\ntitle='Remove runtime command'\nmodule='main'\napi={access='user',result='json'}\n[[commands]]\nid='register'\ntitle='Publish runtime command'\nmodule='main'\napi={access='user',result='json'}\n[[commands]]\nid='hidden'\ntitle='Internal helper'\nmodule='main'";
    let namespace = install(
        &folder.path().join("plugins"),
        "Palette",
        settings,
        commands,
    )?;
    native_test::run_async_visible(
        folder.path().join("project"),
        options,
        |_| {},
        async move |handle, app| {
            let _folder = folder;
            native_test::prepare_project_layout(handle, app).await?;
            let id = |local: &str| command_id(&namespace, local);
            wait(handle, app, |ws| {
                ws.command_registry()
                    .definition(&id("runtime-alias"))
                    .is_some()
            })
            .await?;
            let select =
                |app: &mut AsyncApp, token: &str, found: bool, execute: bool| -> Result<()> {
                    handle.update(app, |ws, w, cx| -> Result<()> {
                        let press = |ws: &mut Workspace,
                                     key,
                                     w: &mut gpui::Window,
                                     cx: &mut gpui::Context<Workspace>|
                         -> Result<()> {
                            ws.key_down(
                                &KeyDownEvent {
                                    keystroke: Keystroke::parse(key)?,
                                    is_held: false,
                                    prefer_character_input: false,
                                },
                                w,
                                cx,
                            );
                            Ok(())
                        };
                        press(ws, "ctrl-shift-p", w, cx)?;
                        ensure!(ws.palette_area().is_some());
                        ws.replace_text_in_range(None, token, w, cx);
                        let row = ws.palette_body.read(cx).row_labels(0).concat();
                        ensure!(
                            row.contains(nanobug::i18n::text("help.no_matches")) != found,
                            "unexpected visible command {row}"
                        );
                        if found && token.ends_with(".runtime-alias") {
                            ensure!(
                                row.contains("runtime-alias")
                                    && row.contains("Runtime echo")
                                    && row.contains("F12"),
                                "the plugin namespace hid the alias {row}"
                            );
                        }
                        press(ws, if execute { "enter" } else { "escape" }, w, cx)?;
                        ensure!(!ws.modal_open());
                        Ok(())
                    })?
                };
            select(app, "Internal helper", false, false)?;
            select(app, &id("runtime-alias"), true, false)?;
            select(app, "Remove runtime command", true, true)?;
            wait(handle, app, |ws| {
                ws.command_registry()
                    .definition(&id("runtime-alias"))
                    .is_none()
            })
            .await?;
            select(app, &id("runtime-alias"), false, false)?;
            // The visible result set follows guest changes without reopening the
            // popup or editing its current query.
            handle.update(app, |ws, w, cx| -> Result<()> {
                ws.execute_command("palette.open", json!({}), Call::user(Source::Menu), w, cx)
                    .into_ready()
                    .unwrap()?;
                ws.replace_text_in_range(None, &id("runtime-alias"), w, cx);
                Ok(())
            })??;
            for (method, published) in [("register", true), ("remove", false)] {
                ensure!(run(handle, app, &id(method), json!({})).await??["status"] == "success");
                wait(handle, app, |ws| {
                    ws.command_registry()
                        .definition(&id("runtime-alias"))
                        .is_some()
                        == published
                })
                .await?;
                handle.update(app, |ws, _, cx| -> Result<()> {
                    ensure!(ws.palette_area().is_some() && ws.accepts_native_text());
                    let text = ws.palette_body.read(cx).row_labels(0).concat();
                    ensure!(
                        text.contains("runtime-alias") == published,
                        "stale result after {method}: {text}"
                    );
                    ensure!(text.contains(nanobug::i18n::text("help.no_matches")) != published);
                    Ok(())
                })??;
            }
            Ok(())
        },
    )
}
