use super::super::defaults;
use super::{
    Binding, Call, Focus, KeyDownEvent, Keymap, Keystroke, Layer, Result, Source, Window, ensure,
    fs, json, key, run_config_test, run_key_test,
};
use gpui::{ClipboardItem, Context, EntityInputHandler};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::time::{Duration, Instant};

mod control_replay;
mod controls;
mod mixed_controls;
mod wheel;

pub(super) fn hwnd(window: &Window) -> Result<isize> {
    let RawWindowHandle::Win32(raw) = HasWindowHandle::window_handle(window)
        .map_err(|_| anyhow::anyhow!("test window closed"))?
        .as_raw()
    else {
        anyhow::bail!("expected a Win32 window");
    };
    Ok(raw.hwnd.get())
}

fn paste_jj(
    ws: &mut super::Workspace,
    window: &mut Window,
    cx: &mut Context<super::Workspace>,
) -> Result<()> {
    cx.write_to_clipboard(ClipboardItem::new_string("jj".into()));
    key(ws, "ctrl-v", false, window, cx)
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_text_commit_respects_the_owner_and_never_replays_committed_keys() -> Result<()> {
    use nanobug::commands::{Origin, Status};
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, window, cx| -> Result<()> {
            let mut bindings = defaults();
            bindings.push(
                Binding::new(Layer::User, "j j", "buffer.pin")?
                    .focus("editor")
                    .mode("insert"),
            );
            bindings.push(
                Binding::new(Layer::User, "F8", "text.commit")?
                    .focus("editor")
                    .mode("insert")
                    .args(json!({"text":"jj"})),
            );
            ws.replace_keymap(Keymap::new(bindings), cx);
            key(ws, "i", false, window, cx)?;
            let denied = ws.execute_command(
                "text.commit",
                json!({"text":"拒绝"}),
                Call::restricted(Origin::User(Source::Keyboard), ["edit.vim"]),
                window,
                cx,
            );
            ensure!(
                denied.status() == Status::Denied
                    && ws.projects.active().editor.vim().doc.text == "abcd",
                "denied commit: {:?}",
                denied.status()
            );
            let allowed = ws.execute_command(
                "text.commit",
                json!({"text":"中文"}),
                Call::restricted(Origin::User(Source::Menu), ["edit.input"]),
                window,
                cx,
            );
            ensure!(allowed.status() == Status::Success);
            key(ws, "f8", false, window, cx)?;
            ws.replace_text_in_range(None, "jj", window, cx);
            ensure!(ws.projects.active().editor.vim().doc.text == "中文jjjjabcd");
            ensure!(!ws.projects.active().editor.buffer().pinned());
            for name in ["escape", "u", "q", "shift-;", "i"] {
                key(ws, name, false, window, cx)?;
            }
            let outer = ws.execute_command(
                "text.commit",
                json!({"text":"outer"}),
                Call::user(Source::Keyboard),
                window,
                cx,
            );
            ensure!(outer.status() == Status::Unavailable);
            let scratch = ws.execute_command(
                "command_history.commit",
                json!({"text":"echo 'jj'"}),
                Call::user(Source::Keyboard),
                window,
                cx,
            );
            ensure!(scratch.status() == Status::Success);
            ensure!(
                ws.command_window.as_ref().is_some_and(|h| h
                    .editor
                    .vim()
                    .doc
                    .text
                    .ends_with("echo 'jj'"))
            );
            ensure!(ws.projects.active().editor.vim().doc.text == "abcd");
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_text_prefix_matches_physical_keys_and_commits_before_motion() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, window, cx| -> Result<()> {
            ws.replace_keymap(
                Keymap::new(defaults().into_iter().chain([
                    Binding::new(Layer::User, "j j", "buffer.pin")?.mode("insert"),
                    Binding::new(Layer::User, "x y", "buffer.unpin")?,
                ])),
                cx,
            );
            key(ws, "i", false, window, cx)?;
            ws.replace_text_in_range(None, "jj", window, cx);
            ensure!(ws.projects.active().editor.vim().doc.text == "jjabcd");
            ensure!(!ws.projects.active().editor.buffer().pinned());
            key(ws, "j", false, window, cx)?;
            ensure!(ws.projects.active().editor.vim().doc.text == "jjabcd");
            key(ws, "j", false, window, cx)?;
            ensure!(ws.projects.active().editor.buffer().pinned());
            key(ws, "j", false, window, cx)?;
            key(ws, "left", false, window, cx)?;
            let doc = &ws.projects.active().editor.vim().doc;
            ensure!(
                doc.text == "jjjabcd" && doc.cursor == 2,
                "lost text before Left"
            );
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_expired_sequence_cannot_submit_or_interrupt_a_new_argument_composition() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, window, cx| -> Result<()> {
            let mut short = Binding::new(Layer::User, "F8", "edit.replace_selection")?;
            short.timeout = Some(Duration::from_millis(15));
            let mut bindings = defaults();
            bindings.extend([short, Binding::new(Layer::User, "F8 F9", "buffer.pin")?]);
            ws.replace_keymap(Keymap::new(bindings), cx);
            key(ws, "f8", false, window, cx)?;
            let due = ws.keymap.resolver.deadline().unwrap();
            std::thread::sleep(due.saturating_duration_since(Instant::now()));
            key(ws, "enter", false, window, cx)?;
            ensure!(ws.command_prompt.is_some() && ws.accepts_native_text());
            ws.replace_and_mark_text_in_range(None, "中文", Some(2..2), window, cx);
            for stroke in ["enter", "ctrl-c", "j"] {
                key(ws, stroke, false, window, cx)?;
                ensure!(ws.has_active_composition() && ws.command_prompt.is_some());
                ensure!(ws.projects.active().editor.vim().doc.text == "abcd");
            }
            ws.replace_text_in_range(None, "中文", window, cx);
            key(ws, "enter", false, window, cx)?;
            ensure!(ws.command_prompt.is_none() && !ws.has_active_composition());
            ensure!(ws.projects.active().editor.vim().doc.text == "中文abcd");
            ensure!(!ws.projects.active().editor.buffer().pinned());
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_text_prefix_keeps_the_next_key_after_expiry_and_same_document_mode_change() -> Result<()>
{
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, window, cx| -> Result<()> {
            let mut enter = Binding::new(Layer::User, "F8", "vim.enter_insert")?.mode("normal");
            let mut text = Binding::new(Layer::User, "j j", "buffer.pin")?.mode("insert");
            enter.timeout = Some(Duration::from_millis(20));
            text.timeout = enter.timeout;
            let mut bindings = defaults();
            bindings.extend([
                enter,
                Binding::new(Layer::User, "F8 j", "buffer.pin")?,
                text,
            ]);
            ws.replace_keymap(Keymap::new(bindings), cx);
            key(ws, "f8", false, window, cx)?;
            let due = ws.keymap.resolver.deadline().unwrap();
            std::thread::sleep(due.saturating_duration_since(Instant::now()));
            key(ws, "j", false, window, cx)?;
            ensure!(ws.accepts_native_text() && ws.keymap.resolver.deadline().is_some());
            ensure!(ws.projects.active().editor.vim().doc.text == "abcd");
            let due = ws.keymap.resolver.deadline().unwrap();
            std::thread::sleep(due.saturating_duration_since(Instant::now()));
            key(ws, "j", false, window, cx)?;
            ensure!(ws.projects.active().editor.vim().doc.text == "jabcd");
            ensure!(!ws.projects.active().editor.buffer().pinned());
            key(ws, "left", false, window, cx)?;
            let doc = &ws.projects.active().editor.vim().doc;
            ensure!(doc.text == "jjabcd" && doc.cursor == 1);
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_text_prefix_timeout_and_save_keep_the_original_text_once() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, window, cx| -> Result<()> {
            let mut bindings = defaults();
            bindings.push(Binding::new(Layer::User, "j Space k", "buffer.pin")?.mode("insert"));
            ws.replace_keymap(Keymap::new(bindings), cx);
            key(ws, "i", false, window, cx)?;
            ws.key_down(
                &KeyDownEvent {
                    keystroke: Keystroke {
                        key: "j".into(),
                        key_char: Some("J".into()), // Caps Lock changes text, not the physical key.
                        ..Default::default()
                    },
                    is_held: false,
                    prefer_character_input: false,
                },
                window,
                cx,
            );
            key(ws, "space", false, window, cx)?;
            ws.expire_registered_prefix(Instant::now(), window, cx);
            ensure!(ws.projects.active().editor.vim().doc.text == "abcd");
            let elapsed = Instant::now() + Duration::from_secs(5);
            ws.expire_registered_prefix(elapsed, window, cx);
            ensure!(
                ws.projects.active().editor.vim().doc.text == "J abcd",
                "deadline lost text"
            );
            ensure!(
                ws.notifications.latest().is_none(),
                "ordinary text issued a warning"
            );
            key(ws, "j", false, window, cx)?;
            key(ws, "ctrl-s", false, window, cx)?;
            let file = ws.projects.active().root.join("README.md");
            ensure!(
                fs::read_to_string(file)? == "J jabcd",
                "save missed the last key"
            );
            key(ws, "j", false, window, cx)?;
            key(ws, "escape", false, window, cx)?;
            let vim = ws.projects.active().editor.vim();
            ensure!(vim.doc.text == "J jjabcd" && vim.mode == nanobug::vim::Mode::Normal);
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_text_prefix_does_not_insert_a_suffix_of_a_nontext_chord() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, window, cx| -> Result<()> {
            let chord = Binding::new(Layer::User, "F8 j k", "buffer.pin")?.mode("insert");
            ws.replace_keymap(Keymap::new(defaults().into_iter().chain([chord])), cx);
            key(ws, "i", false, window, cx)?;
            key(ws, "f8", false, window, cx)?;
            key(ws, "j", false, window, cx)?;
            ws.expire_registered_prefix(Instant::now() + Duration::from_secs(5), window, cx);
            ensure!(
                ws.projects.active().editor.vim().doc.text == "abcd",
                "chord suffix became text"
            );
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_text_prefix_never_combines_with_ime_paste_or_preedit() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, window, cx| -> Result<()> {
            // File completion below is a registered Ctrl+x command followed
            // by its Ctrl+f suffix. Overlay jj on the shipped bindings.
            let mut bindings = defaults();
            bindings.push(Binding::new(Layer::User, "j j", "buffer.pin")?.mode("insert"));
            ws.replace_keymap(Keymap::new(bindings), cx);
            key(ws, "i", false, window, cx)?;
            key(ws, "j", false, window, cx)?;
            ws.replace_and_mark_text_in_range(None, "jj", Some(2..2), window, cx);
            ensure!(
                ws.projects.active().editor.vim().doc.text == "jabcd",
                "preedit overtook j"
            );
            key(ws, "j", false, window, cx)?;
            key(ws, "j", false, window, cx)?;
            ensure!(ws.marked_text_range(window, cx) == Some(0..2));
            ws.replace_text_in_range(None, "家jj", window, cx);
            ws.unmark_text(window, cx);
            key(ws, "j", false, window, cx)?;
            ws.paste(ClipboardItem::new_string("jj剪贴".into()), window, cx);
            key(ws, "j", false, window, cx)?;
            ws.replace_text_in_range(None, "jj", window, cx);
            ensure!(!ws.projects.active().editor.buffer().pinned());
            ensure!(ws.projects.active().editor.vim().doc.text == "j家jjjjj剪贴jjjabcd");
            key(ws, "escape", false, window, cx)?;
            ws.replace_text_in_range(None, "迟到", window, cx);
            key(ws, "u", false, window, cx)?;
            ensure!(ws.projects.active().editor.vim().doc.text == "abcd");
            key(ws, "ctrl-r", false, window, cx)?;
            ensure!(ws.projects.active().editor.vim().doc.text == "j家jjjjj剪贴jjjabcd");
            fs::write(ws.projects.active().root.join("jj-example.txt"), "")?;
            key(ws, "o", false, window, cx)?;
            ws.replace_text_in_range(None, "j", window, cx);
            for stroke in ["ctrl-x", "ctrl-f", "ctrl-y"] {
                key(ws, stroke, false, window, cx)?;
            }
            ensure!(ws.projects.active().editor.vim().doc.line(1) == "jj-example.txt");
            ensure!(!ws.projects.active().editor.buffer().pinned());
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_text_prefix_hot_reload_writes_to_the_original_filename_field() -> Result<()> {
    use crate::grid::windows::manager::ManagerAction;
    let temp = tempfile::tempdir()?;
    let directory = temp.path().join("profile/data/keymaps");
    fs::create_dir_all(&directory)?;
    let user = directory.join("user.toml");
    fs::write(
        &user,
        r#"
[[bindings]]
keys = "j j"
command = "buffer.pin"
modal = "explorer_dialog"
text = true
timeout_ms = 30000
"#,
    )?;
    run_config_test(temp.path(), async move |handle, app| {
        handle.update(app, |ws, window, cx| -> Result<()> {
            ws.open_manager_menu(None, window, cx);
            ws.activate_manager_action(
                ManagerAction::NewFile,
                nanobug::commands::Call::user(nanobug::commands::Source::Menu),
                window,
                cx,
            );
            key(ws, "j", false, window, cx)?;
            ensure!(ws.manager_dialog.as_ref().unwrap().value.is_empty());
            ensure!(ws.registered_hint().is_some(), "user binding missing");
            Ok(())
        })??;
        fs::write(&user, "bindings = []\n")?;
        let deadline = Instant::now() + Duration::from_secs(4);
        while handle.update(app, |ws, _, _| ws.registered_hint().is_some())? {
            ensure!(Instant::now() < deadline, "no change notification");
            app.background_executor()
                .timer(Duration::from_millis(25))
                .await;
        }
        handle.update(app, |ws, window, cx| -> Result<()> {
            ws.replace_text_in_range(None, "新", window, cx);
            ensure!(
                ws.manager_dialog.as_ref().unwrap().value == "j新",
                "reload dropped a key"
            );
            ensure!(ws.projects.active().editor.vim().doc.text == "abcd");
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_disabled_vim_preserves_pending_text_for_typed_and_named_commands() -> Result<()> {
    use nanobug::commands::{Command, Failure, NoArgs};
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, window, cx| -> Result<()> {
            ws.execute_command(
                "keymap.set_vim",
                json!({"scope":"project","enabled":false}),
                Call::user(Source::Menu),
                window,
                cx,
            )
            .into_ready()
            .unwrap()?;
            let mut bindings = defaults();
            bindings.push(Binding::new(Layer::User, "j j", "buffer.pin")?.mode("plain"));
            ws.replace_keymap(Keymap::new(bindings), cx);
            key(ws, "j", false, window, cx)?;
            let command = Command::<NoArgs, ()>::new("vim.literal_input");
            let named = ws
                .execute_command(command.id, json!({}), Call::user(Source::Menu), window, cx)
                .into_ready()
                .unwrap();
            ensure!(named.unwrap_err() == Failure::unavailable("vim_unavailable"));
            let typed = ws
                .invoke_command(command, NoArgs {}, Call::user(Source::Menu), window, cx)
                .into_ready()
                .unwrap();
            ensure!(
                typed == Err(Failure::unavailable("vim_unavailable"))
                    && ws.projects.active().editor.vim().doc.text == "abcd",
                "typed Vim request touched a disabled editor: {typed:?}"
            );
            key(ws, "j", false, window, cx)?;
            ensure!(ws.projects.active().editor.buffer().pinned());
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_text_prefix_vim_disabled_retains_normal_clipboard_paste() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, window, cx| -> Result<()> {
            key(ws, "i", false, window, cx)?;
            ws.execute_command(
                "keymap.set_vim",
                json!({"scope":"project","enabled":false}),
                Call::user(Source::Menu),
                window,
                cx,
            )
            .into_ready()
            .unwrap()?;
            ensure!(!ws.shortcut_context().vim);
            paste_jj(ws, window, cx)?;
            ensure!(
                ws.projects.active().editor.vim().doc.text == "jjabcd",
                "Ctrl+V failed to paste"
            );
            ensure!(
                ws.execute_command(
                    "vim.literal_input",
                    json!({}),
                    Call::user(Source::Palette),
                    window,
                    cx
                )
                .into_ready()
                .unwrap()
                .is_err()
            );
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_text_prefix_stays_with_its_document_and_the_filename_dialog() -> Result<()> {
    use crate::grid::windows::manager::ManagerAction;
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, window, cx| -> Result<()> {
            let mut field =
                Binding::new(Layer::User, "j j", "buffer.pin")?.modal("explorer_dialog");
            field.text = Some(true);
            ws.replace_keymap(
                Keymap::new(
                    crate::grid::workspace::keymap::defaults()
                        .into_iter()
                        .chain([
                            Binding::new(Layer::User, "j j", "buffer.pin")?.mode("insert"),
                            field,
                        ]),
                ),
                cx,
            );
            key(ws, "i", false, window, cx)?;
            key(ws, "j", false, window, cx)?;
            ws.open_manager_menu(None, window, cx);
            ws.activate_manager_action(
                ManagerAction::NewFile,
                nanobug::commands::Call::user(nanobug::commands::Source::Menu),
                window,
                cx,
            );
            ensure!(ws.accepts_text_input(window, cx));
            ensure!(
                ws.projects.active().editor.vim().doc.text == "jabcd",
                "menu lost a key"
            );
            key(ws, "j", false, window, cx)?;
            ensure!(ws.manager_dialog.as_ref().unwrap().value.is_empty());
            key(ws, "left", false, window, cx)?;
            ws.replace_text_in_range(None, "新", window, cx);
            ensure!(ws.manager_dialog.as_ref().unwrap().value == "新j");
            key(ws, "j", false, window, cx)?;
            ws.keymap.variables.set_host("context_changed", true)?;
            ws.sync(window, cx);
            ensure!(
                ws.manager_dialog.as_ref().unwrap().value == "新jj",
                "a context refresh dropped the filename prefix"
            );
            key(ws, "j", false, window, cx)?;
            paste_jj(ws, window, cx)?;
            ensure!(ws.manager_dialog.as_ref().unwrap().value == "新jjjjj");
            key(ws, "escape", false, window, cx)?;
            ws.select_pane(Focus::Editor);
            ws.sync(window, cx);
            key(ws, "j", false, window, cx)?;
            let root = ws.projects.active().root.clone();
            let other = root.join("other.txt");
            fs::write(&other, "second")?;
            ws.open(other, window, cx);
            key(ws, "i", false, window, cx)?;
            ws.replace_text_in_range(None, "新", window, cx);
            ensure!(
                ws.projects.active().editor.vim().doc.text == "新second",
                "text crossed files"
            );
            ws.open(root.join("README.md"), window, cx);
            ensure!(ws.projects.active().editor.vim().doc.text == "jjabcd");
            ensure!(!ws.projects.active().editor.buffer().pinned());
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_text_prefix_commits_before_changing_the_input_owner() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let directory = temp.path().join("profile/data/keymaps");
    fs::create_dir_all(&directory)?;
    fs::write(
        directory.join("user.toml"),
        "[[bindings]]\nkeys = 'j j'\ncommand = 'buffer.pin'\nmode = 'insert'\n",
    )?;
    run_config_test(temp.path(), async move |handle, app| {
        handle.update(app, |ws, window, cx| -> Result<()> {
            key(ws, "i", false, window, cx)?;
            key(ws, "j", false, window, cx)?;
            ws.execute_command(
                "buffer.pin",
                json!({}),
                Call::user(Source::Menu),
                window,
                cx,
            )
            .into_ready()
            .unwrap()?;
            ensure!(
                ws.projects.active().editor.vim().doc.text == "jabcd",
                "menu command"
            );
            key(ws, "j", false, window, cx)?;
            ws.open_shortcut_help(Focus::Editor, window, cx);
            ensure!(
                ws.projects.active().editor.vim().doc.text == "jjabcd",
                "popup"
            );
            key(ws, "q", false, window, cx)?;
            key(ws, "j", false, window, cx)?;
            ws.open_start_tab(window, cx);
            ws.select_tab(0, window, cx);
            ws.sync(window, cx);
            ensure!(
                ws.projects.active().editor.vim().doc.text == "jjjabcd",
                "tab switch"
            );
            ws.replace_and_mark_text_in_range(None, "ni", Some(2..2), window, cx);
            ws.select_tab(1, window, cx);
            ws.select_tab(0, window, cx);
            ws.sync(window, cx);
            ensure!(
                ws.marked_text_range(window, cx).is_none(),
                "preedit survived a tab change"
            );
            ws.replace_text_in_range(None, "你", window, cx);
            key(ws, "j", false, window, cx)?;
            ws.select_pane(Focus::Manager);
            ws.sync(window, cx);
            ensure!(
                ws.projects.active().editor.vim().doc.text == "jjj你jabcd",
                "pane switch"
            );
            ws.select_pane(Focus::Editor);
            ws.sync(window, cx);
            key(ws, "j", false, window, cx)?;
            ws.replace_keymap(Keymap::new(defaults()), cx);
            ensure!(
                ws.projects.active().editor.vim().doc.text == "jjj你jjabcd",
                "keymap switch"
            );
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_text_prefix_deactivation_commits_keys_but_cancels_preedit() -> Result<()> {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        PostMessageW, WA_ACTIVE, WA_INACTIVE, WM_ACTIVATE,
    };

    run_key_test(async move |handle, app| {
        let hwnd = handle.update(app, |ws, window, cx| -> Result<isize> {
            let mut binding = Binding::new(Layer::User, "j j", "buffer.pin")?.mode("insert");
            binding.timeout = Some(Duration::from_secs(30));
            ws.replace_keymap(Keymap::new(defaults().into_iter().chain([binding])), cx);
            key(ws, "i", false, window, cx)?;
            hwnd(window)
        })??;
        for (index, state) in [WA_ACTIVE, WA_INACTIVE, WA_ACTIVE, WA_INACTIVE, WA_ACTIVE]
            .into_iter()
            .enumerate()
        {
            ensure!(unsafe { PostMessageW(hwnd as _, WM_ACTIVATE, state as _, 0) } != 0);
            let deadline = Instant::now() + Duration::from_secs(3);
            loop {
                app.background_executor()
                    .timer(Duration::from_millis(10))
                    .await;
                if handle.update(app, |_, window, _| window.is_window_active())?
                    == (state == WA_ACTIVE)
                {
                    break;
                }
                ensure!(Instant::now() < deadline, "missed activation");
            }
            handle.update(app, |ws, window, cx| -> Result<()> {
                match index {
                    0 => key(ws, "j", false, window, cx)?,
                    1 => ensure!(ws.projects.active().editor.vim().doc.text == "jabcd"),
                    2 => {
                        ws.replace_and_mark_text_in_range(None, "hao", Some(3..3), window, cx);
                        ensure!(ws.marked_text_range(window, cx).is_some());
                    }
                    3 => ensure!(ws.marked_text_range(window, cx).is_none(), "stale preedit"),
                    _ => {
                        ws.unmark_text(window, cx);
                        key(ws, "escape", false, window, cx)?;
                        key(ws, "l", false, window, cx)?;
                        ensure!(ws.projects.active().editor.vim().doc.cursor == 1);
                        key(ws, "i", false, window, cx)?;
                        ws.replace_and_mark_text_in_range(None, "ni", Some(2..2), window, cx);
                        ws.replace_text_in_range(None, "你", window, cx);
                        ensure!(ws.projects.active().editor.vim().doc.text == "j你abcd");
                    }
                }
                Ok(())
            })??;
        }
        Ok(())
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_text_prefix_win32_typing_and_auto_repeat_do_not_drop_characters() -> Result<()> {
    use gpui::AppContext;
    use windows_sys::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_KEYDOWN, WM_KEYUP};

    run_key_test(async move |handle, app| {
        let hwnd = handle.update(app, |ws, window, cx| -> Result<isize> {
            let mut sequence = Binding::new(Layer::User, "j j", "buffer.pin")?.mode("insert");
            sequence.timeout = Some(Duration::from_secs(20));
            ws.replace_keymap(
                Keymap::new(defaults().into_iter().chain([
                    sequence,
                    Binding::new(Layer::User, "x y", "buffer.pin")?,
                    Binding::unbind(Layer::User, "k")?.mode("insert"),
                ])),
                cx,
            );
            key(ws, "i", false, window, cx)?;
            hwnd(window)
        })??;
        app.update_window(handle.into(), |_, window, cx| window.draw(cx).clear(cx))?;
        // Exercise TranslateMessage, including the WM_CHAR for keys left to the native input handler.
        for (keys, repeats, expected) in [
            ("X", 0, "xabcd"),
            ("JK", 0, "xjkabcd"),
            ("J", 2, "xjkjjjabcd"),
        ] {
            for code in keys.bytes() {
                let send =
                    |msg, flags| unsafe { PostMessageW(hwnd as _, msg, code as usize, flags) };
                ensure!(send(WM_KEYDOWN, 1) != 0);
                for _ in 0..repeats {
                    ensure!(send(WM_KEYDOWN, 0x40000001) != 0);
                }
                ensure!(send(WM_KEYUP, 0xc0000001u32 as isize) != 0);
            }
            let deadline = Instant::now() + Duration::from_secs(2);
            loop {
                app.background_executor()
                    .timer(Duration::from_millis(15))
                    .await;
                let (actual, pinned) = handle.update(app, |ws, _, _| {
                    let editor = &ws.projects.active().editor;
                    (
                        editor.vim().doc.text.to_ascii_lowercase(),
                        editor.buffer().pinned(),
                    )
                })?;
                ensure!(!pinned, "a held key advanced a sequence");
                if actual == expected {
                    break;
                }
                ensure!(
                    Instant::now() < deadline,
                    "{keys} produced {actual:?}, expected {expected:?}"
                );
            }
        }
        Ok(())
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_background_interrupt_yields_to_literal_arguments_and_committed_text() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            let job = super::background_job(ws);
            let mut bindings = defaults();
            for key in ["Tab", "Ctrl+s", "u", "4", "j j"] {
                bindings.push(Binding::new(Layer::User, key, "execution.cancel")?.mode("insert"));
            }
            ws.replace_keymap(Keymap::new(bindings), cx);
            for name in ["i", "ctrl-v", "tab", "ctrl-q", "ctrl-s", "ctrl-q"] {
                key(ws, name, false, w, cx)?;
            }
            ensure!(
                !job.is_cancelled(),
                "a literal argument cancelled a background job"
            );
            ensure!(ws.projects.active().editor.vim().doc.text == "\t\u{13}abcd");
            for digit in ["u", "4", "f", "6", "0"] {
                key(ws, digit, false, w, cx)?;
                ws.replace_text_in_range(None, digit, w, cx);
            }
            ensure!(!ws.projects.active().editor.vim().awaits_literal_argument());
            key(ws, "j", false, w, cx)?;
            ws.replace_and_mark_text_in_range(None, "未上屏", None, w, cx);
            key(ws, "j", false, w, cx)?;
            ws.replace_text_in_range(None, "字jj", w, cx);
            ensure!(ws.projects.active().editor.vim().doc.text == "\t\u{13}你j字jjabcd");
            ensure!(!job.is_cancelled());
            key(ws, "tab", false, w, cx)?;
            ensure!(job.is_cancelled(), "the fresh command was lost");
            ensure!(ws.projects.active().editor.vim().doc.text == "\t\u{13}你j字jjabcd");
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_text_prefix_literal_input_uses_the_next_key_as_data() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, window, cx| -> Result<()> {
            let mut bindings = defaults();
            for name in ["j j", "Tab", "u", "Ctrl+s", "4", "x"] {
                bindings.push(Binding::new(Layer::User, name, "buffer.pin")?.mode("insert"));
            }
            bindings.push(Binding::new(Layer::User, "F8", "vim.literal_input")?.mode("insert"));
            ws.replace_keymap(Keymap::new(bindings.clone()), cx);
            key(ws, "i", false, window, cx)?;
            for stroke in ["j", "ctrl-v", "tab", "ctrl-q"] {
                key(ws, stroke, false, window, cx)?;
            }
            ensure!(
                ws.projects.active().editor.vim().doc.text == "j\tabcd",
                "Tab was intercepted"
            );
            for ch in ["u", "4", "f", "6", "0"] {
                key(ws, ch, false, window, cx)?;
                ws.replace_text_in_range(None, ch, window, cx);
            }
            ensure!(ws.projects.active().editor.vim().doc.text == "j\t你abcd");
            key(ws, "f8", false, window, cx)?;
            key(ws, "ctrl-s", false, window, cx)?;
            ensure!(ws.projects.active().editor.vim().doc.text == "j\t你\u{13}abcd");
            key(ws, "j", false, window, cx)?;
            ws.execute_command(
                "vim.literal_input",
                json!({}),
                Call::user(Source::Palette),
                window,
                cx,
            )
            .into_ready()
            .unwrap()?;
            ws.replace_text_in_range(None, "👩‍💻", window, cx);
            ensure!(ws.projects.active().editor.vim().doc.text == "j\t你\u{13}j👩‍💻abcd");
            ensure!(
                !ws.projects.active().editor.buffer().pinned(),
                "a data key ran another command"
            );
            bindings.push(Binding::unbind(Layer::User, "Ctrl+v")?.mode("insert"));
            ws.replace_keymap(Keymap::new(bindings), cx);
            key(ws, "ctrl-v", false, window, cx)?;
            ensure!(!ws.projects.active().editor.vim().awaits_literal_argument());
            key(ws, "escape", false, window, cx)?;
            ensure!(
                ws.execute_command(
                    "vim.literal_input",
                    json!({}),
                    Call::user(Source::Palette),
                    window,
                    cx
                )
                .into_ready()
                .unwrap()
                .is_err()
            );
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_text_prefix_yields_to_platform_composition_and_dead_keys() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, window, cx| -> Result<()> {
            ws.replace_keymap(
                Keymap::new(
                    defaults()
                        .into_iter()
                        .chain([Binding::new(Layer::User, "j j", "buffer.pin")?.mode("insert")]),
                ),
                cx,
            );
            key(ws, "i", false, window, cx)?;
            for (raw, text) in [("j", "ĵ"), ("processkey", "中")] {
                key(ws, "j", false, window, cx)?;
                ws.key_down(
                    &KeyDownEvent {
                        keystroke: Keystroke {
                            key: raw.into(),
                            key_char: Some(text.into()),
                            ..Default::default()
                        },
                        is_held: false,
                        prefer_character_input: raw == "j",
                    },
                    window,
                    cx,
                );
                ws.replace_text_in_range(None, text, window, cx);
            }
            ensure!(
                !ws.projects.active().editor.buffer().pinned(),
                "dead key matched jj"
            );
            ensure!(
                ws.notifications.latest().is_none(),
                "text produced an invalid prefix warning"
            );
            ensure!(ws.projects.active().editor.vim().doc.text == "jĵj中abcd");
            Ok(())
        })?
    })
}
