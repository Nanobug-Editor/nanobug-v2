//! Real command entries and native input share guarded, per-project layout history.
use super::{fields::session_keys, *};
use nanobug::commands::Status;

mod focus;

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_command_coverage_drag_cancel_rebind_restores_initial_width() -> Result<()> {
    use gpui::{MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, point, px};
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            session_keys(
                ws,
                json!([
                    {"modal":"divider","keys":"Escape","unbind":true},
                    {"modal":"divider","keys":"F8","command":"workspace.cancel_drag"}
                ]),
                w,
                cx,
            )?;
            ws.execute_command("settings.open", json!({}), Call::user(Source::Menu), w, cx)
                .into_ready()
                .unwrap()?;
            let (initial, band) = ws.settings_divider().unwrap();
            let start = band.center();
            let end = start + point(px(ws.metrics.cw * 5.), px(0.));
            for cancel in [true, false] {
                ws.mouse_down(
                    &MouseDownEvent {
                        button: MouseButton::Left,
                        position: start,
                        click_count: 1,
                        ..Default::default()
                    },
                    w,
                    cx,
                );
                ws.mouse_move(
                    &MouseMoveEvent {
                        pressed_button: Some(MouseButton::Left),
                        position: end,
                        ..Default::default()
                    },
                    w,
                    cx,
                );
                ensure!(ws.settings_divider().unwrap().0 == initial + 5);
                if cancel {
                    key(ws, "escape", false, w, cx)?;
                    ensure!(
                        ws.pane_resize.is_some() && ws.settings_divider().unwrap().0 == initial + 5
                    );
                    key(ws, "f8", false, w, cx)?;
                    ensure!(
                        ws.pane_resize.is_none() && ws.settings_divider().unwrap().0 == initial
                    );
                }
                ws.mouse_up(
                    &MouseUpEvent {
                        button: MouseButton::Left,
                        position: end,
                        ..Default::default()
                    },
                    w,
                    cx,
                );
                ensure!(ws.pane_resize.is_none());
                ensure!(
                    ws.settings_divider().unwrap().0 == if cancel { initial } else { initial + 5 }
                );
            }
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_command_coverage_scroll_divider_and_background_sources() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            let user = || Call::user(Source::Keyboard);
            let path = ws.projects.active().root.join("long.rs");
            fs::write(&path, "abcdef".repeat(125) + &"\nline".repeat(300))?;
            ws.open(path, w, cx);
            ws.execute_command("editor.scroll", json!({"rows":20}), user(), w, cx)
                .into_ready()
                .unwrap()?;
            ws.scroll_epoch -= std::time::Duration::from_secs(1);
            ws.scroll_frame([nanobug::animation::scroll::ScrollInput::Advance; 3], w, cx);
            ensure!(ws.projects.active().editor.buffer().scroll.y().position() == 20.);
            ws.execute_command("editor.scroll", json!({"rows":-2000}), user(), w, cx)
                .into_ready()
                .unwrap()?;
            ws.scroll_epoch -= std::time::Duration::from_secs(1);
            ws.scroll_frame([nanobug::animation::scroll::ScrollInput::Advance; 3], w, cx);
            ensure!(ws.projects.active().editor.buffer().scroll.y().position() == 0.);
            ensure!(
                ws.execute_command("settings.set_divider", json!({"width":14}), user(), w, cx)
                    .status()
                    == Status::Unavailable
            );
            ws.execute_command("settings.open", json!({}), user(), w, cx)
                .into_ready()
                .unwrap()?;
            ws.execute_command("settings.set_divider", json!({"width":14}), user(), w, cx)
                .into_ready()
                .unwrap()?;
            ensure!(ws.settings_divider().unwrap().0 == ws.settings_area().x + 14);
            ensure!(
                ws.execute_command("editor.scroll", json!({"rows":2}), user(), w, cx)
                    .status()
                    == Status::Unavailable
            );
            ensure!(
                ws.execute_command("files.observe_changes", json!({}), user(), w, cx)
                    .status()
                    == Status::Denied
            );
            ensure!(
                ws.execute_command(
                    "files.observe_changes",
                    json!({}),
                    Call::background(["files.observe_changes"]),
                    w,
                    cx
                )
                .status()
                    == Status::Unavailable
            );
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_command_coverage_enew_and_listing_keep_authority_and_document() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            let original = ws.projects.active().editor.buffer().id;
            ensure!(submit_window(ws, w, cx, "buffers", &[])? == Status::Denied);
            ensure!(submit_window(ws, w, cx, "enew", &[])? == Status::Denied);
            ensure!(ws.projects.active().editor.buffer().id == original);
            ensure!(submit_window(ws, w, cx, "enew", &["buffer.new"])? == Status::Success);
            let editor = &ws.projects.active().editor;
            ensure!(editor.buffer().id != original && editor.vim().doc.text.is_empty());
            ensure!(
                editor
                    .buffers()
                    .iter()
                    .any(|b| b.id == original && b.vim.doc.text == "abcd")
            );
            let before = ws.projects.active().split_count();
            let denied =
                Call::restricted(nanobug::commands::Origin::User(Source::Menu), ["edit.vim"]);
            use nanobug::commands::GuardedValue;
            let text = GuardedValue::protected_text(String::from("one\ntwo").into(), "edit.vim")?;
            let args = GuardedValue::object([("text", text)]);
            ensure!(
                ws.execute_guarded_command("workspace.open_listing", args.clone(), denied, w, cx)
                    .status()
                    == Status::Denied
            );
            ensure!(ws.projects.active().split_count() == before);
            ws.execute_guarded_command(
                "workspace.open_listing",
                args,
                Call::user(Source::Menu),
                w,
                cx,
            )
            .into_ready()
            .unwrap()?;
            ensure!(ws.projects.active().split_count() == before + 1);
            let vim = ws.projects.active().editor.vim();
            ensure!(vim.doc.text == "one\ntwo" && !vim.is_read_only());
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_command_coverage_spelldump_uses_the_guarded_listing() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            let original = ws.projects.active().active_editor_id();
            let before = ws.projects.active().split_count();
            ensure!(submit_window(ws, w, cx, "spelldump", &[])? == Status::Denied);
            ensure!(ws.projects.active().split_count() == before);
            let status = submit_window(ws, w, cx, "spelldump", &["workspace.split_horizontal"])?;
            ensure!(status == Status::Success, "spelldump: {status:?}");
            let project = ws.projects.active();
            ensure!(project.split_count() == before + 1);
            ensure!(project.editor_by_id(original).unwrap().vim().doc.text == "abcd");
            let vim = project.editor.vim();
            ensure!(!vim.is_read_only() && vim.doc.text.lines().any(|word| word == "walked"));
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_command_coverage_ex_locations_check_grants_and_reuse_the_preview() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            let original = ws.projects.active().active_editor_id();
            let before = ws.projects.active().split_count();
            let split = &["workspace.split_horizontal"];
            let preview = &["preview.open"];
            ensure!(submit_window(ws, w, cx, "isplit /cd/", &[])? == Status::Denied);
            ensure!(submit_window(ws, w, cx, "psearch /cd/", &[])? == Status::Denied);
            ensure!(ws.projects.active().split_count() == before);
            let path = ws.projects.active().root.join("include.txt");
            fs::write(&path, "one\ntwo")?;
            let denied = Call::restricted(
                nanobug::commands::Origin::User(Source::Menu),
                ["workspace.split_horizontal"],
            );
            ensure!(
                ws.execute_command(
                    "workspace.open_location",
                    json!({"path":path}),
                    denied,
                    w,
                    cx
                )
                .status()
                    == Status::Denied
            );
            let mut preview_id = None;
            for (cmd, cursor) in [("psearch /cd/", 2), ("psearch /bc/", 1)] {
                let status = submit_window(ws, w, cx, cmd, preview)?;
                ensure!(status == Status::Success, "{cmd}: {status:?}");
                let project = ws.projects.active();
                ensure!(project.active_editor_id() == original);
                ensure!(project.split_count() == before + 1);
                let id = project.preview_pane().unwrap();
                ensure!(*preview_id.get_or_insert(id) == id);
                ensure!(project.editor_by_id(id).unwrap().vim().doc.cursor == cursor);
                ensure!(project.editor.vim().doc.cursor == 0);
            }
            ensure!(submit_window(ws, w, cx, "isplit /cd/", split)? == Status::Success);
            let project = ws.projects.active();
            ensure!(project.split_count() == before + 2);
            ensure!(project.active_editor_id() != original);
            ensure!(project.editor.vim().doc.cursor == 2);
            Ok(())
        })?
    })
}

