//! Verify custom binding rows in the delayed workspace hint.

use super::*;
use gpui::EntityInputHandler;
use nanobug::{
    i18n::{self, Locale},
    shortcuts::bindings::{Binding, Keymap, Layer},
    vim::Mode,
};

#[test]
#[ignore = "requires the Windows DirectWrite and DirectX renderer"]
fn native_vim_hint_uses_active_operator_aliases_masks_and_manual_overrides() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let project = temp.path().join("project");
    fs::create_dir(&project)?;
    fs::write(project.join("README.md"), "one two three\n")?;
    let options = Options::take(&mut vec!["--no-plugins".into()], temp.path())?;
    native_test::run_async(
        project,
        options,
        |ws| ws.projects.active_mut().focus_pane(Focus::Editor),
        async move |handle, app| {
            let _keep_temp = temp;
            native_test::prepare_project_layout(handle, app).await?;
            handle.update(app, |ws, window, cx| -> Result<()> {
                let mut bindings = crate::grid::workspace::keymap::defaults();
                for (keys, command) in [
                    ("F8", "vim.motion.word_forward"),
                    ("F9", "vim.motion.word_forward"),
                    ("F10", "vim.operator.delete"),
                    ("F11", "vim.join"),
                    ("d i w", "edit.undo"),
                    ("w", ""),
                ] {
                    let mut binding = if command.is_empty() {
                        Binding::unbind(Layer::User, keys)?
                    } else {
                        Binding::new(Layer::User, keys, command)?
                    }
                    .focus("editor")
                    .mode("normal");
                    binding.primary = keys != "F9";
                    bindings.push(binding);
                }
                ws.replace_keymap(Keymap::new(bindings), cx);
                press_hidden(ws, "f10", window, cx)
            })??;
            wait_for_hint(handle, app).await?;
            handle.update(app, |ws, window, cx| -> Result<()> {
                let hint = ws.visible_sequence_hint().context("operator hint")?;
                ensure!(hint.title().contains("F10"), "{}", hint.title());
                let rows = hint.rows();
                ensure!(rows.iter().any(|(key, name, _)| *key == "F8"
                    && *name == i18n::text("vim_command.motion_word_forward")));
                ensure!(
                    !rows
                        .iter()
                        .any(|(key, _, _)| matches!(*key, "F9" | "w" | "F11"))
                );
                press(ws, "escape", window, cx)?;
                press(ws, "d", window, cx)?;
                press(ws, "i", window, cx)
            })??;
            wait_for_hint(handle, app).await?;
            handle.update(app, |ws, window, cx| -> Result<()> {
                let hint = ws.visible_sequence_hint().context("object hint")?;
                let rows = hint.rows();
                ensure!(
                    rows.iter().any(|(key, _, _)| *key == "("),
                    "lost sibling object"
                );
                ensure!(rows.iter().filter(|(key, _, _)| *key == "w").count() == 1);
                press(ws, "escape", window, cx)?;
                ensure!(!ws.projects.active().editor.vim().awaiting_key());
                Ok(())
            })?
        },
    )
}

