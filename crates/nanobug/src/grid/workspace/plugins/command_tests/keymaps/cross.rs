//! Late requests from real guests must respect the state of the original caller.
use super::*;
use crate::grid::workspace::layout::Focus;
use nanobug::commands::Status;

fn with_guest_save(
    test: impl AsyncFnOnce(
        WindowHandle<Workspace>,
        &mut AsyncApp,
        String,
        std::path::PathBuf,
    ) -> Result<()>
    + 'static,
) -> Result<()> {
    let (folder, options) = fixture()?;
    let root = folder.path().join("project");
    let path = root.join("README.md");
    fs::write(&path, "abcd")?;
    let ns = install(
        &folder.path().join("plugins"),
        "Writer",
        "permissions=['read_document','edit_document','change_files','execute_commands']\nexperiments.commands='commands-1'",
        "[[commands]]\nid='relay'\ntitle='Relay'\nmodule='main'\napi={access='background',public=true,parameters=[{name='destination',kind='json'},{name='args',kind='json'}],result='json'}",
    )?;
    let relay = command_id(&ns, "relay");
    native_test::run_async_visible(
        root,
        options,
        |ws| ws.projects.active_mut().focus_pane(Focus::Editor),
        async move |handle, app| {
            native_test::prepare_project_layout(handle, app).await?;
            wait(handle, app, |ws| {
                ws.command_registry().definition(&relay).is_some()
            })
            .await?;
            run(handle, app, "keymap.set_vim", json!({"enabled":false})).await??;
            run(handle, app, "keymap.edit", json!({"binding":{
                "keys":"j j","command":"buffer.pin","focus":"editor","mode":"plain","timeout_ms":30000
            }})).await??;
            test(handle, app, relay, path).await
        },
    )
}

fn guest_save(
    ws: &mut Workspace,
    relay: &str,
    args: Value,
    w: &mut gpui::Window,
    cx: &mut gpui::Context<Workspace>,
) -> Result<nanobug::commands::Execution> {
    let job = ws.execute_command(
        relay,
        json!({"destination":{"scope":"host","id":"file.save"},"args":args}),
        Call::user(Source::Menu),
        w,
        cx,
    );
    if ws.command_prompt.is_some() {
        key(ws, "y", w, cx)?;
    }
    ensure!(job.status() == Status::Running);
    Ok(job)
}

#[test]
#[ignore = "requires Windows GPUI, matching runtime and NANOBUG_COMMAND_BRIDGE_WASM"]
fn native_guest_save_includes_the_pending_plain_text_prefix_once() -> Result<()> {
    with_guest_save(async |handle, app, relay, path| {
        let (job, generation) = handle.update(app, |ws, w, cx| -> Result<_> {
            let generation = ws.projects.active().editor.vim().doc.save_generation();
            let job = guest_save(ws, &relay, json!({}), w, cx)?;
            key(ws, "j", w, cx)?;
            ensure!(ws.pending_text_opening().is_some());
            ensure!(ws.projects.active().editor.vim().doc.text == "abcd");
            Ok((job, generation))
        })??;
        let response = job.wait().await;
        let disk = fs::read_to_string(&path)?;
        ensure!(
            disk == "jabcd",
            "saved {disk:?}, guest returned {response:?}"
        );
        ensure!(response? == json!({"status":"success","value":null}));
        handle.update(app, |ws, _, _| -> Result<()> {
            let project = ws.projects.active();
            let doc = &project.editor.vim().doc;
            ensure!(project.focus == Focus::Editor && doc.text == "jabcd");
            ensure!(!doc.modified() && doc.save_generation() == generation + 1);
            ensure!(ws.pending_text_opening().is_none());
            Ok(())
        })?
    })
}

