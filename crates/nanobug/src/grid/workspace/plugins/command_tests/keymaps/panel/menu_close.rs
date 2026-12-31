//! The same callback name may be declared on a form, the panel and a context menu.
use super::*;
use nanobug::plugins::session::{Key, PanelOrigin, Surface};

mod wheel;

struct Publication {
    owner: Key,
    surface: Surface,
}

fn declaration(pane: &str, revision: u64, menu: Option<u64>) -> Value {
    let context_menu = menu.map(|id| {
        json!({
            "id":id, "source":pane, "target":{"pinned":"b"},
            "anchor":{"type":"selection","row":"b"}, "on_close":"close",
            "tree":{"root":"root","levels":{"root":{"title":"Main","items":[
                {"id":"dismiss","label":"Close","mnemonic":"C",
                 "kind":{"kind":"action","action":"close","argument":{"focus":"invoice"}}}
            ]}}}
        })
    });
    json!({
        "id":"close", "revision":revision, "focus":pane, "focus_revision":1,
        "on_escape":"close", "metadata_actions":["close"], "context_menu":context_menu,
        "layout":{"type":"pane","id":pane},
        "panes":[{"id":pane, "title":"Entries", "bindings":[{"key":"q","action":"close"}],
            "content":{"type":"list","selected":"b","rows":[{"id":"b","text":"Bravo"}]}}]
    })
}

async fn publish(
    handle: WindowHandle<Workspace>,
    app: &mut AsyncApp,
    ns: &str,
    panel: Value,
) -> Result<Publication> {
    let open = command_id(ns, "publish-panel");
    wait(handle, app, |ws| {
        ws.command_registry().definition(&open).is_some()
    })
    .await?;
    let previous = handle.update(app, |ws, _, _| {
        ws.plugins.surface.accepted_surface().map(|s| s.revision)
    })?;
    ensure!(run(handle, app, &open, json!({"panel":panel})).await?? == true);
    wait(handle, app, |ws| {
        ws.plugins
            .surface
            .accepted_surface()
            .is_some_and(|s| Some(s.revision) != previous)
    })
    .await?;
    handle.update(app, |ws, _, _| Publication {
        owner: ws.plugins.surface.key.clone().unwrap(),
        surface: ws.plugins.surface.accepted_surface().unwrap().clone(),
    })
}

/// Submit a callback captured before the next publication, through the live supervisor.
fn send_close(ws: &Workspace, shown: &Publication, pane: &str, argument: Value) -> Result<()> {
    let panel = shown.surface.frame.panel.as_ref().unwrap();
    ws.plugins
        .session
        .as_ref()
        .unwrap()
        .send(Action::PanelAction {
            origin: PanelOrigin::UserInput,
            key: shown.owner.clone(),
            generation: shown.surface.generation,
            surface_revision: shown.surface.revision,
            panel_id: panel.id.clone(),
            panel_revision: panel.revision,
            menu: panel.menu.clone(),
            checkbox: None,
            pane: pane.into(),
            action: "close".into(),
            argument,
        })
}

fn with_guest(
    test: impl AsyncFnOnce(WindowHandle<Workspace>, &mut AsyncApp, String) -> Result<()> + 'static,
) -> Result<()> {
    let (folder, options, ns) = panel_fixture()?;
    native_test::run_async_visible(
        folder.path().join("project"),
        options,
        |_| {},
        async move |handle, app| {
            native_test::prepare_project_layout(handle, app).await?;
            test(handle, app, ns).await
        },
    )
}

