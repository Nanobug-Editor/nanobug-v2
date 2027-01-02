//! Exercise the real root keyboard entry with isolated settings and project state.
use super::super::{Workspace, layout::Focus, native_test};
use anyhow::{Result, ensure};
use gpui::{Context, KeyDownEvent, Keystroke, Window};
use nanobug::{
    commands::{Call, Source},
    plugins::session::Options,
    shortcuts::bindings::{Binding, Keymap, Layer},
};
use serde_json::json;
use std::fs;

/// Keep an unrelated command pending without starting an external process.
fn background_job(ws: &mut Workspace) -> nanobug::commands::Cancellation {
    let job = Call::user(Source::Keyboard).cancellation().clone();
    ws.running_shells.push(job.clone());
    job
}

fn key(
    ws: &mut Workspace,
    name: &'static str,
    held: bool,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> Result<()> {
    ws.key_down(
        &KeyDownEvent {
            keystroke: Keystroke::parse(name)?,
            is_held: held,
            prefer_character_input: false,
        },
        window,
        cx,
    );
    Ok(())
}

fn run_key_test(
    test: impl AsyncFnOnce(gpui::WindowHandle<Workspace>, &mut gpui::AsyncApp) -> Result<()> + 'static,
) -> Result<()> {
    let temp = tempfile::tempdir()?;
    run_config_test(temp.path(), test)
}

fn long_profile_root(temp: &tempfile::TempDir) -> std::path::PathBuf {
    // Exceed MAX_PATH even with a short TEMP, without exceeding a component limit.
    temp.path()
        .join("portable".repeat(17))
        .join("快捷键".repeat(44))
}

fn run_config_test(
    directory: &std::path::Path,
    test: impl AsyncFnOnce(gpui::WindowHandle<Workspace>, &mut gpui::AsyncApp) -> Result<()> + 'static,
) -> Result<()> {
    let root = directory.join("project");
    fs::create_dir_all(&root)?;
    fs::write(root.join("README.md"), "abcd")?;
    let options = Options::take(
        &mut vec![
            "--no-plugins".into(),
            "--plugin-profile".into(),
            directory.join("profile").into_os_string(),
        ],
        directory,
    )?;
    native_test::run_async(
        root,
        options,
        |ws| ws.projects.active_mut().focus_pane(Focus::Editor),
        async move |handle, app| {
            native_test::prepare_project_layout(handle, app).await?;
            test(handle, app).await
        },
    )
}

mod composites;
mod config;
mod control_display;
mod examples;
mod fields;
mod language;
mod layout;
mod macros;
mod nested_cancel;
mod picker;
mod plain;
mod plugin_migration;
mod protected;
mod text;
mod win32;

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_file_save_rebinding_unbind_and_repeat_write_once() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, window, cx| -> Result<()> {
            let file = ws.projects.active().root.join("README.md");
            let mut keys = super::defaults();
            keys.extend([
                Binding::unbind(Layer::User, "Ctrl+s")?,
                Binding::new(Layer::User, "F8", "file.save")?.focus("editor"),
            ]);
            ws.replace_keymap(Keymap::new(keys), cx);
            key(ws, "x", false, window, cx)?;
            let before = ws.projects.active().editor.vim().doc.save_generation();
            key(ws, "ctrl-s", false, window, cx)?;
            ensure!(
                fs::read_to_string(&file)? == "abcd",
                "unbound Ctrl+S wrote to disk"
            );
            key(ws, "f8", false, window, cx)?;
            ensure!(
                fs::read_to_string(&file)? == "bcd",
                "F8 did not save the edit"
            );
            key(ws, "f8", true, window, cx)?;
            ensure!(ws.projects.active().editor.vim().doc.save_generation() == before + 1);
            ws.replace_keymap(Keymap::new(super::defaults()), cx);
            key(ws, "x", false, window, cx)?;
            // No registered save at all: the Vim fallback must not implement this chord.
            ws.replace_keymap(Keymap::new([]), cx);
            key(ws, "ctrl-s", false, window, cx)?;
            ensure!(
                fs::read_to_string(&file)? == "bcd",
                "Vim bypassed an empty keymap"
            );
            ws.replace_keymap(Keymap::new(super::defaults()), cx);
            ws.open_shortcut_help(Focus::Editor, window, cx);
            key(ws, "ctrl-s", false, window, cx)?;
            ensure!(ws.help.is_open() && fs::read_to_string(&file)? == "bcd");
            key(ws, "q", false, window, cx)?;
            ensure!(!ws.help.is_open());
            key(ws, "ctrl-s", false, window, cx)?;
            ensure!(fs::read_to_string(&file)? == "cd");
            ensure!(ws.projects.active().editor.vim().doc.save_generation() == before + 2);
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_rebinding_dispatches_only_one_workspace_command() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, window, cx| -> Result<()> {
            let mut keys = super::defaults();
            keys.extend([
                Binding::unbind(Layer::User, "Alt+f")?,
                Binding::new(Layer::User, "F8", "workspace.toggle_fullscreen")?
                    .focus("editor")
                    .mode("normal"),
                Binding::new(Layer::User, "Ctrl+Shift+P", "buffer.pin")?.focus("editor"),
                Binding::new(Layer::User, "F9", "buffer.pin")?.args(json!({"pinned":false})),
            ]);
            ws.replace_keymap(Keymap::new(keys), cx);
            key(ws, "alt-f", false, window, cx)?;
            ensure!(
                ws.fullscreen_editor().is_none(),
                "the old key was still live"
            );
            key(ws, "f8", false, window, cx)?;
            ensure!(
                ws.fullscreen_editor().is_some(),
                "F8 must toggle exactly once"
            );
            key(ws, "f8", true, window, cx)?;
            ensure!(
                ws.fullscreen_editor().is_some(),
                "repeat toggled fullscreen"
            );
            key(ws, "f8", false, window, cx)?;
            ensure!(ws.fullscreen_editor().is_none());
            key(ws, "ctrl-shift-p", false, window, cx)?;
            ensure!(ws.projects.active().editor.buffer().pinned());
            key(ws, "f9", false, window, cx)?;
            ensure!(!ws.projects.active().editor.buffer().pinned());
            key(ws, "i", false, window, cx)?;
            key(ws, "f8", false, window, cx)?;
            ensure!(ws.fullscreen_editor().is_none());
            ws.replace_keymap(Keymap::default(), cx);
            let direct = ws.execute_command(
                "buffer.pin",
                json!({}),
                Call::user(Source::Palette),
                window,
                cx,
            );
            ensure!(direct.into_ready().unwrap()? == true);
            ensure!(ws.projects.active().editor.buffer().pinned());
            Ok(())
        })??;
        Ok(())
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_rebinding_prefix_timeout_cancel_and_context_switch() -> Result<()> {
    use std::time::{Duration, Instant};
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, window, cx| -> Result<()> {
            let mut short = Binding::new(Layer::User, "F8", "buffer.pin")?;
            short.timeout = Some(Duration::from_millis(600));
            let mut bindings = super::defaults();
            bindings.extend([
                short,
                Binding::new(Layer::User, "F8 F10", "workspace.toggle_fullscreen")?,
                Binding::new(Layer::User, "F9", "buffer.pin")?,
                Binding::new(Layer::User, "Esc", "workspace.toggle_fullscreen")?,
            ]);
            ws.replace_keymap(Keymap::new(bindings.clone()), cx);
            key(ws, "f8", false, window, cx)?;
            key(ws, "f9", false, window, cx)?;
            ensure!(
                !ws.projects.active().editor.buffer().pinned(),
                "invalid suffix was replayed"
            );
            ensure!(
                ws.notifications.latest().is_some(),
                "missing mismatch warning"
            );
            key(ws, "f8", false, window, cx)?;
            key(ws, "escape", false, window, cx)?;
            ensure!(
                ws.fullscreen_editor().is_none(),
                "cancel escaped the prefix"
            );
            key(ws, "f8", false, window, cx)?;
            key(ws, "f10", false, window, cx)?;
            ensure!(ws.fullscreen_editor().is_some());
            key(ws, "escape", false, window, cx)?;
            ensure!(
                ws.fullscreen_editor().is_none(),
                "standalone Esc binding was ignored"
            );
            key(ws, "f8", false, window, cx)?;
            ws.open_shortcut_help(Focus::Editor, window, cx);
            key(ws, "escape", false, window, cx)?;
            ensure!(
                ws.help.is_open() && ws.fullscreen_editor().is_none(),
                "Esc left the help layer"
            );
            key(ws, "q", false, window, cx)?;
            ensure!(!ws.help.is_open());
            key(ws, "f10", false, window, cx)?;
            ensure!(
                ws.fullscreen_editor().is_none(),
                "stale prefix survived a modal"
            );
            let mut unbound = bindings.clone();
            unbound.push(Binding::unbind(Layer::User, "q")?.modal("help"));
            ws.replace_keymap(Keymap::new(unbound), cx);
            ws.open_shortcut_help(Focus::Editor, window, cx);
            key(ws, "q", false, window, cx)?;
            ensure!(ws.help.is_open(), "explicitly unbound q closed help");
            ws.replace_keymap(Keymap::new(bindings), cx);
            key(ws, "q", false, window, cx)?;
            ensure!(
                !ws.help.is_open(),
                "restored primary key did not close help"
            );
            key(ws, "f8", false, window, cx)?;
            ensure!(
                ws.keymap.resolver.delay() == Some(Duration::from_millis(600)),
                "F8 lost its explicit timeout"
            );
            Ok(())
        })??;
        let deadline = Instant::now() + Duration::from_secs(4);
        let mut saw_hint = false;
        loop {
            app.background_executor()
                .timer(Duration::from_millis(20))
                .await;
            let (shown, pinned) = handle.update(app, |ws, _, _| {
                (
                    ws.sequence_hint_area().is_some(),
                    ws.projects.active().editor.buffer().pinned(),
                )
            })?;
            saw_hint |= shown;
            if pinned {
                ensure!(
                    saw_hint && !shown,
                    "candidate popup did not follow the timeout"
                );
                break;
            }
            ensure!(
                Instant::now() < deadline,
                "short command never executed, hint seen {saw_hint}, still visible {shown}"
            );
        }
        Ok(())
    })
}

