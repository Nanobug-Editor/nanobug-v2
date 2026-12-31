//! Exercise physical strokes and committed text through real mode and project changes.
use super::*;
use gpui::EntityInputHandler;
use nanobug::vim::Mode;

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_plain_win32_delivers_vim_letters_once_and_restores_the_first_motion() -> Result<()> {
    use gpui::AppContext;
    use std::time::{Duration, Instant};
    use windows_sys::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_KEYDOWN, WM_KEYUP};

    run_key_test(async move |handle, app| {
        let hwnd = handle.update(app, |ws, window, cx| -> Result<isize> {
            key(ws, "d", false, window, cx)?;
            ensure!(ws.shortcut_context().vim_pending);
            super::text::hwnd(window)
        })??;
        for (enabled, keys, caret) in [(false, "QDDJU X", 7), (true, "H", 6)] {
            handle.update(app, |ws, window, cx| set_vim(ws, enabled, window, cx))??;
            app.update_window(handle.into(), |_, window, cx| window.draw(cx).clear(cx))?;
            for code in keys.bytes() {
                // Only the isolated test HWND receives these physical key messages.
                unsafe {
                    ensure!(PostMessageW(hwnd as _, WM_KEYDOWN, code as usize, 1) != 0);
                    ensure!(
                        PostMessageW(hwnd as _, WM_KEYUP, code as usize, 0xc0000001u32 as isize)
                            != 0
                    );
                }
            }
            let until = Instant::now() + Duration::from_secs(4);
            loop {
                app.background_executor()
                    .timer(Duration::from_millis(15))
                    .await;
                let (value, at) = handle.update(app, |ws, _, _| {
                    let doc = &ws.projects.active().editor.vim().doc;
                    (doc.text.to_ascii_lowercase(), doc.cursor)
                })?;
                if value == "qddju xabcd" && at == caret {
                    break;
                }
                ensure!(Instant::now() < until, "{keys} produced {value:?} at {at}");
            }
        }
        Ok(())
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_plain_hot_reload_and_composite_replace_use_the_same_selection_and_undo_tree() -> Result<()>
{
    use std::time::Duration;
    let temp = tempfile::tempdir()?;
    let data = temp.path().join("profile/data");
    fs::create_dir_all(data.join("commands"))?;
    let settings = data.join("settings.toml");
    fs::write(&settings, "[keymap]\nvim = true\n")?;
    fs::write(
        data.join("commands/user.toml"),
        r#"
[[commands]]
id = "user.replace"
name = "Replace literal"
steps = [
  {command="edit.replace_selection", args={text={value="中"}}, when='mode == "plain" && !vim.enabled && !results.active'},
  {command="edit.replace_selection", args={text={value="!"}}, when='!vim.enabled'}
]
"#,
    )?;
    run_config_test(temp.path(), async move |handle, app| {
        handle.update(app, |ws, window, cx| -> Result<()> {
            for name in ["l", "v", "l"] {
                key(ws, name, false, window, cx)?;
            }
            ensure!(
                ws.projects
                    .active()
                    .editor
                    .vim()
                    .selection_text()
                    .as_deref()
                    == Some("bc")
            );
            Ok(())
        })??;
        for enabled in [false, true] {
            fs::write(&settings, format!("[keymap]\nvim = {enabled}\n"))?;
            for _ in 0..120 {
                if handle.update(app, |ws, _, _| ws.keymap.vim_enabled == enabled)? {
                    break;
                }
                app.background_executor()
                    .timer(Duration::from_millis(20))
                    .await;
            }
            handle.update(app, |ws, window, cx| -> Result<()> {
                ensure!(
                    ws.keymap.vim_enabled == enabled,
                    "configuration did not reload"
                );
                if enabled {
                    ensure!(ws.projects.active().editor.vim().mode == Mode::Normal);
                    key(ws, "u", false, window, cx)?;
                    ensure!(ws.projects.active().editor.vim().doc.text == "abcd");
                    key(ws, "ctrl-r", false, window, cx)?;
                    ensure!(ws.projects.active().editor.vim().doc.text == "a中!d");
                } else {
                    ensure!(
                        ws.projects
                            .active()
                            .editor
                            .vim()
                            .selection_text()
                            .as_deref()
                            == Some("bc")
                    );
                    ws.execute_command(
                        "user.replace",
                        json!({}),
                        Call::user(Source::Menu),
                        window,
                        cx,
                    )
                    .into_ready()
                    .unwrap()?;
                    ensure!(ws.projects.active().editor.vim().doc.text == "a中!d");
                }
                Ok(())
            })??;
        }
        Ok(())
    })
}

#[test]
#[ignore = "uses native offscreen Windows workspaces"]
fn native_plain_project_switch_and_restart_restore_mode_without_touching_dirty_text() -> Result<()>
{
    let temp = tempfile::tempdir()?;
    let second = temp.path().join("second");
    fs::create_dir_all(&second)?;
    fs::write(second.join("README.md"), "other")?;
    for restarted in [false, true] {
        let second = second.clone();
        run_config_test(temp.path(), async move |handle, app| {
            handle.update(app, |ws, window, cx| -> Result<()> {
                let file = ws.projects.active().root.join("README.md");
                let opening = ws.projects.active().editor.vim().doc.opening;
                if !restarted {
                    ensure!(ws.shortcut_context().vim);
                    key(ws, "i", false, window, cx)?;
                    ws.replace_text_in_range(None, "1234\n", window, cx);
                    for name in ["escape", "k", "0", "l", "ctrl-v", "l", "j"] {
                        key(ws, name, false, window, cx)?;
                    }
                    ensure!(
                        ws.projects
                            .active()
                            .editor
                            .vim()
                            .selection_text()
                            .as_deref()
                            == Some("23\nbc")
                    );
                    key(ws, "ctrl-shift-p", false, window, cx)?;
                    ws.replace_text_in_range(None, "keymap.disable_project_vim", window, cx);
                    key(ws, "enter", false, window, cx)?;
                }
                ensure!(
                    ws.accepts_native_text() && !ws.shortcut_context().vim,
                    "startup={restarted}"
                );
                ws.open_project(&second, window, cx);
                ws.projects.active_mut().focus_pane(Focus::Editor);
                ensure!(ws.shortcut_context().vim && !ws.accepts_native_text());
                key(ws, "l", false, window, cx)?;
                ensure!(ws.projects.active().editor.vim().doc.cursor == 1);
                ensure!(ws.select_tab(0, window, cx));
                ensure!(ws.accepts_native_text() && !ws.shortcut_context().vim);
                let vim = ws.projects.active().editor.vim();
                ensure!(vim.doc.opening == opening);
                if !restarted {
                    ensure!(vim.doc.modified() && vim.doc.text == "1234\nabcd");
                    ensure!(vim.selection_text().as_deref() == Some("23\nbc"));
                    set_vim(ws, true, window, cx)?;
                    let vim = ws.projects.active().editor.vim();
                    ensure!(vim.mode == Mode::VisualBlock);
                    ensure!(vim.selection_text().as_deref() == Some("23\nbc"));
                    key(ws, "escape", false, window, cx)?;
                    key(ws, "u", false, window, cx)?;
                    ensure!(ws.projects.active().editor.vim().doc.text == "abcd");
                    set_vim(ws, false, window, cx)?;
                } else {
                    ws.replace_text_in_range(None, "新", window, cx);
                    ensure!(ws.projects.active().editor.vim().doc.text.starts_with("新"));
                    ws.execute_command(
                        "keymap.inherit_project_vim",
                        json!({}),
                        Call::user(Source::Menu),
                        window,
                        cx,
                    )
                    .into_ready()
                    .unwrap()?;
                    ensure!(ws.shortcut_context().vim);
                }
                ensure!(fs::read_to_string(file)? == "abcd");
                Ok(())
            })?
        })?;
    }
    Ok(())
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_plain_disables_ex_commands_bindings_and_script_hooks_then_restores_them() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, window, cx| -> Result<()> {
            let path = ws.projects.active().root.join("README.md");
            ws.execute_command("keymap.edit", json!({"scope":"project","bindings":[
                {"keys":"Ctrl+v", "command":"vim.delete_char"},
                {"keys":"F8", "command":"vim.delete_char"},
                {"keys":"F10", "command":"keymap.set_vim", "args":{"scope":"project","enabled":false}},
                {"keys":"F11", "command":"keymap.set_vim", "args":{"scope":"project","enabled":true}}
            ]}), Call::user(Source::Menu), window, cx).into_ready().unwrap()?;
            ws.execute_ex_input("autocmd BufWritePre README.md normal! x", "fixture", 1, false, window, cx);
            key(ws, "f10", false, window, cx)?;
            ensure!(!ws.shortcut_context().vim && ws.accepts_native_text());
            ensure!(ws.command_title("vim.delete_char").is_none());
            ensure!(ws.keymap.resolver.map().resolve(&"F8".parse()?, &ws.shortcut_context()).is_none());
            ensure!(ws.execute_command("vim.delete_char", json!({}), Call::user(Source::Menu), window, cx)
                .into_ready().unwrap().is_err_and(|e|e.code=="vim_unavailable"));
            ws.execute_ex_input("normal! x", "fixture", 1, false, window, cx);
            cx.write_to_clipboard(gpui::ClipboardItem::new_string("A".into()));
            key(ws, "ctrl-v", false, window, cx)?;
            key(ws, "ctrl-s", false, window, cx)?;
            ensure!(fs::read_to_string(&path)? == "Aabcd");
            key(ws,"f11",false,window,cx)?;
            ensure!(ws.command_title("vim.delete_char").is_some());
            key(ws,"f8",false,window,cx)?;
            ensure!(ws.projects.active().editor.vim().doc.text == "Abcd");
            key(ws,"ctrl-s",false,window,cx)?;
            ensure!(fs::read_to_string(&path)? == "Acd");
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_plain_find_uses_literal_unicode_text_and_never_executes_ex() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, window, cx| -> Result<()> {
            set_vim(ws, false, window, cx)?;
            let original = "中文X\n中文.\n:delete\n中文.";
            key(ws, "ctrl-a", false, window, cx)?;
            ws.replace_text_in_range(None, original, window, cx);
            key(ws, "ctrl-home", false, window, cx)?;
            key(ws, "ctrl-f", false, window, cx)?;
            ensure!(ws.shortcut_context().mode == "search" && ws.accepts_native_text());
            ws.replace_and_mark_text_in_range(None, "zhong", Some(5..5), window, cx);
            ws.replace_text_in_range(None, "中文.!👩‍💻", window, cx);
            for name in ["left", "backspace", "delete", "enter"] {
                key(ws, name, false, window, cx)?;
            }
            let vim = ws.projects.active().editor.vim();
            ensure!(vim.mode == Mode::Plain && vim.selection() == Some(8..15));
            key(ws, "f3", false, window, cx)?;
            ensure!(
                ws.projects.active().editor.vim().selection()
                    == Some(original.len() - 7..original.len())
            );
            key(ws, "f3", false, window, cx)?;
            ensure!(ws.projects.active().editor.vim().selection() == Some(8..15));
            key(ws, "shift-f3", false, window, cx)?;
            ensure!(
                ws.projects
                    .active()
                    .editor
                    .vim()
                    .selection_text()
                    .as_deref()
                    == Some("中文.")
            );
            key(ws, "ctrl-f", false, window, cx)?;
            cx.write_to_clipboard(gpui::ClipboardItem::new_string(":delete".into()));
            key(ws, "ctrl-v", false, window, cx)?;
            key(ws, "shift-enter", false, window, cx)?;
            ensure!(
                ws.projects
                    .active()
                    .editor
                    .vim()
                    .selection_text()
                    .as_deref()
                    == Some(":delete")
            );
            key(ws, "ctrl-f", false, window, cx)?;
            ws.replace_text_in_range(None, "xyz", window, cx);
            key(ws, "escape", false, window, cx)?;
            let vim = ws.projects.active().editor.vim();
            ensure!(vim.doc.text == original && vim.selection_text().as_deref() == Some(":delete"));
            set_vim(ws, true, window, cx)?;
            let vim = ws.projects.active().editor.vim();
            ensure!(vim.mode == Mode::Visual && vim.selection_text().as_deref() == Some(":delete"));
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_plain_platform_navigation_word_selection_and_explicit_unbinds() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, window, cx| -> Result<()> {
            let path = ws.projects.active().root.join("README.md");
            set_vim(ws, false, window, cx)?;
            key(ws, "ctrl-a", false, window, cx)?;
            let original = "one two\nx\nabcd中文\nend";
            ws.replace_text_in_range(None, original, window, cx);
            for name in ["ctrl-home", "ctrl-right", "down", "shift-down"] {
                key(ws, name, false, window, cx)?;
            }
            ensure!(
                ws.projects
                    .active()
                    .editor
                    .vim()
                    .selection_text()
                    .as_deref()
                    == Some("\nabcd")
            );
            for name in ["ctrl-end", "ctrl-shift-left", "ctrl-c"] {
                key(ws, name, false, window, cx)?;
            }
            ensure!(
                cx.read_from_clipboard()
                    .and_then(|item| item.text())
                    .as_deref()
                    == Some("end")
            );
            for name in [
                "left",
                "ctrl-backspace",
                "ctrl-z",
                "ctrl-home",
                "ctrl-delete",
            ] {
                key(ws, name, false, window, cx)?;
            }
            ensure!(ws.projects.active().editor.vim().doc.text == "two\nx\nabcd中文\nend");
            key(ws, "ctrl-z", false, window, cx)?;
            key(ws, "ctrl-home", false, window, cx)?;
            key(ws, "pagedown", false, window, cx)?;
            ensure!(ws.projects.active().editor.vim().doc.cursor == original.len() - 3);
            key(ws, "pageup", false, window, cx)?;
            ensure!(ws.projects.active().editor.vim().doc.cursor == 0);
            let mut keys = super::super::defaults();
            for chord in [
                "Ctrl+v",
                "Ctrl+x",
                "Ctrl+c",
                "Ctrl+s",
                "Ctrl+z",
                "Ctrl+a",
                "Right",
                "Enter",
                "Backspace",
                "Delete",
                "Tab",
                "Ctrl+f",
            ] {
                keys.push(Binding::unbind(Layer::Project, chord)?);
            }
            keys.push(Binding::new(Layer::Project, "F8", "edit.paste")?);
            for binding in keys.iter_mut().filter(|b| b.layer == Layer::Project) {
                binding.project = ws.shortcut_context().project;
            }
            ws.replace_keymap(Keymap::new(keys), cx);
            for name in [
                "ctrl-a",
                "ctrl-x",
                "ctrl-c",
                "ctrl-v",
                "ctrl-z",
                "ctrl-s",
                "right",
                "enter",
                "backspace",
                "delete",
                "tab",
                "ctrl-f",
            ] {
                key(ws, name, false, window, cx)?;
                let vim = ws.projects.active().editor.vim();
                ensure!(
                    vim.mode == Mode::Plain
                        && vim.selection_mode().is_none()
                        && vim.doc.text == original
                        && vim.doc.cursor == 0,
                    "{name} bypassed unbind"
                );
            }
            ensure!(fs::read_to_string(path)? == "abcd");
            key(ws, "f8", false, window, cx)?;
            ensure!(ws.projects.active().editor.vim().doc.text == format!("end{original}"));
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_plain_navigation_selection_clipboard_and_history_share_one_document() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, window, cx| -> Result<()> {
            let path = ws.projects.active().root.join("README.md");
            set_vim(ws, false, window, cx)?;
            let keys = |ws: &mut Workspace,
                        names: &[&'static str],
                        window: &mut Window,
                        cx: &mut Context<Workspace>|
             -> Result<()> {
                for name in names {
                    key(ws, name, false, window, cx)?;
                }
                Ok(())
            };
            keys(
                ws,
                &["right", "shift-right", "shift-right", "ctrl-c"],
                window,
                cx,
            )?;
            ensure!(
                cx.read_from_clipboard()
                    .and_then(|item| item.text())
                    .as_deref()
                    == Some("bc")
            );
            key(ws, "ctrl-x", false, window, cx)?;
            ensure!(ws.projects.active().editor.vim().doc.text == "ad");
            keys(ws, &["end", "ctrl-v"], window, cx)?;
            ensure!(ws.projects.active().editor.vim().doc.text == "adbc");
            key(ws, "ctrl-z", false, window, cx)?;
            ensure!(ws.projects.active().editor.vim().doc.text == "ad");
            keys(ws, &["ctrl-y", "ctrl-s"], window, cx)?;
            ensure!(fs::read_to_string(&path)? == "adbc");
            key(ws, "ctrl-a", false, window, cx)?;
            ws.replace_text_in_range(None, "中👩‍💻文", window, cx);
            ensure!(ws.projects.active().editor.vim().doc.text == "中👩‍💻文");
            keys(ws, &["left", "shift-left", "ctrl-c"], window, cx)?;
            ensure!(
                cx.read_from_clipboard()
                    .and_then(|item| item.text())
                    .as_deref()
                    == Some("👩‍💻")
            );
            keys(
                ws,
                &["delete", "home", "enter", "tab", "right", "backspace"],
                window,
                cx,
            )?;
            ensure!(ws.projects.active().editor.vim().doc.text == "\n\t文");
            keys(ws, &["ctrl-a", "ctrl-x"], window, cx)?;
            ensure!(ws.projects.active().editor.vim().doc.text.is_empty());
            key(ws, "ctrl-z", false, window, cx)?;
            ensure!(ws.projects.active().editor.vim().doc.text == "\n\t文");
            keys(ws, &["ctrl-shift-z", "ctrl-v"], window, cx)?;
            ensure!(ws.projects.active().editor.vim().doc.text == "\n\t文");
            ensure!(ws.projects.active().editor.register().text.is_empty());
            ensure!(fs::read_to_string(path)? == "adbc");
            Ok(())
        })?
    })
}

pub(super) fn set_vim(
    ws: &mut Workspace,
    enabled: bool,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> Result<()> {
    ws.execute_command(
        "keymap.set_vim",
        json!({"scope":"project","enabled":enabled}),
        Call::user(Source::Menu),
        window,
        cx,
    )
    .into_ready()
    .expect("mode changes apply before the next key")?;
    Ok(())
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_plain_typing_discards_partial_vim_without_moving_the_caret() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, window, cx| -> Result<()> {
            for token in ["l", "2", "d"] {
                key(ws, token, false, window, cx)?;
            }
            ensure!(ws.shortcut_context().vim_pending);
            set_vim(ws, false, window, cx)?;
            ensure!(ws.accepts_native_text(), "typing must work immediately");
            ws.replace_and_mark_text_in_range(None, "中", Some(1..1), window, cx);
            ensure!(ws.has_active_composition());
            ensure!(ws.projects.active().editor.vim().doc.text == "abcd");
            ws.replace_text_in_range(None, "中文:dd@a.", window, cx);
            let vim = ws.projects.active().editor.vim();
            ensure!(vim.doc.text == "a中文:dd@a.bcd" && !vim.awaiting_key());
            let caret = vim.doc.cursor;
            ws.replace_and_mark_text_in_range(None, "未", Some(1..1), window, cx);
            set_vim(ws, true, window, cx)?;
            ensure!(!ws.has_active_composition() && !ws.accepts_native_text());
            let vim = ws.projects.active().editor.vim();
            ensure!(vim.mode == Mode::Normal && vim.doc.cursor == caret);
            key(ws, "l", false, window, cx)?;
            let vim = ws.projects.active().editor.vim();
            ensure!(vim.doc.text == "a中文:dd@a.bcd" && vim.doc.cursor == caret + 1);
            key(ws, "u", false, window, cx)?;
            ensure!(ws.projects.active().editor.vim().doc.text == "abcd");
            Ok(())
        })?
    })
}
