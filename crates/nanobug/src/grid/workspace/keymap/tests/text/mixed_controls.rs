//! Recording incomplete hint controls that have both physical keys and text.
mod boundaries;
mod counts;
mod grammar;
mod once_actions;

use super::super::{fields::session_keys, macros::keys, *};
use serde_json::Value;

fn control(keys: &str) -> Value {
    json!({"keys":keys, "modal":"sequence", "text":true,
           "command":"sequence.cancel", "timeout_ms":4000})
}

fn insert(keys: &str, text: &str) -> Value {
    json!({"keys":keys, "mode":"insert", "command":"text.commit",
           "args":{"text":text}, "timeout_ms":4000})
}

fn hint_action() -> Value {
    json!({"keys":"m", "modal":"sequence", "text":true,
           "command":"text.commit", "args":{"text":"+"}})
}

fn masked_escape() -> Value {
    json!({"keys":"Escape", "modal":"sequence", "unbind":true})
}

fn parent() -> Value {
    json!({"keys":"j j", "mode":"insert", "command":"buffer.pin", "timeout_ms":4000})
}

fn check_edit(
    ws: &mut Workspace,
    w: &mut Window,
    cx: &mut Context<Workspace>,
    stage: impl std::fmt::Display,
    expected: &str,
    pinned: bool,
) -> Result<()> {
    let editor = &ws.projects.active().editor;
    ensure!(
        editor.vim().doc.text == expected
            && editor.buffer().pinned() == pinned
            && editor.vim().mode == nanobug::vim::Mode::Normal,
        "{stage} expected {expected:?}, pinned {pinned}, got {:?}, pinned {}, {:?}",
        editor.vim().doc.text,
        editor.buffer().pinned(),
        editor.vim().mode
    );
    if pinned {
        ws.execute_command(
            "buffer.pin",
            json!({"pinned":false}),
            Call::user(Source::Menu),
            w,
            cx,
        )
        .into_ready()
        .unwrap()?;
    }
    keys(ws, w, cx, "u 0")?;
    ensure!(
        ws.projects.active().editor.vim().doc.text == "abcd",
        "{stage} undo"
    );
    Ok(())
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_cancelled_mixed_control_does_not_form_a_printable_shortcut() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            let parent =
                json!({"keys":"j j", "mode":"insert", "command":"buffer.pin", "timeout_ms":4000});
            let control = json!({"keys":"k F9 m l", "modal":"sequence", "text":true,
                                 "command":"sequence.cancel", "timeout_ms":4000});
            let conflict = json!({"keys":"k m", "modal":"sequence", "text":true,
                                  "command":"text.commit", "args":{"text":"+"}, "timeout_ms":4000});
            let original = json!([parent, control, conflict]);
            let single = json!({"keys":"F9", "mode":"insert", "command":"buffer.pin"});
            let both = json!({"keys":"j k F9 m", "mode":"insert", "command":"text.commit",
                              "args":{"text":"="}});
            let mask = json!({"keys":"j k F9", "mode":"insert", "unbind":true});
            let other = json!({"keys":"j k z", "mode":"insert", "command":"buffer.pin"});
            for (stage, map, expected) in [
                ("live", original.clone(), "jkmabcd"),
                ("same", original, "jkmabcd"),
                ("longer", json!([control, both, single]), "=abcd"),
                ("removed", json!([parent, single]), "jkmabcd"),
                ("masked", json!([parent, other, mask, single]), "jkmabcd"),
            ] {
                session_keys(ws, map, w, cx)?;
                keys(
                    ws,
                    w,
                    cx,
                    if stage == "live" {
                        "q a i j k f9 m escape q"
                    } else {
                        "shift-2 a"
                    },
                )?;
                check_edit(ws, w, cx, stage, expected, false)?;
            }
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_returning_from_a_clicked_group_starts_a_fresh_control() -> Result<()> {
    run_key_test(async move |handle, app| {
        let parent = json!({"keys":"<Leader> b F12", "mode":"insert",
                            "command":"buffer.pin", "timeout_ms":4000});
        let prior = json!({"keys":"k m", "modal":"sequence", "text":true,
                           "command":"text.commit", "args":{"text":"!"}, "timeout_ms":4000});
        for (next, expected) in [
            (
                json!({"keys":"m", "modal":"sequence", "text":true,
                    "command":"text.commit", "args":{"text":"+"}}),
                " k+abcd",
            ),
            (
                json!({"keys":"m n", "modal":"sequence", "text":true,
                    "command":"sequence.cancel", "timeout_ms":4000}),
                " kmabcd",
            ),
        ] {
            handle.update(app, |ws, w, cx| -> Result<()> {
                session_keys(ws, json!([parent, prior, next]), w, cx)?;
                keys(ws, w, cx, "q a i space k")
            })??;
            native_test::click_hint_row(handle, app, "b", true).await?;
            handle.update(app, |ws, w, cx| -> Result<()> {
                for stage in ["backspace m escape q", "shift-2 a"] {
                    keys(ws, w, cx, stage)?;
                    check_edit(ws, w, cx, stage, expected, false)?;
                }
                Ok(())
            })??;
        }
        Ok(())
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_clicking_a_command_does_not_join_cancelled_control_prefixes() -> Result<()> {
    run_key_test(async move |handle, app| {
        let original = json!([
            {"keys":"<Leader> F12", "mode":"insert", "command":"buffer.pin",
             "args":{"pinned":true}, "timeout_ms":4000},
            {"keys":"k m", "mode":"insert", "command":"text.commit", "args":{"text":"+"}},
            {"keys":"k l", "modal":"sequence", "text":true,
             "command":"sequence.cancel", "timeout_ms":4000},
            {"keys":"m n", "modal":"sequence", "text":true,
             "command":"sequence.cancel", "timeout_ms":4000},
            {"keys":"Escape", "modal":"sequence", "unbind":true},
            {"keys":"k F9 m l", "modal":"sequence", "text":true,
             "command":"sequence.cancel", "timeout_ms":4000},
            {"keys":"k F8 m l", "modal":"sequence", "text":true,
             "command":"sequence.cancel", "timeout_ms":4000},
            {"keys":"k F8", "mode":"insert", "command":"text.commit", "args":{"text":"!"}},
            {"keys":"F9", "mode":"insert", "command":"text.commit", "args":{"text":"?"}}
        ]);
        for (gesture, rebound) in [
            ("k escape m", "kmabcd"),
            ("k f9 m", "=abcd"),
            ("k f8 m", "kmabcd"),
        ] {
            handle.update(app, |ws, w, cx| -> Result<()> {
                session_keys(ws, original.clone(), w, cx)?;
                keys(ws, w, cx, "q a i space")?;
                keys(ws, w, cx, gesture)
            })??;
            native_test::click_hint_row(handle, app, "F12", false).await?;
            handle.update(app, |ws, w, cx| -> Result<()> {
                for (stage, expected) in [("live", "kmabcd"), ("same", "kmabcd"), ("new", rebound)] {
                    if stage == "new" {
                        session_keys(ws, json!([
                            {"keys":"k F9 m", "mode":"insert", "command":"text.commit", "args":{"text":"="}},
                            {"keys":"k m", "mode":"insert", "command":"text.commit", "args":{"text":"+"}},
                            {"keys":"F8", "mode":"insert", "command":"text.commit", "args":{"text":"?"}}
                        ]), w, cx)?;
                    }
                    keys(ws, w, cx, if stage == "live" { "escape q" } else { "shift-2 a" })?;
                    check_edit(ws, w, cx, format_args!("{gesture}, {stage}"), expected, true)?;
                }
                Ok(())
            })??;
        }
        Ok(())
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_mixed_control_replay_keeps_the_release_before_the_next_action() -> Result<()> {
    use gpui::EntityInputHandler;
    use std::time::Duration;
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            for (gesture, finish, expected) in [
                ("k f8 m", "escape", "jkmabcd"),
                ("k escape m", "escape", "jkmabcd"),
                ("k f8 f9 m", "mismatch", "jkm!abcd"),
                ("k f9 m", "commit", "jkm甲abcd"),
                ("k f9 m", "child", "jkmabcd"),
                ("k f9 m", "parent", "km#abcd"),
                ("k f9", "child", "jkabcd"),
            ] {
                let outer = if finish == "parent" { 150 } else { 4000 };
                let inner = if finish == "child" { 150 } else { 4000 };
                session_keys(ws, json!([
                    {"keys":"j", "mode":"insert", "command":"text.commit", "args":{"text":"#"}, "timeout_ms":outer},
                    {"keys":"j j", "mode":"insert", "command":"buffer.pin", "timeout_ms":outer},
                    {"keys":format!("{gesture} l"), "modal":"sequence", "text":true,
                     "command":"sequence.cancel", "timeout_ms":inner},
                    {"keys":"k m", "modal":"sequence", "text":true,
                     "command":"text.commit", "args":{"text":"!"}, "timeout_ms":inner},
                    {"keys":"x", "mode":"insert", "command":"text.commit", "args":{"text":"!"}},
                    {"keys":"F8", "mode":"insert", "command":"buffer.pin"},
                    {"keys":"F9", "mode":"insert", "command":"buffer.pin"}
                ]), w, cx)?;
                keys(ws, w, cx, "q a i j")?;
                keys(ws, w, cx, gesture)?;
                ensure!(ws.projects.active().editor.vim().doc.text == "abcd");
                match finish {
                    "mismatch" => keys(ws, w, cx, "x")?,
                    "commit" => ws.replace_text_in_range(None, "甲", w, cx),
                    "parent" | "child" => {
                        std::thread::sleep(Duration::from_millis(180));
                        ws.expire_sequence_deadlines(w, cx);
                        ensure!(ws.projects.active().editor.vim().doc.text == expected, "{gesture} {finish} deadline");
                    }
                    _ => {}
                }
                for stage in ["escape q", "shift-2 a"] {
                    keys(ws, w, cx, stage)?;
                    check_edit(ws, w, cx, format_args!("{gesture}, {finish}, {stage}"), expected, false)?;
                }
            }
            // The last gesture ended on a physical F9. Its deadline now
            // resolves the explicit field chord that really claimed it.
            session_keys(ws, json!([
                {"keys":"j k F9", "mode":"insert", "command":"text.commit", "args":{"text":"="}},
                {"keys":"j k F9 m", "mode":"insert", "command":"buffer.pin"}
            ]), w, cx)?;
            keys(ws, w, cx, "shift-2 a")?;
            let editor = &ws.projects.active().editor;
            ensure!(editor.vim().doc.text == "=abcd" && !editor.buffer().pinned());
            keys(ws, w, cx, "u")?;
            ensure!(ws.projects.active().editor.vim().doc.text == "abcd");
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_selected_group_keeps_controls_and_intervening_text_in_order() -> Result<()> {
    use std::time::{Duration, Instant};
    run_key_test(async move |handle, app| {
        let bindings = json!([
            {"keys":"<Leader> b", "mode":"insert", "command":"buffer.pin",
             "args":{"pinned":true}, "timeout_ms":900},
            {"keys":"<Leader> b F12", "mode":"insert", "command":"buffer.pin",
             "args":{"pinned":true}, "timeout_ms":4000},
            {"keys":"<Leader> b 1 F12", "mode":"insert", "command":"buffer.pin", "timeout_ms":4000},
            {"keys":"k F9 m l", "modal":"sequence","text":true,
             "command":"sequence.cancel","timeout_ms":4000},
            {"keys":"n y", "modal":"sequence","text":true,
             "command":"sequence.cancel","timeout_ms":4000},
            {"keys":"m n","mode":"insert","command":"text.commit","args":{"text":"+"}},
            {"keys":"k m","mode":"insert","command":"text.commit","args":{"text":"!"}},
            {"keys":"Escape","modal":"sequence","unbind":true},
            {"keys":"F10","modal":"sequence","command":"sequence.cancel"}
        ]);
        for (tail, expected, rebound, pinned) in [
            ("n escape f10", " kmnabcd", " =~abcd", false),
            ("1 n escape f10", " km1nabcd", " =1~abcd", false),
            ("n escape f12", "kmnabcd", "=~abcd", true),
            ("n", "kmnabcd", "=~abcd", true),
        ] {
            handle.update(app, |ws, w, cx| -> Result<()> {
                session_keys(ws, bindings.clone(), w, cx)?;
                keys(ws, w, cx, "q a i space k f9 m")
            })??;
            native_test::click_hint_row(handle, app, "b", true).await?;
            handle.update(app, |ws, w, cx| -> Result<()> {
                keys(ws, w, cx, tail)?;
                if tail == "n" {
                    let deadline = ws.registered_hint().unwrap().deadline.unwrap();
                    std::thread::sleep(deadline.saturating_duration_since(Instant::now()) + Duration::from_millis(1));
                    ws.expire_sequence_deadlines(w, cx);
                }
                for (stage, text) in [("live", expected), ("same", expected), ("new", rebound)] {
                    if stage == "new" {
                        session_keys(ws, json!([
                            {"keys":"k F9 m", "mode":"insert", "command":"text.commit", "args":{"text":"="}},
                            {"keys":"n", "mode":"insert", "command":"text.commit", "args":{"text":"~"}}
                        ]), w, cx)?;
                    }
                    keys(ws, w, cx, if stage == "live" { "escape q" } else { "shift-2 a" })?;
                    check_edit(ws, w, cx, format_args!("{tail}, {stage}"), text, pinned)?;
                }
                Ok(())
            })??;
        }
        Ok(())
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_back_keeps_child_text_out_of_an_unrelated_parent_shortcut() -> Result<()> {
    run_key_test(async move |handle, app| {
        let group = json!({"keys":"<Leader> b F12", "mode":"insert", "command":"buffer.pin", "timeout_ms":4000});
        let parent = json!({"keys":"<Leader> k", "mode":"insert", "command":"buffer.pin", "args":{"pinned":true}});
        let control = json!({"keys":"k F9 m", "modal":"sequence", "text":true, "command":"sequence.cancel", "timeout_ms":4000});
        let plus = json!({"keys":"m", "modal":"sequence", "text":true, "command":"text.commit", "args":{"text":"+"}});
        let longer = json!({"keys":"<Leader> k F9", "mode":"insert", "command":"text.commit", "args":{"text":"="}});
        let complete = json!({"keys":"<Leader> k F9 m", "mode":"insert", "command":"buffer.pin"});
        let mask = json!({"keys":"<Leader> k", "mode":"insert", "unbind":true});
        for (prior, original) in [
            ("short", json!([group, parent, control, plus])),
            ("none", json!([group, control, plus])),
            ("long", json!([group, longer, complete, control, plus])),
        ] {
            handle.update(app, |ws, w, cx| -> Result<()> {
                session_keys(ws, original.clone(), w, cx)?;
                keys(ws, w, cx, "q a i space")
            })??;
            native_test::click_hint_row(handle, app, "b", true).await?;
            native_test::wait_for_hint(handle, app).await?;
            let back = handle.update(app, |ws, w, cx| -> Result<_> {
                keys(ws, w, cx, "k f9")?;
                let area = ws.sequence_hint_area().unwrap();
                Ok(ws.metrics.at(
                    (area.x + area.w * 3 / 4) as f32 + 0.5,
                    (area.y + area.h - 2) as f32 + 0.5,
                ))
            })??;
            native_test::click(handle, app, back)?;
            handle.update(app, |ws, w, cx| -> Result<()> {
                keys(ws, w, cx, "m escape q")?;
                check_edit(ws, w, cx, "live", " k+abcd", false)?;
                for (stage, map, expected, pinned) in [
                    ("same", original, " k+abcd", false),
                    (
                        "mask",
                        json!([group, mask, control, plus]),
                        " k+abcd",
                        false,
                    ),
                    (
                        "removed control",
                        json!([group, parent, plus]),
                        "mabcd",
                        true,
                    ),
                    (
                        "new parent",
                        json!([group, parent, control, plus]),
                        if prior == "short" { " k+abcd" } else { "mabcd" },
                        prior != "short",
                    ),
                    (
                        "longer",
                        json!([group, longer, control, plus]),
                        if prior == "long" { " k+abcd" } else { "=mabcd" },
                        false,
                    ),
                ] {
                    session_keys(ws, map, w, cx)?;
                    keys(ws, w, cx, "shift-2 a")?;
                    check_edit(
                        ws,
                        w,
                        cx,
                        format_args!("{stage} prior={prior}"),
                        expected,
                        pinned,
                    )?;
                }
                Ok(())
            })??;
        }
        Ok(())
    })
}
