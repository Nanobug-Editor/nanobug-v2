//! The palette and the keyboard resolve the same Vim grammar and overrides.
use super::*;
use crate::grid::workspace::keymap::defaults;

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_spelling_candidate_click_uses_the_rebound_action_and_one_undo() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path().join("profile/data/keymaps");
    fs::create_dir_all(&root)?;
    fs::write(
        root.join("user.toml"),
        native_test::examples::shortcuts().spelling,
    )?;
    run_config_test(temp.path(), async move |handle, app| {
        let (position, expected) = handle.update(app, |ws, w, cx| -> Result<_> {
            for name in ["c", "c"] {
                key(ws, name, false, w, cx)?;
            }
            ws.replace_text_in_range(None, "teh teh", w, cx);
            for name in ["escape", "0", "z", "="] {
                key(ws, name, false, w, cx)?;
            }
            let word = ws
                .projects
                .active()
                .editor
                .vim()
                .spelling_suggestions()
                .and_then(|words| words.first())
                .cloned()
                .ok_or_else(|| anyhow::anyhow!("missing spelling suggestion"))?;
            key(ws, "1", false, w, cx)?;
            ensure!(
                ws.projects.active().editor.vim().doc.text == "teh teh",
                "unbound candidate was applied"
            );
            let keys = ws
                .command_hints()
                .keys("vim.spell.choose", &serde_json::json!({"index":1}));
            ensure!(keys == ["F8"], "{keys:?}");
            let area = ws
                .sequence_hint_area()
                .ok_or_else(|| anyhow::anyhow!("missing spelling popup"))?;
            Ok((
                ws.metrics.at(area.x as f32 + 2.5, area.y as f32 + 1.5),
                format!("{word} teh"),
            ))
        })??;
        click(handle, app, position)?;
        handle.update(app, |ws, w, cx| -> Result<()> {
            ensure!(ws.projects.active().editor.vim().doc.text == expected);
            key(ws, "u", false, w, cx)?;
            ensure!(ws.projects.active().editor.vim().doc.text == "teh teh");
            for name in ["0", "z", "=", "f8"] {
                key(ws, name, false, w, cx)?;
            }
            ensure!(ws.projects.active().editor.vim().doc.text == expected);
            Ok(())
        })??;
        Ok(())
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_history_spelling_operates_only_on_the_active_scratch_draft() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            for name in ["q", "shift-;", "i"] {
                key(ws, name, false, w, cx)?;
            }
            ws.replace_text_in_range(None, "teh", w, cx);
            for name in ["escape", "0", "z", "="] {
                key(ws, name, false, w, cx)?;
            }
            let draft = ws
                .command_window
                .as_ref()
                .ok_or_else(|| anyhow::anyhow!("missing history"))?;
            let word = draft
                .editor
                .vim()
                .spelling_suggestions()
                .and_then(|words| words.first())
                .cloned()
                .ok_or_else(|| anyhow::anyhow!("missing scratch spelling suggestion"))?;
            let keys = ws
                .command_hints()
                .keys("command_history.spell", &serde_json::json!({"index":1}));
            ensure!(keys == ["1"], "{keys:?}");
            key(ws, "1", false, w, cx)?;
            let draft = ws.command_window.as_ref().unwrap();
            ensure!(draft.editor.vim().doc.text.ends_with(&word));
            ensure!(ws.projects.active().editor.vim().doc.text == "abcd");
            Ok(())
        })??;
        Ok(())
    })
}