#[test]
#[ignore = "requires Windows GPUI, matching runtime and NANOBUG_COMMAND_BRIDGE_WASM"]
fn native_guest_save_rejection_or_stale_revision_leaves_the_plain_chord_intact() -> Result<()> {
    use gpui::EntityInputHandler;
    with_guest_save(async |handle, app, relay, path| {
        for stale in [false, true] {
            let job = handle.update(app, |ws, w, cx| -> Result<_> {
                let args = if stale {
                    json!({})
                } else {
                    json!({"path":"other.md"})
                };
                let job = guest_save(ws, &relay, args, w, cx)?;
                if stale {
                    ws.replace_text_in_range(None, "new ", w, cx);
                }
                key(ws, "j", w, cx)?;
                Ok(job)
            })??;
            let reply = job.wait().await;
            if stale {
                ensure!(
                    reply == Err(Failure::unavailable("stale_document")),
                    "{reply:?}"
                );
            } else {
                ensure!(reply?["status"] == "denied");
            }
            handle.update(app, |ws, w, cx| -> Result<()> {
                ensure!(ws.pending_text_opening().is_some());
                key(ws, "j", w, cx)?;
                let editor = &ws.projects.active().editor;
                ensure!(editor.buffer().pinned());
                ensure!(editor.vim().doc.text == if stale { "new abcd" } else { "abcd" });
                ensure!(editor.vim().doc.save_generation() == 0);
                Ok(())
            })??;
            run(handle, app, "buffer.unpin", json!({})).await??;
        }
        ensure!(fs::read_to_string(&path)? == "abcd" && !path.with_file_name("other.md").exists());
        Ok(())
    })
}

#[test]
#[ignore = "requires Windows GPUI, matching runtime and NANOBUG_COMMAND_BRIDGE_WASM"]
fn native_guest_save_keeps_the_prefix_in_the_replacement_editor() -> Result<()> {
    with_guest_save(async |handle, app, relay, path| {
        let other = path.with_file_name("other.md");
        fs::write(&other, "other")?;
        let job = handle.update(app, |ws, w, cx| -> Result<_> {
            let job = guest_save(ws, &relay, json!({}), w, cx)?;
            ws.open(other.clone(), w, cx);
            ws.sync(w, cx);
            ensure!(ws.projects.active().editor.vim().is_plain());
            key(ws, "j", w, cx)?;
            ensure!(
                ws.pending_text_opening() == Some(ws.projects.active().editor.vim().doc.opening)
            );
            Ok(job)
        })??;
        let reply = job.wait().await?;
        ensure!(reply["code"] == "inactive_target", "{reply}");
        handle.update(app, |ws, w, cx| -> Result<()> {
            ensure!(ws.projects.active().focus == Focus::Editor);
            ensure!(
                ws.pending_text_opening() == Some(ws.projects.active().editor.vim().doc.opening)
            );
            key(ws, "j", w, cx)?;
            let editor = &ws.projects.active().editor;
            ensure!(
                editor.buffer().pinned(),
                "second j did not complete the chord"
            );
            ensure!(
                editor.vim().doc.text == "other",
                "editor received {:?}",
                editor.vim().doc.text
            );
            ensure!(
                editor
                    .buffers()
                    .iter()
                    .all(|b| b.vim.doc.save_generation() == 0 && !b.vim.doc.modified())
            );
            ensure!(fs::read_to_string(&path)? == "abcd" && fs::read_to_string(&other)? == "other");
            Ok(())
        })?
    })
}

#[test]
#[ignore = "requires Windows GPUI, matching runtime and NANOBUG_COMMAND_BRIDGE_WASM"]
fn native_guest_save_during_preedit_keeps_the_composition_uncommitted() -> Result<()> {
    use gpui::EntityInputHandler;
    with_guest_save(async |handle, app, relay, path| {
        let job = handle.update(app, |ws, w, cx| -> Result<_> {
            let job = guest_save(ws, &relay, json!({}), w, cx)?;
            ws.replace_and_mark_text_in_range(None, "zhong", Some(5..5), w, cx);
            Ok(job)
        })??;
        let reply = job.wait().await?;
        ensure!(reply["code"] == "plugin_context", "{reply}");
        handle.update(app, |ws, w, cx| -> Result<()> {
            ensure!(ws.has_active_composition());
            let doc = &ws.projects.active().editor.vim().doc;
            ensure!(doc.text == "abcd" && doc.save_generation() == 0);
            ws.replace_text_in_range(None, "中", w, cx);
            ensure!(ws.projects.active().editor.vim().doc.text == "中abcd");
            ensure!(fs::read_to_string(&path)? == "abcd");
            Ok(())
        })?
    })
}