fn submit_window(
    ws: &mut Workspace,
    w: &mut Window,
    cx: &mut Context<Workspace>,
    command: &str,
    permissions: &[&str],
) -> Result<Status> {
    use nanobug::commands::Origin;
    key(ws, "shift-;", false, w, cx)?;
    ws.deliver_typed_text(command, w, cx);
    let call = Call::restricted(
        Origin::User(Source::Keyboard),
        std::iter::once("edit.vim").chain(permissions.iter().copied()),
    );
    Ok(ws
        .execute_command("vim.prompt.submit", json!({}), call, w, cx)
        .status())
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_ex_resize_and_syncbind_check_permissions_and_restore_split_layout() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            ws.execute_command(
                "workspace.split_horizontal",
                json!({}),
                Call::user(Source::Direct),
                w,
                cx,
            )
            .into_ready()
            .unwrap()?;
            let before = ws.active_editor_area().h;
            let source = ws.projects.active().active_editor_id();
            for command in ["resize 5", "syncbind"] {
                let denied = submit_window(ws, w, cx, command, &[])?;
                ensure!(denied == Status::Denied, "{command}: {denied:?}");
                ensure!(ws.active_editor_area().h == before);
            }
            let grants = &["workspace.resize"];
            ensure!(submit_window(ws, w, cx, "99resize 5", grants)? == Status::Unavailable);
            ensure!(ws.active_editor_area().h == before);
            ensure!(submit_window(ws, w, cx, "resize 5", grants)? == Status::Success);
            let resized = ws.active_editor_area().h;
            ensure!(
                resized < before,
                "expected reduced view height {before} to {resized}"
            );
            ensure!(submit_window(ws, w, cx, "2resize -1", grants)? == Status::Success);
            ensure!(ws.projects.active().active_editor_id() == source);
            ensure!(ws.active_editor_area().h == resized + 1);
            for height in [resized, before] {
                ws.execute_command(
                    "workspace.undo_layout",
                    json!({}),
                    Call::user(Source::Direct),
                    w,
                    cx,
                )
                .into_ready()
                .unwrap()?;
                ensure!(ws.active_editor_area().h == height);
            }
            ensure!(
                submit_window(ws, w, cx, "syncbind", &["workspace.sync_scroll"])?
                    == Status::Success
            );
            Ok(())
        })?
    })
}

