use super::*;

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_center_settings_button_and_letter_guard_pending_edits() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| ws.open_settings(w, cx))?;
        super::super::palette::capture(handle, app, "center-settings").await?;
        handle.update(app, |ws, w, cx| -> Result<()> {
            let area = ws.settings_area();
            let invoke = MouseDownEvent {
                position: ws.metrics.at(
                    (area.x + area.w - 4) as f32 + 0.5,
                    (area.y + area.h - 3) as f32 + 0.5,
                ),
                button: MouseButton::Left,
                click_count: 1,
                ..Default::default()
            };
            ws.mouse_down(&invoke, w, cx);
            ensure!(
                ws.settings.is_none()
                    && ws
                        .palette
                        .as_ref()
                        .is_some_and(|p| p.kind() == crate::grid::windows::palette::Kind::Bindings),
                "clicking Shortcuts did not open the center"
            );
            input(ws, "escape", w, cx)?;
            ws.open_settings(w, cx);
            input(ws, "s", w, cx)?;
            ensure!(
                ws.settings.is_none()
                    && ws
                        .palette
                        .as_ref()
                        .is_some_and(|p| p.kind() == crate::grid::windows::palette::Kind::Bindings),
                "the settings mnemonic did not open the center"
            );
            input(ws, "escape", w, cx)?;
            ws.open_settings(w, cx);
            input(ws, "tab j enter", w, cx)?;
            ensure!(ws.accepts_native_text(), "expected a numeric field");
            ws.replace_text_in_range(None, "2", w, cx);
            ws.mouse_down(&invoke, w, cx);
            ensure!(
                ws.settings.is_some()
                    && ws.accepts_native_text()
                    && !ws
                        .palette
                        .as_ref()
                        .is_some_and(|p| p.kind() == crate::grid::windows::palette::Kind::Bindings),
                "settings draft lost on navigation"
            );
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_center_resizes_record_editor_and_exposes_long_keys_and_live_focus_hint() -> Result<()> {
    use super::super::palette::{capture, visible_palette};
    use gpui::{AppContext, px, size};
    use std::time::Duration;
    let temp = tempfile::tempdir()?;
    let path = temp.path().join("profile/data/keymaps/user.toml");
    fs::create_dir_all(path.parent().unwrap())?;
    fs::write(
        path,
        "[[bindings]]\nkeys='Ctrl+Shift+K Ctrl+Alt+F12'\ncommand='buffer.pin'\nprimary=true\nwhen='mode == \"normal\"'\nargs={pinned=true}\n[[bindings]]\nkeys='F10'\ncommand='buffer.pin'\nenabled=false\n[[bindings]]\nkeys='F2'\ncommand='keymap.control'\nmodal='keymap'\nprimary=true\nargs={action='search'}\n",
    )?;
    run_config_test(temp.path(), async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            open(ws, json!({"command":"buffer.pin"}), w, cx)?;
            input(ws, "tab", w, cx)
        })??;
        let mut missing = Vec::new();
        for (name, width, height) in [
            ("large", 1500., 975.),
            ("medium", 900., 600.),
            ("small", 570., 365.),
        ] {
            app.update_window(handle.into(), |_, w, _| {
                w.resize(size(px(width), px(height)))
            })?;
            app.background_executor()
                .timer(Duration::from_millis(150))
                .await;
            capture(handle, app, &format!("center-list-{name}")).await?;
            let (caption, cols, rows) = handle.update(app, |ws, w, cx| -> Result<_> {
                let area = ws.palette_area().unwrap();
                let caption = visible_palette(ws, cx);
                input(ws, "enter", w, cx)?;
                Ok((caption, area.w, area.h))
            })??;
            if !caption.contains("Ctrl+Shift+K Ctrl+Alt+F12") || !caption.contains("F2") {
                missing.push((name, cols, rows, caption));
            }
            capture(handle, app, &format!("center-editor-{name}")).await?;
            handle.update(app, |ws, w, cx| input(ws, "escape", w, cx))??;
        }
        ensure!(
            missing.is_empty(),
            "sequence or remapped focus hint missing: {missing:?}"
        );
        handle.update(app, |ws, w, cx| -> Result<()> {
            input(ws, "f2", w, cx)?;
            ensure!(ws.accepts_native_text(), "remapped focus hint must work");
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_center_small_more_menu_switches_profile_and_vim_and_diagnoses_with_the_mouse()
-> Result<()> {
    use super::super::palette::{capture, click as press, visible_palette};
    use crate::ui::components::grid_shortcut::GridShortcut;
    use gpui::{AppContext, px, size};
    use nanobug::i18n::text;
    let temp = tempfile::tempdir()?;
    let keys = temp.path().join("profile/data/keymaps");
    fs::create_dir_all(keys.join("profiles"))?;
    fs::write(
        keys.join("user.toml"),
        "[[bindings]]\nkeys='F8'\ncommand='buffer.pin'\n",
    )?;
    fs::write(
        keys.join("profiles/travel.toml"),
        "[[bindings]]\nkeys='F10'\ncommand='buffer.unpin'\n",
    )?;
    run_config_test(temp.path(), async move |handle, app| {
        app.update_window(handle.into(), |_, w, _| w.resize(size(px(570.), px(365.))))?;
        app.background_executor()
            .timer(std::time::Duration::from_millis(140))
            .await;
        handle.update(app, |ws, w, cx| {
            open(ws, json!({"command":"buffer.pin"}), w, cx)
        })??;
        for (label, choose) in [
            (text("key_center.plan"), Some("center-profile")),
            ("Vim", Some("center-vim")),
            (text("palette.diagnose"), None),
        ] {
            let more = handle.update(app, |ws, _, _| {
                let a = ws.palette_area().unwrap();
                let start = ["palette.close", "key_center.edit", "key_center.add"]
                    .iter()
                    .map(|key| GridShortcut::localized_button(text(key)).columns(&ws.spacing) + 1)
                    .sum::<usize>();
                ws.metrics
                    .at((a.x + start + 4) as f32 + 0.5, (a.y + a.h - 3) as f32 + 0.5)
            })?;
            press(handle, app, more)?;
            capture(handle, app, "center-more-small").await?;
            let action = handle.update(app, |ws, _, cx| -> Result<_> {
                let a = ws.palette_area().unwrap();
                let h = ws.palette.as_ref().unwrap().body(a).h;
                let row = (0..h)
                    .find(|&n| {
                        ws.palette_body
                            .read(cx)
                            .row_labels(n)
                            .concat()
                            .contains(label)
                    })
                    .ok_or_else(|| {
                        anyhow::anyhow!(
                            "{label} missing from visible actions: {}",
                            visible_palette(ws, cx)
                        )
                    })?;
                Ok(ws
                    .metrics
                    .at((a.x + 5) as f32, (a.y + 4 + row) as f32 + 0.5))
            })??;
            press(handle, app, action)?;
            if let Some(screen) = choose {
                capture(handle, app, screen).await?;
                let second = handle.update(app, |ws, _, _| {
                    let a = ws.palette_area().unwrap();
                    ws.metrics.at((a.x + 5) as f32, (a.y + 5) as f32 + 0.5)
                })?;
                press(handle, app, second)?;
            }
        }
        handle.update(app, |ws, w, cx| -> Result<()> {
            ensure!(ws.shortcut_context().profile.as_ref() == "travel" && !ws.keymap.vim_enabled);
            input(ws, "f8", w, cx)?;
            ensure!(visible_palette(ws, cx).contains("buffer.pin"));
            ensure!(
                !ws.projects.active().editor.buffer().pinned(),
                "diagnostic executed the shortcut"
            );
            Ok(())
        })?
    })
}

pub(super) async fn wheel(
    handle: gpui::WindowHandle<Workspace>,
    app: &mut gpui::AsyncApp,
    delta: f32,
) -> Result<()> {
    use gpui::{ScrollDelta, ScrollEvent, point};
    use std::time::Duration;
    handle.update(app, |ws, w, cx| {
        let area = ws.palette_area().unwrap();
        let position = ws.metrics.at((area.x + 2) as f32, (area.y + 4) as f32);
        ws.scroll(
            &ScrollEvent {
                position,
                delta: ScrollDelta::Lines(point(0., delta)),
                ..Default::default()
            },
            w,
            cx,
        );
    })?;
    for _ in 0..10 {
        app.background_executor()
            .timer(Duration::from_millis(35))
            .await;
        handle.update(app, |ws, w, cx| {
            ws.scroll_frame([nanobug::animation::scroll::ScrollInput::Advance; 3], w, cx)
        })?;
    }
    Ok(())
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_center_more_shows_position_only_on_overflow_and_reaches_reset() -> Result<()> {
    use super::super::palette::{capture, click as press, visible_palette};
    use gpui::{AppContext, px, size};
    use nanobug::i18n::text;
    let temp = tempfile::tempdir()?;
    let keys = temp.path().join("profile/data/keymaps");
    fs::create_dir_all(&keys)?;
    let file = keys.join("user.toml");
    let original = "[[bindings]]\nkeys='F8'\ncommand='buffer.pin'\n";
    fs::write(&file, original)?;
    run_config_test(temp.path(), async move |handle, app| {
        let header =
            |ws: &Workspace, cx: &gpui::App| ws.popup_panel.read(cx).row_labels(1).concat();
        handle.update(app, |ws, w, cx| -> Result<()> {
            open(ws, json!({"command":"buffer.pin"}), w, cx)?;
            input(ws, "tab m", w, cx)?;
            ensure!(header(ws, cx) == text("key_center.actions"));
            Ok(())
        })??;
        app.update_window(handle.into(), |_, w, _| w.resize(size(px(570.), px(365.))))?;
        app.background_executor()
            .timer(std::time::Duration::from_millis(150))
            .await;
        // Offscreen windows only run layout when the application draws them.
        app.update_window(handle.into(), |_, w, cx| w.draw(cx).clear(cx))?;
        let count = handle.update(app, |ws, _, cx| -> Result<usize> {
            let label = header(ws, cx);
            ensure!(
                label.contains(text("key_center.actions")),
                "hidden menu title: {label}"
            );
            let total = label
                .split_once("1/")
                .and_then(|(_, s)| s.trim().parse().ok())
                .ok_or_else(|| anyhow::anyhow!("hidden additional actions: {label}"))?;
            ensure!(
                total
                    > ws.palette
                        .as_ref()
                        .unwrap()
                        .body(ws.palette_area().unwrap())
                        .h
            );
            Ok(total)
        })??;
        wheel(handle, app, -100.).await?;
        let last = handle.update(app, |ws, _, cx| -> Result<_> {
            let a = ws.palette_area().unwrap();
            let end = ws.palette.as_ref().unwrap().body(a).h - 1;
            let row = ws.palette_body.read(cx).row_labels(end).concat();
            let reset = text("key_center.reset")
                .split("(&")
                .next()
                .unwrap()
                .replace('&', "");
            ensure!(row.contains(&reset), "wheel missed last item: {row}");
            Ok(ws
                .metrics
                .at((a.x + 5) as f32, (a.y + 4 + end) as f32 + 0.5))
        })??;
        press(handle, app, last)?;
        handle.update(app, |ws, w, cx| -> Result<()> {
            ensure!(visible_palette(ws, cx).contains("keymaps/user.toml"));
            input(ws, "escape m pagedown pagedown pagedown", w, cx)?;
            ensure!(
                header(ws, cx).ends_with(&format!("{count}/{count}")),
                "{}",
                header(ws, cx)
            );
            Ok(())
        })??;
        wheel(handle, app, -100.).await?;
        capture(handle, app, "center-more-end-small").await?;
        handle.update(app, |ws, w, cx| -> Result<()> {
            input(ws, "enter", w, cx)?;
            ensure!(visible_palette(ws, cx).contains("keymaps/user.toml"));
            input(ws, "escape m escape", w, cx)?;
            ensure!(
                visible_palette(ws, cx).contains("buffer.pin")
                    && fs::read_to_string(file)? == original
            );
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_center_prefix_stays_on_the_original_binding_when_selecting_rows() -> Result<()> {
    run_key_test(async move |handle, app| {
        let (first, row) = handle.update(app, |ws, w, cx| -> Result<_> {
            super::super::fields::session_keys(
                ws,
                json!([{"keys":"F8 F9","modal":"keymap","command":"keymap.control",
                    "args":{"action":"edit"},"timeout_ms":4000}]),
                w,
                cx,
            )?;
            open(ws, json!({}), w, cx)?;
            input(ws, "tab home f8", w, cx)?;
            ensure!(ws.keymap.resolver.prefix().is_some() && !ws.accepts_native_text());
            let list = ws.palette.as_ref().unwrap();
            let body = list.body(ws.palette_area().unwrap());
            Ok((
                list.navigation_target(),
                ws.metrics.at(body.x as f32 + 4., body.y as f32 + 1.5),
            ))
        })??;
        native_test::click(handle, app, row)?;
        let second = handle.update(app, |ws, w, cx| -> Result<_> {
            let selected = ws.palette.as_ref().unwrap().navigation_target();
            ensure!(first != selected && !ws.accepts_native_text());
            input(ws, "f9", w, cx)?;
            ensure!(ws.palette.as_ref().and_then(|p| p.assignment()).is_some());
            input(ws, "f8", w, cx)?;
            ensure!(ws.keymap.resolver.prefix().is_some());
            Ok(selected)
        })??;
        wheel(handle, app, -8.).await?;
        handle.update(app, |ws, w, cx| -> Result<()> {
            let list = ws.palette.as_ref().unwrap();
            ensure!(list.navigation_target() != second && !ws.accepts_native_text());
            let command = list.assignment().unwrap().0.entry.command.clone();
            input(ws, "f9", w, cx)?;
            ensure!(ws.palette.as_ref().and_then(|p| p.assignment()).is_some());
            input(ws, "f8 f9", w, cx)?;
            let draft = ws.palette.as_ref().and_then(|p| p.draft()).unwrap();
            ensure!(draft.entry.command == command && !w.is_window_active());
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_center_scroll_and_ime_follow_only_the_active_page() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            open(ws, json!({}), w, cx)?;
            ws.replace_and_mark_text_in_range(None, "尚未上屏", Some(4..4), w, cx);
            ensure!(ws.marked_text_range(w, cx).is_some());
            click(ws, 4, 4, w, cx)?;
            ensure!(
                ws.marked_text_range(w, cx).is_none() && !ws.accepts_native_text(),
                "preedit crossed into the list"
            );
            input(ws, "tab", w, cx)?;
            ensure!(
                ws.accepts_native_text(),
                "first command after leaving composition went missing"
            );
            ws.replace_and_mark_text_in_range(None, "buffer", Some(6..6), w, cx);
            ws.replace_text_in_range(None, "buffer.pin", w, cx);
            input(ws, "enter down enter", w, cx)?;
            ensure!(ws.accepts_native_text());
            ws.replace_and_mark_text_in_range(None, "未完成", Some(3..3), w, cx);
            click(ws, 3, 2, w, cx)?;
            ensure!(
                ws.marked_text_range(w, cx).is_none() && !ws.accepts_native_text(),
                "recording retained a preedit"
            );
            input(ws, "f8", w, cx)?;
            click(ws, 3, 2, w, cx)?;
            input(ws, "escape ctrl-a backspace tab", w, cx)?;
            ensure!(!ws.accepts_native_text());
            Ok(())
        })??;
        let first = handle.update(app, |ws, _, cx| {
            ws.palette_body.read(cx).row_labels(0).concat()
        })?;
        let mut last = String::new();
        for (delta, expect_start) in [(-3., false), (-9., false), (500., true), (4., true)] {
            wheel(handle, app, delta).await?;
            let now = handle.update(app, |ws, _, cx| {
                ws.palette_body.read(cx).row_labels(0).concat()
            })?;
            ensure!(
                (now == first) == expect_start,
                "scroll direction or boundary mismatch {delta}: {first}, {now}"
            );
            if !expect_start {
                ensure!(now != last, "successive wheel events stalled");
            }
            last = now;
        }
        handle.update(app, |ws, w, cx| -> Result<()> {
            input(ws, "pagedown pageup escape", w, cx)?;
            ensure!(
                !ws.modal_open()
                    && ws.projects.active().editor.vim().doc.text == "abcd"
                    && !ws.projects.active().editor.buffer().pinned()
            );
            Ok(())
        })?
    })
}
