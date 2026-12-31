//! Command, binding and keyboard integration on isolated Windows workspaces.
mod ex;
mod pointer;
use super::super::{Workspace, layout::Focus, native_test};
use anyhow::{Result, ensure};
use gpui::{Context, KeyDownEvent, Keystroke, Window};
use nanobug::{
    commands::{Call, Source},
    plugins::session::Options,
    shortcuts::bindings::{Binding, Keymap, Layer},
};
use std::fs;

fn workspace(
    text: &str,
    check: impl FnOnce(&mut Workspace, &mut Window, &mut Context<Workspace>) -> Result<()> + 'static,
) -> Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path().join("project");
    fs::create_dir(&root)?;
    fs::write(root.join("README.md"), text)?;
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
        |ws| ws.projects.active_mut().focus_pane(Focus::Editor),
        async move |handle, app| {
            let _keep = temp;
            native_test::prepare_project_layout(handle, app).await?;
            handle.update(app, check)?
        },
    )
}

fn keys(
    ws: &mut Workspace,
    window: &mut Window,
    cx: &mut Context<Workspace>,
    sequence: &'static str,
) -> Result<()> {
    for value in sequence.split_ascii_whitespace() {
        ws.key_down(
            &KeyDownEvent {
                keystroke: Keystroke::parse(value)?,
                is_held: false,
                prefer_character_input: false,
            },
            window,
            cx,
        );
    }
    Ok(())
}

fn bind(
    ws: &mut Workspace,
    cx: &mut Context<Workspace>,
    definitions: &[(&str, &str)],
) -> Result<()> {
    let mut bindings = super::super::keymap::defaults();
    for &(key, id) in definitions {
        let binding = if id.is_empty() {
            Binding::unbind(Layer::User, key)?
        } else {
            Binding::new(Layer::User, key, id)?
        };
        bindings.push(binding.focus("editor").mode("normal"));
    }
    ws.replace_keymap(Keymap::new(bindings), cx);
    Ok(())
}

#[test]
#[ignore = "opens a native Windows workspace"]
fn native_vim_popup_propagates_its_authority_and_uses_the_native_rhs_once() -> Result<()> {
    use gpui::EntityInputHandler;
    use nanobug::commands::{Origin, Status};
    workspace("abcd", |ws, window, cx| {
        let ex = |ws: &mut Workspace,
                  window: &mut Window,
                  cx: &mut Context<Workspace>,
                  input: &str|
         -> Result<()> {
            keys(ws, window, cx, "shift-;")?;
            ws.replace_text_in_range(None, input, window, cx);
            keys(ws, window, cx, "enter")
        };
        ex(ws, window, cx, "nnoremenu Tools.&Step l")?;
        ex(ws, window, cx, "popup Tools")?;
        ensure!(ws.vim_menu.is_some());
        let denied = ws.execute_command(
            "menu.activate",
            serde_json::json!({}),
            Call::restricted(Origin::User(Source::Keyboard), ["menu.control"]),
            window,
            cx,
        );
        ensure!(
            denied.status() == Status::Denied && ws.projects.active().editor.vim().doc.cursor == 0,
            "{:?} cursor={}",
            denied.status(),
            ws.projects.active().editor.vim().doc.cursor
        );
        if ws.vim_menu.is_some() {
            keys(ws, window, cx, "escape")?;
        }
        bind(ws, cx, &[("x", "")])?;
        ex(ws, window, cx, "nnoremenu Tools.&Step x")?;
        ex(ws, window, cx, "popup Tools")?;
        let allowed = ws.execute_command(
            "menu.activate",
            serde_json::json!({"mnemonic":"s"}),
            Call::restricted(Origin::User(Source::Pointer), ["menu.control", "edit.vim"]),
            window,
            cx,
        );
        ensure!(
            allowed.status() == Status::Success && ws.vim_menu.is_none(),
            "{:?}",
            allowed.status()
        );
        ensure!(ws.projects.active().editor.vim().doc.text == "bcd");
        keys(ws, window, cx, "u x")?;
        ensure!(ws.projects.active().editor.vim().doc.text == "abcd");
        keys(ws, window, cx, "shift-;")?;
        ws.replace_text_in_range(None, "popup Tools", window, cx);
        let denied = ws.execute_command(
            "vim.prompt.submit",
            serde_json::json!({}),
            Call::restricted(Origin::User(Source::Keyboard), ["edit.vim"]),
            window,
            cx,
        );
        ensure!(denied.status() == Status::Denied && ws.vim_menu.is_none());
        Ok(())
    })
}