#[test]
#[ignore = "requires Windows GPUI, matching runtime and NANOBUG_COMMAND_BRIDGE_WASM"]
fn native_macro_waits_for_risk_and_project_trust_before_sending_the_guest_command() -> Result<()> {
    play_with_trust(Review::Approve)
}

#[test]
#[ignore = "requires Windows GPUI, matching runtime and NANOBUG_COMMAND_BRIDGE_WASM"]
fn native_macro_interrupt_dismisses_only_its_pending_project_trust_request() -> Result<()> {
    play_with_trust(Review::AtTrust(Response::Interrupt))
}

#[test]
#[ignore = "requires Windows GPUI, matching runtime and NANOBUG_COMMAND_BRIDGE_WASM"]
fn native_macro_project_switch_cannot_resume_either_review_in_another_project() -> Result<()> {
    play_with_trust(Review::AtRisk(Response::Switch))?;
    play_with_trust(Review::AtTrust(Response::Switch))
}

#[test]
#[ignore = "requires Windows GPUI, matching runtime and NANOBUG_COMMAND_BRIDGE_WASM"]
fn native_macro_declined_risk_or_restricted_project_sends_nothing() -> Result<()> {
    play_with_trust(Review::AtRisk(Response::Decline))?;
    play_with_trust(Review::AtRisk(Response::Interrupt))?;
    play_with_trust(Review::AtTrust(Response::Decline))
}

#[test]
#[ignore = "requires Windows GPUI, matching runtime and NANOBUG_COMMAND_BRIDGE_WASM"]
fn native_macro_cancellation_during_and_after_approving_trust_never_resumes_the_guest() -> Result<()>
{
    play_with_trust(Review::AtTrust(Response::Cancel))?;
    play_with_trust(Review::AtTrust(Response::CancelAfterChoice))
}

#[test]
#[ignore = "requires Windows GPUI, matching runtime and NANOBUG_COMMAND_BRIDGE_WASM"]
fn native_cancelled_plugin_command_retires_its_trust_review_without_a_macro() -> Result<()> {
    play_with_trust(Review::Menu)
}

#[derive(Clone, Copy)]
enum Review {
    Approve,
    Menu,
    AtRisk(Response),
    AtTrust(Response),
}

#[derive(Clone, Copy, PartialEq)]
enum Response {
    Decline,
    Interrupt,
    Cancel,
    CancelAfterChoice,
    Switch,
}

