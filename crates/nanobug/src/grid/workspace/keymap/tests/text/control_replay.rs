//! Borrowed toolbar keys remain distinct from the editor's own bindings.
use super::super::{fields::session_keys, macros::keys, *};

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_cancelled_control_keys_keep_their_context_until_rebound() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            let parent = json!({"keys":"j j", "mode":"insert", "command":"buffer.pin"});
            let control = json!({"keys":"k l", "modal":"sequence", "text":true,
                                 "command":"sequence.cancel"});
            let key = json!({"keys":"k", "mode":"insert", "command":"text.commit",
                             "args":{"text":"!"}});
            let both = json!({"keys":"j k", "mode":"insert", "command":"buffer.pin"});
            let original = json!([parent, control, key]);
            session_keys(ws, original.clone(), w, cx)?;
            keys(ws, w, cx, "q a i j k escape q")?;
            ensure!(ws.projects.active().editor.vim().doc.text == "jkabcd");
            for (map, expected, pinned) in [
                (original, "jkabcd", false),
                (json!([parent, key]), "j!abcd", false),
                (json!([parent, control, key, both]), "abcd", true),
            ] {
                keys(ws, w, cx, "u 0")?;
                session_keys(ws, map, w, cx)?;
                keys(ws, w, cx, "shift-2 a")?;
                let editor = &ws.projects.active().editor;
                ensure!(
                    editor.vim().doc.text == expected && editor.buffer().pinned() == pinned,
                    "expected {expected:?}, got {:?}, pinned {}",
                    editor.vim().doc.text,
                    editor.buffer().pinned()
                );
            }
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_failed_control_never_joins_its_suffix_to_a_field_shortcut() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            let parent = json!({"keys":"j j", "mode":"insert", "command":"buffer.pin"});
            let control = json!({"keys":"k l", "modal":"sequence", "text":true,
                                 "command":"sequence.cancel"});
            let x = json!({"keys":"x", "mode":"insert", "command":"text.commit",
                           "args":{"text":"!"}});
            let suffix = json!({"keys":"k x", "mode":"insert", "command":"buffer.pin",
                                "args":{"pinned":true}});
            let continuation = json!({"keys":"j x", "mode":"insert", "command":"buffer.pin"});
            for map in [
                json!([parent, control, suffix, x]),
                json!([parent, control, suffix, x, continuation]),
            ] {
                session_keys(ws, map.clone(), w, cx)?;
                keys(ws, w, cx, "q a i j k x escape q")?;
                for stage in ["live", "playback"] {
                    if stage == "playback" {
                        keys(ws, w, cx, "shift-2 a")?;
                    }
                    let editor = &ws.projects.active().editor;
                    ensure!(
                        editor.vim().doc.text == "jk!abcd" && !editor.buffer().pinned(),
                        "{stage} got {:?}, pinned {}, map {map}",
                        editor.vim().doc.text,
                        editor.buffer().pinned()
                    );
                    keys(ws, w, cx, "u 0")?;
                }
            }
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_sequence_command_replays_the_actual_key_after_committing_its_parent() -> Result<()> {
    use nanobug::commands::{Origin, Status};
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            let parent = json!({"keys":"j j", "mode":"insert", "command":"buffer.pin"});
            let control = json!({"keys":"k", "modal":"sequence", "text":true,
                                 "command":"buffer.pin", "args":{"pinned":true}});
            session_keys(ws, json!([parent, control]), w, cx)?;
            keys(ws, w, cx, "q a i j k escape l q")?;
            for stage in ["live", "playback"] {
                if stage == "playback" {
                    keys(ws, w, cx, "shift-2 a")?;
                }
                let editor = &ws.projects.active().editor;
                ensure!(
                    editor.vim().doc.text == "jabcd"
                        && editor.buffer().pinned()
                        && editor.vim().doc.cursor == 1,
                    "{stage} got {:?}, pinned {}",
                    editor.vim().doc.text,
                    editor.buffer().pinned()
                );
                ws.execute_command(
                    "buffer.pin",
                    json!({"pinned":false}),
                    Call::user(Source::Menu),
                    w,
                    cx,
                )
                .into_ready()
                .unwrap()?;
                keys(ws, w, cx, "u 0")?;
            }
            for (grants, expected) in [
                (["edit.vim", "buffer.pin"], "abcd"),
                (["edit.vim", "edit.input"], "jabcd"),
            ] {
                let job = ws.execute_command(
                    "vim.macro.play",
                    json!({"register":"a"}),
                    Call::restricted(Origin::User(Source::Keyboard), grants),
                    w,
                    cx,
                );
                let editor = &ws.projects.active().editor;
                ensure!(
                    job.status() == Status::Denied
                        && !editor.buffer().pinned()
                        && editor.vim().doc.text == expected
                        && editor.vim().doc.cursor == 0
                        && editor.vim().mode == nanobug::vim::Mode::Normal,
                    "restricted {grants:?} got {:?}, {:?}, pinned {}, {:?}",
                    job.status(),
                    editor.vim().doc.text,
                    editor.buffer().pinned(),
                    editor.vim().mode
                );
                if expected != "abcd" {
                    keys(ws, w, cx, "u 0")?;
                }
            }
            let changed = json!({"keys":"k", "modal":"sequence", "text":true,
                                 "command":"text.commit", "args":{"text":"!"}});
            session_keys(ws, json!([parent, changed]), w, cx)?;
            keys(ws, w, cx, "shift-2 a")?;
            let editor = &ws.projects.active().editor;
            ensure!(!editor.buffer().pinned() && editor.vim().doc.text == "j!abcd");
            keys(ws, w, cx, "u")?;
            ensure!(ws.projects.active().editor.vim().doc.text == "abcd");
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_sequence_short_and_long_commands_record_their_full_physical_chord() -> Result<()> {
    use std::time::{Duration, Instant};
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            let original = json!([
                {"keys":"j", "mode":"insert", "command":"buffer.pin", "timeout_ms":4000},
                {"keys":"j j", "mode":"insert", "command":"buffer.pin"},
                {"keys":"k", "modal":"sequence", "text":true, "command":"text.commit",
                 "args":{"text":"!"}, "timeout_ms":100},
                {"keys":"k l", "modal":"sequence", "text":true, "command":"text.commit",
                 "args":{"text":"+"}},
                {"keys":"F8 k F9", "modal":"sequence", "text":true, "command":"text.commit",
                 "args":{"text":"#"}}
            ]);
            for (chord, expected) in [("k l", "j+abcd"), ("k", "j!abcd"), ("f8 k f9", "j#abcd")] {
                session_keys(ws, original.clone(), w, cx)?;
                keys(ws, w, cx, "q a i j")?;
                keys(ws, w, cx, chord)?;
                if chord == "k" {
                    let due = ws.registered_hint().unwrap().deadline.unwrap();
                    ensure!(due > Instant::now() + Duration::from_millis(200));
                    std::thread::sleep(Duration::from_millis(120));
                }
                for stage in ["escape q", "u 0 shift-2 a"] {
                    keys(ws, w, cx, stage)?;
                    let editor = &ws.projects.active().editor;
                    ensure!(
                        editor.vim().doc.text == expected && !editor.buffer().pinned(),
                        "{chord}, {stage} expected {expected:?}, got {:?}, pinned {}",
                        editor.vim().doc.text,
                        editor.buffer().pinned()
                    );
                }
                keys(ws, w, cx, "u 0")?;
                let outer = format!("j {chord}");
                let mut changed = vec![json!({"keys":outer, "mode":"insert",
                    "command":"text.commit", "args":{"text":"="}})];
                if chord == "k" {
                    changed.push(json!({"keys":"j k y", "mode":"insert",
                        "command":"buffer.pin","timeout_ms":4000}));
                }
                session_keys(ws, json!(changed), w, cx)?;
                keys(ws, w, cx, "shift-2 a")?;
                let editor = &ws.projects.active().editor;
                ensure!(
                    editor.vim().doc.text == "=abcd" && !editor.buffer().pinned(),
                    "{chord} changed to {outer} expected =abcd, got {:?}, pinned {}",
                    editor.vim().doc.text,
                    editor.buffer().pinned()
                );
                keys(ws, w, cx, "u 0")?;
            }
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_outer_timeout_preserves_control_layout_text_and_literal_commits() -> Result<()> {
    use gpui::EntityInputHandler;
    use std::time::{Duration, Instant};
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            let map = json!([
                {"keys":"j j", "mode":"insert", "command":"buffer.pin", "timeout_ms":150},
                {"keys":"k l", "modal":"sequence", "text":true,
                 "command":"sequence.cancel", "timeout_ms":4000},
                {"keys":"k", "mode":"insert", "command":"text.commit", "args":{"text":"!"}}
            ]);
            session_keys(ws, map, w, cx)?;
            keys(ws, w, cx, "q a i j")?;
            ws.key_down(
                &KeyDownEvent {
                    keystroke: Keystroke {
                        key: "k".into(),
                        key_char: Some("β".into()),
                        ..Default::default()
                    },
                    is_held: false,
                    prefer_character_input: false,
                },
                w,
                cx,
            );
            let due = ws.registered_hint().unwrap().deadline.unwrap();
            ensure!(Instant::now() < due);
            std::thread::sleep(
                due.saturating_duration_since(Instant::now()) + Duration::from_millis(1),
            );
            ws.expire_sequence_deadlines(w, cx);
            ws.replace_text_in_range(None, "jk", w, cx);
            for stage in ["escape q", "u 0 shift-2 a"] {
                keys(ws, w, cx, stage)?;
                let editor = &ws.projects.active().editor;
                ensure!(
                    editor.vim().doc.text == "jβjkabcd" && !editor.buffer().pinned(),
                    "{stage} got {:?}, pinned {}",
                    editor.vim().doc.text,
                    editor.buffer().pinned()
                );
            }
            keys(ws, w, cx, "u 0")?;
            session_keys(
                ws,
                json!([
                    {"keys":"j k", "mode":"insert", "command":"text.commit","args":{"text":"="}},
                    {"keys":"j k y", "mode":"insert", "command":"buffer.pin"}
                ]),
                w,
                cx,
            )?;
            keys(ws, w, cx, "shift-2 a")?;
            let editor = &ws.projects.active().editor;
            ensure!(editor.vim().doc.text == "=jkabcd" && !editor.buffer().pinned());
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_clicked_sequence_keeps_shadowed_keys_without_blocking_new_field_chords() -> Result<()> {
    run_key_test(async move |handle, app| {
        let parent = json!({"keys":"<Leader> F12", "mode":"insert", "command":"buffer.pin",
                            "args":{"pinned":true}, "timeout_ms":4000});
        let group = json!({"keys":"<Leader> b F12", "mode":"insert", "command":"buffer.pin",
                           "args":{"pinned":true}, "timeout_ms":4000});
        let control = json!({"keys":"k m l", "modal":"sequence", "mode":"leader", "text":true,
                             "command":"sequence.cancel", "timeout_ms":4000});
        let single = json!({"keys":"k", "mode":"insert", "command":"text.commit",
                            "args":{"text":"!"}});
        let chord = json!({"keys":"k m", "mode":"insert", "command":"text.commit",
                           "args":{"text":"+"}});
        for (click, cancel, prefix, had_chord) in [
            ("F12", false, "", false),
            ("b", true, " ", false),
            ("F12", false, "", true),
            ("b", true, " ", true),
        ] {
            let original = if had_chord {
                json!([parent, group, control, single, chord])
            } else {
                json!([parent, group, control, single])
            };
            handle.update(app, |ws, w, cx| -> Result<()> {
                session_keys(ws, original.clone(), w, cx)?;
                keys(ws, w, cx, "q a i space k m")
            })??;
            native_test::click_hint_row(handle, app, click, cancel).await?;
            handle.update(app, |ws, w, cx| -> Result<()> {
                keys(ws, w, cx, "escape q")?;
                for (stage, expected, map) in [
                    ("live", "km", None),
                    ("same", "km", Some(original.clone())),
                    (
                        "with chord",
                        if had_chord { "km" } else { "+" },
                        Some(json!([parent, group, control, single, chord])),
                    ),
                    (
                        "no toolbar",
                        "+",
                        Some(json!([parent, group, single, chord])),
                    ),
                    (
                        "removed control",
                        "!m",
                        Some(json!([parent, group, single])),
                    ),
                ] {
                    if let Some(map) = map {
                        session_keys(ws, map, w, cx)?;
                        keys(ws, w, cx, "shift-2 a")?;
                    }
                    let editor = &ws.projects.active().editor;
                    let expected = format!("{prefix}{expected}abcd");
                    ensure!(
                        editor.vim().doc.text == expected && editor.buffer().pinned() != cancel,
                        "{click}, {stage} expected {expected:?}, got {:?}, pinned {}",
                        editor.vim().doc.text,
                        editor.buffer().pinned()
                    );
                    ws.execute_command(
                        "buffer.pin",
                        json!({"pinned":false}),
                        Call::user(Source::Menu),
                        w,
                        cx,
                    )
                    .into_ready()
                    .unwrap()?;
                    keys(ws, w, cx, "u 0")?;
                }
                Ok(())
            })??;
        }
        Ok(())
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_abandoned_control_cannot_claim_a_later_gesture_on_replay() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            let parent = json!({"keys":"j j", "mode":"insert", "command":"buffer.pin"});
            let mask = json!({"keys":"Escape", "modal":"sequence", "unbind":true});
            let pending = json!({"keys":"k l", "modal":"sequence", "text":true,
                                 "command":"sequence.cancel"});
            let action = json!({"keys":"l", "modal":"sequence", "text":true,
                                "command":"text.commit", "args":{"text":"+"}});
            session_keys(ws, json!([parent, mask, pending, action]), w, cx)?;
            keys(ws, w, cx, "q a i j k escape l")?;
            for stage in ["escape q", "u 0 shift-2 a"] {
                keys(ws, w, cx, stage)?;
                let editor = &ws.projects.active().editor;
                ensure!(
                    editor.vim().doc.text == "jk+abcd" && !editor.buffer().pinned(),
                    "{stage} got {:?}, pinned {}",
                    editor.vim().doc.text,
                    editor.buffer().pinned()
                );
            }
            keys(ws, w, cx, "u 0")?;
            session_keys(
                ws,
                json!([parent, pending, action,
                    {"keys":"j k", "mode":"insert", "command":"text.commit", "args":{"text":"="}},
                    {"keys":"l", "mode":"insert", "command":"text.commit", "args":{"text":"*"}}
                ]),
                w,
                cx,
            )?;
            keys(ws, w, cx, "shift-2 a")?;
            let editor = &ws.projects.active().editor;
            ensure!(editor.vim().doc.text == "=*abcd" && !editor.buffer().pinned());
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_control_command_in_a_clicked_group_replays_its_public_choice_once() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            session_keys(
                ws,
                json!([
                    {"keys":"<Leader> b F12", "mode":"insert",
                     "command":"buffer.pin", "timeout_ms":4000},
                    {"keys":"k l", "modal":"sequence", "text":true, "command":"text.commit",
                     "args":{"text":"+"}, "timeout_ms":4000}
                ]),
                w,
                cx,
            )?;
            keys(ws, w, cx, "q a i space")
        })??;
        native_test::click_hint_row(handle, app, "b", true).await?;
        handle.update(app, |ws, w, cx| -> Result<()> {
            keys(ws, w, cx, "k l escape q")?;
            for stage in ["live", "playback", "removed"] {
                if stage == "removed" {
                    session_keys(ws, json!([]), w, cx)?;
                }
                if stage != "live" {
                    keys(ws, w, cx, "shift-2 a")?;
                }
                let editor = &ws.projects.active().editor;
                ensure!(
                    editor.vim().doc.text == " +abcd" && !editor.buffer().pinned(),
                    "{stage} got {:?}, pinned {}",
                    editor.vim().doc.text,
                    editor.buffer().pinned()
                );
                keys(ws, w, cx, "u 0")?;
                ensure!(ws.projects.active().editor.vim().doc.text == "abcd");
            }
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_sequence_rebound_command_waits_for_a_fresh_answer_and_honors_cancel() -> Result<()> {
    use nanobug::commands::Status;
    run_key_test(async move |handle, app| {
        let cancelled = handle.update(app, |ws, w, cx| -> Result<_> {
            let parent = json!({"keys":"j j", "mode":"insert", "command":"buffer.pin"});
            session_keys(
                ws,
                json!([parent, {
                    "keys":"k", "modal":"sequence", "text":true,
                    "command":"text.commit", "args":{"text":"+"}
                }]),
                w,
                cx,
            )?;
            keys(ws, w, cx, "q a i j k escape x q")?;
            ensure!(ws.projects.active().editor.vim().doc.text == "jabcd");
            keys(ws, w, cx, "u u 0")?;
            ensure!(ws.projects.active().editor.vim().doc.text == "abcd");
            session_keys(
                ws,
                json!([parent, {
                    "keys":"k", "modal":"sequence", "text":true,
                    "command":"edit.replace_selection"
                }]),
                w,
                cx,
            )?;
            let job = ws.execute_command(
                "vim.macro.play",
                json!({"register":"a"}),
                Call::user(Source::Menu),
                w,
                cx,
            );
            ensure!(
                job.status() == Status::Running && ws.command_prompt.is_some(),
                "rebound command did not wait: {:?}",
                job.status()
            );
            ensure!(ws.projects.active().editor.vim().doc.text == "jabcd");
            keys(ws, w, cx, "escape")?;
            Ok(job)
        })??;
        ensure!(cancelled.wait_guarded().await.unwrap_err().status == Status::Cancelled);
        handle.update(app, |ws, w, cx| -> Result<()> {
            ensure!(ws.projects.active().editor.vim().doc.text == "jabcd");
            keys(ws, w, cx, "u")?;
            ensure!(ws.projects.active().editor.vim().doc.text == "abcd");
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_clicked_control_keeps_a_shadowed_single_key_after_a_field_mismatch() -> Result<()> {
    run_key_test(async move |handle, app| {
        let parent = json!({"keys":"<Leader> F12", "mode":"insert", "command":"buffer.pin",
                            "args":{"pinned":true}, "timeout_ms":4000});
        let pending = json!({"keys":"k x", "mode":"insert", "command":"buffer.pin"});
        let single = json!({"keys":"m", "mode":"insert", "command":"text.commit",
                            "args":{"text":"!"}});
        for (gesture, expected, mask) in [
            ("k m", "kmabcd", false),
            ("k m", "kmabcd", true),
            ("k m n", "kmnabcd", false),
        ] {
            let tail = gesture == "k m n";
            let control = json!({"keys":format!("{gesture} l"),"modal":"sequence", "mode":"leader",
                                 "text":true,"command":"sequence.cancel", "timeout_ms":4000});
            let masked = json!([parent, control, pending, single,
                {"keys":"k m", "mode":"insert", "unbind":true}
            ]);
            let original = if mask {
                masked.clone()
            } else if tail {
                json!([parent, control, pending, single,
                    {"keys":"m y", "mode":"insert", "command":"buffer.pin"}
                ])
            } else {
                json!([parent, control, pending, single])
            };
            handle.update(app, |ws, w, cx| -> Result<()> {
                session_keys(ws, original.clone(), w, cx)?;
                keys(ws, w, cx, "q a i space")?;
                keys(ws, w, cx, gesture)
            })??;
            native_test::click_hint_row(handle, app, "F12", false).await?;
            handle.update(app, |ws, w, cx| -> Result<()> {
                keys(ws, w, cx, "escape q")?;
                let with_chord = |keys: &str| {
                    Some(json!([parent, control, pending, single, {
                        "keys":keys, "mode":"insert", "command":"text.commit", "args":{"text":"+"}
                    }]))
                };
                let removed = json!([parent, pending, single]);
                for (stage, expected, map) in [
                    ("live", expected, None),
                    ("same", expected, None),
                    ("reload", expected, Some(original.clone())),
                    ("unbound", expected, Some(masked)),
                    (
                        "longer",
                        if tail { "+abcd" } else { expected },
                        with_chord("k m n"),
                    ),
                    (
                        "retry",
                        if tail { "k+abcd" } else { expected },
                        with_chord("m n"),
                    ),
                    (
                        "new chord",
                        if tail { "+nabcd" } else { "+abcd" },
                        with_chord("k m"),
                    ),
                    (
                        "removed control",
                        if tail { "k!nabcd" } else { "k!abcd" },
                        Some(removed),
                    ),
                ] {
                    if let Some(map) = map {
                        session_keys(ws, map, w, cx)?;
                    }
                    if stage != "live" {
                        keys(ws, w, cx, "shift-2 a")?;
                    }
                    let editor = &ws.projects.active().editor;
                    ensure!(
                        editor.vim().doc.text == expected && editor.buffer().pinned(),
                        "{gesture}, {stage} expected {expected:?}, got {:?}, pinned {}",
                        editor.vim().doc.text,
                        editor.buffer().pinned()
                    );
                    ws.execute_command(
                        "buffer.pin",
                        json!({"pinned":false}),
                        Call::user(Source::Menu),
                        w,
                        cx,
                    )
                    .into_ready()
                    .unwrap()?;
                    keys(ws, w, cx, "u 0")?;
                }
                Ok(())
            })??;
        }
        Ok(())
    })
}