#[test]
#[ignore = "requires an isolated native Windows workspace and ConPTY"]
fn native_terminal_startinsert_requires_input_permission_from_the_prompt() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            key(ws, "ctrl-/", false, w, cx)?;
            key(ws, "escape", false, w, cx)?;
            ensure!(ws.terminal_keys_active() && !ws.accepts_native_text());
            for line in ["startinsert", "stopinsert"] {
                let status = submit_window(ws, w, cx, line, &[])?;
                ensure!(status == Status::Denied, "{line} {status:?}");
                ensure!(ws.terminal_input_editor().is_none());
            }
            ensure!(
                submit_window(ws, w, cx, "stopinsert", &["terminal.review"])? == Status::Success
            );
            ensure!(ws.terminal_input_editor().is_none());
            ensure!(
                submit_window(ws, w, cx, "startinsert!", &["terminal.input"])? == Status::Success
            );
            ensure!(ws.terminal_input_editor().is_some());
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_ex_helpclose_checks_authority_and_closes_only_the_help_pane() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            let source = ws.projects.active().active_editor_id();
            ensure!(
                submit_window(ws, w, cx, "help", &["vim.help", "file.open"])? == Status::Success
            );
            ensure!(ws.projects.active().editor.vim().is_help());
            ws.execute_command(
                "workspace.focus",
                json!({"pane":source}),
                Call::user(Source::Pointer),
                w,
                cx,
            )
            .into_ready()
            .unwrap()?;
            let denied = submit_window(ws, w, cx, "helpclose", &[])?;
            ensure!(denied == Status::Denied, "helpclose {denied:?}");
            ensure!(ws.projects.active().split_count() == 2);
            let grants = &["workspace.close_window"];
            ensure!(submit_window(ws, w, cx, "helpclose", grants)? == Status::Success);
            ensure!(ws.projects.active().active_editor_id() == source);
            ensure!(ws.projects.active().split_count() == 1);
            ensure!(submit_window(ws, w, cx, "helpclose", grants)? == Status::Unavailable);
            ensure!(ws.projects.active().editor.vim().doc.text == "abcd");
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_ex_preview_buffer_keeps_authority_focus_and_nested_results() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            let source = ws.projects.active().active_editor_id();
            let denied = submit_window(ws, w, cx, "pbuffer", &[])?;
            ensure!(denied == Status::Denied, "pbuffer {denied:?}");
            ensure!(ws.projects.active().preview_pane().is_none());
            let grants = &["preview.open"];
            let search = submit_window(ws, w, cx, "pbuffer +/bc", grants)?;
            ensure!(search == Status::Success, "preview search {search:?}");
            ensure!(ws.projects.active().active_editor_id() == source);
            let pane = ws.projects.active().preview_pane().unwrap();
            ensure!(
                ws.projects
                    .active()
                    .editor_by_id(pane)
                    .unwrap()
                    .vim()
                    .doc
                    .cursor
                    == 1
            );
            ensure!(ws.projects.active().editor.vim().doc.cursor == 0);
            let trust = submit_window(ws, w, cx, "pbuffer +trust", grants)?;
            ensure!(trust == Status::Denied, "nested trust {trust:?}");
            ensure!(ws.shortcut_modal().is_none());
            ensure!(submit_window(ws, w, cx, "pbuffer 99999", grants)? == Status::Failed);
            ensure!(ws.projects.active().preview_pane() == Some(pane));
            ensure!(ws.projects.active().active_editor_id() == source);
            ensure!(submit_window(ws, w, cx, "pclose", &["preview.close"])? == Status::Success);
            ensure!(ws.projects.active().preview_pane().is_none());
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_preview_path_failure_cannot_reuse_the_previous_success() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            let source = ws.projects.active().active_editor_id();
            let root = ws.projects.active().root.clone();
            fs::write(root.join("preview.txt"), "kept preview")?;
            let open =
                |ws: &mut Workspace, path: &str, w: &mut Window, cx: &mut Context<Workspace>| {
                    ws.execute_command(
                        "preview.open",
                        json!({"path":path}),
                        Call::user(Source::Palette),
                        w,
                        cx,
                    )
                    .status()
                };
            ensure!(open(ws, "preview.txt", w, cx) == Status::Success);
            let pane = ws.projects.active().preview_pane().unwrap();
            let failed = open(ws, ".", w, cx);
            ensure!(failed == Status::Failed, "existing preview: {failed:?}");
            ensure!(ws.projects.active().active_editor_id() == source);
            ensure!(ws.projects.active().preview_pane() == Some(pane));
            ensure!(
                ws.projects
                    .active()
                    .editor_by_id(pane)
                    .unwrap()
                    .vim()
                    .doc
                    .text
                    == "kept preview"
            );
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_hidden_pane_toasts_only_offer_live_recovery_keys() -> Result<()> {
    use crate::grid::render::MessageLevel;
    use nanobug::{commands::Status, i18n::Locale};

    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            let labels = match nanobug::i18n::locale() {
                Locale::English => [
                    "Explorer closed. Reopen: F8",
                    "This is the last pane. Quit: F10",
                    "Editor closed. Reopen: F9",
                    "Explorer closed.",
                ],
                Locale::SimplifiedChinese => [
                    "已关闭文件管理器。恢复: F8",
                    "这是最后一个窗格。退出: F10",
                    "已关闭编辑区。恢复: F9",
                    "已关闭文件管理器。",
                ],
            };
            let check = |ws: &Workspace, index: usize| -> Result<()> {
                let level = if index == 1 {
                    MessageLevel::Warning
                } else {
                    MessageLevel::Info
                };
                ensure!(
                    ws.notifications
                        .latest()
                        .is_some_and(|toast| toast.matches_message(level, labels[index])),
                    "missing recovery toast {}",
                    labels[index]
                );
                ensure!(ws.projects.active().status.is_empty());
                Ok(())
            };
            ws.replace_keymap(
                Keymap::new([
                    Binding::new(Layer::User, "F8", "explorer.toggle")?.focus("editor"),
                    Binding::new(Layer::User, "F9", "workspace.focus")?
                        .focus("explorer")
                        .args(json!({"direction":"editor"})),
                    Binding::new(Layer::User, "F10", "workspace.close_window")?
                        .focus("editor")
                        .args(json!({"quit":true})),
                ]),
                cx,
            );
            let close = |ws: &mut Workspace, args, w: &mut Window, cx: &mut Context<Workspace>| {
                ws.execute_command(
                    "workspace.close_window",
                    args,
                    Call::user(Source::Pointer),
                    w,
                    cx,
                )
                .status()
            };
            key(ws, "f8", false, w, cx)?;
            ensure!(ws.projects.active().hidden_pane == Some(Focus::Manager));
            check(ws, 0)?;
            ensure!(close(ws, json!({}), w, cx) == Status::Unavailable);
            check(ws, 1)?;
            key(ws, "f8", false, w, cx)?;
            ensure!(close(ws, json!({"target":"editor"}), w, cx) == Status::Success);
            ensure!(ws.projects.active().hidden_pane == Some(Focus::Editor));
            check(ws, 2)?;
            key(ws, "f9", false, w, cx)?;
            ensure!(
                ws.projects.active().hidden_pane.is_none()
                    && ws.projects.active().focus == Focus::Editor
            );
            ws.replace_keymap(Keymap::new([]), cx);
            ensure!(close(ws, json!({"target":"explorer"}), w, cx) == Status::Success);
            check(ws, 3)?;
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_ex_layout_preferences_and_trust_keep_the_original_authority() -> Result<()> {
    use crate::ui::theme::ThemeChoice;

    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            let path = ws.appearance_settings_path.clone().unwrap();
            let saved = fs::read(&path).ok();
            for command in [
                "trust",
                "language messages en",
                "colorscheme light",
                "theme light",
                "zoom 150",
                "fontsize 18",
            ] {
                let result = submit_window(ws, w, cx, command, &[])?;
                ensure!(result == Status::Denied, "{command}: {result:?}");
                ensure!(ws.shortcut_modal().is_none());
                ensure!(fs::read(&path).ok() == saved);
            }
            let grants = &["ui.set_appearance"];
            ensure!(submit_window(ws, w, cx, "colorscheme light", grants)? == Status::Success);
            ensure!(ws.appearance.theme == ThemeChoice::Light);
            let saved = fs::read_to_string(&path)?;
            ensure!(saved.contains("theme = \"light\""));
            ws.appearance_settings_path = Some(ws.projects.active().root.clone());
            ensure!(submit_window(ws, w, cx, "theme dark", grants)? == Status::Failed);
            ensure!(ws.appearance.theme == ThemeChoice::Light);
            ensure!(fs::read_to_string(path)? == saved);

            use nanobug::i18n::{self, Locale};
            let previous = i18n::locale();
            let command = if previous == Locale::English {
                "language messages zh-CN"
            } else {
                "language messages en"
            };
            let failed = submit_window(ws, w, cx, command, &["ui.set_locale"]);
            let unchanged = i18n::locale() == previous;
            i18n::set_locale(previous);
            ensure!(
                failed? == Status::Failed && unchanged,
                "failed locale write must keep the previous language"
            );
            for command in ["language messages xyz", "language ctype en"] {
                ensure!(submit_window(ws, w, cx, command, &["ui.set_locale"])? == Status::Failed);
            }
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_wincmd_reports_missing_windows_without_bypassing_permissions() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            let original = ws.projects.active().active_editor_id();
            for (key, id) in [
                ("P", "preview.focus"),
                ("z", "preview.close"),
                ("T", "workspace.move_to_tabpage"),
            ] {
                let line = format!("wincmd {key}");
                let denied = submit_window(ws, w, cx, &line, &[])?;
                ensure!(denied == Status::Denied, "{line} without {id}: {denied:?}");
                let status = submit_window(ws, w, cx, &line, &[id])?;
                ensure!(status == Status::Unavailable, "{line}: {status:?}");
                ensure!(ws.projects.active().active_editor_id() == original);
            }
            Ok(())
        })?
    })
}

