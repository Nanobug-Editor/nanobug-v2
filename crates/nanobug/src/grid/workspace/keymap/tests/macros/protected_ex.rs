//! Exercise only the review/cancel path. Never approve or start a terminal.
use super::*;
use nanobug::{commands::Status, vim::Action};

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_ex_masks_the_program_during_preedit_and_caret_movement() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, window, cx| -> Result<()> {
            keys(ws, window, cx, "shift-;")?;
            ws.replace_text_in_range(None, "te! ", window, cx);
            ws.replace_and_mark_text_in_range(None, "demo", Some(4..4), window, cx);
            let editor = &ws.projects.active().editor;
            ensure!(editor.command_text() == ":te! ••••");
            ensure!(editor.command_caret_text() == ":te! ");
            ws.replace_text_in_range(None, "DEMO_MARK", window, cx);
            keys(ws, window, cx, "left")?;
            let editor = &ws.projects.active().editor;
            ensure!(editor.command_text() == ":te! •••••••••");
            ensure!(editor.command_caret_text() == ":te! ••••••••");
            ensure!(editor.vim().command == "te! DEMO_MARK");
            keys(ws, window, cx, "escape shift-;")?;
            ws.replace_text_in_range(None, "echo 'ordinary'", window, cx);
            ensure!(ws.projects.active().editor.command_text() == ":echo 'ordinary'");
            keys(ws, window, cx, "escape")?;
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace with an isolated clipboard"]
fn native_macro_drops_edited_ex_keys_commits_pastes_and_presets_before_escape() -> Result<()> {
    use nanobug::vim::MacroInput;
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, window, cx| -> Result<()> {
            keys(ws, window, cx, "q a shift-;")?;
            for letter in ["d", "e", "m", "o"] {
                key(ws, letter, false, window, cx)?;
                ws.replace_text_in_range(None, letter, window, cx);
            }
            keys(ws, window, cx, "home")?;
            ws.replace_text_in_range(None, "te ", window, cx);
            keys(ws, window, cx, "end")?;
            cx.write_to_clipboard(ClipboardItem::new_string("_MARK".into()));
            keys(ws, window, cx, "ctrl-v")?;
            ws.run_user_command(
                "text.commit",
                json!({"text":"_EXTRA"}),
                Call::user(Source::Menu),
                window,
                cx,
            );
            ensure!(ws.projects.active().editor.vim().command == "te demo_MARK_EXTRA");
            keys(ws, window, cx, "escape l q 0")?;
            let editor = &mut ws.projects.active_mut().editor;
            let mut frame = editor.take_macro_frame(Some('a')).unwrap();
            ensure!(matches!(editor.next_macro_input(&mut frame), Some(MacroInput::Key(name, _)) if name == ":"));
            ensure!(matches!(editor.next_macro_input(&mut frame), Some(MacroInput::Unavailable)));
            ensure!(matches!(editor.next_macro_input(&mut frame), Some(MacroInput::Key(name, _)) if name == "l"));
            ensure!(frame.finished());
            keys(ws, window, cx, "shift-2 a")?;
            ensure!(ws.notifications.latest().is_some_and(|toast| toast.matches_message(
                crate::grid::render::MessageLevel::Warning,
                nanobug::i18n::text("shortcut_feedback.macro_unavailable"),
            )));
            let vim = ws.projects.active().editor.vim();
            ensure!(vim.doc.cursor == 0 && vim.mode == Mode::Normal);
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace with an isolated clipboard"]
fn native_macro_rechecks_ex_when_the_current_paste_changes_its_meaning() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, window, cx| -> Result<()> {
            cx.write_to_clipboard(ClipboardItem::new_string("s/a/A/".into()));
            keys(ws, window, cx, "q a shift-; ctrl-v enter x q u u 0")?;
            ensure!(ws.projects.active().editor.vim().doc.text == "abcd");
            cx.write_to_clipboard(ClipboardItem::new_string("te! DEMO_MARK".into()));
            let result = ws.execute_command(
                "vim.macro.play",
                json!({"register":"a"}),
                Call::user(Source::Keyboard),
                window,
                cx,
            );
            if ws.command_prompt.is_some() {
                keys(ws, window, cx, "escape")?;
                anyhow::bail!("the macro submitted a protected operand for review");
            }
            ensure!(matches!(
                result.status(),
                Status::Unavailable | Status::Denied
            ));
            let editor = &ws.projects.active().editor;
            ensure!(editor.terminal().is_none() && editor.vim().mode == Mode::Normal);
            ensure!(editor.vim().doc.text == "abcd");
            ensure!(editor.vim().command_window_text(':', editor.register()).0 == "s/a/A/\n");
            cx.write_to_clipboard(ClipboardItem::new_string("s/a/AA/".into()));
            keys(ws, window, cx, "shift-2 a")?;
            ensure!(ws.projects.active().editor.vim().doc.text == "Abcd");
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_macro_cancelled_terminal_review_keeps_neither_history_nor_recorded_arguments()
-> Result<()> {
    cancelled_terminal_review(None, "terminal DEMO_MARK")
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_ex_over_budget_draft_stays_out_of_history_and_stops_macro_replay() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, window, cx| -> Result<()> {
            let prefix = "exe join(repeat(['x'], 300), repeat(' ', ";
            keys(ws, window, cx, "shift-;")?;
            ws.replace_text_in_range(None, "exe join(['echo', '1'])", window, cx);
            keys(ws, window, cx, "enter shift-;")?;
            ws.replace_text_in_range(None, prefix, window, cx);
            ws.replace_and_mark_text_in_range(None, "9000", Some(4..4), window, cx);
            let editor = &ws.projects.active().editor;
            ensure!(editor.command_text().starts_with(":exe •"));
            ensure!(!editor.command_text().contains("9000"));
            ws.replace_text_in_range(None, "9000))", window, cx);
            keys(ws, window, cx, "left ctrl-f")?;
            let history = ws
                .command_window
                .as_ref()
                .expect("editable command history");
            ensure!(history.editor.vim().doc.text == "exe join(['echo', '1'])\n");
            ensure!(history.selected() == (String::new(), 0));
            keys(ws, window, cx, "k ctrl-c escape q a l shift-;")?;
            ws.replace_text_in_range(None, &format!("{prefix}9000))"), window, cx);
            keys(ws, window, cx, "escape x q u 0")?;
            let job = ws.execute_command(
                "vim.macro.play",
                json!({"register":"a"}),
                Call::user(Source::Keyboard),
                window,
                cx,
            );
            ensure!(job.status() == Status::Unavailable && ws.command_prompt.is_none());
            let vim = ws.projects.active().editor.vim();
            ensure!(vim.mode == Mode::Normal && vim.doc.text == "abcd" && vim.doc.cursor == 1);
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_ex_segment_preedit_and_cancelled_recording_keep_the_command_private() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, window, cx| -> Result<()> {
            keys(ws, window, cx, "q a l shift-;")?;
            ws.replace_text_in_range(None, "exe 'echo 1 | ' .. trim('echo 2 | te ", window, cx);
            ws.replace_and_mark_text_in_range(None, "DEMO_MARK", Some(9..9), window, cx);
            let editor = &ws.projects.active().editor;
            ensure!(editor.command_text().starts_with(":exe •"));
            ensure!(!editor.command_text().contains("DEMO_MARK"));
            ws.replace_text_in_range(None, "DEMO_MARK')", window, cx);
            keys(ws, window, cx, "left")?;
            let editor = &ws.projects.active().editor;
            ensure!(!editor.command_caret_text().contains("DEMO_MARK"));
            ensure!(
                editor
                    .vim()
                    .command_window_text(':', editor.register())
                    .0
                    .is_empty()
            );
            keys(ws, window, cx, "escape x q u 0")?;
            let editor = &mut ws.projects.active_mut().editor;
            let listing = editor.edit(|vim, reg| vim.execute_ex_line("registers a", reg));
            ensure!(
                matches!(listing.action, Action::ShowListing(text) if !text.contains("DEMO_MARK"))
            );
            let job = ws.execute_command(
                "vim.macro.play",
                json!({"register":"a"}),
                Call::user(Source::Keyboard),
                window,
                cx,
            );
            ensure!(job.status() == Status::Unavailable && ws.command_prompt.is_none());
            let editor = &ws.projects.active().editor;
            ensure!(editor.terminal().is_none() && editor.vim().doc.text == "abcd");
            ensure!(editor.vim().mode == Mode::Normal && editor.vim().doc.cursor == 1);
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_ex_expression_preedit_cancel_and_error_keep_recordings_private() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, window, cx| -> Result<()> {
            for trigger in ["ctrl-r =", "ctrl-\\ e"] {
                for (source, finish) in [
                    ("'te DEMO_MARK'", "escape"),
                    ("'te DEMO_MARK' .. (", "enter"),
                    ("'te DEMO_MARK'", "enter"),
                ] {
                    keys(ws, window, cx, "q a shift-;")?;
                    keys(ws, window, cx, trigger)?;
                    ensure!(ws.projects.active().editor.vim().prompt() == '=');
                    ws.replace_and_mark_text_in_range(None, "'te DEMO_MARK", Some(13..13), window, cx);
                    let editor = &ws.projects.active().editor;
                    ensure!(editor.command_text().starts_with("=•"));
                    ensure!(!editor.command_text().contains("DEMO_MARK"));
                    ws.replace_text_in_range(None, source, window, cx);
                    keys(ws, window, cx, finish)?;
                    let editor = &ws.projects.active().editor;
                    ensure!(editor.vim().prompt() == ':');
                    ensure!(!editor.command_text().contains("DEMO_MARK"));
                    ensure!(editor.vim().command_window_text('=', editor.register()).0.is_empty());
                    keys(ws, window, cx, "escape q")?;
                    let editor = &mut ws.projects.active_mut().editor;
                    let listing = editor.edit(|vim, reg| vim.execute_ex_line("registers a=", reg));
                    ensure!(matches!(listing.action, Action::ShowListing(text) if !text.contains("DEMO_MARK")));
                    ensure!(editor.terminal().is_none() && editor.vim().mode == Mode::Normal);
                    ensure!(editor.vim().doc.text == "abcd");
                }
            }
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_ex_choice_preedit_and_history_edits_do_not_reveal_the_operand() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, window, cx| -> Result<()> {
            keys(ws, window, cx, "shift-;")?;
            ws.replace_text_in_range(None, "exe ['echo 123'][0]", window, cx);
            keys(ws, window, cx, "enter shift-;")?;
            ws.replace_text_in_range(None, "exe (1 ? ['te ", window, cx);
            ws.replace_and_mark_text_in_range(None, "DEMO_MARK", Some(9..9), window, cx);
            let editor = &ws.projects.active().editor;
            ensure!(editor.command_text().starts_with(":exe •"));
            ensure!(!editor.command_text().contains("DEMO_MARK"));
            ws.replace_text_in_range(None, "DEMO_MARK'][0] : 'echo 2')", window, cx);
            keys(ws, window, cx, "left ctrl-f")?;
            let history = ws
                .command_window
                .as_ref()
                .expect("editable command history");
            ensure!(history.editor.vim().doc.text == "exe ['echo 123'][0]\n");
            ensure!(history.selected() == (String::new(), 0));
            keys(ws, window, cx, "k ctrl-c")?;
            ensure!(ws.command_window.is_none());
            let editor = &ws.projects.active().editor;
            ensure!(editor.command_text() == ":exe ['echo 123'][0]");
            keys(ws, window, cx, "escape")?;
            ensure!(ws.projects.active().editor.terminal().is_none());
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_macro_cancelled_dynamic_terminal_command_keeps_its_argument_private() -> Result<()> {
    cancelled_terminal_review(
        Some(
            "command -buffer -nargs=1 DemoRun let g:action = 'te' | exe g:action .. ' ' .. <q-args>",
        ),
        "DemoRun DEMO_MARK",
    )
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_macro_cancelled_split_terminal_command_keeps_its_argument_private() -> Result<()> {
    cancelled_terminal_review(
        Some(
            r"command -buffer -nargs=1 DemoRun exe join(split('t,;e ' .. <q-args>, '[,;]\+'), '')",
        ),
        "DemoRun DEMO_MARK",
    )
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_macro_cancelled_execute_choice_hides_the_selected_operand() -> Result<()> {
    cancelled_terminal_review(
        Some(
            "command -buffer -nargs=1 DemoExecute exe (1 ? #{cmd: ['echo 1', 'te ' .. <q-args>]}['cmd'][-1] : 'echo 2')",
        ),
        "DemoE DEMO_MARK",
    )
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_macro_cancelled_execute_call_does_not_keep_a_literal_command() -> Result<()> {
    cancelled_terminal_review(
        Some("command -buffer -nargs=1 DemoExecute exe get(['te ' .. <q-args>], 0)"),
        "DemoE DEMO_MARK",
    )
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_macro_cancelled_user_command_reviews_only_the_expanded_execute_literal() -> Result<()> {
    cancelled_terminal_review(
        Some("command -buffer -nargs=1 DemoTerminal exe (('echo ' .. 1) .. ' | te ' .. <q-args>)"),
        "DemoT DEMO_MARK",
    )
}

fn cancelled_terminal_review(definition: Option<&'static str>, line: &'static str) -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, window, cx| -> Result<()> {
            if let Some(definition) = definition {
                let editor = &mut ws.projects.active_mut().editor;
                editor.edit(|vim, reg| vim.execute_ex_line(definition, reg));
                ensure!(!editor.vim().ex_failed());
            }
            keys(ws, window, cx, "q a l shift-;")?;
            ws.replace_text_in_range(None, line, window, cx);
            keys(ws, window, cx, "enter")?;
            ensure!(
                ws.command_prompt.is_some() && ws.projects.active().editor.terminal().is_none()
            );
            keys(ws, window, cx, "escape x q u 0")?;
            ensure!(ws.command_prompt.is_none());
            let editor = &mut ws.projects.active_mut().editor;
            ensure!(editor.terminal().is_none() && editor.vim().doc.text == "abcd");
            for query in ["history", "registers a"] {
                let listing = editor.edit(|vim, reg| vim.execute_ex_line(query, reg));
                let Action::ShowListing(text) = listing.action else {
                    anyhow::bail!("expected {query} output")
                };
                ensure!(
                    !text.contains("DEMO_MARK"),
                    "{query} retained the protected operand"
                );
            }
            let job = ws.execute_command(
                "vim.macro.play",
                json!({"register":"a"}),
                Call::user(Source::Keyboard),
                window,
                cx,
            );
            ensure!(job.status() == Status::Unavailable && ws.command_prompt.is_none());
            let vim = ws.projects.active().editor.vim();
            ensure!(vim.mode == Mode::Normal && vim.doc.text == "abcd" && vim.doc.cursor == 1);
            Ok(())
        })?
    })
}