#[test]
#[ignore = "requires Windows GPUI, matching runtime and NANOBUG_COMMAND_BRIDGE_WASM"]
fn native_panel_menu_close_preserves_declared_focus_and_distinguishes_dismissal() -> Result<()> {
    with_guest(async move |handle, app, ns| {
        for (id, stroke) in [(7, "c"), (8, "escape")] {
            let shown = publish(handle, app, &ns, declaration("list", id, Some(id))).await?;
            let revision = shown.surface.frame.panel.as_ref().unwrap().revision;
            handle.update(app, |ws, w, cx| -> Result<()> {
                ensure!(ws.plugins.surface.native().unwrap().menu_open());
                key(ws, stroke, w, cx)?;
                let panel = ws.plugins.surface.native().unwrap();
                ensure!(!panel.menu_open() && panel.focus() == "list");
                Ok(())
            })??;
            let observed = run(handle, app, &command_id(&ns, "notices"), json!({})).await??;
            let mut expected = json!({
                "menu_instance":id, "menu_source":"list", "menu_target":{"pinned":"b"},
                "menu_entry":null, "menu_payload":null, "pane":"@menu", "panel_revision":revision
            });
            if stroke == "c" {
                expected["menu_entry"] = json!("dismiss");
                expected["menu_payload"] = json!({"focus":"invoice"});
                expected["focus"] = json!("invoice");
            }
            ensure!(
                observed == json!([["close", expected, true]]),
                "{stroke}: {observed}"
            );
        }
        Ok(())
    })
}

#[test]
#[ignore = "requires Windows GPUI, matching runtime and NANOBUG_COMMAND_BRIDGE_WASM"]
fn native_panel_menu_legacy_close_keeps_its_original_callback_shapes() -> Result<()> {
    with_guest(async move |handle, app, ns| {
        for (revision, stroke) in [(1, "enter"), (2, "escape")] {
            let mut panel = declaration("list", revision, None);
            panel["menu"] = json!({
                "title":format!("Menu {revision}"), "on_close":"close",
                "items":[{"label":"Close", "action":"close", "argument":{"slot":2}}]
            });
            publish(handle, app, &ns, panel).await?;
            handle.update(app, |ws, w, cx| -> Result<()> {
                ensure!(ws.plugins.surface.native().unwrap().menu_open());
                key(ws, stroke, w, cx)
            })??;
            let observed = run(handle, app, &command_id(&ns, "notices"), json!({})).await??;
            ensure!(
                observed.as_array().unwrap().len() == 1 && observed[0][0] == "close",
                "{observed}"
            );
            let argument = &observed[0][1];
            if stroke == "enter" {
                ensure!(
                    argument["focus"] == "list"
                        && argument["slot"] == 2
                        && argument["pane"] == "@menu"
                        && argument.get("menu_payload").is_none(),
                    "{observed}"
                );
            } else {
                ensure!(argument.is_null(), "{observed}");
            }
        }
        Ok(())
    })
}

#[test]
#[ignore = "requires Windows GPUI, matching runtime and NANOBUG_COMMAND_BRIDGE_WASM"]
fn native_panel_menu_invalid_publication_leaves_the_guest_and_menu_live() -> Result<()> {
    with_guest(async move |handle, app, ns| {
        publish(handle, app, &ns, declaration("list", 1, Some(7))).await?;
        let mut unknown_source = declaration("list", 2, Some(8));
        unknown_source["context_menu"]["source"] = json!("missing");
        for panel in [json!("invalid"), unknown_source] {
            let publish = command_id(&ns, "publish-panel");
            ensure!(run(handle, app, &publish, json!({"panel":panel})).await?? == false);
        }
        handle.update(app, |ws, w, cx| key(ws, "escape", w, cx))??;
        let observed = run(handle, app, &command_id(&ns, "notices"), json!({})).await??;
        ensure!(
            observed.as_array().unwrap().len() == 1
                && observed[0][2] == true
                && observed[0][1]["menu_instance"] == 7,
            "{observed}"
        );
        Ok(())
    })
}