#[test]
#[ignore = "requires an isolated native Windows workspace and ConPTY"]
fn native_terminal_masked_find_drops_its_count_before_the_next_action() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            let mut bindings = super::super::defaults();
            bindings.push(
                Binding::unbind(Layer::User, "f")?
                    .focus("terminal")
                    .mode("browse"),
            );
            bindings.push(
                Binding::new(Layer::User, "F8", "terminal.search")?
                    .focus("terminal")
                    .mode("browse")
                    .args(json!({"action":"find"})),
            );
            ws.replace_keymap(Keymap::new(bindings), cx);
            for stroke in ["ctrl-/", "escape", "2"] {
                key(ws, stroke, false, w, cx)?;
            }
            ensure!(ws.projects.active().editor.terminal().unwrap().counting());
            key(ws, "f", false, w, cx)?;
            let editor = &ws.projects.active().editor;
            ensure!(!editor.vim().awaits_literal_argument());
            ensure!(
                !editor.terminal().unwrap().counting(),
                "the masked find leaked a count"
            );
            key(ws, "f8", false, w, cx)?;
            ensure!(ws.projects.active().editor.vim().awaits_literal_argument());
            ws.deliver_typed_text("A", w, cx);
            ensure!(ws.terminal_keys_active() && !ws.accepts_native_text());
            Ok(())
        })?
    })
}

#[test]
#[ignore = "requires an isolated native Windows workspace and ConPTY"]
fn native_terminal_click_discards_partial_copy_and_checks_the_view() -> Result<()> {
    use crate::grid::windows::editor::EditorWindow;
    use gpui::{MouseButton, MouseDownEvent};
    use nanobug::commands::{Host, TargetKind};

    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            let source = ws.projects.active().active_editor_id();
            key(ws, "ctrl-/", false, w, cx)?;
            key(ws, "escape", false, w, cx)?;
            for stroke in ["2", "y", "3"] {
                key(ws, stroke, false, w, cx)?;
            }
            let terminal = ws.projects.active().editor.terminal().unwrap();
            ensure!(terminal.pending_copy() && terminal.counting());
            let area = EditorWindow::terminal_viewport(ws.active_editor_area());
            let position = area
                .metrics(ws.metrics)
                .at(area.cells.x as f32 + 1.5, area.cells.y as f32 + 0.5);
            ws.mouse_down(
                &MouseDownEvent {
                    position,
                    button: MouseButton::Left,
                    click_count: 1,
                    ..Default::default()
                },
                w,
                cx,
            );
            let terminal = ws.projects.active().editor.terminal().unwrap();
            ensure!(
                !terminal.pending_copy() && !terminal.counting(),
                "the mouse click retained a half-finished yank"
            );
            let captured = ws.resolve(TargetKind::Document, &Default::default())?;
            let click = Call::user(Source::Pointer).with_target(captured);
            let place =
                |ws: &mut Workspace, column, w: &mut Window, cx: &mut Context<Workspace>| {
                    ws.execute_command(
                        "terminal.place_cursor",
                        json!({"column":column,"row":0}),
                        click.clone(),
                        w,
                        cx,
                    )
                    .status()
                };
            key(ws, "i", false, w, cx)?;
            ensure!(ws.terminal_input_editor().is_some());
            ensure!(place(ws, usize::MAX, w, cx) == Status::Failed);
            ensure!(ws.terminal_input_editor().is_some());
            ensure!(place(ws, 1, w, cx) == Status::Success);
            ensure!(ws.terminal_input_editor().is_none());
            ws.execute_command(
                "workspace.focus",
                json!({"pane":source}),
                Call::user(Source::Pointer),
                w,
                cx,
            )
            .into_ready()
            .unwrap()?;
            ensure!(place(ws, 1, w, cx) == Status::Unavailable);
            ensure!(ws.projects.active().active_editor_id() == source);
            ensure!(ws.projects.active().editor.vim().doc.text == "abcd");
            Ok(())
        })?
    })
}

