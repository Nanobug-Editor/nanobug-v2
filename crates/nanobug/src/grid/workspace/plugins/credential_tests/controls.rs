//! No plugin session or credential store. Exercise both host-owned states with synthetic text.
use super::*;

fn run(
    test: impl FnOnce(&mut Workspace, &mut Window, &mut Context<Workspace>) -> Result<()> + 'static,
) -> Result<()> {
    run_async(async move |handle, app| handle.update(app, test)?)
}

fn run_async(
    test: impl AsyncFnOnce(WindowHandle<Workspace>, &mut gpui::AsyncApp) -> Result<()> + 'static,
) -> Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path().join("project");
    fs::create_dir_all(&root)?;
    fs::write(root.join("README.md"), "abcd")?;
    let options = Options::take(
        &mut vec![
            "--no-plugins".into(),
            "--plugin-profile".into(),
            temp.path().join("profile").into_os_string(),
        ],
        temp.path(),
    )?;
    native_test::run_async(
        root,
        options,
        |_| {},
        async move |handle, app| {
            native_test::prepare_project_layout(handle, app).await?;
            handle.update(app, |ws, w, cx| -> Result<()> {
                ensure!(ws.plugins.session.is_none());
                ws.plugins.open = true;
                ws.plugins.manager.prompt = Some(Input::new(
                    Prompt::Credential {
                        target: CredentialTarget {
                            namespace: "fixture".into(),
                            slot: "sample".into(),
                            digest: String::new(),
                        },
                        value: Zeroizing::new(String::with_capacity(2048)),
                    },
                    String::new(),
                ));
                ws.sync(w, cx);
                Ok(())
            })??;
            test(handle, app).await
        },
    )
}