fn selected_id(ws: &Workspace, cx: &gpui::App) -> String {
    ws.popup_panel
        .read(cx)
        .row_labels(ws.palette_area().unwrap().h - 4)
        .concat()
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_palette_finds_complete_vim_groups_in_the_opening_mode() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            for (mode, query, id, label) in [
                ("", "[B", "vim.bracket.first_buffer", "[ B"),
                ("", "[ A", "vim.bracket.first_argument", "[ A"),
                ("", "]B", "vim.bracket.last_buffer", "] B"),
                ("", "za", "vim.fold.toggle", "z a"),
                ("", "ZZ", "vim.leave_and_save", "Z Z"),
                ("", "gU", "vim.operator.uppercase", "g U"),
                ("v", "iw", "vim.object.inner_word", "i w"),
                ("i", "Ctrl+G u", "vim.insert.undo_break", "Ctrl+G u"),
                ("i", "Ctrl+X Ctrl+F", "vim.complete.files", "Ctrl+X Ctrl+F"),
            ] {
                if !mode.is_empty() {
                    key(ws, mode, false, w, cx)?;
                }
                key(ws, "ctrl-shift-p", false, w, cx)?;
                ws.replace_text_in_range(None, query, w, cx);
                let selected = selected_id(ws, cx);
                let first = ws.palette_body.read(cx).row_labels(0).concat();
                ensure!(
                    selected.contains(id) && first.contains(label),
                    "query {query} expected {id} with {label}, got {selected}, {first}"
                );
                key(ws, "escape", false, w, cx)?;
                if !mode.is_empty() {
                    key(ws, "escape", false, w, cx)?;
                }
            }
            key(ws, "ctrl-shift-p", false, w, cx)?;
            ws.replace_text_in_range(None, "gU", w, cx);
            key(ws, "enter", false, w, cx)?;
            key(ws, "w", false, w, cx)?;
            ensure!(ws.projects.active().editor.vim().doc.text == "ABCD");
            key(ws, "u", false, w, cx)?;
            ensure!(ws.projects.active().editor.vim().doc.text == "abcd");
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_background_interrupt_keeps_other_vim_operator_branches() -> Result<()> {
    use super::super::macros::keys;
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            keys(ws, w, cx, "c c")?;
            ws.replace_text_in_range(None, "one two three", w, cx);
            keys(ws, w, cx, "escape 0")?;
            let mut bindings = defaults();
            bindings.extend([
                Binding::new(Layer::User, "F8", "vim.motion.word_forward")?
                    .focus("editor")
                    .when(r#"vim.position == "operator""#)?,
                Binding::new(Layer::User, "d F9", "execution.cancel")?.focus("editor"),
                Binding::new(Layer::User, "o", "execution.cancel")?.mode("normal"),
            ]);
            ws.replace_keymap(Keymap::new(bindings), cx);
            let job = background_job(ws);
            for (sequence, remaining, deleted) in [
                ("d f8", "two three", "one "),
                ("d w", "two three", "one "),
                ("2 d f8", "three", "one two "),
                ("d 2 w", "three", "one two "),
            ] {
                keys(ws, w, cx, sequence)?;
                let editor = &ws.projects.active().editor;
                ensure!(
                    editor.vim().doc.text == remaining,
                    "{sequence} left {:?}",
                    editor.vim().doc.text
                );
                ensure!(editor.register().text == deleted && !job.is_cancelled());
                keys(ws, w, cx, "u 0")?;
                ensure!(ws.projects.active().editor.vim().doc.text == "one two three");
            }
            // A valid Vim continuation still owns its operator in the recording.
            keys(ws, w, cx, "q a d f8 q u 0 shift-2 a")?;
            ensure!(
                !job.is_cancelled() && ws.projects.active().editor.vim().doc.text == "two three"
            );
            keys(ws, w, cx, "u 0 q a 2 d f8 q u 0 shift-2 a")?;
            let editor = &ws.projects.active().editor;
            ensure!(
                !job.is_cancelled()
                    && editor.vim().doc.text == "three"
                    && editor.register().text == "one two "
            );
            keys(ws, w, cx, "u 0 f o")?;
            ensure!(ws.accepts_native_text() && !job.is_cancelled());
            ws.replace_text_in_range(None, "o", w, cx);
            ensure!(!job.is_cancelled() && ws.projects.active().editor.vim().doc.cursor == 6);
            keys(ws, w, cx, "0 d x")?;
            ensure!(ws.projects.active().editor.vim().doc.text == "one two three");
            ensure!(!job.is_cancelled() && !ws.projects.active().editor.vim().awaiting_key());
            keys(ws, w, cx, "d f9")?;
            ensure!(
                job.is_cancelled() && ws.projects.active().editor.vim().doc.text == "one two three"
            );
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_palette_diagnoses_one_grammar_sequence_without_executing_a_prefix() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            let mut bindings = defaults();
            let mut word = Binding::new(Layer::User, "F8", "vim.motion.word_forward")?
                .focus("editor")
                .when(r#"vim.position == "operator""#)?;
            word.origin = Some("keymaps/user.toml#7".into());
            bindings.extend([
                word,
                Binding::new(Layer::User, "d F9", "buffer.pin")?.focus("editor"),
            ]);
            ws.replace_keymap(Keymap::new(bindings), cx);
            let owner = ws.shortcut_context();
            for (typed, label, action) in [
                ("g shift-u w", "g U w", "vim.motion.word_forward"),
                ("d i w", "d i w", "vim.object.inner_word"),
                ("d f8", "d F8", "vim.motion.word_forward"),
                ("d f9", "d F9", "buffer.pin"),
                ("z a", "z a", "vim.fold.toggle"),
                ("f", "f", "vim.motion.find"),
            ] {
                key(ws, "ctrl-shift-p", false, w, cx)?;
                key(ws, "ctrl-d", false, w, cx)?;
                for stroke in typed.split_ascii_whitespace() {
                    key(ws, stroke, false, w, cx)?;
                }
                let report = visible_palette(ws, cx);
                ensure!(
                    report.contains(label) && selected_id(ws, cx).contains(action),
                    "wrong route for {typed}: {report}"
                );
                if label == "d F8" {
                    ensure!(
                        report.contains("keymaps/user.toml#7")
                            && report.contains("vim.operator.delete")
                            && !report.contains("d F9"),
                        "the report included a different manual branch: {report}"
                    );
                }
                key(ws, "x", false, w, cx)?;
                ensure!(visible_palette(ws, cx) == report);
                key(ws, "escape", false, w, cx)?;
                ensure!(ws.shortcut_context() == owner);
                ensure!(
                    ws.projects.active().editor.vim().doc.text == "abcd"
                        && !ws.projects.active().editor.buffer().pinned()
                );
            }
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_palette_explains_inactive_vim_commands_in_the_current_language() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            key(ws, "ctrl-shift-p", false, w, cx)?;
            ws.replace_text_in_range(None, "vim.insert.undo_break", w, cx);
            let info = selected_id(ws, cx);
            ensure!(
                !info.contains("vim_unavailable")
                    && info.contains(nanobug::i18n::text("palette.vim_mode")),
                "disabled reason {info}"
            );
            key(ws, "enter", false, w, cx)?;
            ensure!(ws.palette_area().is_some());
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_palette_and_help_agree_on_group_rebinding_and_removal() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            let mut custom = defaults();
            custom.extend([
                Binding::unbind(Layer::User, "[")?
                    .focus("editor")
                    .when(r#"vim.position == "command""#)?,
                Binding::new(Layer::User, "F8", "vim.prefix.back")?
                    .focus("editor")
                    .when(r#"vim.position == "command""#)?,
            ]);
            ws.replace_keymap(Keymap::new(custom.clone()), cx);
            ws.open_shortcut_help(Focus::Editor, w, cx);
            key(ws, "/", false, w, cx)?;
            ws.replace_text_in_range(None, nanobug::i18n::text("vim_bracket.first_buffer"), w, cx);
            let body = |ws: &Workspace, cx: &Context<Workspace>| {
                (0..ws.help.body(ws.help_layout()).h)
                    .flat_map(|y| ws.help.body.read(cx).row_labels(y))
                    .collect::<String>()
            };
            let text = body(ws, cx);
            ensure!(
                text.contains("F8 B") && !text.contains("[B") && !text.contains("[ B"),
                "wrong group: {text}"
            );
            custom.pop();
            ws.replace_keymap(Keymap::new(custom), cx);
            let text = body(ws, cx);
            ensure!(
                text.contains(nanobug::i18n::text("palette.unbound"))
                    && !text.contains("F8 B")
                    && !text.contains("[B")
            );
            ws.replace_keymap(Keymap::new(defaults()), cx);
            ensure!(body(ws, cx).contains("[ B"));
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_palette_group_aliases_track_both_slots_and_full_sequence_overrides() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            let mut bindings = defaults();
            let mut prefix = Binding::new(Layer::User, "F8", "vim.prefix.back")?
                .focus("editor")
                .when(r#"vim.position == "command""#)?;
            let mut terminal = Binding::new(Layer::User, "F9", "vim.bracket.first_buffer")?
                .focus("editor")
                .when(r#"vim.position == "[""#)?;
            prefix.primary = true;
            terminal.primary = true;
            bindings.extend([prefix, terminal]);
            ws.replace_keymap(Keymap::new(bindings.clone()), cx);
            key(ws, "ctrl-shift-p", false, w, cx)?;
            ws.replace_text_in_range(None, "vim.bracket.first_buffer", w, cx);
            let text = visible_palette(ws, cx);
            ensure!(
                text.contains("F8 F9 (+3)"),
                "both user primaries should be shown: {text}"
            );
            key(ws, "tab", false, w, cx)?;
            let text = visible_palette(ws, cx);
            for alias in ["[ B", "[ F9", "F8 B", "F8 F9"] {
                ensure!(text.contains(alias), "missing {alias} in {text}");
            }
            bindings.extend([
                Binding::new(Layer::User, "F8 F9", "buffer.pin")?.focus("editor"),
                Binding::unbind(Layer::User, "[")?
                    .focus("editor")
                    .when(r#"vim.position == "command""#)?,
            ]);
            ws.replace_keymap(Keymap::new(bindings), cx);
            let text = visible_palette(ws, cx);
            ensure!(
                text.contains("F8 B")
                    && !text.contains("F8 F9")
                    && !text.contains("[ F9")
                    && !text.contains("[ B"),
                "stale alias: {text}"
            );
            ws.replace_keymap(Keymap::new(defaults()), cx);
            let text = visible_palette(ws, cx);
            ensure!(text.contains("[ B") && !text.contains("F8 B"));
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_palette_expands_only_eligible_vim_combinations_and_respects_manual_exceptions()
-> Result<()> {
    use nanobug::i18n;
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            let mut bindings = defaults();
            for name in ["F8", "F9", "F11"] {
                let mut word = Binding::new(Layer::User, name, "vim.motion.word_forward")?
                    .focus("editor")
                    .mode("normal");
                word.primary = name == "F8";
                if name == "F11" {
                    word = word.when("vim.position == \"command\"")?;
                }
                bindings.push(word);
            }
            ws.replace_keymap(Keymap::new(bindings.clone()), cx);
            key(ws, "ctrl-shift-p", false, w, cx)?;
            ws.replace_text_in_range(None, "vim.operator.delete", w, cx);
            key(ws, "tab", false, w, cx)?;
            let text = visible_palette(ws, cx);
            ensure!(
                text.contains("d F8") && !text.contains("d F9") && !text.contains("d F11"),
                "expected one primary word combination, got {text}"
            );
            key(ws, "down", false, w, cx)?;
            ensure!(
                visible_palette(ws, cx).contains(i18n::text("vim_command.motion_word_forward"))
            );
            key(ws, "tab", false, w, cx)?;
            let aliases = visible_palette(ws, cx);
            ensure!(
                aliases.contains("d F8")
                    && aliases.contains("d F9")
                    && aliases.contains("d w")
                    && !aliases.contains("d F11"),
                "wrong operator aliases: {aliases}"
            );
            key(ws, "tab", false, w, cx)?;
            let mut manual = bindings.clone();
            manual.push(Binding::new(Layer::User, "d F8", "vim.motion.line_end")?.focus("editor"));
            ws.replace_keymap(Keymap::new(manual), cx);
            let text = visible_palette(ws, cx);
            // The built-in w is primary. F9 is an alternate, so overriding
            // the user primary d F8 exposes d w with d F9 still expandable.
            ensure!(
                !text.contains("d F8") && text.contains("d w (+1)"),
                "manual override was ignored: {text}"
            );
            let area = ws.palette_area().unwrap();
            for _ in 0..area.h.saturating_sub(6) {
                if ws
                    .popup_panel
                    .read(cx)
                    .row_labels(area.h - 4)
                    .concat()
                    .contains("vim.motion.word_forward")
                {
                    break;
                }
                key(ws, "down", false, w, cx)?;
            }
            key(ws, "tab", false, w, cx)?;
            let text = visible_palette(ws, cx);
            ensure!(text.contains("d w") && text.contains("d F9") && !text.contains("d F8"));
            key(ws, "tab", false, w, cx)?;
            ws.replace_keymap(Keymap::new(bindings), cx);
            ensure!(visible_palette(ws, cx).contains("d F8"));
            key(ws, "down", false, w, cx)?;
            ensure!(visible_palette(ws, cx).contains(i18n::text("palette.expand")));
            Ok(())
        })??;
        capture(handle, app, "operator").await?;
        handle.update(app, |ws, w, cx| -> Result<()> {
            key(ws, "escape", false, w, cx)?;
            key(ws, "escape", false, w, cx)?;
            ensure!(!ws.modal_open() && ws.projects.active().editor.vim().doc.text == "abcd");
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_palette_clicks_live_vim_aliases_even_behind_a_manual_branch() -> Result<()> {
    use std::time::Duration;
    run_key_test(async move |handle, app| {
        for manual in [false, true] {
            handle.update(app, |ws, w, cx| -> Result<()> {
                let mut bindings = defaults();
                let mut word = Binding::new(Layer::User, "F8", "vim.motion.word_forward")?
                    .focus("editor")
                    .mode("normal");
                word.primary = true;
                bindings.push(word);
                let mut upper = Binding::new(Layer::User, "F10", "vim.operator.uppercase")?
                    .focus("editor")
                    .mode("normal");
                upper.timeout = Some(Duration::from_secs(5));
                bindings.push(upper);
                if manual {
                    bindings.push(
                        Binding::new(Layer::User, "F10 F9", "vim.motion.line_end")?
                            .focus("editor")
                            .mode("normal"),
                    );
                }
                ws.replace_keymap(Keymap::new(bindings), cx);
                key(ws, "f10", false, w, cx)
            })??;
            app.background_executor()
                .timer(Duration::from_millis(225))
                .await;
            let position = handle.update(app, |ws, w, cx| -> Result<_> {
                for _ in 0..12 {
                    let Some(area) = ws.sequence_hint_area() else {
                        break;
                    };
                    for y in 1..area.h.saturating_sub(3) {
                        let row = ws.popup_panel.read(cx).row_labels(y);
                        if row.first().is_some_and(|label| label == "F8") {
                            ensure!(
                                row.concat().contains(nanobug::i18n::text(
                                    "vim_command.motion_word_forward"
                                ))
                            );
                            return Ok(ws
                                .metrics
                                .at(area.x as f32 + 3.5, (area.y + y) as f32 + 0.5));
                        }
                    }
                    key(ws, "pagedown", false, w, cx)?;
                }
                anyhow::bail!("missing live word motion in operator candidates, manual={manual}")
            })??;
            click(handle, app, position)?;
            handle.update(app, |ws, w, cx| -> Result<()> {
                ensure!(
                    ws.projects.active().editor.vim().doc.text == "ABCD",
                    "clicking F8 did not complete the displayed operator, manual={manual}"
                );
                ensure!(
                    !ws.projects.active().editor.vim().awaiting_key()
                        && ws.sequence_hint_area().is_none()
                );
                key(ws, "u", false, w, cx)?;
                ensure!(ws.projects.active().editor.vim().doc.text == "abcd");
                Ok(())
            })??;
        }
        Ok(())
    })
}