#[test]
#[ignore = "requires an isolated native Windows workspace and ConPTY"]
fn native_terminal_ex_is_rebindable_only_in_vim_review_mode() -> Result<()> {
    use nanobug::vim::Mode;

    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            key(ws, "ctrl-/", false, w, cx)?;
            ensure!(ws.terminal_input_editor().is_some());
            key(ws, "shift-;", false, w, cx)?;
            ensure!(ws.terminal_input_editor().is_some());
            key(ws, "escape", false, w, cx)?;
            key(ws, "shift-;", false, w, cx)?;
            ensure!(
                ws.projects.active().editor.vim().mode == Mode::Command,
                "terminal review did not open Ex"
            );
            key(ws, "escape", false, w, cx)?;
            for binding in [
                json!({"keys":":","focus":"terminal","mode":"browse","unbind":true}),
                json!({"keys":"F8","focus":"terminal","mode":"browse","command":"terminal.open_ex"}),
            ] {
                ws.execute_command(
                    "keymap.edit",
                    json!({"scope":"session","binding":binding}),
                    Call::user(Source::Palette),
                    w,
                    cx,
                )
                .into_ready()
                .unwrap()?;
            }
            key(ws, "shift-;", false, w, cx)?;
            ensure!(ws.terminal_keys_active() && !ws.accepts_native_text());
            for enabled in [false, true] {
                ws.execute_command(
                    "keymap.set_vim",
                    json!({"scope":"project", "enabled":enabled}),
                    Call::user(Source::Menu),
                    w,
                    cx,
                )
                .into_ready()
                .unwrap()?;
                if !enabled {
                    key(ws, "f8", false, w, cx)?;
                    key(ws, "/", false, w, cx)?;
                    ensure!(ws.terminal_keys_active() && !ws.accepts_native_text());
                    ensure!(ws.vim_command_disabled("terminal.open_ex"));
                }
            }
            key(ws, "f8", true, w, cx)?;
            ensure!(ws.terminal_keys_active());
            key(ws, "f8", false, w, cx)?;
            ensure!(ws.projects.active().editor.vim().mode == Mode::Command);
            ws.deliver_typed_text("close", w, cx);
            let result = ws.execute_command(
                "vim.prompt.submit",
                json!({}),
                Call::user(Source::Keyboard),
                w,
                cx,
            );
            ensure!(result.status() == Status::Success, "{:?}", result.into_ready());
            ensure!(ws.projects.active().split_count() == 1);
            ensure!(ws.projects.active().editor.vim().doc.text == "abcd");
            Ok(())
        })?
    })
}

#[test]
#[ignore = "requires an isolated native Windows workspace and ConPTY"]
fn native_terminal_ex_keeps_the_callers_grants_and_waits_for_a_program() -> Result<()> {
    use nanobug::commands::Origin;

    run_key_test(async move |handle, app| {
        for (line, grants, answer) in [
            ("terminal", &[][..], None),
            ("terminal pause", &["terminal.open"][..], None),
            ("terminal pause", &["shell.run"][..], None),
            (
                "terminal pause",
                &["terminal.open", "shell.run"][..],
                Some("escape"),
            ),
            (
                "vertical terminal pause",
                &["terminal.open", "shell.run"][..],
                Some("y"),
            ),
        ] {
            let job = handle.update(app, |ws, w, cx| -> Result<_> {
                key(ws, "shift-;", false, w, cx)?;
                ws.deliver_typed_text(line, w, cx);
                let job = ws.execute_command(
                    "vim.prompt.submit",
                    json!({}),
                    Call::restricted(
                        Origin::User(Source::Keyboard),
                        std::iter::once("edit.vim").chain(grants.iter().copied()),
                    ),
                    w,
                    cx,
                );
                ensure!(
                    ws.projects.active().editor.terminal().is_none()
                        && ws.projects.active().split_count() == 1,
                    "{line} launched before authorization"
                );
                if let Some(answer) = answer {
                    ensure!(job.status() == Status::Running && ws.command_prompt.is_some());
                    key(ws, answer, false, w, cx)?;
                } else {
                    ensure!(job.status() == Status::Denied && ws.command_prompt.is_none());
                }
                Ok(job)
            })??;
            let result = job.wait_guarded().await;
            match answer {
                Some("y") => {
                    result?;
                    handle.update(app, |ws, _, _| -> Result<()> {
                        ensure!(ws.projects.active().split_count() == 2);
                        ensure!(ws.terminal_input_editor().is_some());
                        Ok(())
                    })??;
                }
                Some(_) => ensure!(result.is_err_and(|e| e.status == Status::Cancelled)),
                None => ensure!(result.is_err_and(|e| e.status == Status::Denied)),
            }
        }
        Ok(())
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_composite_follows_a_closed_and_reopened_file_tab() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            let path = ws.projects.active().root.join("second.txt");
            fs::write(&path, "second")?;
            ws.execute_command(
                "file.open",
                json!({"path": path, "mode": "jump"}),
                Call::user(Source::Keyboard),
                w,
                cx,
            )
            .into_ready()
            .unwrap()?;
            let catalog = toml::from_str(
                r#"
[[commands]]
id = "user.reopen"
name = "Close and reopen"
steps = [
    {command = "buffer.close"},
    {command = "edit.replace_selection", args = {text = {value = "A"}}},
    {command = "buffer.reopen"},
    {command = "edit.replace_selection", args = {text = {value = "B"}}}
]
"#,
            )?;
            ws.replace_composites(&catalog)?;
            let result = ws.execute_command(
                "user.reopen",
                json!({}),
                Call::user(Source::Keyboard),
                w,
                cx,
            );
            let editor = &ws.projects.active().editor;
            ensure!(
                result.status() == Status::Success,
                "{:?} {:?}",
                result.into_ready(),
                editor.vim().doc.path
            );
            ensure!(editor.buffers()[0].vim.doc.text == "Aabcd");
            ensure!(editor.vim().doc.text == "Bsecond");
            ensure!(fs::read_to_string(path)? == "second");
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_script_follows_its_own_tab_and_split_navigation() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            let root = ws.projects.active().root.clone();
            fs::write(root.join("second.txt"), "second")?;
            fs::write(root.join("third.txt"), "third")?;
            fs::write(
                root.join("tabs.vim"),
                "tabnew second.txt\nnormal! x\ntabprevious\nnormal! x\ntabnext\nnormal! x\n",
            )?;
            fs::write(
                root.join("panes.vim"),
                "vsplit third.txt\nnormal! x\nwincmd p\nnormal! x\n",
            )?;
            for (script, expected) in [("tabs.vim", "cond"), ("panes.vim", "ond")] {
                let task = ws.execute_command(
                    "vim.source",
                    json!({"path":script}),
                    Call::user(Source::Keyboard),
                    w,
                    cx,
                );
                let project = ws.projects.active();
                let doc = &project.editor.vim().doc;
                ensure!(
                    task.status() == Status::Success && doc.text == expected,
                    "{script}: {:?} {:?} {:?}",
                    task.into_ready(),
                    doc.path,
                    doc.text
                );
            }
            ensure!(ws.projects.active().split_count() == 2);
            ensure!(ws.projects.active().page_count() == 2);
            ensure!(fs::read_to_string(root.join("second.txt"))? == "second");
            ensure!(fs::read_to_string(root.join("third.txt"))? == "third");
            Ok(())
        })?
    })
}