#[test]
#[ignore = "requires Windows GPUI, matching runtime and NANOBUG_COMMAND_BRIDGE_WASM"]
fn native_panel_menu_close_cannot_follow_a_replaced_or_removed_menu() -> Result<()> {
    with_guest(async move |handle, app, ns| {
        let read = command_id(&ns, "notices");
        let shown = publish(handle, app, &ns, declaration("form", 1, Some(7))).await?;
        let panel = shown.surface.frame.panel.as_ref().unwrap();
        let menu = panel.context_menu.as_ref().unwrap();
        let item = menu.action_argument(&json!({"focus":"invoice"}), Some("dismiss"));
        let dismiss = menu.action_argument(&Value::Null, None);
        let mut wrong_source = item.clone();
        wrong_source["menu_source"] = json!("another");
        publish(handle, app, &ns, declaration("form", 2, Some(7))).await?;
        handle.update(app, |ws, _, _| -> Result<()> {
            send_close(ws, &shown, "@menu", wrong_source)?;
            send_close(ws, &shown, "@menu", item.clone())
        })??;
        let observed = run(handle, app, &read, json!({})).await??;
        ensure!(
            observed.as_array().unwrap().len() == 1
                && observed[0][2] == true
                && observed[0][1]["panel_revision"] == panel.revision,
            "{observed}"
        );

        publish(handle, app, &ns, declaration("form", 3, Some(8))).await?;
        handle.update(app, |ws, _, _| send_close(ws, &shown, "@menu", item))??;
        ensure!(run(handle, app, &read, json!({})).await?? == json!([]));

        publish(handle, app, &ns, declaration("list", 4, None)).await?;
        handle.update(app, |ws, _, _| -> Result<()> {
            send_close(ws, &shown, "@menu", dismiss)?;
            send_close(
                ws,
                &shown,
                "form",
                json!({"pane":"form","focus":"form","focus_revision":1}),
            )
        })??;
        let observed = run(handle, app, &read, json!({})).await??;
        ensure!(
            observed.as_array().unwrap().len() == 1
                && observed[0][1]["pane"] == "form"
                && observed[0][1]["focus"] == "list",
            "{observed}"
        );
        Ok(())
    })
}

#[test]
#[ignore = "requires Windows GPUI, matching runtime and NANOBUG_COMMAND_BRIDGE_WASM"]
fn native_panel_escape_named_close_reports_the_pane_focused_by_tab() -> Result<()> {
    with_guest(async move |handle, app, ns| {
        let mut panel = declaration("form", 1, None);
        panel["layout"] = json!({"type":"split","axis":"horizontal","children":[
            {"size":{"type":"flex","value":1},"node":{"type":"pane","id":"form"}},
            {"size":{"type":"flex","value":1},"node":{"type":"pane","id":"details"}}
        ]});
        panel["panes"].as_array_mut().unwrap().push(json!({
            "id":"details","title":"Details","content":{"type":"label","text":"Details"}
        }));
        publish(handle, app, &ns, panel).await?;
        handle.update(app, |ws, w, cx| -> Result<()> {
            key(ws, "tab", w, cx)?;
            ensure!(ws.plugins.surface.native().unwrap().focus() == "details");
            key(ws, "escape", w, cx)
        })??;
        let observed = run(handle, app, &command_id(&ns, "notices"), json!({})).await??;
        ensure!(
            observed.as_array().unwrap().len() == 1
                && observed[0][1]["pane"] == "@panel"
                && observed[0][1]["focus"] == "details",
            "{observed}"
        );
        Ok(())
    })
}

#[test]
#[ignore = "requires Windows GPUI, matching runtime and NANOBUG_COMMAND_BRIDGE_WASM"]
fn native_panel_escape_named_close_stays_bound_to_the_return_focus() -> Result<()> {
    with_guest(async move |handle, app, ns| {
        let read = command_id(&ns, "notices");
        let shown = publish(handle, app, &ns, declaration("form", 1, None)).await?;
        let report = json!({"pane":"form","focus":"form","focus_revision":1});
        for (revision, focus_revision) in [(2, 1), (3, 2)] {
            let mut next = declaration("form", revision, None);
            next["focus_revision"] = json!(focus_revision);
            publish(handle, app, &ns, next).await?;
            handle.update(app, |ws, _, _| {
                send_close(ws, &shown, "@panel", report.clone())
            })??;
            let observed = run(handle, app, &read, json!({})).await??;
            if focus_revision == 1 {
                ensure!(
                    observed.as_array().unwrap().len() == 1
                        && observed[0][1]["pane"] == "@panel"
                        && observed[0][1]["focus"] == "form",
                    "{observed}"
                );
            } else {
                ensure!(
                    observed == json!([]),
                    "stale return reached the guest: {observed}"
                );
            }
        }
        Ok(())
    })
}