fn play_with_trust(review: Review) -> Result<()> {
    let (folder, options) = fixture()?;
    let root = folder.path().join("project");
    let other = folder.path().join("second");
    fs::create_dir(&other)?;
    fs::write(other.join("README.md"), "other")?;
    fs::write(root.join("README.md"), "abcd")?;
    // The marker records one boolean in the WASM instance. No tool is declared or run.
    let ns = install(
        &folder.path().join("plugins"),
        "NeedsTrust",
        "permissions=['run_tool']\nexperiments.commands='commands-1'",
        "[[commands]]\nid='menu-capture'\ntitle='Mark once'\nmodule='main'\napi={access='background'}\n\
        [[commands]]\nid='notices'\ntitle='Observations'\nmodule='main'\napi={access='user',result='json'}",
    )?;
    let marker = command_id(&ns, "menu-capture");
    let notices = command_id(&ns, "notices");
    native_test::run_async_visible(
        root,
        options,
        |ws| ws.projects.active_mut().focus_pane(Focus::Editor),
        async move |handle, app| {
            native_test::prepare_project_layout(handle, app).await?;
            wait(handle, app, |ws| {
                ws.command_registry().definition(&marker).is_some()
                    && ws
                        .plugins
                        .view
                        .project_trust
                        .get(&ws.projects.active().plugin_scope)
                        .is_some_and(|status| !status.decided)
            })
            .await?;
            let assign =
                |id: &str| json!({"scope":"session", "bindings":[{"keys":"F8","command":id}]});
            run(handle, app, "keymap.edit", assign("buffer.pin")).await??;
            handle.update(app, |ws, w, cx| -> Result<()> {
                for k in ["q", "a", "f8", "l", "q", "0"] {
                    key(ws, k, w, cx)?;
                }
                ensure!(ws.projects.active().editor.buffer().pinned());
                Ok(())
            })??;
            run(handle, app, "buffer.unpin", json!({})).await??;
            run(handle, app, "keymap.edit", assign(&marker)).await??;
            let (job, sent) = handle.update(app, |ws, w, cx| -> Result<_> {
                let sent = ws.plugins.request_id;
                let job = if matches!(review, Review::Menu) {
                    ws.execute_command(&marker, json!({}), Call::user(Source::Menu), w, cx)
                } else {
                    ws.execute_command(
                        "vim.macro.play",
                        json!({"register":"a"}),
                        Call::user(Source::Keyboard),
                        w,
                        cx,
                    )
                };
                ensure!(
                    job.status() == Status::Running && ws.command_prompt.is_some(),
                    "risk prompt missing: {:?}",
                    job.status()
                );
                ensure!(ws.project_trust_area().is_none() && ws.plugins.request_id == sent);
                if matches!(review, Review::AtRisk(_)) {
                    return Ok((job, sent));
                }
                key(ws, "y", w, cx)?;
                ensure!(
                    ws.command_prompt.is_none() && ws.project_trust_area().is_some(),
                    "trust prompt missing"
                );
                Ok((job, sent))
            })??;
            if matches!(review, Review::Menu) {
                handle.update(app, |ws, w, cx| -> Result<()> {
                    ensure!(job.cancel());
                    // A physical key can reach the dialog before the cancellation task runs.
                    let stale = ws.execute_command(
                        "trust.respond",
                        json!({"choice":"project"}),
                        Call::user(Source::Keyboard),
                        w,
                        cx,
                    );
                    ensure!(
                        stale.status() == Status::Unavailable,
                        "cancelled command still accepted an answer: {:?}",
                        stale.status()
                    );
                    Ok(())
                })??;
                wait(handle, app, |ws| {
                    job.status() != Status::Running && ws.project_trust_area().is_none()
                })
                .await?;
                ensure!(job.wait().await == Err(Failure::cancelled()));
                return handle.update(app, |ws, _, _| -> Result<()> {
                    ensure!(
                        !ws.plugins.view.project_trust[&ws.projects.active().plugin_scope].decided
                    );
                    ensure!(ws.plugins.request_id == sent);
                    Ok(())
                })?;
            }
            if let Review::AtRisk(answer) | Review::AtTrust(answer) = review {
                let trust = matches!(review, Review::AtTrust(_));
                let original = handle.update(app, |ws, w, cx| -> Result<_> {
                    ensure!(job.status() == Status::Running && ws.plugins.request_id == sent);
                    ensure!(
                        ws.command_prompt.is_some() != trust
                            && ws.project_trust_area().is_some() == trust
                    );
                    let original = ws.projects.active().plugin_scope;
                    match answer {
                        Response::Decline => key(ws, if trust { "r" } else { "n" }, w, cx)?,
                        Response::Interrupt => key(ws, "ctrl-c", w, cx)?,
                        Response::Cancel | Response::CancelAfterChoice => {
                            if answer == Response::CancelAfterChoice {
                                key(ws, "t", w, cx)?;
                            }
                            ensure!(job.cancel());
                        }
                        Response::Switch => {
                            ws.open_project(&other, w, cx);
                            ws.sync(w, cx);
                            ensure!(ws.projects.active().plugin_scope != original);
                        }
                    }
                    Ok(original)
                })??;
                wait(handle, app, |_| job.status() != Status::Running).await?;
                let failure = job.wait().await.unwrap_err();
                if answer == Response::Decline && trust {
                    ensure!(
                        failure == Failure::denied("project_restricted"),
                        "{failure}"
                    );
                } else {
                    ensure!(failure.status == Status::Cancelled, "{failure}");
                }
                if answer == Response::CancelAfterChoice {
                    wait(handle, app, |ws| {
                        ws.plugins.view.project_execution.get(&original) == Some(&true)
                            && ws.project_trust_area().is_none()
                    })
                    .await?;
                }
                return handle.update(app, |ws, w, cx| -> Result<()> {
                    if answer == Response::Switch {
                        ensure!(ws.projects.active().editor.vim().doc.cursor == 0);
                        ensure!(ws.select_tab(0, w, cx));
                        ws.sync(w, cx);
                    }
                    ensure!(ws.projects.active().plugin_scope == original);
                    ensure!(
                        ws.command_prompt.is_none() && ws.project_trust_area().is_none(),
                        "abandoned review still owns the keyboard"
                    );
                    ensure!(
                        ws.plugins.request_id == sent
                            && ws.projects.active().editor.vim().doc.cursor == 0
                    );
                    if matches!(answer, Response::Interrupt | Response::Cancel) {
                        ensure!(!ws.plugins.view.project_trust[&original].decided);
                    }
                    Ok(())
                })?;
            }
            handle.update(app, |ws, w, cx| -> Result<()> {
                ensure!(
                    job.status() == Status::Running && ws.project_trust_area().is_some(),
                    "macro ended during project trust: {:?}",
                    job.status()
                );
                ensure!(
                    ws.projects.active().editor.vim().doc.cursor == 0
                        && ws.plugins.request_id == sent
                );
                key(ws, "t", w, cx)
            })??;
            job.wait().await.context("resume after approval")?;
            let read = handle.update(app, |ws, w, cx| -> Result<_> {
                ensure!(ws.plugins.request_id == sent + 1 && ws.project_trust_area().is_none());
                ensure!(ws.projects.active().editor.vim().doc.cursor == 1);
                let read = ws.execute_command(&notices, json!({}), Call::user(Source::Menu), w, cx);
                if ws.command_prompt.is_some() {
                    key(ws, "y", w, cx)?;
                }
                Ok(read)
            })??;
            ensure!(
                read.wait().await? == json!([false]),
                "expected exactly one guest marker"
            );
            Ok(())
        },
    )
}