#[test]
#[ignore = "requires an isolated native Windows workspace and ConPTY"]
fn native_terminal_rebinds_panel_review_once_and_live_input() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app,|ws,w,cx|->Result<()>{
            let call=Call::user(Source::Palette);
            for binding in [
                json!({"keys":"Ctrl+/","unbind":true}),
                json!({"keys":"F8","command":"terminal.toggle_panel"}),
                json!({"keys":"Escape","focus":"terminal","mode":"input","unbind":true}),
                json!({"keys":"F9","focus":"terminal","mode":"input","command":"terminal.review"}),
                json!({"keys":"F10","focus":"terminal","command":"terminal.input"}),
                json!({"keys":"F11","focus":"terminal","command":"terminal.once"}),
                json!({"keys":"F12","focus":"terminal","command":"terminal.search","args":{"action":"forward"}}),
            ] {
                ws.execute_command("keymap.edit",json!({"scope":"session","binding":binding}),call.clone(),w,cx).into_ready().unwrap()?;
            }
            key(ws,"ctrl-/",false,w,cx)?;
            ensure!(ws.projects.active().split_count()==1);
            key(ws,"f8",false,w,cx)?;
            let number=ws.projects.active().editor.vim().doc.buffer_number();
            ensure!(ws.terminal_input_editor().is_some());
            key(ws,"escape",false,w,cx)?;
            ensure!(ws.terminal_input_editor().is_some());
            key(ws,"f9",false,w,cx)?;
            ensure!(ws.terminal_keys_active() && !ws.accepts_native_text());
            key(ws,"f12",false,w,cx)?;
            ensure!(ws.projects.active().editor.vim().mode==nanobug::vim::Mode::Search);
            key(ws,"escape",false,w,cx)?;
            key(ws,"f10",false,w,cx)?;
            ensure!(ws.terminal_input_editor().is_some());
            key(ws,"f11",false,w,cx)?;
            ensure!(!ws.accepts_native_text());
            key(ws,"j",false,w,cx)?;
            ensure!(ws.terminal_input_editor().is_some());
            key(ws,"f8",false,w,cx)?;
            ensure!(ws.projects.active().split_count()==1);
            ws.execute_command("workspace.undo_layout",json!({}),call.clone(),w,cx).into_ready().unwrap()?;
            ensure!(ws.projects.active().editor.terminal().is_some());
            ensure!(ws.projects.active().editor.vim().doc.buffer_number()==number);
            ws.execute_command("workspace.redo_layout",json!({}),call,w,cx).into_ready().unwrap()?;
            ensure!(ws.projects.active().split_count()==1);
            Ok(())
        })?
    })
}