#[test]
#[ignore = "requires Windows GPUI, matching runtime and NANOBUG_COMMAND_BRIDGE_WASM"]
fn native_panel_menu_and_escape_cannot_use_a_closed_panels_retained_declarations() -> Result<()> {
    with_guest(async move |handle, app, ns| {
        let shown = publish(handle, app, &ns, declaration("list", 1, Some(7))).await?;
        let mut closed = declaration("list", 2, Some(7));
        closed["closed"] = json!(true);
        let open = command_id(&ns, "publish-panel");
        ensure!(run(handle, app, &open, json!({"panel":closed})).await?? == true);
        wait(handle, app, |ws| {
            ws.plugins
                .view
                .surfaces
                .get(&shown.owner)
                .and_then(|s| s.frame.panel.as_ref())
                .is_some_and(|p| p.closed)
        })
        .await?;
        handle.update(app, |ws, _, _| -> Result<()> {
            let hidden = Publication {
                owner: shown.owner.clone(),
                surface: ws.plugins.view.surfaces[&shown.owner].clone(),
            };
            for frame in [&shown, &hidden] {
                let menu = frame
                    .surface
                    .frame
                    .panel
                    .as_ref()
                    .unwrap()
                    .context_menu
                    .as_ref()
                    .unwrap();
                send_close(ws, frame, "@menu", menu.action_argument(&Value::Null, None))?;
                send_close(
                    ws,
                    frame,
                    "@panel",
                    json!({"pane":"list","focus":"list","focus_revision":1}),
                )?;
            }
            Ok(())
        })??;
        let observed = run(handle, app, &command_id(&ns, "notices"), json!({})).await??;
        ensure!(observed == json!([]), "closed callbacks: {observed}");
        Ok(())
    })
}

fn copy_panel(revision: u64, menu: u64, text: &str) -> Value {
    let mut panel = declaration("list", revision, Some(menu));
    panel["context_menu"]["tree"]["levels"]["root"]["items"] = json!([{
        "id":"copy", "label":"Copy", "mnemonic":"C",
        "kind":{"kind":"action","action":"@clipboard","argument":{"text":text}}
    }]);
    panel
}

#[test]
#[ignore = "requires Windows GPUI, matching runtime and NANOBUG_COMMAND_BRIDGE_WASM"]
fn native_panel_menu_copy_checks_the_live_publication_before_repaint() -> Result<()> {
    with_guest(async move |handle, app, ns| {
        let text = "Alpha\nBravo";
        let mut closed = copy_panel(10, 9, text);
        closed["closed"] = json!(true);
        for (id, stroke, next, expected) in [
            (1, "enter", copy_panel(2, 1, text), text),
            (3, "c", copy_panel(4, 3, "changed"), "prior"),
            (5, "enter", copy_panel(6, 42, text), "prior"),
            (7, "c", declaration("list", 8, None), "prior"),
            (9, "enter", closed, "prior"),
        ] {
            let shown = publish(handle, app, &ns, copy_panel(id, id, text)).await?;
            // Deliver the key after the supervisor publishes but before GPUI repaints.
            let task = handle.update(app, |ws, w, cx| -> Result<_> {
                cx.write_to_clipboard(gpui::ClipboardItem::new_string("prior".into()));
                let task = ws.execute_command(
                    &command_id(&ns, "publish-panel"),
                    json!({"panel":next}),
                    Call::user(Source::Menu),
                    w,
                    cx,
                );
                wait_for_session(ws, |view| {
                    view.surfaces
                        .get(&shown.owner)
                        .and_then(|s| s.frame.panel.as_ref())
                        .is_some_and(|p| p.revision == id + 1)
                })?;
                let panel = ws.plugins.surface.native().unwrap();
                ensure!(panel.menu_open() && panel.frame().revision == id);
                key(ws, stroke, w, cx)?;
                let copied = cx.read_from_clipboard().and_then(|item| item.text());
                ensure!(
                    copied.as_deref() == Some(expected),
                    "menu {id} copied {copied:?}"
                );
                Ok(task)
            })??;
            ensure!(task.wait().await? == true);
            let notices = run(handle, app, &command_id(&ns, "notices"), json!({})).await??;
            let callbacks = if expected == text {
                json!([["close", {
                    "menu_instance":id, "menu_source":"list", "menu_target":{"pinned":"b"},
                    "menu_entry":null, "menu_payload":null, "pane":"@menu", "panel_revision":id
                }, true]])
            } else {
                json!([])
            };
            ensure!(notices == callbacks, "menu {id} callbacks: {notices}");
        }
        Ok(())
    })
}