#[test]
#[ignore = "requires Windows GPUI, matching runtime and NANOBUG_COMMAND_BRIDGE_WASM"]
fn native_denied_guest_request_leaves_the_pending_plain_text_chord_intact() -> Result<()> {
    let (folder, options) = fixture()?;
    let root = folder.path().join("project");
    fs::write(root.join("README.md"), "abcd")?;
    let ns = install(
        &folder.path().join("plugins"),
        "Guest",
        "permissions=['execute_commands']\nexperiments.commands='commands-1'",
        "[[commands]]\nid='pin'\ntitle='Pin tab'\nmodule='main'\napi={access='user',result='json'}",
    )?;
    let pin = command_id(&ns, "pin");
    native_test::run_async_visible(
        root,
        options,
        |ws| ws.projects.active_mut().focus_pane(Focus::Editor),
        async move |handle, app| {
            native_test::prepare_project_layout(handle, app).await?;
            wait(handle, app, |ws| {
                ws.command_registry().definition(&pin).is_some()
            })
            .await?;
            run(handle, app, "keymap.set_vim", json!({"enabled":false})).await??;
            run(handle, app, "keymap.edit", json!({"binding":{
                "keys":"j j","command":"buffer.pin","focus":"editor","mode":"plain","timeout_ms":30000
            }})).await??;
            let job = handle.update(app, |ws, w, cx| -> Result<_> {
                let job = ws.execute_command(&pin, json!({}), Call::user(Source::Menu), w, cx);
                ensure!(job.status() == Status::Running);
                key(ws, "j", w, cx)?;
                ensure!(ws.pending_text_opening().is_some());
                Ok(job)
            })??;
            let response = job.wait().await;
            handle.update(app, |ws, w, cx| -> Result<()> {
                ensure!(!ws.projects.active().editor.buffer().pinned());
                ensure!(
                    ws.projects.active().editor.vim().doc.text == "abcd",
                    "denied guest committed the pending letter; outer result {response:?}"
                );
                ensure!(response? == json!({"status":"denied","code":"permission_denied"}));
                key(ws, "j", w, cx)?;
                ensure!(ws.projects.active().editor.buffer().pinned());
                ensure!(ws.projects.active().editor.vim().doc.text == "abcd");
                key(ws, "j", w, cx)?;
                key(ws, "ctrl-s", w, cx)?;
                let doc = &ws.projects.active().editor.vim().doc;
                ensure!(
                    doc.text == "jabcd"
                        && fs::read_to_string(doc.path.as_ref().unwrap())? == "jabcd"
                );
                Ok(())
            })?
        },
    )
}