#[test]
#[ignore = "requires an isolated native Windows workspace"]
fn native_layout_commands_rebind_resize_and_protect_split_history() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app,|ws,w,cx|->Result<()>{
            let call=Call::user(Source::Palette);
            let exec=|ws:&mut Workspace,id:&str,args:serde_json::Value,w:&mut Window,cx:&mut Context<Workspace>|ws.execute_command(id,args,call.clone(),w,cx);
            ensure!(exec(ws,"workspace.undo_layout",json!({}),w,cx).status()==Status::Unavailable);
            for binding in [
                json!({"keys":"Ctrl+w v","unbind":true,"focus":"editor"}),
                json!({"keys":"F8 v","command":"workspace.split_vertical","focus":"editor","primary":true}),
                json!({"keys":"F9","command":"workspace.resize","args":{"axis":"columns","change":"grow","count":2},"focus":"editor"}),
            ]{
                exec(ws,"keymap.edit",json!({"scope":"session","binding":binding}),w,cx).into_ready().unwrap()?;
            }
            for stroke in ["ctrl-w","v"]{key(ws,stroke,false,w,cx)?;}
            ensure!(ws.projects.active().split_count()==1);
            for stroke in ["f8","v"]{key(ws,stroke,false,w,cx)?;}
            ensure!(ws.projects.active().split_count()==2);
            let first=ws.projects.active().active_editor_id();
            let original=ws.active_editor_area().w;
            for stroke in ["f9","f9","f9"]{key(ws,stroke,false,w,cx)?;}
            ensure!(ws.active_editor_area().w==original+6);
            let larger=ws.active_editor_area().w;
            for stroke in ["ctrl-w","w","ctrl-w","shift-w"]{key(ws,stroke,false,w,cx)?;}
            ensure!(ws.projects.active().active_editor_id()==first);
            key(ws,"f9",false,w,cx)?;
            exec(ws,"workspace.undo_layout",json!({}),w,cx).into_ready().unwrap()?;
            ensure!(ws.active_editor_area().w==larger);
            exec(ws,"workspace.undo_layout",json!({}),w,cx).into_ready().unwrap()?;
            ensure!(ws.active_editor_area().w==original);
            exec(ws,"workspace.undo_layout",json!({}),w,cx).into_ready().unwrap()?;
            ensure!(ws.projects.active().split_count()==1);
            exec(ws,"workspace.redo_layout",json!({}),w,cx).into_ready().unwrap()?;
            ensure!(ws.projects.active().split_count()==2);
            exec(ws,"workspace.split_horizontal",json!({"source":"empty"}),w,cx).into_ready().unwrap()?;
            key(ws,"i",false,w,cx)?;
            ws.commit_text("secret draft",w,cx);
            key(ws,"escape",false,w,cx)?;
            let undo=exec(ws,"workspace.undo_layout",json!({}),w,cx);
            ensure!(undo.status()==Status::Unavailable || undo.status()==Status::Running);
            if undo.status()==Status::Running{key(ws,"escape",false,w,cx)?;}
            ensure!(ws.projects.active().editor.modified() && ws.projects.active().split_count()==3);
            let close=exec(ws,"workspace.close_window",json!({}),w,cx);
            ensure!(close.status()==Status::Running);
            key(ws,"escape",false,w,cx)?;
            ensure!(close.status()==Status::Cancelled && ws.projects.active().editor.modified());
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_tabpage_keys_caption_ex_and_close_share_layout_history() -> Result<()> {
    use crate::grid::workspace::tabs::CaptionTarget;
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            let exec = |ws: &mut Workspace,
                        id: &str,
                        args,
                        w: &mut Window,
                        cx: &mut Context<Workspace>| {
                ws.execute_command(id, args, Call::user(Source::Palette), w, cx)
            };
            for binding in [
                json!({"keys":"<Leader> Tab Tab","unbind":true}),
                json!({"keys":"F9","command":"tabpage.new"}),
                json!({"keys":"F10","command":"tabpage.close"}),
            ] {
                exec(
                    ws,
                    "keymap.edit",
                    json!({"scope":"session","binding":binding}),
                    w,
                    cx,
                )
                .into_ready()
                .unwrap()?;
            }
            for k in ["space", "tab", "tab"] {
                key(ws, k, false, w, cx)?;
            }
            ensure!(ws.projects.active().page_count() == 1);
            key(ws, "f9", false, w, cx)?;
            ensure!(ws.projects.active().page_count() == 2);
            let new_id = ws.projects.active().active_editor_id();
            key(ws, ":", false, w, cx)?;
            ws.commit_text("tabmove 0", w, cx);
            key(ws, "enter", false, w, cx)?;
            ensure!(ws.projects.active().active_page() == 0);
            ws.activate_caption_target(CaptionTarget::Page(1), w, cx);
            ensure!(ws.projects.active().active_page() == 1);
            exec(ws, "workspace.undo_layout", json!({}), w, cx)
                .into_ready()
                .unwrap()?;
            ensure!(
                ws.projects.active().active_page() == 1
                    && ws.projects.active().active_editor_id() == new_id
            );
            key(ws, "f10", false, w, cx)?;
            ensure!(ws.projects.active().page_count() == 1);
            exec(ws, "workspace.undo_layout", json!({}), w, cx)
                .into_ready()
                .unwrap()?;
            ensure!(
                ws.projects.active().page_count() == 2
                    && ws.projects.active().active_editor_id() == new_id
            );
            key(ws, "i", false, w, cx)?;
            ws.commit_text("dirty tabpage", w, cx);
            key(ws, "escape", false, w, cx)?;
            let close = exec(ws, "tabpage.close", json!({}), w, cx);
            ensure!(close.status() == Status::Running);
            key(ws, "escape", false, w, cx)?;
            ensure!(close.status() == Status::Cancelled && ws.projects.active().editor.modified());
            let redo = exec(ws, "workspace.redo_layout", json!({}), w, cx);
            ensure!(redo.status() == Status::Unavailable);
            ensure!(
                ws.projects.active().page_count() == 2 && ws.projects.active().editor.modified()
            );
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_file_tabs_rebind_preserve_pin_order_and_refuse_stale_moves() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            let exec = |ws: &mut Workspace,
                        id: &str,
                        args,
                        w: &mut Window,
                        cx: &mut Context<Workspace>| {
                ws.execute_command(id, args, Call::user(Source::Palette), w, cx)
            };
            let p = ws.projects.active_mut();
            let a = p.root.join("first.txt");
            let b = p.root.join("second.txt");
            fs::write(&a, "alpha")?;
            fs::write(&b, "beta")?;
            p.open_editor_file(a, 0.)?;
            let first = p.editor.buffer().id;
            p.open_editor_file(b.clone(), 0.)?;
            let second = p.editor.buffer().id;
            let order = p.editor.buffers().iter().map(|b| b.id).collect::<Vec<_>>();
            ws.sync(w, cx);
            exec(ws, "buffer.pin", json!({}), w, cx)
                .into_ready()
                .unwrap()?;
            ensure!(ws.projects.active().editor.buffers()[0].id == second);
            exec(ws, "workspace.undo_layout", json!({}), w, cx)
                .into_ready()
                .unwrap()?;
            ensure!(
                ws.projects
                    .active()
                    .editor
                    .buffers()
                    .iter()
                    .map(|b| b.id)
                    .eq(order.iter().copied())
                    && !ws.projects.active().editor.buffer().pinned()
            );
            for binding in [
                json!({"keys":"<Leader> b d","unbind":true}),
                json!({"keys":"F9","command":"buffer.close"}),
                json!({"keys":"F10","command":"buffer.reopen"}),
                json!({"keys":"F11","command":"buffer.switch_alternate"}),
            ] {
                exec(
                    ws,
                    "keymap.edit",
                    json!({"scope":"session","binding":binding}),
                    w,
                    cx,
                )
                .into_ready()
                .unwrap()?;
            }
            for k in ["space", "b", "d"] {
                key(ws, k, false, w, cx)?;
            }
            ensure!(ws.projects.active().editor.buffers().len() == order.len());
            key(ws, "f11", false, w, cx)?;
            ensure!(ws.projects.active().editor.buffer().id == first);
            key(ws, "f11", false, w, cx)?;
            ensure!(ws.projects.active().editor.buffer().id == second);
            key(ws, "f9", false, w, cx)?;
            ensure!(ws.projects.active().editor.buffers().len() == order.len() - 1);
            key(ws, "f10", false, w, cx)?;
            ensure!(ws.projects.active().editor.vim().doc.path.as_ref() == Some(&b));
            let dest = ws.projects.active().active_editor_id();
            exec(
                ws,
                "workspace.split_vertical",
                json!({"source":"empty"}),
                w,
                cx,
            )
            .into_ready()
            .unwrap()?;
            let source = ws.projects.active().active_editor_id();
            let moving = ws.projects.active().editor.buffer().id;
            exec(ws, "buffer.move", json!({"pane":dest}), w, cx)
                .into_ready()
                .unwrap()?;
            ensure!(
                ws.projects.active().split_count() == 1
                    && ws.projects.active().editor.buffer().id == moving
            );
            key(ws, "i", false, w, cx)?;
            ws.commit_text("draft", w, cx);
            key(ws, "escape", false, w, cx)?;
            exec(ws, "workspace.undo_layout", json!({}), w, cx)
                .into_ready()
                .unwrap()?;
            ensure!(
                ws.projects.active().active_editor_id() == source
                    && ws.projects.active().editor.vim().doc.text == "draft"
            );
            exec(ws, "workspace.redo_layout", json!({}), w, cx)
                .into_ready()
                .unwrap()?;
            ensure!(
                ws.projects.active().active_editor_id() == dest
                    && ws.projects.active().editor.vim().doc.text == "draft"
            );
            ensure!(
                exec(ws, "buffer.move", json!({"pane":source}), w, cx).status()
                    == Status::Unavailable
            );
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_removing_all_layout_defaults_releases_the_old_keys() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            let p = ws.projects.active_mut();
            let a = p.root.join("first.txt");
            let b = p.root.join("second.txt");
            fs::write(&a, "alpha")?;
            fs::write(&b, "beta")?;
            p.open_editor_file(a, 0.)?;
            p.open_editor_file(b, 0.)?;
            let second = p.editor.buffer().id;
            let count = p.editor.buffers().len();
            ws.sync(w, cx);
            ws.replace_keymap(Keymap::new([]), cx);
            #[cfg(windows)]
            ensure!(
                !ws.editor_accepts_alt_escape(),
                "an unbound Alt+Escape must be left to Windows"
            );
            for sequence in [
                &["ctrl-h"][..],
                &["space", "e"],
                &["space", "-"],
                &["space", "b", "d"],
                &["space", "tab", "tab"],
                &["ctrl-6"],
                &["alt-escape"],
            ] {
                for k in sequence {
                    key(ws, k, false, w, cx)?;
                }
                let p = ws.projects.active();
                ensure!(
                    p.focus == Focus::Editor
                        && p.hidden_pane.is_none()
                        && p.split_count() == 1
                        && p.page_count() == 1
                        && p.editor.buffer().id == second
                        && p.editor.buffers().len() == count,
                    "stale shortcut {sequence:?}"
                );
            }
            ws.replace_keymap(Keymap::new(super::super::defaults()), cx);
            #[cfg(windows)]
            ensure!(ws.editor_accepts_alt_escape());
            key(ws, "ctrl-h", false, w, cx)?;
            ensure!(ws.projects.active().focus == Focus::Manager);
            key(ws, "ctrl-l", false, w, cx)?;
            ensure!(ws.projects.active().focus == Focus::Editor);
            for k in ["space", "p", "a"] {
                key(ws, k, false, w, cx)?;
            }
            ensure!(ws.projects.start().is_some());
            ws.execute_command(
                "workspace.undo_layout",
                json!({}),
                Call::user(Source::Direct),
                w,
                cx,
            )
            .into_ready()
            .unwrap()
            .expect_err("plain navigation");
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_title_close_restores_the_same_split_only_while_disk_matches() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            let file = ws.projects.active().root.join("split.txt");
            fs::write(&file, "first version")?;
            ws.open_editor_split(false, Some("split.txt".into()), w, cx);
            let project = ws.projects.active();
            ensure!(project.split_count() == 2);
            let (pane, id) = (project.active_editor_id(), project.editor.buffer().id);
            let action =
                |ws: &mut Workspace, id: &str, w: &mut Window, cx: &mut Context<Workspace>| {
                    ws.execute_command(id, json!({}), Call::user(Source::Direct), w, cx)
                };
            ws.close_editor_title(pane, id, w, cx);
            ensure!(ws.projects.active().split_count() == 1);
            action(ws, "workspace.undo_layout", w, cx)
                .into_ready()
                .unwrap()?;
            ensure!(ws.projects.active().active_editor_id() == pane);
            ensure!(
                ws.projects.active().editor.buffer().id == id
                    && ws.projects.active().editor.vim().doc.text == "first version"
            );
            action(ws, "workspace.redo_layout", w, cx)
                .into_ready()
                .unwrap()?;
            ensure!(ws.projects.active().split_count() == 1);
            fs::write(&file, "another application changed this")?;
            ensure!(action(ws, "workspace.undo_layout", w, cx).status() == Status::Unavailable);
            ensure!(
                ws.projects.active().split_count() == 1
                    && fs::read_to_string(file)? == "another application changed this"
            );
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_layout_navigation_delimits_continuous_resize_without_undoing_text() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            let file = ws.projects.active().root.join("README.md");
            ws.projects.active_mut().open_editor_file(file, 0.)?;
            ws.sync(w, cx);
            ws.open_editor_split(false, None, w, cx);
            let width = ws.active_editor_area().w;
            for k in ["ctrl-right", "l", "ctrl-right"] {
                key(ws, k, false, w, cx)?;
            }
            ensure!(ws.active_editor_area().w == width + 4);
            let cursor = ws.projects.active().editor.vim().doc.cursor;
            ensure!(cursor > 0);
            for expected in [width + 2, width] {
                ws.execute_command(
                    "workspace.undo_layout",
                    json!({}),
                    Call::user(Source::Direct),
                    w,
                    cx,
                )
                .into_ready()
                .unwrap()?;
                ensure!(
                    ws.active_editor_area().w == expected
                        && ws.projects.active().editor.vim().doc.cursor == cursor
                );
            }
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_markdown_tab_navigation_uses_effective_bindings() -> Result<()> {
    use crate::grid::windows::editor::MarkdownViewMode;
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            let invoke = |ws: &mut Workspace,
                          id: &str,
                          args,
                          w: &mut Window,
                          cx: &mut Context<Workspace>| {
                ws.execute_command(id, args, Call::user(Source::Direct), w, cx)
                    .into_ready()
                    .unwrap()
            };
            invoke(ws, "tabpage.new", json!({"path":"README.md"}), w, cx)?;
            ws.projects
                .active_mut()
                .editor
                .set_markdown_view_mode(MarkdownViewMode::Preview);
            ws.sync(w, cx);
            let preview = ws.projects.active().active_page();
            ensure!(
                preview == 1
                    && ws.projects.active().editor.markdown_view_mode()
                        == Some(MarkdownViewMode::Preview)
            );
            ws.replace_keymap(Keymap::new([]), cx);
            for sequence in [
                &["ctrl-tab"][..],
                &["g", "t"],
                &["g", "shift-t"],
                &["g", "tab"],
            ] {
                for k in sequence {
                    key(ws, k, false, w, cx)?;
                }
                ensure!(
                    ws.projects.active().active_page() == preview,
                    "removed preview keys {sequence:?}"
                );
            }
            ws.replace_keymap(Keymap::new(super::super::defaults()), cx);
            for sequence in [
                &["g", "t"][..],
                &["g", "shift-t"],
                &["g", "tab"],
                &["g", "ctrl-i"],
                &["ctrl-tab"],
            ] {
                for k in sequence {
                    key(ws, k, false, w, cx)?;
                }
                ensure!(
                    ws.projects.active().active_page() == 0,
                    "missing preview keys {sequence:?}"
                );
                invoke(ws, "tabpage.select", json!({"index":preview}), w, cx)?;
            }
            for binding in [
                json!({"keys":"g t","unbind":true,"focus":"editor"}),
                json!({
                "keys":"F10 t","command":"tabpage.navigate",
                "args":{"direction":"next"},"focus":"editor"
                }),
            ] {
                invoke(
                    ws,
                    "keymap.edit",
                    json!({"scope":"session","binding":binding}),
                    w,
                    cx,
                )?;
            }
            for k in ["g", "t"] {
                key(ws, k, false, w, cx)?;
            }
            ensure!(ws.projects.active().active_page() == preview);
            for k in ["f10", "t"] {
                key(ws, k, false, w, cx)?;
            }
            ensure!(ws.projects.active().active_page() == 0);
            Ok(())
        })?
    })
}