#[test]
#[ignore = "opens a native Windows workspace"]
fn native_vim_counted_lines_and_inner_word_keep_register_names_literal() -> Result<()> {
    workspace("one\ntwo\nthree\nfour five", |ws, window, cx| {
        // A word movement override must not steal the register name or iw.
        let mut bindings = super::super::keymap::defaults();
        let movement = r#"vim.position == "command" || vim.position == "operator""#;
        bindings.push(
            Binding::unbind(Layer::User, "w")?
                .focus("editor")
                .when(movement)?,
        );
        bindings.push(
            Binding::new(Layer::User, "F8", "vim.motion.word_forward")?
                .focus("editor")
                .when(movement)?,
        );
        ws.replace_keymap(Keymap::new(bindings), cx);
        keys(ws, window, cx, "shift-' w 3 d d")?;
        ensure!(ws.projects.active().editor.vim().doc.text == "four five");
        ensure!(ws.projects.active().editor.register().linewise);
        ensure!(ws.projects.active().editor.register().text == "one\ntwo\nthree\n");
        keys(ws, window, cx, "f8 c i w")?;
        ws.deliver_typed_text("五", window, cx);
        keys(ws, window, cx, "escape")?;
        ensure!(ws.projects.active().editor.vim().doc.text == "four 五");
        ensure!(ws.projects.active().editor.register().text == "five");
        keys(ws, window, cx, "shift-' w shift-p")?;
        ensure!(ws.projects.active().editor.vim().doc.text == "one\ntwo\nthree\nfour 五");
        keys(ws, window, cx, "u u u")?;
        ensure!(ws.projects.active().editor.vim().doc.text == "one\ntwo\nthree\nfour five");
        Ok(())
    })
}

#[test]
#[ignore = "opens a native Windows workspace"]
fn native_vim_multikey_motion_survives_a_shared_manual_partial_sequence() -> Result<()> {
    workspace("one two three four", |ws, window, cx| {
        let forward = "vim.motion.word_forward";
        bind(
            ws,
            cx,
            &[
                ("F8 F9", forward),
                ("F8 F10 F11", forward),
                ("d F8 F7", "edit.undo"),
            ],
        )?;
        let aliases = ws.vim_combinations("vim.operator.delete", false);
        ensure!(aliases.contains(&("d F8 F9".into(), forward)));
        keys(ws, window, cx, "d f8 f9")?;
        ensure!(ws.projects.active().editor.vim().doc.text == "two three four");
        keys(ws, window, cx, "d f8 f7")?;
        ensure!(ws.projects.active().editor.vim().doc.text == "one two three four");
        keys(ws, window, cx, "2 d f8 f10 f11")?;
        ensure!(ws.projects.active().editor.vim().doc.text == "three four");
        keys(ws, window, cx, "2 d f8 f10 escape x")?;
        ensure!(ws.projects.active().editor.vim().doc.text == "hree four");
        Ok(())
    })
}

#[test]
#[ignore = "opens a native Windows workspace"]
fn native_vim_manual_branch_overrides_only_its_complete_object_or_group() -> Result<()> {
    workspace("alpha (beta gamma)\ndelta", |ws, window, cx| {
        bind(
            ws,
            cx,
            &[("d i w", "edit.undo"), ("g U w", "vim.motion.line_end")],
        )?;
        let aliases = ws.vim_combinations("vim.operator.delete", false);
        ensure!(!aliases.iter().any(|(keys, _)| keys == "d i w"));
        ensure!(
            aliases.iter().any(|(keys, _)| keys == "d i ("),
            "lost sibling object"
        );
        keys(ws, window, cx, "w l d i shift-9")?;
        ensure!(ws.projects.active().editor.vim().doc.text == "alpha ()\ndelta");
        keys(ws, window, cx, "d i w")?;
        ensure!(ws.projects.active().editor.vim().doc.text == "alpha (beta gamma)\ndelta");
        keys(ws, window, cx, "0 g shift-u w")?;
        ensure!(ws.projects.active().editor.vim().doc.cursor == 17);
        keys(ws, window, cx, "0 g shift-u e")?;
        ensure!(ws.projects.active().editor.vim().doc.text == "ALPHA (beta gamma)\ndelta");
        Ok(())
    })
}

