//! Real ZIP, provider handshake, resolver, keymap edits and per-view guest responses.
use super::*;
use nanobug::commands::{Call, Origin, Source};
use nanobug_plugin_sdk::preview::Event;
use serde_json::{Value, json};

fn events(ws: &Workspace) -> &[Event] {
    ws.projects.active().editor.file_surface().unwrap().queued()
}

fn bindings(
    ws: &mut Workspace,
    entries: Value,
    w: &mut Window,
    cx: &mut Context<Workspace>,
) -> Result<()> {
    ws.execute_command(
        "keymap.edit",
        json!({"scope":"session","bindings":entries}),
        Call::user(Source::Menu),
        w,
        cx,
    )
    .into_ready()
    .unwrap()?;
    Ok(())
}

#[test]
#[ignore = "requires Windows GPUI, matching runtime and an Image plugin ZIP"]
fn native_preview_keys_are_scoped_rebindable_and_single_delivery() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path().canonicalize()?;
    let options = native_test::preview_profile(&root)?;
    let path = root.join("photo.png");
    let other = root.join("other.txt");
    image::RgbaImage::from_pixel(240, 200, image::Rgba([80, 20, 16, 255])).save(&path)?;
    std::fs::write(&other, "unchanged")?;
    let original = std::fs::read(&path)?;
    native_test::run_async_visible(
        root,
        options,
        |ws| ws.projects.active_mut().focus_pane(Focus::Editor),
        async move |handle, app| {
            let _dir = dir;
            handle.update(app, |ws, w, cx| {
                ws.open(path.clone(), w, cx);
                ws.sync(w, cx);
            })?;
            wait_for_preview(app, handle, "preview with current labels", |ws| {
                Ok(ws.projects.active().editor.file_surface().is_some_and(|s| {
                    s.raster().is_some()
                        && (s.hint().contains("WASD") || s.hint().contains("w/a/s/d"))
                }))
            })
            .await?;
            let id=handle.update(app,|ws,w,cx|->Result<_> {
            let commands=ws.plugins.registrations.iter().filter(|(_,cmd)|cmd.declaration().preview.is_some())
                .map(|(id,cmd)|(cmd.declaration().id.clone(),id.clone())).collect::<std::collections::BTreeMap<_,_>>();
            if ws.projects.active().editor.file_surface().unwrap().command_provider().is_none() {
                ensure!(commands.is_empty());
                press(ws,"w",w,cx)?;
                ensure!(matches!(events(ws),[Event::Key(key)] if key=="w"));
                bindings(ws,json!([{"keys":"w","when":"host.file_view","unbind":true}]),w,cx)?;
                press(ws,"w",w,cx)?;
                ensure!(events(ws).len()==1);
                return Ok(None);
            }
            ensure!(commands.len()==9,"{:?}",commands);
            let id=&commands["pan-up"];
            let denied=Call::restricted(Origin::User(Source::Palette),["none"]);
            ensure!(ws.execute_command(id,json!({}),denied,w,cx).into_ready().unwrap().is_err());
            ensure!(ws.execute_command(id,json!({"key":"x"}),Call::user(Source::Palette),w,cx).into_ready().unwrap().is_err());
            ensure!(events(ws).is_empty());
            for (raw,local) in [("-","zoom-out"),("=","zoom-in"),("shift-=","zoom-in"),("w","pan-up"),("a","pan-left"),
                ("s","pan-down"),("d","pan-right"),("r","fit"),("o","original"),("c","center")] {
                let before=events(ws).len();
                press(ws,raw,w,cx)?;
                ensure!(matches!(&events(ws)[before..],[Event::Command(action)] if action==local),
                    "expected {raw} => {local}, got {:?}, keys {:?}",events(ws),ws.command_hints().keys(&commands[local],&json!({})));
            }
            ws.execute_command(id,json!({}),Call::user(Source::Palette),w,cx).into_ready().unwrap()?;
            ensure!(matches!(events(ws).last(),Some(Event::Command(action)) if action=="pan-up"),"palette: {:?}",events(ws));
            for origin in [Origin::Macro,Origin::Composite("user.preview".into())] {
                let before=events(ws).len();
                let denied=Call::restricted(origin.clone(),["edit.vim"]);
                ensure!(ws.execute_command(id,json!({}),denied,w,cx).into_ready().unwrap().is_err());
                let allowed=Call::restricted(origin,["read_document"]);
                ws.execute_command(id,json!({}),allowed,w,cx).into_ready().unwrap()?;
                ensure!(matches!(&events(ws)[before..],[Event::Command(action)] if action=="pan-up"));
            }
            let guest=Call::restricted(Origin::Plugin("peer".into()),["read_document","execute_commands","collaborate"]);
            ensure!(ws.execute_command(id,json!({}),guest,w,cx).into_ready().unwrap().is_err());
            for (scope,target) in [("global",id),("project",&commands["pan-left"])] {
                ws.execute_command("keymap.edit",json!({"scope":scope,"bindings":[{"keys":"F10","command":target}]}),
                    Call::user(Source::Menu),w,cx).into_ready().unwrap()?;
            }
            let context=ws.shortcut_context();
            let sequence="F10".parse()?;
            let map=ws.keymap.resolver.map();
            let diagnostics=map.explain(&sequence,&context);
            ensure!(diagnostics.iter().any(|r|r.command==Some(id.as_str())) && diagnostics.iter().any(|r|r.command==Some(commands["pan-left"].as_str())));
            press(ws,"f10",w,cx)?;
            ensure!(matches!(events(ws).last(),Some(Event::Command(action)) if action=="pan-left"));
            for scope in ["project","global"] {
                ws.execute_command("keymap.edit",json!({"scope":scope,"bindings":[]}),Call::user(Source::Menu),w,cx).into_ready().unwrap()?;
                if scope=="project" {
                    press(ws,"f10",w,cx)?;
                    ensure!(matches!(events(ws).last(),Some(Event::Command(action)) if action=="pan-up"), "inherited global binding: {:?}, {:?}",events(ws),ws.command_hints().keys(id,&json!({})));
                }
            }
            let alias=json!({"keys":"F9","command":id,"primary":true});
            let mask=json!({"keys":"w","when":"host.file_view","unbind":true});
            bindings(ws,json!([alias,mask]),w,cx)?;
            let before=events(ws).len();
            press(ws,"w",w,cx)?;
            ensure!(events(ws).len()==before, "old key resurrected");
            press(ws,"f9",w,cx)?;
            ensure!(matches!(&events(ws)[before..],[Event::Command(action)] if action=="pan-up"));
            ensure!(ws.command_hints().primary(id).as_deref()==Some("F9"));
            Ok(Some(id.clone()))
        })??;
            let Some(id) = id else { return Ok(()) };
            wait_for_preview(app, handle, "remapped guest hint", |ws| {
                Ok(ws
                    .projects
                    .active()
                    .editor
                    .file_surface()
                    .is_some_and(|s| s.hint().contains("F9") && !s.hint().contains("w/a/s/d")))
            })
            .await?;
            let (original_pane, previous, namespace) =
                handle.update(app, |ws, w, cx| -> Result<_> {
                    bindings(
                        ws,
                        json!([{"keys":"w","when":"host.file_view","unbind":true}]),
                        w,
                        cx,
                    )?;
                    ensure!(ws.command_hints().primary(&id).is_none());
                    let before = events(ws).len();
                    for key in ["f9", "w"] {
                        press(ws, key, w, cx)?;
                    }
                    ensure!(events(ws).len() == before);
                    bindings(ws, json!([]), w, cx)?;
                    ensure!(ws.command_hints().primary(&id).as_deref() == Some("w"));
                    press(ws, "w", w, cx)?;
                    ensure!(events(ws).len() == before + 1);
                    bindings(ws, json!([{"keys":"F9","command":id}]), w, cx)?;
                    let original_pane = ws.projects.active().active_editor_id();
                    press(ws, "ctrl-w", w, cx)?;
                    press(ws, "v", w, cx)?;
                    ensure!(ws.projects.active().split_count() == 2);
                    let previous = ws.projects.active().active_editor_id();
                    ensure!(previous != original_pane);
                    let original_doc = &ws
                        .projects
                        .active()
                        .editor_by_id(original_pane)
                        .unwrap()
                        .vim()
                        .doc;
                    ensure!(original_doc.opening != ws.projects.active().editor.vim().doc.opening);
                    // A split shares bytes, but its new opening must first be authorized.
                    if ws.command_hints().keys(&id, &json!({})).is_empty() {
                        let before = events(ws).len();
                        press(ws, "f9", w, cx)?;
                        ensure!(events(ws).len() == before);
                        ensure!(
                            ws.execute_command(&id, json!({}), Call::user(Source::Palette), w, cx)
                                .into_ready()
                                .unwrap()
                                .is_err()
                        );
                    }
                    Ok((
                        original_pane,
                        previous,
                        ws.plugins.registrations[&id].key().namespace.clone(),
                    ))
                })??;
            wait_for_preview(app, handle, "split preview authorization", |ws| {
                Ok(ws
                    .command_hints()
                    .keys(&id, &json!({}))
                    .iter()
                    .any(|key| key == "F9"))
            })
            .await?;
            handle.update(app, |ws, w, cx| -> Result<()> {
                let before = ws
                    .projects
                    .active()
                    .editor_by_id(original_pane)
                    .unwrap()
                    .file_surface()
                    .unwrap()
                    .queued()
                    .len();
                press(ws, "f9", w, cx)?;
                ensure!(
                    matches!(events(ws).last(),Some(Event::Command(action)) if action=="pan-up"),
                    "new split: {:?}, {:?}, {:?}",
                    events(ws),
                    ws.command_hints().keys(&id, &json!({})),
                    ws.shortcut_context().focus
                );
                ensure!(
                    ws.projects
                        .active()
                        .editor_by_id(original_pane)
                        .unwrap()
                        .file_surface()
                        .unwrap()
                        .queued()
                        .len()
                        == before
                );
                ws.open(other.clone(), w, cx);
                ws.sync(w, cx);
                ensure!(ws.projects.active().active_editor_id() == previous);
                ensure!(ws.command_hints().primary(&id).is_none());
                ensure!(
                    ws.execute_command(&id, json!({}), Call::user(Source::Palette), w, cx)
                        .into_ready()
                        .unwrap()
                        .is_err()
                );
                press(ws, "f9", w, cx)?;
                ensure!(ws.projects.active().editor.vim().doc.text == "unchanged");
                ensure!(std::fs::read(&path)? == original);
                ensure!(ws.focus_editor_pane(original_pane, w, cx));
                ws.sync(w, cx);
                Ok(())
            })??;
            use nanobug::plugins::session::Action;
            for enabled in [false, true] {
                handle.update(app, |ws, _, _| {
                    ws.plugins
                        .session
                        .as_ref()
                        .unwrap()
                        .send(Action::SetEnabled(namespace.clone(), enabled))
                })??;
                wait_for_preview(app, handle, "preview command lifecycle", |ws| {
                    let live = ws.plugins.registrations.contains_key(&id);
                    let keys = ws.command_hints().keys(&id, &json!({}));
                    Ok(live == enabled && keys.iter().any(|key| key == "F9") == enabled)
                })
                .await?;
                handle.update(app,|ws,w,cx|->Result<()>{
                let status=ws.execute_command(&id,json!({}),Call::user(Source::Palette),w,cx).status();
                ensure!((status==nanobug::commands::Status::Success)==enabled);
                if enabled {
                    let before=events(ws).len();
                    press(ws,"f9",w,cx)?;
                    ensure!(matches!(&events(ws)[before..],[Event::Command(action)] if action=="pan-up"));
                }
                Ok(())
            })??;
            }
            Ok(())
        },
    )
}
