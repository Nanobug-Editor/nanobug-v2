//! Shell bindings are resolved in the same offscreen window as normal editor input.
use super::*;
use gpui::EntityInputHandler;

mod menu_wheel;

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_leader_remap_invalidates_captured_rows_without_reviving_legacy_keys() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, window, cx| -> Result<()> {
            let binding = Binding::new(Layer::User, "<Leader> b x", "buffer.pin")?;
            ws.replace_keymap(Keymap::new([binding.clone()]), cx);
            for key_name in ["space", "b"] {
                key(ws, key_name, false, window, cx)?;
            }
            let captured = ws.registered_hint().unwrap();
            ensure!(captured.rows.len() == 1);
            ws.replace_keymap(Keymap::with_leader([binding], "F8".parse()?), cx);
            ensure!(ws.registered_hint().is_none());
            let initial = ws.projects.active().editor.markdown_view_mode();
            for k in ["space", "m", "p", "\\", "m", "p", "space", "b", "x"] {
                key(ws, k, false, window, cx)?;
                ensure!(
                    ws.registered_hint().is_none(),
                    "old branch reappeared at {k}"
                );
            }
            ensure!(ws.projects.active().editor.markdown_view_mode() == initial);
            key(ws, "f8", false, window, cx)?;
            let current = ws.registered_hint().unwrap();
            ensure!(current.rows.len() == 1 && current.rows[0].is_group());
            ws.activate_registered_hint(current.deadline, &current.rows[0], window, cx);
            let group = ws.registered_hint().unwrap();
            ws.activate_registered_hint(captured.deadline, &captured.rows[0], window, cx);
            ensure!(ws.registered_hint().is_some());
            ensure!(!ws.projects.active().editor.buffer().pinned());
            ws.activate_registered_hint(group.deadline, &group.rows[0], window, cx);
            ensure!(ws.projects.active().editor.buffer().pinned());
            ensure!(ws.registered_hint().is_none());
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_leader_only_offers_live_groups_and_drops_an_invalid_suffix() -> Result<()> {
    run_key_test(async move |handle, app| {
        for (leader, first) in [("<Leader>", "space"), ("\\", "\\")] {
            handle.update(app, |ws, window, cx| -> Result<()> {
                let binding = Binding::new(Layer::User, &format!("{leader} b x"), "buffer.pin")?
                    .args(json!({"pinned": first == "space"}));
                ws.replace_keymap(Keymap::new([binding]), cx);
                key(ws, first, false, window, cx)
            })??;
            native_test::wait_for_hint(handle, app).await?;
            handle.update(app, |ws, window, cx| -> Result<()> {
                let area = ws
                    .sequence_hint_area()
                    .expect("the user group should be visible");
                let labels = (1..area.h - 3)
                    .flat_map(|row| ws.popup_panel.read(cx).row_labels(row))
                    .collect::<Vec<_>>();
                ensure!(
                    labels.iter().any(|label| label == "b")
                        && !labels
                            .iter()
                            .any(|label| matches!(label.as_str(), "m" | "p" | "w" | "Tab")),
                    "a removed group reappeared: {labels:?}"
                );
                key(ws, "m", false, window, cx)?;
                ensure!(ws.sequence_hint_area().is_none());
                for k in [first, "b", "x"] {
                    key(ws, k, false, window, cx)?;
                }
                ensure!(ws.projects.active().editor.buffer().pinned() == (first == "space"));
                Ok(())
            })??;
        }
        Ok(())
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_cursor_toast_follows_reassigned_and_removed_directions() -> Result<()> {
    use crate::grid::render::MessageLevel;
    use nanobug::i18n::{self, Locale};
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, window, cx| -> Result<()> {
            let mut keys = super::super::defaults();
            keys.extend([
                Binding::unbind(Layer::User, "F6")?,
                Binding::unbind(Layer::User, "Shift+F6")?,
                Binding::new(Layer::User, "F10", "cursor.cycle")?.args(json!({"direction":"next"})),
            ]);
            ws.replace_keymap(Keymap::new(keys), cx);
            let before = ws.cursor.read(cx).effect();
            key(ws, "f6", false, window, cx)?;
            key(ws, "shift-f6", false, window, cx)?;
            ensure!(ws.cursor.read(cx).effect() == before);
            let next = ws.command_title_for("cursor.cycle", &json!({"direction":"next"}));
            let previous = ws.command_title_for("cursor.cycle", &json!({"direction":"previous"}));
            ensure!(
                next.is_some()
                    && previous.is_some()
                    && next != previous
                    && ![next, previous, ws.command_title("cursor.reload")]
                        .into_iter()
                        .flatten()
                        .any(|title| title.contains("F6") || title.contains("F7")),
                "command titles must distinguish the two directions without default key names"
            );
            // Cycle past the first preset before any previous toast expires.
            for _ in 0..6 {
                let prior = ws.cursor.read(cx).effect();
                key(ws, "f10", false, window, cx)?;
                let effect = ws.cursor.read(cx).effect();
                ensure!(effect != prior);
                let message = match i18n::locale() {
                    Locale::English => format!("Cursor: {} · Next: F10", effect.label()),
                    Locale::SimplifiedChinese => {
                        format!("光标动效：{} · 下一种: F10", effect.label())
                    }
                };
                ensure!(
                    ws.notifications
                        .latest()
                        .is_some_and(|toast| toast.matches_message(MessageLevel::Info, &message)),
                    "the visible preset toast must follow the live assignment: {message}"
                );
            }
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_cursor_reload_keeps_focus_and_reports_invalid_project_overrides() -> Result<()> {
    use crate::grid::render::MessageLevel;
    use nanobug::{animation::cursor::CursorConfig, commands::Status, i18n};
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, window, cx| -> Result<()> {
            let project = ws.projects.active();
            let initial = (
                project.focus,
                project.status.clone(),
                ws.cursor.read(cx).effect(),
            );
            let root = project.root.clone();
            fs::write(root.join("cursor-effects.toml"), "[broken")?;
            let error = CursorConfig::load(&root).err().unwrap();
            let message = i18n::format("cursor.config_error", &[("error", &error)]);
            let result = ws.execute_command(
                "cursor.reload",
                json!({}),
                Call::user(Source::Menu),
                window,
                cx,
            );
            ensure!(result.status() == Status::Failed);
            ensure!(
                ws.notifications
                    .latest()
                    .is_some_and(|toast| toast.matches_message(MessageLevel::Error, &message)),
                "cursor reload must report a parse error through the current window"
            );
            let project = ws.projects.active();
            ensure!(
                (
                    project.focus,
                    project.status.clone(),
                    ws.cursor.read(cx).effect()
                ) == initial
            );
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_menu_rebinding_unbind_and_repeated_close_preserve_the_owner() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, window, cx| -> Result<()> {
            for command in ["nnoremenu PopUp.One l", "nnoremenu PopUp.Two 2l"] {
                key(ws, ":", false, window, cx)?;
                ws.replace_text_in_range(None, command, window, cx);
                key(ws, "enter", false, window, cx)?;
            }
            let mut keys = super::super::defaults();
            keys.extend([
                Binding::unbind(Layer::User, "Enter")?.modal("menu"),
                Binding::unbind(Layer::User, "Escape")?.modal("menu"),
                Binding::new(Layer::User, "F8", "menu.open")?.args(json!({"kind":"popup"})),
                Binding::new(Layer::User, "F9", "menu.move")?
                    .modal("menu")
                    .args(json!({"to":"next"})),
                Binding::new(Layer::User, "F10", "menu.activate")?.modal("menu"),
                Binding::new(Layer::User, "F11", "menu.dismiss")?.modal("menu"),
            ]);
            ws.replace_keymap(Keymap::new(keys.clone()), cx);
            key(ws, "f8", false, window, cx)?;
            ensure!(ws.vim_menu.is_some(), "unbound menu.open");
            let footer = |ws: &Workspace, window: &Window, cx: &Context<Workspace>| {
                let area = ws.vim_menu_area().unwrap();
                let layers = ws.cursor_menu().unwrap().layers(
                    ws.vim_menu_viewport(),
                    &ws.spacing,
                    ws.vim_menu_metrics(),
                    window,
                    cx,
                );
                layers[0].panel.read(cx).row_labels(area.h - 1).concat()
            };
            let labels = footer(ws, window, cx);
            ensure!(
                ["F9", "F10", "F11"].iter().all(|key| labels.contains(key))
                    && !labels.contains("Enter")
                    && !labels.contains("Esc"),
                "menu footer before navigation: {labels:?}"
            );
            for k in ["escape", "enter", "f9", "right", "x"] {
                key(ws, k, false, window, cx)?;
                ensure!(ws.vim_menu.is_some(), "{k} leaked out of the menu");
            }
            key(ws, "f10", false, window, cx)?;
            key(ws, "f10", true, window, cx)?;
            ensure!(ws.vim_menu.is_none());
            let doc = &ws.projects.active().editor.vim().doc;
            ensure!(doc.text == "abcd" && doc.cursor == 2);
            key(ws, "f8", false, window, cx)?;
            keys.extend([
                Binding::unbind(Layer::Session, "F10")?.modal("menu"),
                Binding::new(Layer::Session, "F12", "menu.activate")?.modal("menu"),
            ]);
            ws.replace_keymap(Keymap::new(keys), cx);
            let labels = footer(ws, window, cx);
            ensure!(
                labels.contains("F12") && !labels.contains("F10"),
                "menu footer after rebind: {labels:?}"
            );
            key(ws, "f10", false, window, cx)?;
            ensure!(
                ws.vim_menu.is_some(),
                "masked F10 still activated a menu item"
            );
            key(ws, "f11", false, window, cx)?;
            ensure!(ws.vim_menu.is_none());
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_sequence_deadline_precedes_a_late_control_key() -> Result<()> {
    use std::time::{Duration, Instant};
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, window, cx| -> Result<()> {
            let mut short = Binding::new(Layer::User, "F8", "buffer.pin")?;
            short.timeout = Some(Duration::from_millis(10));
            let mut bindings = super::super::defaults();
            bindings.extend([short, Binding::new(Layer::User, "F8 F9", "buffer.unpin")?]);
            ws.replace_keymap(Keymap::new(bindings), cx);
            key(ws, "f8", false, window, cx)?;
            let due = ws.registered_hint().unwrap().deadline.unwrap();
            ensure!(!ws.projects.active().editor.buffer().pinned());
            // Keep the UI occupied until the short command is due. Its timer
            // cannot run before this real press reaches the input router.
            std::thread::sleep(due.saturating_duration_since(Instant::now()));
            key(ws, "escape", false, window, cx)?;
            ensure!(
                ws.projects.active().editor.buffer().pinned(),
                "a late Escape cancelled an already expired short command"
            );
            ensure!(ws.registered_hint().is_none());
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_sequence_deadline_cannot_turn_the_next_key_into_an_unseen_approval() -> Result<()> {
    use std::time::{Duration, Instant};
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, window, cx| -> Result<()> {
            let file = ws.projects.active().root.join("README.md");
            let mut save =
                Binding::new(Layer::User, "F8", "file.save")?.args(json!({"force": true}));
            save.timeout = Some(Duration::from_millis(10));
            let mut bindings = super::super::defaults();
            bindings.extend([save, Binding::new(Layer::User, "F8 F9", "buffer.pin")?]);
            ws.replace_keymap(Keymap::new(bindings), cx);
            key(ws, "x", false, window, cx)?;
            key(ws, "f8", false, window, cx)?;
            let due = ws.registered_hint().unwrap().deadline.unwrap();
            std::thread::sleep(due.saturating_duration_since(Instant::now()));
            key(ws, "y", false, window, cx)?;
            ensure!(
                ws.command_prompt.is_some() && fs::read_to_string(&file)? == "abcd",
                "a late y approved a confirmation that was not on screen"
            );
            key(ws, "y", false, window, cx)?;
            ensure!(ws.command_prompt.is_none() && fs::read_to_string(&file)? == "bcd");
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_sequence_nested_control_cannot_join_two_presses_across_its_deadline() -> Result<()> {
    use std::time::Duration;
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, window, cx| -> Result<()> {
            let mut bindings = super::super::defaults();
            let mut cancel =
                Binding::new(Layer::User, "F9 F9", "sequence.cancel")?.modal("sequence");
            let interval = Duration::from_millis(20);
            cancel.timeout = Some(interval);
            bindings.push(cancel);
            ws.replace_keymap(Keymap::new(bindings), cx);
            key(ws, "space", false, window, cx)?;
            key(ws, "f9", false, window, cx)?;
            std::thread::sleep(interval);
            key(ws, "f9", false, window, cx)?;
            ensure!(
                ws.registered_hint().is_some(),
                "late F9 completed an expired control"
            );
            key(ws, "f9", false, window, cx)?;
            ensure!(ws.registered_hint().is_none());
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_sequence_controls_follow_rebinding_without_eating_an_explicit_continuation() -> Result<()>
{
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, window, cx| -> Result<()> {
            let mut keys = super::super::defaults();
            keys.extend([
                Binding::unbind(Layer::User, "Backspace")?.modal("sequence"),
                Binding::unbind(Layer::User, "Escape")?.modal("sequence"),
                Binding::new(Layer::User, "F8", "sequence.back")?.modal("sequence"),
                Binding::new(Layer::User, "F9 F9", "sequence.cancel")?.modal("sequence"),
                Binding::new(Layer::User, "<Leader> F8", "ui.language")?,
            ]);
            ws.replace_keymap(Keymap::new(keys), cx);
            for k in ["space", "b", "backspace", "escape"] {
                key(ws, k, false, window, cx)?;
            }
            ensure!(
                ws.keymap
                    .resolver
                    .prefix()
                    .is_some_and(|p| p.strokes().len() == 2),
                "masked controls closed the group"
            );
            key(ws, "f8", false, window, cx)?;
            ensure!(
                ws.keymap
                    .resolver
                    .prefix()
                    .is_some_and(|p| p.strokes().len() == 1)
            );
            key(ws, "f8", false, window, cx)?;
            ensure!(ws.shortcut_context().modal == Some("language"));
            key(ws, "escape", false, window, cx)?;
            for k in ["space", "f9"] {
                key(ws, k, false, window, cx)?;
            }
            ensure!(ws.keymap.resolver.prefix().is_some());
            key(ws, "f9", false, window, cx)?;
            ensure!(ws.keymap.resolver.prefix().is_none() && ws.sequence_hint_area().is_none());
            ensure!(ws.projects.active().editor.vim().doc.text == "abcd");
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_settings_rebinding_and_text_focus_commit_then_cancel() -> Result<()> {
    let profile = tempfile::tempdir()?;
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, window, cx| -> Result<()> {
            let path = profile.path().join("settings.toml");
            fs::write(&path, "[vim.options.buffer]\nshiftwidth = 8\n")?;
            ws.appearance_settings_path = Some(path.clone());
            ws.vim_settings_path = Some(path.clone());
            ws.load_vim_config();
            let mut keys = super::super::defaults();
            keys.extend([
                Binding::new(Layer::User, "F8", "settings.open")?,
                Binding::new(Layer::User, "F9", "settings.apply")?.modal("settings"),
                Binding::new(Layer::User, "F10", "settings.cancel")?.modal("settings"),
                Binding::new(Layer::User, "F11", "settings.finish_edit")?.modal("settings"),
                Binding::unbind(Layer::User, "Ctrl+v")?.modal("settings"),
                Binding::new(Layer::User, "F7", "settings.paste")?.modal("settings"),
                Binding::unbind(Layer::User, "a")?.modal("settings"),
                Binding::unbind(Layer::User, "c")?.modal("settings"),
                Binding::unbind(Layer::User, "Enter")?
                    .modal("settings")
                    .when("text")?,
            ]);
            ws.replace_keymap(Keymap::new(keys), cx);
            key(ws, "f8", false, window, cx)?;
            ensure!(
                ws.settings.is_some(),
                "settings.open failed to capture settings"
            );
            for k in ["tab", "j", "enter"] {
                key(ws, k, false, window, cx)?;
            }
            ensure!(ws.accepts_native_text());
            cx.write_to_clipboard(gpui::ClipboardItem::new_string("82".into()));
            key(ws, "ctrl-a", false, window, cx)?;
            for id in ["settings.copy", "settings.cut", "settings.paste"] {
                ensure!(
                    ws.execute_command(id, json!({}), Call::user(Source::Direct), window, cx)
                        .into_ready()
                        .unwrap()
                        .is_err(),
                    "{id} accepted non-interactive access"
                );
            }
            let initial = ws
                .settings
                .as_ref()
                .unwrap()
                .selected_text()
                .unwrap()
                .to_owned();
            key(ws, "ctrl-v", false, window, cx)?;
            ensure!(ws.settings.as_ref().unwrap().selected_text() == Some(initial.as_str()));
            key(ws, "f7", false, window, cx)?;
            key(ws, "ctrl-a", false, window, cx)?;
            ensure!(ws.settings.as_ref().unwrap().selected_text() == Some("82"));
            ws.replace_text_in_range(None, "3", window, cx);
            key(ws, "enter", false, window, cx)?;
            ensure!(ws.accepts_native_text(), "unbound Enter committed field");
            key(ws, "f11", false, window, cx)?;
            ensure!(!ws.accepts_native_text());
            for k in ["a", "c"] {
                key(ws, k, false, window, cx)?;
            }
            ensure!(ws.settings.is_some() && fs::read_to_string(&path)?.contains("shiftwidth = 8"));
            key(ws, "f9", false, window, cx)?;
            ensure!(ws.settings.is_some() && fs::read_to_string(&path)?.contains("shiftwidth = 3"));
            key(ws, "f10", false, window, cx)?;
            ensure!(ws.settings.is_none() && fs::read_to_string(&path)?.contains("shiftwidth = 8"));
            key(ws, "l", false, window, cx)?;
            ensure!(ws.projects.active().editor.vim().doc.cursor == 1);
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_shell_notifications_preserve_focus_and_busy_updates_reject_clicks() -> Result<()> {
    use crate::grid::{render::MessageLevel, workspace::software_update::State};
    use nanobug::commands::Status;
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, window, cx| -> Result<()> {
            let mut keys = super::super::defaults();
            keys.push(Binding::new(Layer::User, "F8", "notification.dismiss")?);
            ws.replace_keymap(Keymap::new(keys), cx);
            let before = ws.shortcut_context();
            let show = ws.execute_command(
                "notification.show",
                json!({"level":"warning","message":"check draft"}),
                Call::background(["notification.show"]),
                window,
                cx,
            );
            ensure!(
                show.into_ready().unwrap().is_ok(),
                "background notification missing"
            );
            ensure!(
                ws.notifications
                    .latest()
                    .is_some_and(|note| note.matches_message(MessageLevel::Warning, "check draft"))
            );
            key(ws, "f8", false, window, cx)?;
            ensure!(
                !ws.notifications
                    .latest()
                    .is_some_and(|note| note.matches_message(MessageLevel::Warning, "check draft"))
            );
            for busy in [State::Checking, State::Downloading] {
                ws.software_update = busy;
                for id in ["update.check", "update.download", "update.restart"] {
                    let result =
                        ws.execute_command(id, json!({}), Call::user(Source::Menu), window, cx);
                    ensure!(result.status() == Status::Unavailable, "{id} was not gated");
                }
            }
            ws.software_update = State::Idle;
            for id in ["update.download", "update.restart"] {
                let result =
                    ws.execute_command(id, json!({}), Call::user(Source::Menu), window, cx);
                ensure!(result.status() == Status::Unavailable);
            }
            ensure!(before.same_target(&ws.shortcut_context()));
            key(ws, "l", false, window, cx)?;
            ensure!(ws.projects.active().editor.vim().doc.cursor == 1);
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_close_rebind_checks_the_top_dialog_and_never_answers_twice() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, window, cx| -> Result<()> {
            let mut keys = super::super::defaults();
            keys.extend([
                Binding::new(Layer::User, "F8", "app.quit")?,
                Binding::new(Layer::User, "F9", "close.respond")?
                    .modal("editor_close")
                    .args(json!({"choice":"cancel"})),
                Binding::unbind(Layer::User, "Escape")?.modal("editor_close"),
                Binding::unbind(Layer::User, "c")?.modal("editor_close"),
            ]);
            ws.replace_keymap(Keymap::new(keys), cx);
            key(ws, "x", false, window, cx)?;
            ensure!(ws.projects.active().editor.vim().doc.text == "bcd");
            Ok(())
        })??;
        for sequence in [&["f8"][..], &["space", "q", "q"], &["\\", "q", "q"], &[]] {
            handle.update(app, |ws, window, cx| -> Result<()> {
                if sequence.is_empty() {
                    ensure!(!ws.native_close_request(window, cx));
                }
                for k in sequence {
                    key(ws, k, false, window, cx)?;
                }
                Ok(())
            })??;
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
            while !handle.update(app, |ws, _, _| ws.editor_close.is_some())? {
                ensure!(
                    std::time::Instant::now() < deadline,
                    "{sequence:?} failed to ask about a dirty buffer"
                );
                app.background_executor()
                    .timer(std::time::Duration::from_millis(15))
                    .await;
            }
            handle.update(app, |ws, window, cx| -> Result<()> {
                for k in ["escape", "c", "x"] {
                    key(ws, k, false, window, cx)?;
                }
                ensure!(
                    ws.editor_close.is_some(),
                    "an unbound answer closed a dirty buffer"
                );
                let response = ws.execute_command(
                    "close.respond",
                    json!({"choice":"discard"}),
                    Call::user(Source::Direct),
                    window,
                    cx,
                );
                ensure!(response.into_ready().unwrap().is_err() && ws.editor_close.is_some());
                key(ws, "f9", true, window, cx)?;
                ensure!(
                    ws.editor_close.is_some(),
                    "held answer leaked to the new request"
                );
                key(ws, "f9", false, window, cx)?;
                ensure!(
                    ws.editor_close.is_none()
                        && ws.projects.active().editor.vim().doc.text == "bcd"
                );
                Ok(())
            })??;
        }
        Ok(())
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_help_row_bindings_reveal_the_selection_without_repositioning_visible_rows() -> Result<()>
{
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            fields::session_keys(
                ws,
                json!([
                    {"keys":"F8","modal":"help","command":"shortcuts.select","args":{"row":1,"top":1}},
                    {"keys":"F9","modal":"help","command":"shortcuts.select","args":{"row":12,"top":0}}
                ]),
                w,
                cx,
            )?;
            for k in ["space", "shift-/", "f8"] {
                key(ws, k, false, w, cx)?;
            }
            let list = ws.help.list.as_ref().unwrap();
            ensure!(list.selected == 1);
            ensure!(
                list.scroll.y().target() == 0 && list.scroll.y().position() == 0.,
                "a keyboard preset jumped to row {} instead of revealing the visible selection",
                list.scroll.y().position()
            );
            key(ws, "f9", false, w, cx)?;
            let list = ws.help.list.as_ref().unwrap();
            let height = ws.help.body(ws.help_layout()).h;
            ensure!(list.selected == 12 && list.selected_line() >= height);
            ensure!(
                list.scroll.y().target() + height > list.selected_line()
                    && list.scroll.is_active(),
                "offscreen selection should animate into view"
            );
            ensure!(ws.projects.active().editor.buffer().scroll.y().target() == 0);
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_help_click_on_a_partially_visible_row_preserves_fractional_scroll() -> Result<()> {
    use crate::grid::windows::help::HelpWindow;
    use nanobug::animation::scroll::ScrollInput;

    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            for k in ["space", "shift-/", "j"] {
                key(ws, k, false, w, cx)?;
            }
            let body = ws.help.body(ws.help_layout());
            // Sample one animated frame and dispatch the press at that same instant.
            let now = ws.scroll_epoch.elapsed().as_secs_f64() + 1.;
            let list = ws.help.list.as_mut().unwrap();
            list.track(ScrollInput::Wheel(1), body.h, now);
            list.track(ScrollInput::Advance, body.h, now + 0.025);
            let position = list.scroll.y().position();
            ensure!(position > 0. && position < 1. && list.selected != 0);
            ws.mouse_down(
                &gpui::MouseDownEvent {
                    position: HelpWindow::content_metrics(ws.metrics)
                        .at(body.x as f32 + 1., body.y as f32 + (1. - position) / 2.),
                    button: gpui::MouseButton::Left,
                    click_count: 1,
                    ..Default::default()
                },
                w,
                cx,
            );
            let list = ws.help.list.as_mut().unwrap();
            ensure!(list.selected == 0, "missed the partially visible first row");
            ensure!(
                list.scroll.y().position() == position && list.scroll.is_active(),
                "click snapped the help viewport from {position} to {}",
                list.scroll.y().position()
            );
            list.track(ScrollInput::Advance, body.h, now + 0.045);
            ensure!(list.scroll.y().position() > 0.);
            list.track(ScrollInput::Advance, body.h, now + 1.);
            ensure!(list.selected == 0 && list.scroll.y().position() == 0.);
            ensure!(ws.projects.active().editor.buffer().scroll.y().target() == 0);
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_help_binding_and_filter_use_their_own_focus_and_first_command() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, window, cx| -> Result<()> {
            let mut keys = super::super::defaults();
            keys.extend([
                Binding::new(Layer::User, "F8", "shortcuts.filter")?.modal("help"),
                Binding::new(Layer::User, "F9", "shortcuts.apply_filter")?.modal("help"),
                Binding::new(Layer::User, "F10", "shortcuts.close")?.modal("help"),
                Binding::unbind(Layer::User, "Ctrl+v")?.modal("help"),
                Binding::unbind(Layer::User, "Backspace")?.modal("help"),
                Binding::new(Layer::User, "F6", "shortcuts.paste")?.modal("help"),
                Binding::new(Layer::User, "F7", "shortcuts.backspace")?.modal("help"),
                Binding::unbind(Layer::User, "q")?.modal("help"),
                Binding::unbind(Layer::User, "/")?.modal("help"),
                Binding::unbind(Layer::User, "Enter")?.modal("help"),
            ]);
            ws.replace_keymap(Keymap::new(keys), cx);
            for k in ["space", "shift-/", "/", "q"] {
                key(ws, k, false, window, cx)?;
            }
            ensure!(
                ws.help.is_open() && !ws.help.is_filtering(),
                "help was closed by an unbound key"
            );
            key(ws, "f8", false, window, cx)?;
            ensure!(
                ws.accepts_native_text() && ws.help.is_filtering(),
                "replacement filter key did not enter a text field"
            );
            let count = |ws: &Workspace| ws.help.list.as_ref().unwrap().len();
            let initial = count(ws);
            cx.write_to_clipboard(gpui::ClipboardItem::new_string("👩‍💻".into()));
            ensure!(
                ws.execute_command(
                    "shortcuts.paste",
                    json!({}),
                    Call::user(Source::Direct),
                    window,
                    cx
                )
                .into_ready()
                .unwrap()
                .is_err(),
                "help accepted non-interactive paste"
            );
            key(ws, "ctrl-v", false, window, cx)?;
            ensure!(initial > 0 && count(ws) == initial);
            key(ws, "f6", false, window, cx)?;
            key(ws, "backspace", false, window, cx)?;
            ensure!(count(ws) == 0);
            key(ws, "f7", false, window, cx)?;
            ensure!(count(ws) == initial);
            ws.replace_and_mark_text_in_range(None, "q中", Some(2..2), window, cx);
            key(ws, "enter", false, window, cx)?;
            ensure!(ws.help.is_filtering());
            ws.replace_text_in_range(None, "q中", window, cx);
            key(ws, "f9", false, window, cx)?;
            ensure!(!ws.help.is_filtering() && !ws.accepts_native_text());
            for k in ["escape", "2", "j"] {
                key(ws, k, false, window, cx)?;
            }
            ensure!(
                ws.help.list.as_ref().unwrap().selected == 2,
                "first navigation after filter was lost"
            );
            for k in ["g", "f10"] {
                key(ws, k, false, window, cx)?;
            }
            ensure!(
                ws.help.is_open(),
                "unmatched help suffix reached another action"
            );
            key(ws, "f10", false, window, cx)?;
            ensure!(!ws.help.is_open());
            key(ws, "l", false, window, cx)?;
            let doc = &ws.projects.active().editor.vim().doc;
            ensure!(doc.cursor == 1 && doc.text == "abcd");
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_language_shortcuts_rebind_without_stealing_input_or_dropping_focus() -> Result<()> {
    use nanobug::i18n::{self, Locale};
    let profile = tempfile::tempdir()?;
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, window, cx| -> Result<()> {
            let saved = i18n::locale();
            let path = profile.path().join("preferences.toml");
            ws.appearance_settings_path = Some(path.clone());
            let mut keys = super::super::defaults();
            keys.extend([
                Binding::new(Layer::User, "F8", "ui.language")?,
                Binding::new(Layer::User, "F9", "ui.set_locale")?.modal("language"),
                Binding::new(Layer::User, "F10", "ui.cancel_locale")?.modal("language"),
                Binding::unbind(Layer::User, "Enter")?.modal("language"),
                Binding::unbind(Layer::User, "Escape")?.modal("language"),
            ]);
            ws.replace_keymap(Keymap::new(keys), cx);
            for k in ["space", "shift-l", "j", "escape", "enter", "x"] {
                key(ws, k, false, window, cx)?;
            }
            ensure!(ws.language_selection == Some(Locale::SimplifiedChinese));
            key(ws, "f10", false, window, cx)?;
            ensure!(
                ws.language_selection.is_none() && !path.exists(),
                "cancel left the language menu open or changed its file"
            );
            for (raw, want) in [
                ("k", Locale::English),
                ("j", Locale::SimplifiedChinese),
                (if saved == Locale::English { "k" } else { "j" }, saved),
            ] {
                for k in ["f8", raw, "f9"] {
                    key(ws, k, false, window, cx)?;
                }
                ensure!(ws.language_selection.is_none() && i18n::locale() == want);
                ensure!(fs::read_to_string(&path)?.contains(want.tag()));
            }
            key(ws, "l", false, window, cx)?;
            let doc = &ws.projects.active().editor.vim().doc;
            ensure!(doc.text == "abcd" && doc.cursor == 1);
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_launcher_menu_rebinds_independent_actions_and_rejects_a_stale_target() -> Result<()> {
    use crate::grid::windows::start::{StartAction, StartLayout, StartPage};
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, window, cx| -> Result<()> {
            ws.open_start_tab(window, cx);
            let mut keys = super::super::defaults();
            let mut config = Binding::new(Layer::User, "F8", "start.activate")?
                .args(json!({"action":"config"}))
                .focus("start");
            config.primary = true;
            keys.extend([
                Binding::unbind(Layer::User, "c")?.focus("start"),
                Binding::unbind(Layer::User, "Shift+c")?.focus("start"),
                Binding::unbind(Layer::User, "Down")?.focus("start"),
                config,
                Binding::new(Layer::User, "F9", "start.move")?
                    .focus("start")
                    .args(json!({"to":"next"})),
            ]);
            ws.replace_keymap(Keymap::new(keys), cx);
            ws.sync(window, cx);
            for raw in ["c", "shift-c", "down"] {
                key(ws, raw, false, window, cx)?;
            }
            ensure!(
                ws.settings.is_none()
                    && ws.projects.start().unwrap().selected_action() == StartAction::Projects
            );
            let Some(StartLayout::Menu { actions, area }) = ws.start_layout() else {
                anyhow::bail!("start page")
            };
            ensure!(
                ws.start_panel
                    .read(cx)
                    .row_labels(actions.y + 4)
                    .iter()
                    .any(|text| text == "F8"),
                "launcher must paint the assignment of each row"
            );
            key(ws, "f9", false, window, cx)?;
            ensure!(ws.projects.start().unwrap().selected_action() == StartAction::Open);
            key(ws, "f8", false, window, cx)?;
            ensure!(
                ws.settings.is_some()
                    && ws.projects.start().unwrap().selected_action() == StartAction::Config
            );
            let quit = || json!({"action":"quit"});
            let reject = |ws: &mut Workspace,
                          w: &mut Window,
                          cx: &mut Context<Workspace>|
             -> Result<()> {
                ensure!(
                    ws.execute_command("start.activate", quit(), Call::user(Source::Menu), w, cx)
                        .into_ready()
                        .is_some_and(|r| r.is_err())
                );
                Ok(())
            };
            reject(ws, window, cx)?;
            key(ws, "escape", false, window, cx)?;
            ensure!(ws.shortcut_modal().is_none());
            let metrics = StartPage::content_metrics(ws.metrics);
            ws.press_start_page(
                &gpui::MouseDownEvent {
                    position: metrics.at(
                        (area.x + actions.x) as f32 + 0.5,
                        (area.y + actions.y) as f32 + 0.5,
                    ),
                    button: gpui::MouseButton::Left,
                    click_count: 1,
                    ..Default::default()
                },
                window,
                cx,
            );
            ensure!(ws.shortcut_modal() == Some("recent"));
            reject(ws, window, cx)?;
            key(ws, "escape", false, window, cx)?;
            key(ws, "shift-q", false, window, cx)?;
            key(ws, "shift-q", true, window, cx)?;
            ensure!(
                ws.projects.start().is_none()
                    && ws.projects.active().editor.vim().doc.text == "abcd"
            );
            reject(ws, window, cx)?;
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_app_exit_waits_for_each_confirmation_and_reports_cancellation() -> Result<()> {
    use nanobug::commands::Status;
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| key(ws, "x", false, w, cx))??;
        for id in ["app.quit", "app.restart"] {
            let exit = handle.update(app, |ws, w, cx| {
                ws.execute_command(id, json!({}), Call::user(Source::Menu), w, cx)
            })?;
            ensure!(
                exit.status() == Status::Running,
                "{id} must wait for unsaved documents"
            );
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(6);
            while !handle.update(app, |ws, _, _| ws.editor_close.is_some())? {
                ensure!(
                    std::time::Instant::now() < deadline,
                    "{id} did not request a decision"
                );
                app.background_executor()
                    .timer(std::time::Duration::from_millis(15))
                    .await;
            }
            handle.update(app, |ws, w, cx| key(ws, "escape", false, w, cx))??;
            ensure!(
                exit.status() == Status::Cancelled,
                "{id} swallowed cancellation"
            );
            handle.update(app, |ws, _, _| -> Result<()> {
                ensure!(ws.editor_close.is_none() && ws.close_receipt.is_none());
                ensure!(
                    !ws.main_window_removing && ws.projects.active().editor.vim().doc.text == "bcd"
                );
                Ok(())
            })??;
        }
        Ok(())
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_settings_reject_a_missing_page_without_opening_a_form_or_dismissing_input() -> Result<()>
{
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            key(ws, "i", false, w, cx)?;
            ws.replace_and_mark_text_in_range(None, "han", Some(3..3), w, cx);
            ensure!(ws.has_active_composition());
            let missing = ws.execute_command(
                "settings.open",
                json!({"page":"unknown.page"}),
                Call::user(Source::Menu),
                w,
                cx,
            );
            ensure!(missing.into_ready().is_some_and(|r| r.is_err()));
            ensure!(
                ws.settings.is_none() && ws.has_active_composition(),
                "invalid page changed the current text owner"
            );
            Ok(())
        })?
    })
}

#[test]
#[cfg(target_arch = "x86_64")]
#[ignore = "uses a native offscreen Windows workspace and local, unpackaged update fixtures"]
fn native_update_tracks_preflight_failure_and_awaits_each_save_confirmation() -> Result<()> {
    use crate::grid::workspace::software_update::State;
    use crate::software_update::{staged_offer, unpackaged_offer};
    use nanobug::commands::Status;
    run_key_test(async move |handle, app| {
        let download = handle.update(app, |ws, w, cx| -> Result<_> {
            ws.software_update = State::Available(unpackaged_offer()?);
            let original = ws.execute_command(
                "update.download",
                json!({"version":"1.9.0"}),
                Call::user(Source::Menu),
                w,
                cx,
            );
            ensure!(original.status() == Status::Unavailable);
            ensure!(matches!(ws.software_update, State::Available(_)));
            let download = ws.execute_command(
                "update.download",
                json!({"version":"1.10.0"}),
                Call::user(Source::Menu),
                w,
                cx,
            );
            ensure!(
                download.status() == Status::Running
                    && matches!(ws.software_update, State::Downloading)
            );
            Ok(download)
        })??;
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(6);
        while download.status() == Status::Running {
            ensure!(
                std::time::Instant::now() < deadline,
                "update preflight did not return"
            );
            app.background_executor()
                .timer(std::time::Duration::from_millis(15))
                .await;
        }
        ensure!(download.status() == Status::Failed);
        let restart = handle.update(app, |ws, w, cx| -> Result<_> {
            ensure!(matches!(ws.software_update, State::Idle) && !ws.main_window_removing);
            key(ws, "x", false, w, cx)?;
            ensure!(ws.projects.active().editor.vim().doc.text == "bcd");
            ws.software_update = State::Ready(staged_offer()?);
            let restart = ws.execute_command(
                "update.restart",
                json!({"version":"1.10.0"}),
                Call::user(Source::Menu),
                w,
                cx,
            );
            ensure!(
                restart.status() == Status::Running && ws.command_prompt.is_some(),
                "the high-risk update needs a user decision"
            );
            key(ws, "y", false, w, cx)?;
            ensure!(
                ws.command_prompt.is_none() && restart.status() == Status::Running,
                "the high-risk approval must not skip the dirty document"
            );
            Ok(restart)
        })??;
        while !handle.update(app, |ws, _, _| ws.editor_close.is_some())? {
            ensure!(
                std::time::Instant::now() < deadline,
                "update did not require confirmation"
            );
            app.background_executor()
                .timer(std::time::Duration::from_millis(15))
                .await;
        }
        handle.update(app, |ws, w, cx| -> Result<()> {
            key(ws, "escape", false, w, cx)?;
            ensure!(!ws.main_window_removing && ws.editor_close.is_none());
            ensure!(
                matches!(ws.software_update, State::Ready(_)),
                "cancelling must keep the verified download"
            );
            Ok(())
        })??;
        while restart.status() == Status::Running {
            ensure!(
                std::time::Instant::now() < deadline,
                "restart did not report the decision"
            );
            app.background_executor()
                .timer(std::time::Duration::from_millis(15))
                .await;
        }
        ensure!(restart.status() == Status::Cancelled);
        handle.update(app, |ws, w, cx| -> Result<()> {
            let again = ws.execute_command(
                "update.restart",
                json!({"version":"1.10.0"}),
                Call::user(Source::Menu),
                w,
                cx,
            );
            ensure!(
                ws.command_prompt.is_some(),
                "cancelling the first restart cannot authorize another attempt"
            );
            key(ws, "escape", false, w, cx)?;
            ensure!(again.status() == Status::Cancelled && !ws.main_window_removing);
            Ok(())
        })?
    })
}