#[test]
#[ignore = "opens a native Windows workspace"]
fn native_vim_insert_groups_and_select_mode_accept_live_aliases() -> Result<()> {
    workspace("red", |ws, window, cx| {
        let mut bindings = super::super::keymap::defaults();
        for (key, id, slot) in [
            ("F5", "vim.insert.undo_break", "insert_control"),
            ("F6", "vim.complete.cancel", "completion"),
            ("F7", "vim.select.right", "select"),
            ("F8", "vim.select.delete", "select"),
        ] {
            bindings.push(
                Binding::new(Layer::User, key, id)?
                    .focus("editor")
                    .when(&format!(r#"vim.position == "{slot}""#))?,
            );
        }
        ws.replace_keymap(Keymap::new(bindings), cx);
        keys(ws, window, cx, "i")?;
        ws.deliver_typed_text("黑白", window, cx);
        keys(ws, window, cx, "ctrl-g f5")?;
        ws.deliver_typed_text("蓝", window, cx);
        keys(ws, window, cx, "ctrl-x f6 escape u")?;
        ensure!(ws.projects.active().editor.vim().doc.text == "黑白red");
        keys(ws, window, cx, "0 g h f7 f8")?;
        ensure!(ws.projects.active().editor.vim().doc.text == "red");
        ensure!(ws.projects.active().editor.register().text == "黑白");
        Ok(())
    })
}

#[test]
#[ignore = "opens a native Windows workspace"]
fn native_vim_input_actions_keep_committed_text_and_remapped_escape() -> Result<()> {
    workspace("start", |ws, window, cx| {
        let mut defs = super::super::keymap::defaults();
        for (mode, key, id) in [
            ("normal", "F5", "vim.enter_insert"),
            ("insert", "F6", "vim.insert.newline"),
            ("insert", "F7", "vim.leave_mode"),
            ("command", "F8", "vim.prompt.submit"),
        ] {
            defs.push(
                Binding::new(Layer::User, key, id)?
                    .focus("editor")
                    .mode(mode),
            );
        }
        defs.push(
            Binding::unbind(Layer::User, "Escape")?
                .focus("editor")
                .mode("insert"),
        );
        defs.push(
            Binding::unbind(Layer::User, "Enter")?
                .focus("editor")
                .mode("command"),
        );
        ws.replace_keymap(Keymap::new(defs), cx);
        keys(ws, window, cx, "f5")?;
        ws.deliver_typed_text("汉字", window, cx);
        keys(ws, window, cx, "f6 escape")?;
        ensure!(ws.projects.active().editor.vim().mode.is_insert());
        ws.deliver_typed_text("z", window, cx);
        keys(ws, window, cx, "f7")?;
        ensure!(ws.projects.active().editor.vim().doc.text == "汉字\nzstart");
        keys(ws, window, cx, "u . shift-;")?;
        ensure!(ws.projects.active().editor.vim().doc.text == "汉字\nzstart");
        ws.deliver_typed_text("%s/z/OK/", window, cx);
        keys(ws, window, cx, "enter")?;
        ensure!(ws.projects.active().editor.vim().mode == nanobug::vim::Mode::Command);
        keys(ws, window, cx, "f8")?;
        ensure!(ws.projects.active().editor.vim().doc.text == "汉字\nOKstart");
        Ok(())
    })
}

#[test]
#[ignore = "opens a native Windows workspace"]
fn native_vim_recorded_ex_starts_its_own_prompt_and_replays_the_whole_edit() -> Result<()> {
    workspace("foo\nfoo", |ws, window, cx| {
        keys(ws, window, cx, "q a shift-;")?;
        ensure!(ws.projects.active().editor.register().is_recording_macro());
        ws.deliver_typed_text("s/foo/bar/", window, cx);
        keys(ws, window, cx, "enter q")?;
        ensure!(!ws.projects.active().editor.register().is_recording_macro());
        ensure!(ws.projects.active().editor.vim().doc.text == "bar\nfoo");
        keys(ws, window, cx, "j shift-2 a")?;
        ensure!(ws.projects.active().editor.vim().doc.text == "bar\nbar");
        keys(ws, window, cx, "u")?;
        ensure!(ws.projects.active().editor.vim().doc.text == "bar\nfoo");
        Ok(())
    })
}

#[test]
#[ignore = "opens a native Windows workspace"]
fn native_vim_closed_unnamed_file_mark_never_switches_the_document() -> Result<()> {
    workspace("first", |ws, window, cx| {
        let first = ws.projects.active().editor.vim().doc.opening;
        keys(ws, window, cx, "shift-;")?;
        ws.deliver_typed_text("enew", window, cx);
        keys(ws, window, cx, "enter m shift-a")?;
        ensure!(ws.projects.active().editor.vim().doc.path.is_none());
        keys(ws, window, cx, "shift-;")?;
        ws.deliver_typed_text("bdelete", window, cx);
        keys(ws, window, cx, "enter")?;
        ensure!(ws.projects.active().editor.vim().doc.opening == first);
        keys(ws, window, cx, "l ` shift-a")?;
        let p = ws.projects.active();
        let vim = p.editor.vim();
        ensure!(vim.doc.opening == first && vim.doc.cursor == 1 && vim.doc.text == "first");
        ensure!(
            p.status == nanobug::i18n::text("vim_hint.closed_unnamed_mark")
                && !p.status.contains("vim_hint."),
            "status = {:?}, message = {:?}",
            p.status,
            vim.message
        );
        Ok(())
    })
}

#[test]
#[ignore = "opens a native Windows workspace"]
fn native_vim_bracket_buffers_keep_the_pane_count_and_caller() -> Result<()> {
    use nanobug::commands::{Origin, Status};
    workspace("first", |ws, window, cx| {
        for name in ["second", "third"] {
            let path = ws.projects.active().root.join(format!("{name}.txt"));
            fs::write(&path, name)?;
            ws.projects.active_mut().editor.open(path, 0.)?;
        }
        let mut bindings = super::super::keymap::defaults();
        let suffix = r#"vim.position == "]""#;
        bindings.push(
            Binding::unbind(Layer::User, "b")?
                .focus("editor")
                .when(suffix)?,
        );
        bindings.push(
            Binding::new(Layer::User, "F8", "vim.bracket.next_buffer")?
                .focus("editor")
                .when(suffix)?,
        );
        ws.replace_keymap(Keymap::new(bindings), cx);
        keys(ws, window, cx, "2 ]")?;
        let denied = ws.execute_command(
            "vim.bracket.last_buffer",
            serde_json::json!({}),
            Call::restricted(Origin::User(Source::Keyboard), ["edit.vim"]),
            window,
            cx,
        );
        ensure!(
            denied.status() == Status::Denied
                && ws.projects.active().editor.vim().doc.text == "third",
            "{:?}",
            denied.status()
        );
        keys(ws, window, cx, "2 ] shift-b")?;
        ensure!(ws.projects.active().editor.vim().doc.text == "second");
        keys(ws, window, cx, "] b")?;
        ensure!(ws.projects.active().editor.vim().doc.text == "second");
        keys(ws, window, cx, "2 ] f8")?;
        ensure!(ws.projects.active().editor.vim().doc.text == "first");
        keys(ws, window, cx, "4 ]")?;
        let invalid = ws.execute_command(
            "vim.bracket.last_buffer",
            serde_json::json!({}),
            Call::user(Source::Keyboard),
            window,
            cx,
        );
        ensure!(
            invalid.status() == Status::Failed
                && ws.projects.active().editor.vim().doc.text == "first"
        );
        Ok(())
    })
}

#[test]
#[ignore = "opens a native Windows workspace"]
fn native_vim_argument_lists_keep_ex_syntax_without_replacing_permissions() -> Result<()> {
    use nanobug::commands::{Origin, Status};
    use serde_json::json;
    workspace("foo", |ws, window, cx| {
        let root = ws.projects.active().root.clone();
        let two = root.join("two words.txt");
        fs::write(&two, "second")?;
        let submit = |ws: &mut Workspace,
                      window: &mut Window,
                      cx: &mut Context<Workspace>,
                      line: &str,
                      allowed: &[&str]|
         -> Result<_> {
            keys(ws, window, cx, "shift-;")?;
            ws.deliver_typed_text(line, window, cx);
            let call = Call::restricted(Origin::User(Source::Keyboard), allowed.iter().copied());
            Ok(ws
                .execute_command("vim.prompt.submit", json!({}), call, window, cx)
                .status())
        };
        let line = r"args two\ words.txt README.md";
        let denied = submit(ws, window, cx, line, &["edit.vim"])?;
        ensure!(
            denied == Status::Denied && ws.projects.active().editor.vim().doc.text == "foo",
            "{denied:?}"
        );
        let ok = submit(ws, window, cx, line, &["edit.vim", "arguments.set"])?;
        ensure!(
            ok == Status::Success && ws.projects.active().editor.vim().doc.text == "second",
            "{ok:?} {}",
            ws.projects.active().status
        );
        let raw = ws.execute_command(
            "arguments.set",
            json!({"operands":"README.md"}),
            Call::user(Source::Keyboard),
            window,
            cx,
        );
        ensure!(raw.status() == Status::Denied);
        let denied = submit(ws, window, cx, "next", &["edit.vim"])?;
        ensure!(denied == Status::Denied && ws.projects.active().editor.vim().doc.text == "second");
        let ok = submit(ws, window, cx, "next", &["edit.vim", "arguments.navigate"])?;
        ensure!(ok == Status::Success && ws.projects.active().editor.vim().doc.text == "foo");
        Ok(())
    })
}

#[test]
#[ignore = "opens a native Windows workspace"]
fn native_command_history_opener_rebinds_without_stealing_registers() -> Result<()> {
    use nanobug::commands::{Origin, Status};
    workspace("text", |ws, w, cx| {
        let mut bindings = super::super::keymap::defaults();
        let when = r#"vim.position == "record""#;
        bindings.push(
            Binding::unbind(Layer::User, ":")?
                .focus("editor")
                .when(when)?,
        );
        bindings.push(
            Binding::new(Layer::User, "F8", "command_history.open")?
                .focus("editor")
                .when(when)?
                .args(serde_json::json!({"prompt":":"})),
        );
        ws.replace_keymap(Keymap::new(bindings), cx);
        keys(ws, w, cx, "q shift-;")?;
        ensure!(
            ws.command_window.is_none(),
            "unbound history key opened a draft"
        );
        keys(ws, w, cx, "escape q")?;
        ensure!(
            ws.command_hints()
                .keys("command_history.open", &serde_json::json!({"prompt":":"}))
                == ["F8"]
        );
        keys(ws, w, cx, "f8")?;
        ensure!(
            ws.command_window
                .as_ref()
                .is_some_and(|draft| draft.prompt == ':')
        );
        keys(ws, w, cx, "ctrl-w c")?;
        ensure!(ws.command_window.is_none());
        keys(ws, w, cx, "q a")?;
        ensure!(ws.projects.active().editor.register().is_recording_macro());
        keys(ws, w, cx, "q")?;
        ensure!(!ws.projects.active().editor.register().is_recording_macro());
        let denied = ws.execute_command(
            "command_history.open",
            serde_json::json!({"prompt":"/"}),
            Call::restricted(Origin::User(Source::Menu), ["edit.navigate"]),
            w,
            cx,
        );
        ensure!(denied.status() == Status::Denied && ws.command_window.is_none());
        for prompt in ['/', '?'] {
            let result = ws.execute_command(
                "command_history.open",
                serde_json::json!({"prompt":prompt}),
                Call::user(Source::Menu),
                w,
                cx,
            );
            ensure!(
                result.status() == Status::Success
                    && ws
                        .command_window
                        .as_ref()
                        .is_some_and(|draft| draft.prompt == prompt)
            );
            keys(ws, w, cx, "ctrl-w c")?;
            ensure!(ws.command_window.is_none());
        }
        Ok(())
    })
}

#[test]
#[ignore = "opens a native Windows workspace"]
fn native_command_history_rebound_edits_stay_inside_the_scratch_buffer() -> Result<()> {
    use nanobug::commands::{Origin, Status};
    use serde_json::json;
    workspace("foo", |ws, window, cx| {
        let mut bindings = super::super::keymap::defaults();
        for key in ["x", "Enter", "Ctrl+c"] {
            bindings.push(
                Binding::unbind(Layer::User, key)?
                    .focus("command_history")
                    .modal("command_history"),
            );
        }
        for (key, id) in [
            ("F8", "command_history.run"),
            ("F9", "command_history.return"),
        ] {
            bindings.push(
                Binding::new(Layer::User, key, id)?
                    .focus("command_history")
                    .modal("command_history"),
            );
        }
        ws.replace_keymap(Keymap::new(bindings), cx);
        keys(ws, window, cx, "shift-;")?;
        ws.deliver_typed_text("s/foo/bar/", window, cx);
        keys(ws, window, cx, "ctrl-f 0 x enter ctrl-c")?;
        let hint = ws.command_window_hint();
        ensure!(hint.contains("F8") && hint.contains("F9"), "{hint}");
        ensure!(
            ws.command_window
                .as_ref()
                .is_some_and(|h| h.selected().0 == "s/foo/bar/")
        );
        let edit = ws.execute_command(
            "command_history.edit",
            json!({"operation":"vim.delete_char"}),
            Call::restricted(Origin::User(Source::Keyboard), ["edit.vim"]),
            window,
            cx,
        );
        ensure!(edit.status() == Status::Success, "{:?}", edit.status());
        ensure!(ws.command_window.as_ref().unwrap().selected().0 == "/foo/bar/");
        ensure!(ws.projects.active().editor.vim().doc.text == "foo");
        keys(ws, window, cx, "u i")?;
        let paste = ws.execute_command(
            "command_history.paste",
            json!({}),
            Call::restricted(Origin::User(Source::Keyboard), ["edit.input"]),
            window,
            cx,
        );
        ensure!(paste.status() == Status::Denied);
        keys(ws, window, cx, "escape f9")?;
        ensure!(
            ws.command_window.is_none()
                && ws.projects.active().editor.vim().command == "s/foo/bar/"
        );
        keys(ws, window, cx, "ctrl-f f8")?;
        ensure!(ws.command_window.is_none() && ws.projects.active().editor.vim().doc.text == "bar");
        Ok(())
    })
}

#[test]
#[ignore = "opens a native Windows workspace"]
fn native_command_history_preserves_draft_authority_and_opening() -> Result<()> {
    use nanobug::commands::{Origin, Status};
    workspace("foo", |ws, window, cx| {
        let root = ws.projects.active().root.clone();
        let copy = root.join("copy.txt");
        keys(ws, window, cx, "shift-;")?;
        ws.deliver_typed_text("w copy.txt", window, cx);
        keys(ws, window, cx, "ctrl-f")?;
        ensure!(ws.command_window.is_some());
        let denied = ws.execute_command(
            "command_history.run",
            serde_json::json!({}),
            Call::restricted(Origin::User(Source::Keyboard), ["edit.vim"]),
            window,
            cx,
        );
        ensure!(
            denied.status() == Status::Denied && !copy.exists(),
            "{:?}, exists={}",
            denied.status(),
            copy.exists()
        );
        keys(ws, window, cx, "shift-;")?;
        ws.deliver_typed_text("s/foo/bar/", window, cx);
        keys(ws, window, cx, "ctrl-f")?;
        let second = root.join("second.txt");
        fs::write(&second, "foo here")?;
        ws.projects.active_mut().editor.open(second, 0.)?;
        let stale = ws.execute_command(
            "command_history.run",
            serde_json::json!({}),
            Call::user(Source::Keyboard),
            window,
            cx,
        );
        ensure!(
            stale.status() == Status::Unavailable
                && ws.projects.active().editor.vim().doc.text == "foo here"
        );
        keys(ws, window, cx, "ctrl-w c")?;
        ensure!(ws.command_window.is_none());
        Ok(())
    })
}

#[test]
#[ignore = "opens a native Windows workspace"]
fn native_vim_ex_submission_keeps_delegated_origins_out_of_the_user_draft() -> Result<()> {
    use nanobug::commands::{Origin, Status};
    workspace("foo", |ws, window, cx| {
        keys(ws, window, cx, "shift-;")?;
        ws.deliver_typed_text("%s/foo/bar/", window, cx);
        for name in ["vim.prompt.submit", "command_history.run"] {
            if name == "command_history.run" {
                keys(ws, window, cx, "ctrl-f")?;
                ensure!(ws.command_window.is_some());
            }
            for origin in [
                Origin::Macro,
                Origin::Composite("user.edit".into()),
                Origin::Plugin("example".into()),
                Origin::Background,
            ] {
                let call = Call::user(Source::Keyboard).child(origin.clone(), ["edit.vim"]);
                let action = ws.execute_command(name, serde_json::json!({}), call, window, cx);
                ensure!(
                    action.status() == Status::Denied,
                    "{name} from {origin:?} unexpectedly got {:?}",
                    action.status()
                );
                ensure!(ws.projects.active().editor.vim().doc.text == "foo");
            }
        }
        keys(ws, window, cx, "enter")?;
        ensure!(ws.projects.active().editor.vim().doc.text == "bar");
        Ok(())
    })
}

#[test]
#[ignore = "opens a native Windows workspace"]
fn native_vim_ex_write_keeps_the_permission_and_result_of_its_caller() -> Result<()> {
    use nanobug::commands::{Origin, Status};
    workspace("foo", |ws, window, cx| {
        let file = ws.projects.active().editor.vim().doc.path.clone().unwrap();
        keys(ws, window, cx, "x shift-;")?;
        ws.deliver_typed_text("w", window, cx);
        ensure!(ws.projects.active().editor.vim().doc.text == "oo");
        let denied = ws.execute_command(
            "vim.prompt.submit",
            serde_json::json!({}),
            Call::restricted(Origin::User(Source::Keyboard), ["edit.vim"]),
            window,
            cx,
        );
        ensure!(fs::read_to_string(&file)? == "foo");
        ensure!(denied.status() == Status::Denied, "{:?}", denied.status());
        keys(ws, window, cx, "shift-;")?;
        ws.deliver_typed_text("w", window, cx);
        keys(ws, window, cx, "enter")?;
        ensure!(fs::read_to_string(file)? == "oo");
        Ok(())
    })
}

#[test]
#[ignore = "opens a native Windows workspace"]
fn native_vim_same_edit_through_keyboard_menu_palette_and_direct_call() -> Result<()> {
    workspace("abcde\nfghij", |ws, window, cx| {
        for source in [
            Source::Keyboard,
            Source::Menu,
            Source::Palette,
            Source::Direct,
        ] {
            bind(ws, cx, &[("x", ""), ("F8", "vim.delete_char")])?;
            keys(ws, window, cx, "g g 0 x 2")?;
            if source == Source::Keyboard {
                keys(ws, window, cx, "f8")?;
            } else {
                let action = ws
                    .execute_command(
                        "vim.delete_char",
                        serde_json::json!({}),
                        Call::user(source),
                        window,
                        cx,
                    )
                    .into_ready();
                ensure!(matches!(action, Some(Ok(_))), "{source:?} {action:?}");
            }
            ensure!(
                ws.projects.active().editor.vim().doc.text == "cde\nfghij",
                "{source:?}"
            );
            ensure!(ws.projects.active().editor.register().text == "ab");
            bind(ws, cx, &[("F8", "vim.motion.left"), ("x", "")])?;
            keys(ws, window, cx, ".")?;
            ensure!(ws.projects.active().editor.vim().doc.text == "e\nfghij");
            ensure!(ws.projects.active().editor.register().text == "cd");
            keys(ws, window, cx, "u u")?;
            ensure!(ws.projects.active().editor.vim().doc.text == "abcde\nfghij");
        }
        Ok(())
    })
}

#[test]
#[ignore = "opens a native Windows workspace"]
fn native_vim_background_edit_is_undoable_without_consuming_user_state() -> Result<()> {
    workspace("abcdefg", |ws, window, cx| {
        keys(ws, window, cx, "2 x 3")?;
        let result = ws
            .execute_command(
                "vim.delete_char",
                serde_json::json!({}),
                Call::background(["edit.vim"]),
                window,
                cx,
            )
            .into_ready();
        ensure!(matches!(result, Some(Ok(_))), "{result:?}");
        ensure!(ws.projects.active().editor.vim().doc.text == "defg");
        ensure!(ws.projects.active().editor.vim().has_command_count());
        ensure!(ws.projects.active().editor.register().text == "ab");
        keys(ws, window, cx, "escape u .")?;
        ensure!(ws.projects.active().editor.vim().doc.text == "efg");
        ensure!(ws.projects.active().editor.register().text == "cd");
        keys(ws, window, cx, "u u")?;
        ensure!(ws.projects.active().editor.vim().doc.text == "abcdefg");
        Ok(())
    })
}

#[test]
#[ignore = "opens a native Windows workspace"]
fn native_vim_invalid_suffix_clears_operator_count_and_register_without_replaying() -> Result<()> {
    workspace("hello world", |ws, window, cx| {
        bind(
            ws,
            cx,
            &[
                ("F8", "edit.undo"),
                ("F9", "vim.prefix.quit"),
                ("F10", ""),
                ("F11 F12", "vim.delete_char"),
            ],
        )?;
        keys(ws, window, cx, "x")?;
        for suffix in ["f8", "f9", "f10", "f24", "f11 f12"] {
            keys(ws, window, cx, "2 d 3")?;
            keys(ws, window, cx, suffix)?;
            let vim = ws.projects.active().editor.vim();
            ensure!(vim.doc.text == "ello world", "{suffix} changed document");
            ensure!(!vim.awaiting_key(), "{suffix} leaked a prefix");
            ensure!(!vim.has_command_count());
            keys(ws, window, cx, "0 l")?;
            ensure!(ws.projects.active().editor.vim().doc.cursor == 1);
        }
        keys(ws, window, cx, "f11 f12")?;
        ensure!(ws.projects.active().editor.vim().doc.text == "elo world");
        Ok(())
    })
}

#[test]
#[ignore = "opens a native Windows workspace"]
fn native_vim_prefixes_objects_and_arguments_are_composable() -> Result<()> {
    workspace(
        "Hello world\n(apple pear)\norange\nplum",
        |ws, window, cx| {
            bind(
                ws,
                cx,
                &[
                    ("F6", "vim.object.inner_parentheses"),
                    ("F7", "vim.prefix.go"),
                    ("F8", "vim.motion.word_forward"),
                    ("F9", "vim.object.inner"),
                    ("F10", "vim.operator.uppercase"),
                    ("F11", "vim.motion.find"),
                    ("F12", "vim.motion.paragraph_next"),
                ],
            )?;
            let expanded = ws.vim_combinations("vim.operator.delete", false);
            for (sequence, id) in [
                ("d i w", "vim.object.inner_word"),
                ("d F9 w", "vim.object.inner_word"),
                ("d F6", "vim.object.inner_parentheses"),
                ("d F7 g", "vim.motion.first_line"),
                ("d F11", "vim.motion.find"),
                ("d F12", "vim.motion.paragraph_next"),
            ] {
                ensure!(
                    expanded.contains(&(sequence.to_owned(), id)),
                    "missing {sequence}"
                );
            }
            let upper = ws.vim_combinations("vim.operator.uppercase", false);
            ensure!(upper.contains(&("g U F8".into(), "vim.motion.word_forward")));
            ensure!(upper.contains(&("F10 F8".into(), "vim.motion.word_forward")));
            keys(ws, window, cx, "f10 f8")?;
            ensure!(
                ws.projects
                    .active()
                    .editor
                    .vim()
                    .doc
                    .text
                    .starts_with("HELLO ")
            );
            keys(ws, window, cx, "j l d f6")?;
            ensure!(ws.projects.active().editor.vim().doc.text.contains("()"));
            keys(ws, window, cx, "u f7 g c f9 w")?;
            ensure!(ws.projects.active().editor.vim().mode == nanobug::vim::Mode::Insert);
            keys(ws, window, cx, "escape")?;
            ensure!(
                ws.projects
                    .active()
                    .editor
                    .vim()
                    .doc
                    .text
                    .starts_with(" world")
            );
            keys(ws, window, cx, "u g g 0 d f11")?;
            ensure!(ws.projects.active().editor.vim().doc.cursor == 0);
            ensure!(
                ws.shortcut_context().vim_position == "argument",
                "grammar is {}",
                ws.shortcut_context().vim_position
            );
            keys(ws, window, cx, "w")?;
            // Printable find arguments are committed by the platform after keydown.
            ensure!(ws.shortcut_context().text);
            ws.deliver_typed_text("w", window, cx);
            ensure!(ws.projects.active().editor.register().text == "HELLO w");
            Ok(())
        },
    )
}

#[test]
#[ignore = "opens a native Windows workspace"]
fn native_vim_operator_combines_all_current_aliases_without_stealing_explicit_sequences()
-> Result<()> {
    workspace(
        "one two three four five six seven eight",
        |ws, window, cx| {
            const WORD: &str = "vim.motion.word_forward";
            const DELETE: &str = "vim.operator.delete";
            let mut defs = vec![
                ("w", ""),
                ("F8", WORD),
                ("F9", WORD),
                ("d F8", "vim.motion.left"),
            ];
            bind(ws, cx, &defs)?;
            let expand = ws.vim_combinations(DELETE, false);
            ensure!(expand.contains(&("d F9".into(), WORD)));
            let help = ws.vim_word_examples();
            ensure!(help.iter().any(|(keys, _)| keys == "d F9"));
            ensure!(!help.iter().any(|(keys, _)| keys == "d F8" || keys == "d w"));
            ensure!(
                !expand
                    .iter()
                    .any(|(keys, _)| matches!(&**keys, "d w" | "d F8"))
            );
            ensure!(
                ws.vim_combinations("vim.operator.yank", false)
                    .contains(&("y F8".into(), WORD))
            );
            keys(ws, window, cx, "w")?;
            ensure!(ws.projects.active().editor.vim().doc.cursor == 0);
            keys(ws, window, cx, "f8")?;
            ensure!(ws.projects.active().editor.vim().doc.cursor == 4);
            keys(ws, window, cx, "d f8")?;
            ensure!(ws.projects.active().editor.vim().doc.cursor == 3);
            keys(ws, window, cx, "0 y f8")?;
            ensure!(ws.projects.active().editor.register().text == "one ");
            keys(ws, window, cx, "d f9")?;
            ensure!(
                ws.projects.active().editor.vim().doc.text == "two three four five six seven eight"
            );
            keys(ws, window, cx, "u 2 d 3 f9")?;
            ensure!(ws.projects.active().editor.vim().doc.text == "seven eight");
            keys(ws, window, cx, "u")?;
            defs[1] = ("F10", WORD);
            bind(ws, cx, &defs)?;
            keys(ws, window, cx, "f10 d f8")?;
            ensure!(ws.projects.active().editor.vim().doc.cursor == 3);
            defs.pop();
            defs.push(("F8", WORD));
            bind(ws, cx, &defs)?;
            let expanded = ws.vim_combinations(DELETE, false);
            ensure!(
                ["d F8", "d F9", "d F10"]
                    .iter()
                    .all(|alias| expanded.contains(&(alias.to_string(), WORD)))
            );
            ensure!(
                ws.vim_combinations(DELETE, true)
                    .iter()
                    .filter(|(_, id)| *id == WORD)
                    .count()
                    == 1
            );
            keys(ws, window, cx, "0 d f8")?;
            ensure!(
                ws.projects.active().editor.vim().doc.text == "two three four five six seven eight"
            );
            defs.extend([("d", ""), ("F11", DELETE)]);
            bind(ws, cx, &defs)?;
            keys(ws, window, cx, "d")?;
            ensure!(!ws.projects.active().editor.vim().awaiting_key());
            keys(ws, window, cx, "f11 f10")?;
            ensure!(
                ws.projects.active().editor.vim().doc.text == "three four five six seven eight"
            );
            keys(ws, window, cx, "f11 f11")?;
            ensure!(ws.projects.active().editor.vim().doc.text.is_empty());
            ensure!(ws.projects.active().editor.register().linewise);
            Ok(())
        },
    )
}

#[test]
#[ignore = "opens a native Windows workspace"]
fn native_macro_resolves_recorded_keys_again_while_dot_repeats_the_edit() -> Result<()> {
    workspace("abcde\nfghij\nend", |ws, window, cx| {
        bind(ws, cx, &[("F8", "vim.delete_char")])?;
        keys(ws, window, cx, "q a f8 q")?;
        ensure!(ws.projects.active().editor.vim().doc.text == "bcde\nfghij\nend");
        bind(ws, cx, &[("F8", "vim.delete_line")])?;
        keys(ws, window, cx, ".")?;
        ensure!(ws.projects.active().editor.vim().doc.text == "cde\nfghij\nend");
        keys(ws, window, cx, "shift-2 a")?;
        ensure!(
            ws.projects.active().editor.vim().doc.text == "fghij\nend",
            "F8 did not use its new binding"
        );
        bind(ws, cx, &[("F8", "vim.motion.left")])?;
        keys(ws, window, cx, ".")?;
        ensure!(ws.projects.active().editor.vim().doc.text == "end");
        Ok(())
    })
}