#[test]
#[ignore = "uses a native offscreen Windows workspace without a plugin session"]
fn native_protected_credential_hint_is_passive_and_follows_the_review() -> Result<()> {
    use nanobug::i18n;
    run_async(async move |handle, app| {
        let button = handle.update(app, |ws, w, cx| -> Result<_> {
            bind(ws, serde_json::json!([
                {"keys":"F8","modal":"credential","timeout_ms":6500,"command":"credential.confirm"},
                {"keys":"F8 F9","modal":"credential","command":"credential.paste"},
                {"keys":"F8 F10","modal":"credential","command":"credential.move","args":{"to":"next"}},
                {"keys":"F8 F11","modal":"credential","command":"credential.backspace"},
                {"keys":"F8 F12","modal":"credential","command":"plugins.finish_input"}
            ]), w, cx)?;
            ws.replace_text_in_range(None, "甲", w, cx);
            let area = ws.plugin_manager_area();
            let layout = ws.plugin_manager_view().response_buttons(area);
            let button = (0..area.w)
                .find(|x| layout.hit((area.x + x, area.y + 1)) == Some(false))
                .context("missing credential cancellation button")?;
            key(ws, "f8", w, cx)?;
            ensure!(ws.sequence_hint_area().is_none());
            Ok(ws.metrics.at((area.x + button) as f32 + 0.5, area.y as f32 + 1.5))
        })??;
        for input in [true, false] {
            let rows = native_test::response_hint_rows(handle, app).await?;
            ensure!(rows[0].contains("F8") && rows[0].contains("6500"));
            ensure!(rows.iter().any(|r| r.contains("6500")
                && r.contains(i18n::text("plugin_controls.credential_confirm"))));
            ensure!(
                rows.iter().any(|r| r.starts_with("F9")
                    && r.contains(i18n::text("plugin_controls.credential_paste")))
                    == input
            );
            ensure!(
                rows.iter().any(|r| r.starts_with("F11")
                    && r.contains(i18n::text("plugin_controls.credential_backspace")))
                    == input
            );
            ensure!(
                rows.iter().any(|r| r.starts_with("F10")
                    && r.contains(i18n::text("plugin_controls.credential_move")))
                    != input
            );
            ensure!(rows.iter().filter(|row| !row.is_empty()).count() == if input { 4 } else { 3 });
            ensure!(
                !["甲", "•", "fixture", "sample", "F12", "next"]
                    .iter()
                    .any(|s| rows.concat().contains(s))
            );
            let point = handle.update(app, |ws, _, _| -> Result<_> {
                let hint = ws.sequence_hint_area().unwrap();
                let area = ws.plugin_manager_area();
                let entries = ws.plugin_manager_view().entries_area(area);
                ensure!(hint.y >= area.y + entries.y + if input { 0 } else { 3 });
                ensure!(hint.y + hint.h <= area.y + area.h - 2);
                Ok(ws.metrics.at(hint.x as f32 + 3.5, hint.y as f32 + 1.5))
            })??;
            native_test::click_count(handle, app, point, 2)?;
            handle.update(app, |ws, _, _| -> Result<()> {
                ensure!(ws.sequence_hint_area().is_some() && ws.accepts_native_text() == input);
                ensure!(
                    ws.plugins.credential_draft.is_some() != input
                        && !ws.plugins.credential_waiting
                );
                ensure!(ws.plugins.manager.selection == 0);
                Ok(())
            })??;
            if input {
                native_test::click(handle, app, button)?;
                handle.update(app, |ws, w, cx| -> Result<()> {
                    ensure!(
                        ws.sequence_hint_area().is_none() && ws.plugins.credential_draft.is_some()
                    );
                    key(ws, "f8", w, cx)
                })??;
            }
        }
        handle.update(app, |ws, w, cx| -> Result<()> {
            key(ws, "f10", w, cx)?;
            ensure!(ws.sequence_hint_area().is_none() && ws.plugins.manager.selection == 1);
            key(ws, "enter", w, cx)?;
            ensure!(
                ws.accepts_native_text()
                    && ws.plugin_manager_view().plugin_prompt_text(80).1 == "•"
            );
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace without a plugin session"]
fn native_protected_credential_stop_cannot_follow_a_new_job_or_answer_the_review() -> Result<()> {
    run_async(async move |handle, app| {
        let older = handle.update(app, |ws, w, cx| -> Result<_> {
            bind(ws, serde_json::json!([
                {"keys":"F8 F9","modal":"credential","command":"execution.cancel","timeout_ms":6500},
                {"keys":"F8 F10","modal":"credential","command":"credential.cancel"}
            ]), w, cx)?;
            let older = Call::user(Source::Keyboard).cancellation().clone();
            ws.running_shells.push(older.clone());
            ws.replace_text_in_range(None, "甲", w, cx);
            key(ws, "f8", w, cx)?;
            Ok(older)
        })??;
        let rows = native_test::response_hint_rows(handle, app).await?;
        ensure!(rows.concat().contains("F9") && rows.concat().contains("F10"));
        handle.update(app, |ws, w, cx| -> Result<()> {
            // A newer job becomes the stop target before F9 arrives.
            let latest = Call::user(Source::Keyboard).cancellation().clone();
            ws.retire_background_prefix(w, cx);
            ws.running_shells.push(latest.clone());
            ws.sync(w, cx);
            let hint_retired = ws.sequence_hint_area().is_none();
            key(ws, "f9", w, cx)?;
            ensure!(
                !latest.is_cancelled(),
                "the previous prefix stopped the new job"
            );
            ensure!(hint_retired && ws.accepts_native_text());
            // An older completion leaves the current target and its new chord intact.
            key(ws, "f8", w, cx)?;
            ws.running_shells
                .retain(|token| !token.same_request(&older));
            ws.sync(w, cx);
            key(ws, "f9", w, cx)?;
            ensure!(latest.is_cancelled() && !older.is_cancelled());
            ensure!(ws.plugin_manager_view().plugin_prompt_text(80).1 == "•");
            key(ws, "enter", w, cx)?;
            ensure!(ws.plugins.credential_draft.is_some() && !ws.accepts_native_text());

            let reviewing = Call::user(Source::Keyboard).cancellation().clone();
            ws.running_shells.push(reviewing.clone());
            for name in ["f8", "ctrl-break", "f10"] {
                key(ws, name, w, cx)?;
            }
            ensure!(reviewing.is_cancelled() && ws.plugins.credential_draft.is_some());
            for name in ["f8", "f10"] {
                key(ws, name, w, cx)?;
            }
            ensure!(
                ws.accepts_native_text()
                    && ws.plugin_manager_view().plugin_prompt_text(80).1 == "•"
            );
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace without a plugin session"]
fn native_protected_credential_prefix_warnings_stay_on_their_own_page() -> Result<()> {
    use crate::grid::render::MessageLevel;
    use gpui::AppContext as _;
    run_async(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            ws.replace_text_in_range(None, "甲", w, cx);
            bind(ws, serde_json::json!([
                {"keys":"F8 F9","modal":"credential","command":"credential.cancel","timeout_ms":3000},
                {"keys":"F10 F9","modal":"credential","command":"credential.cancel","timeout_ms":30}
            ]), w, cx)
        })??;
        let layout = |ws: &Workspace| {
            let area = ws.plugin_manager_area();
            let view = ws.plugin_manager_view();
            (
                area,
                view.entries_area(area),
                view.caret(area),
                ws.plugins.manager.selection,
            )
        };
        for (input, expired) in [(true, false), (false, true), (true, true), (false, false)] {
            let before = handle.update(app, |ws, w, cx| -> Result<_> {
                ensure!(ws.notification_layers(cx).is_empty());
                ensure!(ws.accepts_native_text() == input);
                let before = layout(ws);
                if expired {
                    key(ws, "f10", w, cx)?;
                } else {
                    key(ws, "f8", w, cx)?;
                    key(ws, "f11", w, cx)?;
                }
                Ok(before)
            })??;
            if expired {
                app.background_executor()
                    .timer(Duration::from_millis(200))
                    .await;
            }
            let panel = handle.update(app, |ws, _, cx| -> Result<_> {
                let message = nanobug::i18n::text(if expired {
                    "shortcut_feedback.expired"
                } else {
                    "shortcut_feedback.invalid"
                });
                ensure!(
                    ws.notifications
                        .latest()
                        .is_some_and(|toast| toast.matches_message(MessageLevel::Warning, message))
                );
                let layers = ws.notification_layers(cx);
                ensure!(
                    layers.len() == 1 && layers[0].1 == before.0,
                    "prefix warning hidden behind credential dialog"
                );
                let bounds = layers[0].0.bounds;
                let viewport = before.0.pixels(ws.metrics);
                ensure!(bounds.top() > viewport.top() && bounds.right() < viewport.right());
                ensure!(bounds.top() <= viewport.top() + gpui::px(ws.metrics.lh + 0.1));
                ensure!(bounds.right() >= viewport.right() - gpui::px(3. * ws.metrics.cw + 0.1));
                Ok(layers[0].0.panel.clone())
            })??;
            app.update_window(handle.into(), |_, w, cx| w.draw(cx).clear(cx))?;
            app.background_executor()
                .timer(Duration::from_millis(210))
                .await;
            app.update_window(handle.into(), |_, w, cx| w.draw(cx).clear(cx))?;
            if input && expired {
                app.background_executor()
                    .timer(Duration::from_millis(2050))
                    .await;
                ensure!(handle.update(app, |ws, _, cx| ws.notification_layers(cx).is_empty())?);
            }
            handle.update(app, |ws, w, cx| -> Result<()> {
                ensure!(panel.read(cx).presented_at().is_some());
                ensure!(ws.accepts_native_text() == input && layout(ws) == before);
                if input {
                    ensure!(ws.plugin_manager_view().plugin_prompt_text(80).1 == "•");
                    key(ws, "enter", w, cx)?;
                } else {
                    ensure!(
                        ws.plugins.credential_draft.is_some() && !ws.plugins.credential_waiting
                    );
                    if expired {
                        key(ws, "escape", w, cx)?;
                    } else {
                        click_review(ws, 2, 2, w, cx);
                        ensure!(!ws.plugins.protects_input());
                    }
                }
                ensure!(
                    ws.notification_layers(cx).is_empty(),
                    "warning outlived its page"
                );
                Ok(())
            })??;
        }
        Ok(())
    })
}

fn bind(
    ws: &mut Workspace,
    bindings: serde_json::Value,
    w: &mut Window,
    cx: &mut Context<Workspace>,
) -> Result<()> {
    ws.execute_command(
        "keymap.edit",
        serde_json::json!({"scope":"session","bindings":bindings}),
        Call::user(Source::Menu),
        w,
        cx,
    )
    .into_ready()
    .unwrap()?;
    Ok(())
}

fn held(
    ws: &mut Workspace,
    name: &'static str,
    w: &mut Window,
    cx: &mut Context<Workspace>,
) -> Result<()> {
    ws.key_down(
        &KeyDownEvent {
            keystroke: Keystroke::parse(name)?,
            is_held: true,
            prefer_character_input: false,
        },
        w,
        cx,
    );
    Ok(())
}

#[test]
#[ignore = "uses a native offscreen Windows workspace and private clipboard without a plugin session"]
fn native_protected_credential_edit_sequences_never_submit_or_capture_text() -> Result<()> {
    run(|ws, w, cx| {
        let masked = |ws: &Workspace| ws.plugin_manager_view().plugin_prompt_text(80).1;
        ensure!(ws.accepts_native_text() && ws.shortcut_modal() == Some("credential"));
        cx.write_to_clipboard(gpui::ClipboardItem::new_string("甲".into()));
        key(ws, "ctrl-v", w, cx)?;
        ensure!(masked(ws) == "•");
        bind(
            ws,
            serde_json::json!([
                {"keys":"Ctrl+v","modal":"credential","unbind":true},
                {"keys":"Backspace","modal":"credential","unbind":true},
                {"keys":"F8 F9","modal":"credential","when":"text","command":"credential.paste"},
                {"keys":"F8 F10","modal":"credential","command":"credential.backspace"},
                {"keys":"F8 x","modal":"credential","text":true,"command":"credential.paste"},
                {"keys":"F7","modal":"credential","command":"plugins.finish_input"}
            ]),
            w,
            cx,
        )?;
        let hints = rendered_row(ws, ws.plugin_manager_area().h - 2, cx);
        ensure!(hints.contains("F8 F9") && hints.contains("F8 F10") && !hints.contains("F8 x"));
        for name in ["ctrl-v", "backspace", "f7", "f8"] {
            key(ws, name, w, cx)?;
        }
        held(ws, "f8", w, cx)?;
        key(ws, "f9", w, cx)?;
        held(ws, "f9", w, cx)?;
        ensure!(
            masked(ws) == "••",
            "F8 F9 must paste just once into the masked field"
        );
        for name in ["f8", "f10"] {
            key(ws, name, w, cx)?;
        }
        ensure!(masked(ws) == "•");
        for name in ["f8", "x", "f9", "f8"] {
            key(ws, name, w, cx)?;
        }
        ws.replace_and_mark_text_in_range(None, "zhong", Some(5..5), w, cx);
        for name in ["f9", "enter", "escape"] {
            key(ws, name, w, cx)?;
        }
        ensure!(ws.marked_text_range(w, cx) == Some(0..5));
        ensure!(ws.text_for_range(0..5, &mut None, w, cx).is_none());
        ws.replace_text_in_range(None, "中", w, cx);
        key(ws, "f9", w, cx)?;
        ensure!(masked(ws) == "••" && ws.accepts_native_text());
        for id in ["credential.paste", "credential.backspace"] {
            let grants = [id, "clipboard.read"];
            for caller in [
                Call::user(Source::Keyboard),
                Call::user(Source::Pointer),
                Call::plugin("fixture", grants),
                Call::restricted(Origin::Macro, grants),
                Call::user(Source::Menu).child(Origin::Composite("fixture".into()), grants),
            ] {
                let attempt = ws.execute_command(id, serde_json::json!({}), caller, w, cx);
                ensure!(
                    attempt.status() == Status::Denied,
                    "forged {id} reached the active field"
                );
            }
        }
        key(ws, "f8", w, cx)?;
        bind(ws, serde_json::json!([]), w, cx)?;
        key(ws, "f9", w, cx)?;
        ensure!(masked(ws) == "••");
        key(ws, "backspace", w, cx)?;
        held(ws, "backspace", w, cx)?;
        ensure!(masked(ws).is_empty() && ws.accepts_native_text());
        Ok(())
    })
}

fn rendered_row(ws: &Workspace, row: usize, cx: &mut Context<Workspace>) -> String {
    let (frame, _) = ws
        .plugin_manager_view()
        .manager_frame(ws.plugin_manager_area());
    ws.plugin_panel()
        .update(cx, |panel, cx| panel.set(frame, cx));
    ws.plugin_panel().read(cx).row_labels(row).concat()
}

fn reject_delegates(ws: &mut Workspace, w: &mut Window, cx: &mut Context<Workspace>) -> Result<()> {
    for (id, args) in [
        ("credential.confirm", serde_json::json!({})),
        ("credential.cancel", serde_json::json!({})),
        ("credential.move", serde_json::json!({"to":"last"})),
        ("credential.select", serde_json::json!({"index":2})),
        ("plugins.update_credential", serde_json::json!({})),
    ] {
        let grants = [id, "execute_commands", "plugins.update_credential"];
        for caller in [
            Call::user(Source::Keyboard),
            Call::user(Source::Pointer),
            Call::plugin("fixture", grants),
            Call::plugin("fixture", grants).child(Origin::User(Source::Menu), grants),
            Call::background(grants),
            Call::restricted(Origin::Macro, grants),
            Call::user(Source::Menu).macro_playback(),
            Call::user(Source::Menu).child(Origin::Composite("fixture".into()), grants),
            Call::user(Source::Menu).child(Origin::Plugin("fixture".into()), grants),
        ] {
            let attempt = ws.execute_command(id, args.clone(), caller, w, cx);
            ensure!(
                attempt.status() == Status::Denied,
                "delegation reached {id}"
            );
        }
        if id != "plugins.update_credential" {
            let attempt = ws.execute_command(id, args, Call::user(Source::Menu), w, cx);
            ensure!(attempt.status() == Status::Denied);
        }
    }
    Ok(())
}

#[test]
#[ignore = "uses a native offscreen Windows workspace without a plugin session"]
fn native_protected_credential_answers_require_real_input_and_keep_the_review() -> Result<()> {
    run(|ws, w, cx| {
        ws.replace_text_in_range(None, "甲", w, cx);
        bind(
            ws,
            serde_json::json!([
                {"keys":"Enter","modal":"credential","unbind":true},
                {"keys":"Escape","modal":"credential","unbind":true}
            ]),
            w,
            cx,
        )?;
        key(ws, "enter", w, cx)?;
        ensure!(
            ws.accepts_native_text(),
            "unbound Enter must leave the input open"
        );
        key(ws, "escape", w, cx)?;
        ensure!(ws.plugins.credential_draft.is_none());
        ensure!(ws.plugin_manager_view().presentation.keys.prompt == [None, None]);
        let row = rendered_row(ws, 1, cx);
        ensure!(!row.contains("Enter") && !row.contains("Esc"));
        let trusted = ws.execute_command(
            "plugins.update_credential",
            serde_json::json!({}),
            Call::user(Source::Menu),
            w,
            cx,
        );
        ensure!(trusted.status() == Status::Unavailable);
        reject_delegates(ws, w, cx)?;
        ensure!(ws.accepts_native_text() && ws.plugins.credential_draft.is_none());
        let area = ws.plugin_manager_area();
        let layout = ws.plugin_manager_view().response_buttons(area);
        let button = (0..area.w)
            .find(|x| layout.hit((area.x + x, area.y + 1)) == Some(false))
            .context("missing pointer recovery")?;
        ws.mouse_down(
            &gpui::MouseDownEvent {
                button: gpui::MouseButton::Left,
                position: ws
                    .metrics
                    .at((area.x + button) as f32 + 0.5, area.y as f32 + 1.5),
                click_count: 1,
                ..Default::default()
            },
            w,
            cx,
        );
        ensure!(ws.plugins.credential_draft.is_some() && !ws.accepts_native_text());
        key(ws, "escape", w, cx)?;
        reject_delegates(ws, w, cx)?;
        ensure!(
            ws.plugins.credential_draft.is_some()
                && !ws.plugins.credential_waiting
                && ws.plugins.manager.selection == 0
        );
        bind(
            ws,
            serde_json::json!([
                {"keys":"Enter","modal":"credential","unbind":true},
                {"keys":"Escape","modal":"credential","unbind":true},
                {"keys":"j","modal":"credential","unbind":true},
                {"keys":"F8 F9","modal":"credential","command":"credential.confirm"},
                {"keys":"F10","modal":"credential","command":"credential.cancel"},
                {"keys":"F11","modal":"credential","text":false,"command":"credential.move","args":{"to":"next"}}
            ]),
            w,
            cx,
        )?;
        for name in ["j", "enter", "escape"] {
            key(ws, name, w, cx)?;
        }
        ensure!(ws.plugins.manager.selection == 0 && !ws.accepts_native_text());
        for name in ["f8", "f9"] {
            key(ws, name, w, cx)?;
        }
        ensure!(ws.plugins.credential_draft.is_some() && !ws.plugins.credential_waiting);
        ensure!(
            ws.notifications
                .latest()
                .is_some_and(|toast| toast.matches_message(
                    crate::grid::render::MessageLevel::Warning,
                    nanobug::i18n::text("command_prompt.credential_denied"),
                ))
                && ws
                    .notification_layers(cx)
                    .first()
                    .is_some_and(|(_, viewport)| *viewport == area),
            "the rejected save must warn in its credential review"
        );
        for name in ["f11", "f8", "f9"] {
            key(ws, name, w, cx)?;
        }
        ensure!(
            ws.accepts_native_text() && ws.plugin_manager_view().plugin_prompt_text(80).1 == "•"
        );
        ensure!(
            ws.notification_layer(cx).is_none(),
            "the credential field inherited the review's rejected-save warning"
        );
        ensure!(
            ws.plugin_manager_view().presentation.keys.prompt
                == [Some("F8 F9".into()), Some("F10".into())]
        );
        let row = rendered_row(ws, 1, cx);
        ensure!(row.contains("F8 F9") && row.contains("F10"));
        for name in ["f8", "f9"] {
            key(ws, name, w, cx)?;
        }
        held(ws, "f9", w, cx)?;
        ensure!(ws.plugins.credential_draft.is_some() && !ws.plugins.credential_waiting);
        key(ws, "f10", w, cx)?;
        ensure!(ws.accepts_native_text());
        key(ws, "f10", w, cx)?;
        ensure!(ws.plugins.credential_draft.is_some());
        bind(ws, serde_json::json!([]), w, cx)?;
        for name in ["q", "escape", "end", "enter"] {
            key(ws, name, w, cx)?;
        }
        ensure!(!ws.plugins.protects_input() && ws.plugins.credential_draft.is_none());
        Ok(())
    })
}

fn click_review(
    ws: &mut Workspace,
    row: usize,
    clicks: usize,
    w: &mut Window,
    cx: &mut Context<Workspace>,
) {
    let area = ws.plugin_manager_area();
    let entries = ws.plugin_manager_view().entries_area(area);
    ws.mouse_down(
        &gpui::MouseDownEvent {
            button: gpui::MouseButton::Left,
            position: ws.metrics.at(
                (area.x + entries.x) as f32 + 0.5,
                (area.y + entries.y + row) as f32 + 0.5,
            ),
            click_count: clicks,
            ..Default::default()
        },
        w,
        cx,
    );
}

#[test]
#[ignore = "uses a native offscreen Windows workspace without a plugin session"]
fn native_protected_credential_wheel_selects_without_activating_the_review() -> Result<()> {
    run(|ws, w, cx| {
        bind(
            ws,
            serde_json::json!([
                {"keys":"F8 F9","modal":"credential","command":"credential.confirm"}
            ]),
            w,
            cx,
        )?;
        ws.replace_text_in_range(None, "甲", w, cx);
        key(ws, "enter", w, cx)?;
        let area = ws.plugin_manager_area();
        let entries = ws.plugin_manager_view().entries_area(area);
        let position = ws.metrics.at(
            (area.x + entries.x) as f32 + 0.5,
            (area.y + entries.y) as f32 + 0.5,
        );
        let focus = ws.projects.active().focus;
        let editor = ws.projects.active().editor.buffer().scroll.y().target();
        key(ws, "f8", w, cx)?;
        for (rows, selection) in [(0.5, 0), (0.5, 1), (64., 2), (1., 2), (-1., 1), (-64., 0)] {
            ws.scroll(
                &gpui::ScrollEvent {
                    position,
                    delta: gpui::ScrollDelta::Lines(gpui::point(0., -rows)),
                    ..Default::default()
                },
                w,
                cx,
            );
            ensure!(ws.plugins.manager.selection == selection);
            ensure!(ws.plugins.credential_draft.is_some() && !ws.plugins.credential_waiting);
            ensure!(ws.projects.active().focus == focus);
            ensure!(ws.projects.active().editor.buffer().scroll.y().target() == editor);
            if selection == 1 {
                key(ws, "f9", w, cx)?;
                ensure!(
                    ws.plugins.credential_draft.is_some(),
                    "stale keys activated the new row"
                );
            }
        }
        click_review(ws, 2, 1, w, cx);
        ensure!(ws.plugins.manager.selection == 2 && ws.plugins.credential_draft.is_some());
        click_review(ws, 1, 2, w, cx);
        ensure!(
            ws.accepts_native_text() && ws.plugin_manager_view().plugin_prompt_text(80).1 == "•"
        );
        Ok(())
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace without a plugin session"]
fn native_protected_credential_prefix_cannot_confirm_an_unseen_review_row() -> Result<()> {
    run(|ws, w, cx| {
        ws.replace_text_in_range(None, "甲", w, cx);
        bind(
            ws,
            serde_json::json!([
                {"keys":"F8","modal":"credential","timeout_ms":10,"command":"credential.move","args":{"to":"last"}},
                {"keys":"F8 F9","modal":"credential","command":"credential.confirm"},
                {"keys":"F10","modal":"credential","command":"credential.cancel"},
                {"keys":"F11","modal":"credential","command":"credential.move","args":{"to":"next"}}
            ]),
            w,
            cx,
        )?;
        key(ws, "f8", w, cx)?;
        ensure!(ws.prepare_plugin_close(CloseTarget::Tab, w, cx));
        ensure!(ws.plugins.credential_close == Some(CloseTarget::Tab));
        key(ws, "f9", w, cx)?;
        let hints = ws.plugin_manager_view().presentation.keys.footer;
        ensure!(
            hints.iter().any(|(_, label)| label == "F8 F9")
                && hints.iter().any(|(_, label)| label == "F10")
                && hints.iter().any(|(_, label)| label.contains("F11"))
        );
        let footer = rendered_row(ws, ws.plugin_manager_area().h - 2, cx);
        ensure!(
            footer.contains("F8 F9") && footer.contains("F10") && footer.contains("F11"),
            "the visible credential review has no current shortcuts"
        );
        key(ws, "f8", w, cx)?;
        click_review(ws, 1, 1, w, cx);
        ensure!(ws.plugins.manager.selection == 1);
        key(ws, "f9", w, cx)?;
        ensure!(ws.plugins.credential_draft.is_some() && !ws.accepts_native_text());
        click_review(ws, 1, 2, w, cx);
        ensure!(ws.accepts_native_text() && ws.plugins.credential_close.is_none());
        for name in ["f8", "f9", "f11"] {
            key(ws, name, w, cx)?;
        }
        held(ws, "f11", w, cx)?;
        ensure!(ws.plugins.manager.selection == 2);
        key(ws, "home", w, cx)?;
        ensure!(ws.plugins.manager.selection == 0);
        key(ws, "f8", w, cx)?;
        // The next native key is already queued when the shorter move becomes due.
        std::thread::sleep(Duration::from_millis(20));
        key(ws, "enter", w, cx)?;
        ensure!(
            ws.plugins.manager.selection == 2 && ws.plugins.credential_draft.is_some(),
            "late Enter acted on a choice that was not yet visible"
        );
        click_review(ws, 2, 2, w, cx);
        ensure!(!ws.plugins.protects_input());
        Ok(())
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace and private clipboard without a plugin session"]
fn native_protected_credential_input_and_review_are_absent_from_a_macro() -> Result<()> {
    use nanobug::vim::MacroInput;
    run(|ws, w, cx| {
        let field = ws.plugins.manager.prompt.take();
        ws.plugins.open = false;
        ws.sync(w, cx);
        for name in ["q", "a", "l"] {
            key(ws, name, w, cx)?;
        }
        ensure!(ws.projects.active().editor.register().is_recording_macro());
        ws.plugins.open = true;
        ws.plugins.manager.prompt = field;
        ws.sync(w, cx);
        let marker = "SYNTHETIC_TEST_INPUT";
        cx.write_to_clipboard(gpui::ClipboardItem::new_string(marker.into()));
        key(ws, "q", w, cx)?;
        ws.replace_text_in_range(None, "q", w, cx);
        key(ws, "ctrl-v", w, cx)?;
        ensure!(ws.plugin_manager_view().plugin_prompt_text(80).1 == "•".repeat(1 + marker.len()));
        ensure!(
            ws.keymap.recording_keys.is_empty()
                && !format!("{:?}", ws.shortcut_context()).contains(marker)
        );
        let attempt = ws.execute_command(
            "credential.confirm",
            serde_json::json!({"value":marker}),
            Call::user(Source::Menu),
            w,
            cx,
        );
        let error = attempt.into_ready().unwrap().unwrap_err();
        ensure!(!format!("{error:?}").contains(marker) && ws.accepts_native_text());
        key(ws, "enter", w, cx)?;
        key(ws, "j", w, cx)?;
        click_review(ws, 2, 2, w, cx);
        ensure!(!ws.plugins.protects_input());
        ws.plugins.open = false;
        ws.sync(w, cx);
        for name in ["h", "q"] {
            key(ws, name, w, cx)?;
        }
        let editor = &mut ws.projects.active_mut().editor;
        let mut frame = editor
            .take_macro_frame(Some('a'))
            .context("lost editor recording")?;
        for expected in ["l", "h"] {
            ensure!(
                matches!(editor.next_macro_input(&mut frame), Some(MacroInput::Key(name, _)) if name == expected)
            );
        }
        ensure!(frame.finished());
        Ok(())
    })
}