#[test]
#[ignore = "posts Win32 key messages to an isolated Nanobug test window"]
fn native_rebinding_win32_break_pause_and_function_keys() -> Result<()> {
    use gpui::AppContext;
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use std::time::{Duration, Instant};
    use windows_sys::Win32::UI::{
        Input::KeyboardAndMouse::{VK_CANCEL, VK_F8, VK_PAUSE},
        WindowsAndMessaging::{PostMessageW, WM_KEYDOWN, WM_KEYUP},
    };
    run_key_test(async move |handle, app| {
        let hwnd = handle.update(app, |ws, window, cx| -> Result<isize> {
            ws.replace_keymap(
                Keymap::new([
                    Binding::new(Layer::User, "F8", "buffer.pin")?,
                    Binding::new(Layer::User, "Ctrl+Break", "buffer.unpin")?,
                    Binding::new(Layer::User, "Pause", "workspace.toggle_fullscreen")?,
                ]),
                cx,
            );
            let RawWindowHandle::Win32(raw) = window
                .window_handle()
                .map_err(|_| anyhow::anyhow!("window closed"))?
                .as_raw()
            else {
                anyhow::bail!("Win32 handle unavailable");
            };
            Ok(raw.hwnd.get())
        })??;
        app.update_window(handle.into(), |_, window, cx| window.draw(cx).clear(cx))?;
        for (code, pinned, fullscreen) in [
            (VK_F8, true, false),
            (VK_CANCEL, false, false),
            (VK_PAUSE, false, true),
        ] {
            // Queue messages only to the test window. This exercises GPUI's message pump,
            // including translate_accelerator, without changing the user's keyboard state.
            for (msg, flags) in [(WM_KEYDOWN, 1isize), (WM_KEYUP, 0xc0000001u32 as isize)] {
                ensure!(unsafe { PostMessageW(hwnd as _, msg, code as usize, flags) } != 0);
            }
            let deadline = Instant::now() + Duration::from_secs(2);
            loop {
                app.background_executor()
                    .timer(Duration::from_millis(15))
                    .await;
                let actual = handle.update(app, |ws, _, _| {
                    (
                        ws.projects.active().editor.buffer().pinned(),
                        ws.fullscreen_editor().is_some(),
                    )
                })?;
                if actual == (pinned, fullscreen) {
                    break;
                }
                ensure!(
                    Instant::now() < deadline,
                    "Win32 key {code} produced {actual:?}"
                );
            }
        }
        Ok(())
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_rebinding_custom_leader_keeps_existing_branches_and_masks_standalone_keys() -> Result<()>
{
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, window, cx| -> Result<()> {
            let mut bindings = super::defaults();
            bindings.push(Binding::new(Layer::User, "F8", "buffer.pin")?);
            ws.replace_keymap(Keymap::new(bindings.clone()), cx);
            for k in ["space", "f8"] {
                key(ws, k, false, window, cx)?;
            }
            ensure!(
                !ws.projects.active().editor.buffer().pinned(),
                "orphan key ran after Leader"
            );
            ensure!(ws.notifications.latest().is_some());
            key(ws, "space", false, window, cx)?;
            ws.select_pane(Focus::Manager);
            ws.sync(window, cx);
            key(ws, "shift-/", false, window, cx)?;
            ensure!(!ws.help.is_open(), "old Leader survived a change of focus");
            ws.select_pane(Focus::Editor);
            ws.sync(window, cx);
            bindings
                .push(Binding::new(Layer::User, "<Leader> w F8", "buffer.pin")?.focus("editor"));
            ws.replace_keymap(Keymap::new(bindings), cx);
            for k in ["space", "w", "f8"] {
                key(ws, k, false, window, cx)?;
            }
            ensure!(ws.projects.active().editor.buffer().pinned());
            for k in ["space", "shift-/"] {
                key(ws, k, false, window, cx)?;
            }
            ensure!(ws.help.is_open(), "custom Leader masked built-in help");
            key(ws, "q", false, window, cx)?;
            key(ws, "i", false, window, cx)?;
            key(ws, "space", false, window, cx)?;
            key(ws, "alt-f", false, window, cx)?;
            ensure!(
                ws.fullscreen_editor().is_some(),
                "printable prefix was intercepted in insert mode"
            );
            Ok(())
        })??;
        Ok(())
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_rebinding_delayed_feedback_stays_with_its_target() -> Result<()> {
    use nanobug::commands::{Definition, Failure, NoArgs, Repeat, Risk, TargetKind};
    use std::{
        sync::{Arc, mpsc},
        time::Duration,
    };

    run_key_test(async move |handle, app| {
        let (send, receive) = mpsc::channel();
        let other = tempfile::tempdir()?;
        let file = other.path().join("other.txt");
        fs::write(&file, "second")?;
        handle.update(app, |ws, window, cx| -> Result<()> {
            // Keep the real completion pending until cancellation, failure or a target change.
            Arc::make_mut(&mut ws.command_registry).register_named::<NoArgs, ()>(
                "extension.check_document",
                Definition::new("check", TargetKind::Document)
                    .repeat(Repeat::Allowed)
                    .risk(Risk::Low),
                |_, _, _| Ok(()),
                move |_, _, invocation, _| {
                    let (task, completion) = invocation.pending();
                    send.send(completion).unwrap();
                    task
                },
            )?;
            ws.replace_keymap(
                Keymap::new([Binding::new(Layer::User, "F8", "extension.check_document")?]),
                cx,
            );
            key(ws, "f8", false, window, cx)?;
            key(ws, "f8", true, window, cx)?;
            ws.open(file, window, cx);
            Ok(())
        })??;
        receive.try_recv()?.finish(Err(Failure::cancelled()));
        receive.try_recv()?.finish(Err(Failure::failed("stale")));
        app.background_executor()
            .timer(Duration::from_millis(80))
            .await;
        handle.update(app, |ws, window, cx| -> Result<()> {
            ensure!(
                ws.notifications.latest().is_none(),
                "warning crossed documents"
            );
            key(ws, "f8", false, window, cx)?;
            Ok(())
        })??;
        receive
            .try_recv()?
            .finish(Err(Failure::failed("check_failed")));
        app.background_executor()
            .timer(Duration::from_millis(100))
            .await;
        handle.update(app, |ws, _, _| -> Result<()> {
            ensure!(
                ws.notifications.latest().is_some(),
                "asynchronous failure was silently discarded"
            );
            Ok(())
        })?
    })
}

#[test]
#[ignore = "tests activation callbacks on the native test window"]
fn native_rebinding_focus_loss_clears_pending_keys_and_counts() -> Result<()> {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use std::time::{Duration, Instant};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        PostMessageW, WA_ACTIVE, WA_INACTIVE, WM_ACTIVATE,
    };
    run_key_test(async move |handle, app| {
        let hwnd = handle.update(app, |ws, window, cx| -> Result<isize> {
            ws.replace_keymap(
                Keymap::new([
                    // This fixture replaces the complete map. Supply the motion used
                    // to observe a stale count explicitly, just like any other key.
                    Binding::new(Layer::Profile, "l", "vim.motion.right")?.focus("editor"),
                    Binding::new(Layer::Profile, "Escape", "vim.leave_mode")?.focus("editor"),
                    Binding::new(Layer::User, "F8 F9", "buffer.pin")?.when("vim.has_count")?,
                    Binding::new(Layer::User, "F8", "workspace.toggle_fullscreen")?
                        .when("!vim.pending")?,
                ]),
                cx,
            );
            let RawWindowHandle::Win32(raw) = window
                .window_handle()
                .map_err(|_| anyhow::anyhow!("window closed"))?
                .as_raw()
            else {
                anyhow::bail!("Win32 handle unavailable");
            };
            Ok(raw.hwnd.get())
        })??;
        for state in [WA_ACTIVE, WA_INACTIVE] {
            ensure!(unsafe { PostMessageW(hwnd as _, WM_ACTIVATE, state as _, 0) } != 0);
            let deadline = Instant::now() + Duration::from_secs(2);
            loop {
                app.background_executor()
                    .timer(Duration::from_millis(10))
                    .await;
                if handle.update(app, |_, window, _| window.is_window_active())?
                    == (state == WA_ACTIVE)
                {
                    break;
                }
                ensure!(Instant::now() < deadline, "missing window activation event");
            }
            handle.update(app, |ws, window, cx| -> Result<()> {
                if state == WA_ACTIVE {
                    for stroke in ["3", "f8", "f9"] {
                        key(ws, stroke, false, window, cx)?;
                    }
                    ensure!(
                        ws.projects.active().editor.buffer().pinned(),
                        "plain count was mistaken for an operator"
                    );
                    key(ws, "escape", false, window, cx)?;
                    ws.execute_command(
                        "buffer.unpin",
                        json!({}),
                        Call::user(Source::Direct),
                        window,
                        cx,
                    )
                    .into_ready()
                    .unwrap()?;
                    key(ws, "3", false, window, cx)?;
                    key(ws, "f8", false, window, cx)?;
                } else {
                    key(ws, "f9", false, window, cx)?;
                    ensure!(!ws.projects.active().editor.buffer().pinned());
                    key(ws, "l", false, window, cx)?;
                    ensure!(
                        ws.projects.active().editor.vim().doc.cursor == 1,
                        "count survived deactivation"
                    );
                }
                Ok(())
            })??;
        }
        Ok(())
    })
}
mod center;
mod palette;
mod shell;
