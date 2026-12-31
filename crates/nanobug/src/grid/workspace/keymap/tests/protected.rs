//! Native answers, isolated from macro playback, diagnostics and ordinary user commands.
mod caret;
mod interrupt;
mod notice;

use super::{fields::session_keys, *};
use gpui::EntityInputHandler;
use nanobug::commands::Status;

fn register_review(ws: &mut Workspace) -> Result<()> {
    use nanobug::commands::{Definition, Execution, Parameter, Risk, TargetKind, Type};
    use std::sync::Arc;
    Arc::make_mut(&mut ws.command_registry).register_named::<serde_json::Value, ()>(
        "example.review",
        Definition::new("Review", TargetKind::Document)
            .parameter(Parameter::new("details", Type::String))
            .risk(Risk::High)
            .confirm_each_time(),
        |_, _, _| Ok(()),
        |_, _, _, _| Execution::success(()),
    )?;
    Ok(())
}

fn prompt_buttons(ws: &Workspace, cx: &Context<Workspace>) -> String {
    let row = ws.command_prompt_area().unwrap().h - 2;
    ws.popup_panel
        .read(cx)
        .row_labels(row)
        .into_iter()
        .collect()
}

fn visible_prompt(ws: &Workspace, cx: &Context<Workspace>) -> String {
    let area = ws.command_prompt_area().unwrap();
    (0..area.h)
        .flat_map(|row| ws.popup_panel.read(cx).row_labels(row))
        .collect()
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_protected_prompt_shows_a_read_only_hint_beside_the_live_question() -> Result<()> {
    use nanobug::i18n;
    run_key_test(async move |handle, app| {
        let (job, dialog, before) = handle.update(app, |ws, w, cx| -> Result<_> {
            session_keys(ws, json!([
                {"keys":"F8","modal":"command_prompt","command":"prompt.confirm","timeout_ms":6500},
                {"keys":"F8 F9","modal":"command_prompt","command":"prompt.paste"},
                {"keys":"F8 F10","modal":"command_prompt","command":"buffer.pin"},
                {"keys":"F8 Ctrl+c","modal":"command_prompt","command":"prompt.cancel"},
                {"keys":"F8 x","modal":"command_prompt","command":"prompt.cancel"},
                {"keys":"F8 F11","modal":"command_prompt","command":"prompt.next_page"},
                {"keys":"F8 F12","modal":"command_prompt","command":"execution.cancel"}
            ]), w, cx)?;
            let job = ws.execute_command(
                "edit.replace_selection", json!({}), Call::user(Source::Palette), w, cx,
            );
            ws.replace_text_in_range(None, "示例", w, cx);
            let before = visible_prompt(ws, cx);
            key(ws, "f8", false, w, cx)?;
            ensure!(ws.sequence_hint_area().is_none(), "hint opened before the delay");
            ensure!(job.status() == Status::Running && before.contains("示例"));
            Ok((job, ws.command_prompt_area().unwrap(), before))
        })??;
        let rows = native_test::response_hint_rows(handle, app).await?;
        let delay = i18n::format("shortcut_feedback.timeout", &[("ms", &6500)]);
        ensure!(rows[0].contains("F8") && rows[0].contains(&delay));
        ensure!(rows.iter().any(|r| r.starts_with(&delay) && r.contains(i18n::text("commands.prompt_confirm"))));
        ensure!(
            rows.iter()
                .any(|r| r.starts_with("F9") && r.contains(i18n::text("commands.prompt_paste")))
        );
        ensure!(rows.iter().filter(|r| !r.is_empty()).count() == 3);
        ensure!(!rows.concat().contains("示例"));
        let position = handle.update(app, |ws, _, cx| -> Result<_> {
            let hint = ws.sequence_hint_area().unwrap();
            ensure!(
                hint.pixels(ws.metrics)
                    .intersect(&dialog.pixels(ws.metrics))
                    .is_empty(),
                "hint covers the prompt"
            );
            ensure!(ws.command_prompt_area() == Some(dialog) && visible_prompt(ws, cx) == before);
            ensure!(ws.accepts_native_text() && job.status() == Status::Running);
            Ok(ws.metrics.at((hint.x + 3) as f32, hint.y as f32 + 1.5))
        })??;
        native_test::click(handle, app, position)?;
        handle.update(app, |ws, w, cx| -> Result<()> {
            ensure!(ws.sequence_hint_area().is_some() && visible_prompt(ws, cx) == before);
            ensure!(ws.accepts_native_text() && job.status() == Status::Running);
            key(ws, "escape", false, w, cx)?;
            ensure!(ws.sequence_hint_area().is_none() && job.status() == Status::Running);
            key(ws, "enter", false, w, cx)?;
            ensure!(job.status() == Status::Success);
            ensure!(ws.projects.active().editor.vim().doc.text == "示例abcd");
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_protected_hint_wraps_continuations_without_paging_the_question() -> Result<()> {
    run_key_test(async move |handle, app| {
        let job = handle.update(app, |ws, w, cx| -> Result<_> {
            let bindings = (1..=12)
                .map(|n| {
                    json!({
                        "keys":format!("F8 F{n}"),"modal":"command_prompt",
                        "command":"prompt.cancel","timeout_ms":6500
                    })
                })
                .collect::<Vec<_>>();
            session_keys(ws, json!(bindings), w, cx)?;
            let job = ws.execute_command(
                "edit.replace_selection",
                json!({}),
                Call::user(Source::Palette),
                w,
                cx,
            );
            key(ws, "f8", false, w, cx)?;
            Ok(job)
        })??;
        let rows = native_test::response_hint_rows(handle, app).await?;
        let shown = rows
            .concat()
            .matches(nanobug::i18n::text("commands.prompt_cancel"))
            .count();
        ensure!(
            shown == 12,
            "only {shown} continuations visible with room for columns"
        );
        handle.update(app, |ws, w, cx| -> Result<()> {
            let hint = ws.sequence_hint_area().unwrap().pixels(ws.metrics);
            let dialog = ws.command_prompt_area().unwrap().pixels(ws.metrics);
            ensure!(hint.intersect(&dialog).is_empty() && ws.accepts_native_text());
            key(ws, "f12", false, w, cx)?;
            ensure!(ws.sequence_hint_area().is_none() && job.status() == Status::Cancelled);
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_protected_hint_drops_old_deadlines_on_preedit_and_rebinding() -> Result<()> {
    use std::time::{Duration, Instant};
    run_key_test(async move |handle, app| {
        let keys = json!([
            {"keys":"F8","modal":"command_prompt","command":"prompt.confirm","timeout_ms":1000},
            {"keys":"F8 F9","modal":"command_prompt","command":"prompt.cancel"}
        ]);
        let job = handle.update(app, |ws, w, cx| -> Result<_> {
            session_keys(ws, keys.clone(), w, cx)?;
            let job = ws.execute_command(
                "edit.replace_selection",
                json!({}),
                Call::user(Source::Palette),
                w,
                cx,
            );
            ws.replace_text_in_range(None, "甲", w, cx);
            key(ws, "f8", false, w, cx)?;
            Ok(job)
        })??;
        native_test::wait_for_hint(handle, app).await?;
        handle.update(app, |ws, w, cx| -> Result<()> {
            ws.replace_and_mark_text_in_range(None, "zhong", Some(5..5), w, cx);
            ensure!(ws.sequence_hint_area().is_none() && ws.has_active_composition());
            ws.replace_text_in_range(None, "中", w, cx);
            ensure!(ws.sequence_hint_area().is_none() && ws.accepts_native_text());
            key(ws, "f8", false, w, cx)?;
            ensure!(ws.sequence_hint_area().is_none());
            Ok(())
        })??;
        native_test::wait_for_hint(handle, app).await?;
        handle.update(app, |ws, w, cx| -> Result<()> {
            session_keys(ws, json!([]), w, cx)?;
            ensure!(ws.sequence_hint_area().is_none());
            Ok(())
        })??;
        app.background_executor()
            .timer(Duration::from_millis(1100))
            .await;
        handle.update(app, |ws, w, cx| -> Result<()> {
            ensure!(job.status() == Status::Running && ws.accepts_native_text());
            ensure!(ws.sequence_hint_area().is_none() && visible_prompt(ws, cx).contains("甲中"));
            session_keys(ws, keys, w, cx)?;
            key(ws, "f8", false, w, cx)?;
            Ok(())
        })??;
        native_test::wait_for_hint(handle, app).await?;
        let limit = Instant::now() + Duration::from_secs(4);
        while job.status() == Status::Running {
            ensure!(
                Instant::now() < limit,
                "the active short binding did not expire"
            );
            app.background_executor()
                .timer(Duration::from_millis(12))
                .await;
        }
        handle.update(app, |ws, _, _| -> Result<()> {
            ensure!(job.status() == Status::Success && !ws.modal_open());
            ensure!(ws.sequence_hint_area().is_none());
            ensure!(ws.projects.active().editor.vim().doc.text == "甲中abcd");
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_protected_review_hint_follows_the_visible_page_and_drops_on_focus_loss() -> Result<()> {
    use nanobug::i18n;
    run_key_test(async move |handle, app| {
        let job = handle.update(app, |ws, w, cx| -> Result<_> {
            register_review(ws)?;
            session_keys(ws, json!([
                {"keys":"F8","modal":"command_prompt","command":"prompt.confirm","timeout_ms":6500},
                {"keys":"F8 F9","modal":"command_prompt","command":"prompt.next_page"},
                {"keys":"F8 F10","modal":"command_prompt","command":"prompt.previous_page"},
                {"keys":"F8 F11","modal":"command_prompt","command":"prompt.cancel"},
                {"keys":"F8 F12","modal":"command_prompt","command":"prompt.paste"}
            ]), w, cx)?;
            let job = ws.execute_command(
                "example.review", json!({"details":"REVIEW_SAMPLE".repeat(50)}),
                Call::user(Source::Palette), w, cx,
            );
            key(ws, "f8", false, w, cx)?;
            Ok(job)
        })??;
        let first = native_test::response_hint_rows(handle, app).await?;
        ensure!(first.iter().any(|r| r.starts_with("F9") && r.contains(i18n::text("commands.prompt_next_page"))));
        ensure!(
            first
                .iter()
                .any(|r| r.starts_with("F11") && r.contains(i18n::text("commands.prompt_cancel")))
        );
        ensure!(first.iter().filter(|row| !row.is_empty()).count() == 3);
        ensure!(!first.concat().contains("REVIEW_SAMPLE"));
        handle.update(app, |ws, w, cx| -> Result<()> {
            key(ws, "f9", false, w, cx)?;
            ensure!(ws.sequence_hint_area().is_none() && job.status() == Status::Running);
            ensure!(!ws.accepts_native_text() && prompt_buttons(ws, cx).contains("F8 F10"));
            key(ws, "f8", false, w, cx)?;
            Ok(())
        })??;
        let last = native_test::response_hint_rows(handle, app).await?;
        ensure!(last.iter().any(
            |r| r.starts_with("F10") && r.contains(i18n::text("commands.prompt_previous_page"))
        ));
        ensure!(
            last.iter()
                .any(|r| r.contains("6500") && r.contains(i18n::text("commands.prompt_confirm")))
        );
        ensure!(!last.concat().contains("F9") && !last.concat().contains("REVIEW_SAMPLE"));
        handle.update(app, |ws, w, cx| -> Result<()> {
            ws.projects.active_mut().focus_pane(Focus::Manager);
            ws.sync(w, cx);
            ensure!(ws.sequence_hint_area().is_none() && job.status() == Status::Cancelled);
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_protected_prompt_warning_leaves_with_the_question() -> Result<()> {
    use crate::grid::render::MessageLevel;
    use gpui::AppContext as _;
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            register_review(ws)?;
            session_keys(ws, json!([
                {"keys":"F8 F9","modal":"command_prompt","command":"prompt.cancel","timeout_ms":3000}
            ]), w, cx)
        })??;
        for input in [true, false] {
            let (job, before, panel) =
                handle.update(app, |ws, w, cx| -> Result<_> {
                    let (id, args) = if input {
                        ("edit.replace_selection", json!({}))
                    } else {
                        ("example.review", json!({"details":"a".repeat(660)}))
                    };
                    let job = ws.execute_command(id, args, Call::user(Source::Palette), w, cx);
                    let before = visible_prompt(ws, cx);
                    key(ws, "f8", false, w, cx)?;
                    key(ws, "f11", false, w, cx)?;
                    let layers = ws.notification_layers(cx);
                    ensure!(
                        layers.len() == 1
                            && ws.notifications.latest().is_some_and(|toast| toast
                                .matches_message(
                                    MessageLevel::Warning,
                                    nanobug::i18n::text("shortcut_feedback.invalid")
                                ))
                    );
                    Ok((job, before, layers[0].0.panel.clone()))
                })??;
            app.update_window(handle.into(), |_, w, cx| w.draw(cx).clear(cx))?;
            app.background_executor()
                .timer(std::time::Duration::from_millis(220))
                .await;
            app.update_window(handle.into(), |_, w, cx| w.draw(cx).clear(cx))?;
            handle.update(app, |ws, w, cx| -> Result<()> {
                ensure!(panel.read(cx).presented_at().is_some());
                ensure!(visible_prompt(ws, cx) == before && ws.accepts_native_text() == input);
                if !input {
                    key(ws, "pagedown", false, w, cx)?;
                    ensure!(visible_prompt(ws, cx) != before);
                    ensure!(
                        ws.notification_layers(cx).is_empty(),
                        "warning followed the review page"
                    );
                }
                key(ws, "escape", false, w, cx)?;
                ensure!(job.status() == Status::Cancelled && !ws.modal_open());
                ensure!(
                    ws.notification_layers(cx).is_empty(),
                    "warning followed the prompt back to the editor"
                );
                Ok(())
            })??;
        }
        Ok(())
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_protected_prompt_interrupts_leave_unrelated_jobs_running() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            register_review(ws)?;
            for name in ["ctrl-c", "ctrl-break"] {
                let background = background_job(ws);
                for (id, args) in [
                    ("edit.replace_selection", json!({})),
                    ("example.review", json!({"details":"review"})),
                ] {
                    let job = ws.execute_command(id, args, Call::user(Source::Palette), w, cx);
                    ensure!(job.status() == Status::Running && ws.command_prompt.is_some());
                    key(ws, name, false, w, cx)?;
                    ensure!(
                        !background.is_cancelled(),
                        "{name} cancelled an unrelated job"
                    );
                    ensure!(job.status() == Status::Cancelled && !ws.modal_open());
                    ensure!(ws.projects.active().editor.vim().doc.text == "abcd");
                }
                key(ws, name, true, w, cx)?;
                ensure!(!background.is_cancelled());
                key(ws, name, false, w, cx)?;
                ensure!(background.is_cancelled());
            }
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_protected_prompt_buttons_never_offer_reserved_interrupts() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            let ask = |ws: &mut Workspace, w: &mut Window, cx: &mut Context<Workspace>| {
                ws.execute_command(
                    "edit.replace_selection",
                    json!({}),
                    Call::user(Source::Palette),
                    w,
                    cx,
                )
            };
            for (binding, interrupt) in [("Ctrl+c", "ctrl-c"), ("Ctrl+Break", "ctrl-break")] {
                session_keys(
                    ws,
                    json!([
                        {"keys":binding,"modal":"command_prompt","command":"prompt.confirm","primary":true},
                        {"keys":format!("F8 {binding}"),"modal":"command_prompt","command":"prompt.cancel","primary":true},
                        {"keys":"F8 F9","modal":"command_prompt","command":"prompt.confirm"},
                        {"keys":"F10","modal":"command_prompt","command":"prompt.cancel"},
                        {"keys":"Enter","modal":"command_prompt","unbind":true},
                        {"keys":"Escape","modal":"command_prompt","unbind":true}
                    ]),
                    w,
                    cx,
                )?;
                for prefix in [false, true] {
                    let job = ask(ws, w, cx);
                    ws.replace_text_in_range(None, "示", w, cx);
                    let buttons = prompt_buttons(ws, cx);
                    if prefix {
                        key(ws, "f8", false, w, cx)?;
                    }
                    key(ws, interrupt, false, w, cx)?;
                    ensure!(job.status() == Status::Cancelled && !ws.modal_open());
                    ensure!(ws.projects.active().editor.vim().doc.text == "abcd");
                    ensure!(
                        buttons.contains("F8 F9") && buttons.contains("F10")
                            && !buttons.contains("Ctrl") && !buttons.contains("Enter")
                            && !buttons.contains("Esc"),
                        "unreachable keys advertised by the response buttons: {buttons}"
                    );
                }
                let cancelled = ask(ws, w, cx);
                key(ws, "f10", false, w, cx)?;
                ensure!(cancelled.status() == Status::Cancelled);
            }
            let accepted = ask(ws, w, cx);
            ws.replace_text_in_range(None, "示", w, cx);
            key(ws, "f8", false, w, cx)?;
            key(ws, "f9", false, w, cx)?;
            ensure!(accepted.status() == Status::Success);
            ensure!(ws.projects.active().editor.vim().doc.text == "示abcd");
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_protected_pointer_and_interrupt_sequences_do_not_answer_a_recording() -> Result<()> {
    use gpui::{MouseButton, MouseDownEvent};
    run_key_test(async move |handle, app| {
        let background = handle.update(app, |ws, w, cx| -> Result<_> {
            session_keys(
                ws,
                json!([
                    {"keys":"F3","focus":"editor","command":"edit.replace_selection"},
                    {"keys":"Enter","modal":"command_prompt","unbind":true},
                    {"keys":"Escape","modal":"command_prompt","unbind":true}
                ]),
                w,
                cx,
            )?;
            for name in ["q", "a", "f3"] {
                key(ws, name, false, w, cx)?;
            }
            ws.replace_text_in_range(None, "原", w, cx);
            let area = ws.command_prompt_area().unwrap();
            let buttons = prompt_buttons(ws, cx);
            ensure!(!buttons.contains("Enter") && !buttons.contains("Esc"));
            ws.mouse_down(
                &MouseDownEvent {
                    button: MouseButton::Left,
                    position: ws.metrics.at(
                        (area.x + area.w / 2) as f32 - 2.5,
                        (area.y + area.h) as f32 - 1.5,
                    ),
                    click_count: 1,
                    ..Default::default()
                },
                w,
                cx,
            );
            ensure!(!ws.modal_open() && ws.projects.active().editor.vim().doc.text == "原abcd");
            for name in ["q", "u", "0"] {
                key(ws, name, false, w, cx)?;
            }
            session_keys(
                ws,
                json!([
                    {"keys":"F3","focus":"editor","command":"edit.replace_selection"},
                    {"keys":"Alt+s","modal":"command_prompt","command":"prompt.confirm","primary":true},
                    {"keys":"F8 Alt+s","modal":"command_prompt","command":"prompt.cancel","timeout_ms":6500},
                    {"keys":"F8 F9","modal":"command_prompt","command":"execution.cancel","timeout_ms":6500},
                    {"keys":"F8 F10","modal":"command_prompt","command":"prompt.confirm"}
                ]),
                w,
                cx,
            )?;
            let plain = ws.execute_command(
                "edit.replace_selection", json!({}), Call::user(Source::Palette), w, cx,
            );
            ensure!(prompt_buttons(ws, cx).contains("Alt+S"));
            key(ws, "escape", false, w, cx)?;
            ensure!(plain.status() == Status::Cancelled);
            Ok(background_job(ws))
        })??;
        for (answer, status) in [
            ("ctrl-c", Status::Cancelled),
            ("ctrl-break", Status::Cancelled),
            ("alt-s", Status::Cancelled),
            ("f9", Status::Cancelled),
            ("f10", Status::Success),
        ] {
            let job = handle.update(app, |ws, w, cx| -> Result<_> {
                let job = ws.execute_command(
                    "vim.macro.play",
                    json!({"register":"a"}),
                    Call::user(Source::Menu),
                    w,
                    cx,
                );
                ensure!(job.status() == Status::Running && ws.accepts_native_text());
                ensure!(!visible_prompt(ws, cx).contains('原'));
                ws.replace_text_in_range(None, "新", w, cx);
                key(ws, "f8", false, w, cx)?;
                key(ws, "f8", true, w, cx)?;
                ensure!(ws.accepts_native_text());
                Ok(job)
            })??;
            let buttons = handle.update(app, |ws, _, cx| prompt_buttons(ws, cx))?;
            let rows = native_test::response_hint_rows(handle, app).await?;
            handle.update(app, |ws, w, cx| -> Result<()> {
                key(ws, answer, false, w, cx)?;
                ensure!(
                    !ws.modal_open(),
                    "shared interrupt prefix swallowed {answer}"
                );
                ensure!(ws.sequence_hint_area().is_none());
                Ok(())
            })??;
            match job.wait_guarded().await {
                Ok(_) => ensure!(status == Status::Success),
                Err(error) => ensure!(status == Status::Cancelled && error.status == status),
            }
            ensure!(
                !background.is_cancelled(),
                "{answer} stopped an unrelated job"
            );
            ensure!(
                !buttons.contains("Alt+S") && buttons.contains("F8 F10"),
                "the running macro owns the Stop mnemonic"
            );
            ensure!(
                !rows.concat().contains("Alt+S")
                    && rows.concat().contains("F9")
                    && rows.concat().contains("F10")
            );
        }
        ensure!(
            handle.update(app, |ws, _, _| ws.projects.active().editor.vim().doc.text
                == "新abcd")?
        );
        Ok(())
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_protected_timeout_cannot_approve_a_page_before_it_is_shown() -> Result<()> {
    use std::time::Duration;
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            register_review(ws)?;
            let mut keys = super::super::defaults();
            let mut page =
                Binding::new(Layer::User, "F8", "prompt.next_page")?.modal("command_prompt");
            page.timeout = Some(Duration::from_millis(10));
            keys.extend([
                page,
                Binding::new(Layer::User, "F8 F9", "prompt.cancel")?.modal("command_prompt"),
            ]);
            ws.replace_keymap(Keymap::new(keys), cx);
            let pending = ws.execute_command(
                "example.review",
                json!({"details":"a".repeat(660)}),
                Call::user(Source::Palette),
                w,
                cx,
            );
            ensure!(prompt_buttons(ws, cx).matches("F8").count() == 2);
            key(ws, "f8", false, w, cx)?;
            // A queued key arrives on the UI thread after the short binding is due.
            std::thread::sleep(Duration::from_millis(20));
            key(ws, "y", false, w, cx)?;
            ensure!(
                pending.status() == Status::Running,
                "a late key approved the unseen last page"
            );
            ensure!(
                prompt_buttons(ws, cx).matches("F8").count() == 1
                    && prompt_buttons(ws, cx).contains("F8 F9")
            );
            key(ws, "y", false, w, cx)?;
            ensure!(pending.status() == Status::Success);
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_protected_review_cannot_approve_an_unread_page_or_stale_owner() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            register_review(ws)?;
            let ask = |ws: &mut Workspace, w: &mut Window, cx: &mut Context<Workspace>| {
                ws.execute_command(
                    "example.review", json!({"details":"示例".repeat(350)}),
                    Call::user(Source::Palette), w, cx,
                )
            };
            session_keys(ws, json!([
                {"keys":"y","modal":"command_prompt","unbind":true},
                {"keys":"n","modal":"command_prompt","unbind":true},
                {"keys":"PageDown","modal":"command_prompt","unbind":true},
                {"keys":"PageUp","modal":"command_prompt","unbind":true},
                {"keys":"F7","modal":"command_prompt","command":"prompt.previous_page"},
                {"keys":"F8","modal":"command_prompt","command":"prompt.next_page"},
                {"keys":"F9 F10","when":"!text","modal":"command_prompt","command":"prompt.confirm"},
                {"keys":"F12","modal":"command_prompt","command":"prompt.cancel"}
            ]), w, cx)?;
            let pending = ask(ws, w, cx);
            let first = visible_prompt(ws, cx);
            ensure!(first.contains("F8") && first.contains("F12") && !first.contains("F9 F10"));
            for name in ["pagedown", "f9", "f10", "n"] {
                key(ws, name, false, w, cx)?;
            }
            ensure!(visible_prompt(ws, cx) == first && pending.status() == Status::Running);
            key(ws, "f8", false, w, cx)?;
            let second = visible_prompt(ws, cx);
            ensure!(second.contains("F7") && second != first);
            key(ws, "pageup", false, w, cx)?;
            ensure!(visible_prompt(ws, cx) == second);
            key(ws, "f7", false, w, cx)?;
            ensure!(visible_prompt(ws, cx) == first);
            let read_all = |ws: &mut Workspace, w: &mut Window, cx: &mut Context<Workspace>| -> Result<()> {
                for _ in 0..12 {
                    if visible_prompt(ws, cx).contains("F9 F10") {
                        return Ok(());
                    }
                    key(ws, "f8", false, w, cx)?;
                }
                anyhow::bail!("review confirmation did not appear after reading all pages")
            };
            read_all(ws, w, cx)?;
            key(ws, "y", false, w, cx)?;
            key(ws, "f9", false, w, cx)?;
            ensure!(pending.status() == Status::Running);
            ws.projects.active_mut().focus_pane(Focus::Manager);
            ws.sync(w, cx);
            ensure!(pending.status() == Status::Cancelled && !ws.modal_open(), "the old pane kept its review");
            ws.projects.active_mut().focus_pane(Focus::Editor);
            let fresh = ask(ws, w, cx);
            read_all(ws, w, cx)?;
            key(ws, "f10", false, w, cx)?;
            ensure!(fresh.status() == Status::Running);
            key(ws, "f9", false, w, cx)?;
            key(ws, "f10", false, w, cx)?;
            ensure!(fresh.status() == Status::Success);
            let old = ask(ws, w, cx);
            let other = ws.projects.active().root.join("other");
            fs::create_dir(&other)?;
            fs::write(other.join("README.md"), "next")?;
            ws.open_project(&other, w, cx);
            ensure!(old.status() == Status::Cancelled && !ws.modal_open());
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace and its private clipboard"]
fn native_protected_prompt_answers_require_local_input_and_follow_live_keys() -> Result<()> {
    use nanobug::commands::Origin;
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            let ask = |ws: &mut Workspace, w: &mut Window, cx: &mut Context<Workspace>| {
                ws.execute_command(
                    "edit.replace_selection", json!({}), Call::user(Source::Palette), w, cx,
                )
            };
            let pending = ask(ws, w, cx);
            ensure!(pending.status() == Status::Running && ws.accepts_native_text());
            cx.write_to_clipboard(gpui::ClipboardItem::new_string("丙".into()));
            for id in ["prompt.paste", "prompt.confirm", "prompt.cancel"] {
                let grants = [id, "clipboard.read"];
                for caller in [
                    Call::user(Source::Keyboard),
                    Call::user(Source::Pointer),
                    Call::user(Source::Menu),
                    Call::restricted(Origin::Macro, grants),
                    Call::plugin("test", grants),
                    Call::user(Source::Keyboard).child(Origin::Composite("test".into()), grants),
                ] {
                    let attempt = ws.execute_command(id, json!({}), caller, w, cx);
                    ensure!(attempt.status() == Status::Denied, "{id} accepted a fabricated response");
                }
            }
            ensure!(pending.status() == Status::Running && !visible_prompt(ws, cx).contains('丙'));
            session_keys(ws, json!([
                {"keys":"Enter","modal":"command_prompt","unbind":true},
                {"keys":"Escape","modal":"command_prompt","unbind":true},
                {"keys":"F8 F9","text":true,"modal":"command_prompt","command":"prompt.confirm"},
                {"keys":"F10","modal":"command_prompt","command":"prompt.cancel"},
                {"keys":"x","text":true,"modal":"command_prompt","command":"prompt.confirm"}
            ]), w, cx)?;
            let visible = prompt_buttons(ws, cx);
            ensure!(visible.contains("F8 F9") && visible.contains("F10"));
            ensure!(!visible.contains("Enter") && !visible.contains("Esc"));
            for name in ["enter", "escape", "x", "f8"] {
                key(ws, name, false, w, cx)?;
            }
            ws.replace_and_mark_text_in_range(None, "zhong", Some(5..5), w, cx);
            for name in ["f9", "f10"] {
                key(ws, name, false, w, cx)?;
            }
            ensure!(ws.marked_text_range(w, cx) == Some(0..5));
            ws.replace_text_in_range(None, "中", w, cx);
            key(ws, "f9", false, w, cx)?;
            key(ws, "f10", true, w, cx)?;
            ensure!(pending.status() == Status::Running && visible_prompt(ws, cx).contains('中'));
            key(ws, "f10", false, w, cx)?;
            ensure!(pending.status() == Status::Cancelled && !ws.modal_open());
            let next = ask(ws, w, cx);
            ws.replace_text_in_range(None, "文", w, cx);
            for name in ["f8", "f9"] {
                key(ws, name, false, w, cx)?;
            }
            ensure!(next.status() == Status::Success && ws.projects.active().editor.vim().doc.text == "文abcd");
            session_keys(ws, json!([]), w, cx)?;
            let original = ask(ws, w, cx);
            let visible = prompt_buttons(ws, cx);
            ensure!(visible.contains("Enter") && visible.contains("Esc") && !visible.contains("F10"));
            key(ws, "escape", false, w, cx)?;
            ensure!(original.status() == Status::Cancelled);
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace and its private clipboard"]
fn native_protected_prompt_resolves_only_non_printing_sequences_once() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            session_keys(
                ws,
                json!([
                    {"keys":"Ctrl+v","modal":"command_prompt","unbind":true},
                    {"keys":"F8 F9","modal":"command_prompt","command":"prompt.paste",
                     "when":"text"},
                    {"keys":"F8 F10","modal":"command_prompt","command":"buffer.pin"}
                ]),
                w,
                cx,
            )?;
            let job = ws.execute_command(
                "edit.replace_selection",
                json!({}),
                Call::user(Source::Palette),
                w,
                cx,
            );
            ensure!(ws.command_prompt.is_some() && ws.accepts_native_text());
            cx.write_to_clipboard(gpui::ClipboardItem::new_string("乙".into()));
            ws.replace_text_in_range(None, "甲", w, cx);
            for name in ["ctrl-v", "f8", "f10", "f8"] {
                key(ws, name, false, w, cx)?;
            }
            key(ws, "f8", true, w, cx)?;
            key(ws, "f9", false, w, cx)?;
            key(ws, "f9", true, w, cx)?;
            key(ws, "enter", false, w, cx)?;
            ensure!(job.into_ready().unwrap()?.is_null());
            let editor = &ws.projects.active().editor;
            ensure!(!editor.buffer().pinned());
            ensure!(
                editor.vim().doc.text == "甲乙abcd",
                "F8 F9 must paste exactly once"
            );
            Ok(())
        })?
    })
}