/// Resolve active commands across shortcut, operator and text-input contexts.
#[test]
#[ignore = "requires the Windows DirectWrite and DirectX renderer"]
fn native_custom_mapping_hint_lists_mode_bindings_after_delay() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let project = temp.path().join("project");
    fs::create_dir(&project)?;
    fs::write(project.join("README.md"), "cat dog\n")?;
    let options = Options::take(&mut vec!["--no-plugins".into()], temp.path())?;
    native_test::run_async(
        project,
        options,
        |workspace| workspace.projects.active_mut().focus_pane(Focus::Editor),
        async move |handle, app| {
            let _keep_temp = temp;
            app.update_window(handle.into(), |_, window, _| {
                window.resize(size(px(920.), px(580.)))
            })?;
            app.background_executor()
                .timer(Duration::from_millis(60))
                .await;
            handle.update(app, |workspace, window, cx| -> Result<()> {
                workspace.sync(window, cx);
                let mut bindings = crate::grid::workspace::keymap::defaults();
                for (keys, command, mode, slot, layer) in [
                    (
                        "z Ctrl+Left",
                        "vim.motion.left",
                        "normal",
                        "command",
                        Layer::User,
                    ),
                    ("z x", "vim.motion.right", "normal", "command", Layer::User),
                    (
                        "z t",
                        "vim.motion.line_end",
                        "normal",
                        "command",
                        Layer::User,
                    ),
                    (
                        "z t q",
                        "vim.motion.line_start",
                        "normal",
                        "command",
                        Layer::User,
                    ),
                    ("z m", "vim.motion.up", "normal", "command", Layer::Profile),
                    ("z m", "vim.motion.down", "normal", "command", Layer::User),
                    ("z v", "vim.insert.newline", "insert", "input", Layer::User),
                    ("z e", "vim.prompt.submit", "command", "input", Layer::User),
                    (
                        "z o",
                        "vim.object.inner_word",
                        "normal",
                        "operator",
                        Layer::User,
                    ),
                ] {
                    bindings.push(
                        Binding::new(layer, keys, command)?
                            .focus("editor")
                            .mode(mode)
                            .when(&format!(r#"vim.position == "{slot}""#))?,
                    );
                }
                workspace.replace_keymap(Keymap::new(bindings), cx);

                press_hidden(workspace, "z", window, cx)?;
                press(workspace, "x", window, cx)?;
                ensure!(workspace.projects.active().editor.vim().doc.cursor == 1);
                ensure!(workspace.sequence_hint_area().is_none());
                Ok(())
            })??;
            app.background_executor().timer(HINT_SETTLE).await;

            handle.update(app, |workspace, window, cx| -> Result<()> {
                ensure!(workspace.sequence_hint_area().is_none(), "stale zx hint");
                press_hidden(workspace, "z", window, cx)
            })??;
            app.background_executor().timer(HINT_SETTLE).await;
            handle.update(app, |workspace, window, cx| -> Result<()> {
                let hint = workspace.visible_sequence_hint().context("custom z hint")?;
                let rows = hint.rows();
                for (suffix, label) in [
                    ("Ctrl+Left", "vim_command.motion_left"),
                    ("m", "vim_command.motion_down"),
                    ("t", "vim_command.motion_line_end"),
                    ("t q", "vim_command.motion_line_start"),
                    ("x", "vim_command.motion_right"),
                ] {
                    ensure!(
                        rows.contains(&(suffix, i18n::text(label), false)),
                        "{rows:?}"
                    );
                }
                ensure!(!rows.contains(&("m", i18n::text("vim_command.motion_up"), false)));
                let original_locale = i18n::locale();
                i18n::set_locale(Locale::English);
                let english = workspace.registered_hint().context("English hint")?.title;
                i18n::set_locale(Locale::SimplifiedChinese);
                let chinese = workspace.registered_hint().context("Chinese hint")?.title;
                i18n::set_locale(original_locale);
                ensure!(english.starts_with('z') && chinese.starts_with('z') && english != chinese);

                press(workspace, "t", window, cx)?;
                let hint = workspace
                    .visible_sequence_hint()
                    .context("custom zt hint")?;
                let rows = hint.rows();
                ensure!(rows.contains(&("q", i18n::text("vim_command.motion_line_start"), false)));
                ensure!(
                    rows.iter()
                        .any(|(_, name, _)| *name == i18n::text("vim_command.motion_line_end"))
                );
                press(workspace, "q", window, cx)?;
                ensure!(workspace.projects.active().editor.vim().doc.cursor == 0);
                ensure!(workspace.sequence_hint_area().is_none());

                press(workspace, "i", window, cx)?;
                press(workspace, "z", window, cx)?;
                ensure!(workspace.sequence_hint_area().is_none());
                Ok(())
            })??;
            app.background_executor().timer(HINT_SETTLE).await;

            handle.update(app, |workspace, window, cx| -> Result<()> {
                let hint = workspace.visible_sequence_hint().context("Insert z hint")?;
                ensure!(hint.rows() == [("v", i18n::text("vim_command.insert_newline"), false)]);
                press(workspace, "v", window, cx)?;
                ensure!(workspace.projects.active().editor.vim().doc.text == "\ncat dog\n");
                ensure!(workspace.sequence_hint_area().is_none());
                press(workspace, "escape", window, cx)?;

                press(workspace, "u", window, cx)?;
                press(workspace, ":", window, cx)?;
                workspace.replace_text_in_range(None, "echo 'command'", window, cx);
                press(workspace, "z", window, cx)?;
                ensure!(workspace.sequence_hint_area().is_none());
                Ok(())
            })??;
            app.background_executor().timer(HINT_SETTLE).await;

            handle.update(app, |workspace, window, cx| -> Result<()> {
                let hint = workspace
                    .visible_sequence_hint()
                    .context("Command-line z hint")?;
                ensure!(hint.rows() == [("e", i18n::text("vim_command.prompt_submit"), false)]);
                press(workspace, "e", window, cx)?;
                let vim = workspace.projects.active().editor.vim();
                ensure!(vim.message == "command" && vim.mode == Mode::Normal);
                ensure!(workspace.sequence_hint_area().is_none());

                press(workspace, "d", window, cx)?;
                press_hidden(workspace, "z", window, cx)
            })??;
            app.background_executor().timer(HINT_SETTLE).await;

            handle.update(app, |workspace, window, cx| -> Result<()> {
                let hint = workspace
                    .visible_sequence_hint()
                    .context("Operator-pending z hint")?;
                ensure!(hint.rows().contains(&(
                    "o",
                    i18n::text("vim_command.object_inner_word"),
                    false
                )));
                press(workspace, "o", window, cx)?;
                ensure!(workspace.projects.active().editor.vim().doc.text == " dog\n");
                ensure!(workspace.sequence_hint_area().is_none());
                Ok(())
            })?
        },
    )
}

/// Page through a shared Leader prefix and then finish the custom mapping.
#[test]
#[ignore = "requires the Windows DirectWrite and DirectX renderer"]
fn native_custom_leader_hint_pages_without_releasing_the_prefix() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let project = temp.path().join("project");
    fs::create_dir(&project)?;
    fs::write(project.join("README.md"), "fixture\n")?;
    let options = Options::take(&mut vec!["--no-plugins".into()], temp.path())?;
    native_test::run_async(
        project,
        options,
        |workspace| workspace.projects.active_mut().focus_pane(Focus::Editor),
        async move |handle, app| {
            let _keep_temp = temp;
            handle.update(app, |workspace, window, cx| {
                let mut appearance = workspace.appearance;
                appearance.base_size = 24.;
                appearance.zoom = 1.5;
                workspace.apply_appearance(appearance, window, cx);
                window.resize(size(px(800.), px(480.)));
            })?;
            app.background_executor()
                .timer(Duration::from_millis(60))
                .await;
            handle.update(app, |workspace, window, cx| -> Result<()> {
                workspace.sync(window, cx);
                let mut bindings = crate::grid::workspace::keymap::defaults();
                for (first, last) in
                    ('a'..='z').flat_map(|first| ['a', 'b'].map(|last| (first, last)))
                {
                    bindings.push(
                        Binding::new(
                            Layer::User,
                            &format!("<Leader> {first} {last}"),
                            "vim.motion.right",
                        )?
                        .focus("editor")
                        .mode("normal"),
                    );
                }
                workspace.replace_keymap(Keymap::new(bindings), cx);
                press_hidden(workspace, "space", window, cx)
            })??;
            app.background_executor().timer(HINT_SETTLE).await;

            handle.update(app, |workspace, window, cx| -> Result<()> {
                let hint = workspace
                    .visible_sequence_hint()
                    .context("Leader mapping hint")?;
                ensure!(hint.rows().contains(&(
                    "z b",
                    i18n::text("vim_command.motion_right"),
                    false
                )));
                let pages = hint
                    .len()
                    .div_ceil(workspace.sequence_hint_layout(&hint).page_size);
                ensure!(pages > 1, "the fixture should require pagination");
                let original_prefix = workspace.keymap.resolver.prefix().cloned();
                ensure!(original_prefix.is_some());
                for page in 1..pages {
                    press(workspace, "pagedown", window, cx)?;
                    ensure!(workspace.hint_page == page);
                    ensure!(workspace.keymap.resolver.prefix() == original_prefix.as_ref());
                }
                press(workspace, "z", window, cx)?;
                ensure!(workspace.hint_page == 0);
                let hint = workspace
                    .visible_sequence_hint()
                    .context("Leader z mapping hint")?;
                let name = i18n::text("vim_command.motion_right");
                ensure!(
                    hint.rows().contains(&("a", name, false))
                        && hint.rows().contains(&("b", name, false))
                );
                press(workspace, "b", window, cx)?;
                ensure!(workspace.projects.active().editor.vim().doc.cursor == 1);
                ensure!(workspace.sequence_hint_area().is_none());
                Ok(())
            })?
        },
    )
}