#[test]
#[ignore = "requires Windows GPUI, matching runtime and NANOBUG_COMMAND_BRIDGE_WASM"]
fn native_panel_menu_copy_requires_permission_and_the_publishing_instance() -> Result<()> {
    use nanobug::commands::{Origin, Target};
    with_guest(async move |handle, app, ns| {
        let panel = copy_panel(1, 7, "Alpha");
        let shown = publish(handle, app, &ns, panel.clone()).await?;
        let open = command_id(&ns, "publish-panel");
        let project = shown.owner.instance.project;
        handle.update(app, |ws, w, cx| -> Result<()> {
            cx.write_to_clipboard(gpui::ClipboardItem::new_string("prior".into()));
            let limited =
                Call::restricted(Origin::User(Source::Menu), ["panel.menu", "panel.activate"]);
            ensure!(
                ws.execute_command("panel.menu", json!({"to":"accept"}), limited, w, cx)
                    .into_ready()
                    .unwrap()
                    .is_err()
            );
            let unchanged = |cx: &gpui::Context<Workspace>| {
                cx.read_from_clipboard()
                    .and_then(|item| item.text())
                    .as_deref()
                    == Some("prior")
            };
            ensure!(unchanged(cx));
            ws.plugins
                .session
                .as_ref()
                .unwrap()
                .send(Action::SetEnabled(ns.clone(), false))?;
            wait_for_session(ws, |view| {
                !view.surfaces.contains_key(&shown.owner)
                    && !view.registered_commands(project).any(|c| c.id() == open)
            })
            .context("disable the original publisher")?;
            ensure!(ws.plugins.surface.native().unwrap().menu_open());
            key(ws, "enter", w, cx)?;
            ensure!(unchanged(cx));

            // The replacement publishes the same menu while GPUI still shows its predecessor.
            let session = ws.plugins.session.as_ref().unwrap();
            session.send(Action::SetEnabled(ns.clone(), true))?;
            wait_for_session(ws, |view| {
                view.runtime_status
                    .get(&ns)
                    .is_some_and(|s| s.generation != shown.surface.generation)
                    && view.registered_commands(project).any(|c| c.id() == open)
            })
            .context("start the replacement publisher")?;
            let command = session
                .view()
                .registered_commands(project)
                .find(|c| c.id() == open)
                .unwrap();
            let (reply, answer) = async_channel::bounded(1);
            let call = Call::user(Source::Menu).with_target(Target {
                project: Some(project),
                ..Default::default()
            });
            session.send(command.invoke(call, json!({"panel":panel}), Value::Null, reply))?;
            wait_for_session(ws, |_| !answer.is_empty() || answer.is_closed())?;
            let result = answer
                .try_recv()?
                .map_err(anyhow::Error::msg)
                .context("publish the replacement menu")?;
            ensure!(result.output.service_value == Some(json!(true)));
            wait_for_session(ws, |view| {
                view.surfaces.get(&shown.owner).is_some_and(|live| {
                    live.generation != shown.surface.generation
                        && live.frame.panel == shown.surface.frame.panel
                })
            })
            .context("observe the replacement publication")?;
            ensure!(ws.plugins.surface.native().unwrap().menu_open());
            key(ws, "c", w, cx)?;
            ensure!(unchanged(cx));
            Ok(())
        })??;
        wait(handle, app, |ws| {
            ws.plugins
                .view
                .surfaces
                .get(&shown.owner)
                .is_some_and(|s| s.generation != shown.surface.generation)
        })
        .await?;
        let notices = run(handle, app, &command_id(&ns, "notices"), json!({}))
            .await?
            .context("read notices from the replacement publisher")?;
        ensure!(notices == json!([]), "replacement callbacks: {notices}");
        Ok(())
    })
}
