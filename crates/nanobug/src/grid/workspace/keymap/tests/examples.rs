//! Exercise the exact published examples, independently where the guide reuses F8.
use super::*;
use crate::grid::keymap::Location;
use gpui::{ClipboardItem, EntityInputHandler};
use native_test::examples;

#[test]
#[ignore = "uses a native offscreen Windows workspace and its private clipboard"]
fn native_guide_prompt_paste_uses_the_local_sequence_instead_of_ctrl_v() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path().join("profile/data/keymaps");
    fs::create_dir_all(&root)?;
    fs::write(root.join("user.toml"), examples::shortcuts().prompt)?;
    run_config_test(temp.path(), async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            let job = ws.execute_command(
                "edit.replace_selection",
                json!({}),
                Call::user(Source::Palette),
                w,
                cx,
            );
            ensure!(ws.accepts_native_text() && ws.shortcut_modal() == Some("command_prompt"));
            let keys = ws.command_hints().keys("prompt.paste", &json!({}));
            ensure!(keys.first().is_some_and(|key| key == "F8 F9"));
            ensure!(!keys.iter().any(|key| key.eq_ignore_ascii_case("Ctrl+v")));
            cx.write_to_clipboard(ClipboardItem::new_string("甲".into()));
            key(ws, "ctrl-v", false, w, cx)?;
            key(ws, "f8", false, w, cx)?;
            cx.write_to_clipboard(ClipboardItem::new_string("乙".into()));
            key(ws, "f9", false, w, cx)?;
            key(ws, "enter", false, w, cx)?;
            job.into_ready().unwrap()?;
            ensure!(ws.projects.active().editor.vim().doc.text == "乙abcd");
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_guide_profiles_project_overrides_and_hover_bindings_use_the_described_scope() -> Result<()>
{
    let temp = tempfile::tempdir()?;
    let data = temp.path().join("profile/data");
    fs::create_dir_all(data.join("keymaps/profiles"))?;
    let examples = examples::shortcuts();
    fs::write(
        data.join("keymaps/profiles/travel.toml"),
        examples.fullscreen,
    )?;
    fs::write(data.join("settings.toml"), examples.settings)?;
    fs::write(
        data.join("keymaps/user.toml"),
        examples.project + &examples::hover() + &examples.palette,
    )?;
    run_config_test(temp.path(), async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            ensure!(ws.keymap_preferences(Location::Global) == (Some("travel"), Some(true), true));
            ensure!(ws.shortcut_context().profile.as_ref() == "travel");
            key(ws, "f8", false, w, cx)?;
            ensure!(ws.fullscreen_editor().is_some());
            key(ws, "f8", false, w, cx)?;
            key(ws, "f9", false, w, cx)?;
            ensure!(ws.keymap_preferences(Location::Project).0 == Some("travel"));
            key(ws, "f10", false, w, cx)?;
            ensure!(ws.keymap_preferences(Location::Project).0.is_none());
            ensure!(ws.shortcut_context().profile.as_ref() == "travel" && ws.keymap.vim_enabled);
            key(ws, "ctrl-shift-p", false, w, cx)?;
            ws.replace_text_in_range(None, "甲e\u{301}", w, cx);
            key(ws, "f7", false, w, cx)?;
            ws.replace_text_in_range(None, "乙", w, cx);
            ensure!(super::palette::visible_palette(ws, cx).contains("甲乙"));
            key(ws, "escape", false, w, cx)?;
            let mut context = ws.shortcut_context();
            ensure!(
                ws.command_hints_for(&context)
                    .primary("language.hover")
                    .as_deref()
                    == Some("K")
            );
            context.modal = Some("hover");
            context.focus = "hover";
            context.mode = "browse";
            ensure!(
                ws.command_hints_for(&context)
                    .keys("hover.focus", &json!({}))
                    == ["F9"]
            );
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_guide_word_motions_text_prefix_plain_paste_and_macro_limits_apply_at_startup()
-> Result<()> {
    let temp = tempfile::tempdir()?;
    let data = temp.path().join("profile/data");
    fs::create_dir_all(data.join("keymaps"))?;
    let examples = examples::shortcuts();
    fs::write(data.join("settings.toml"), examples.limits)?;
    fs::write(
        data.join("keymaps/user.toml"),
        examples.word + &examples.plain + &examples.typing,
    )?;
    run_config_test(temp.path(), async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            let limits = ws.macro_limits();
            ensure!(
                limits.depth == 16 && limits.events == 10000 && limits.timeout.as_millis() == 30000
            );
            let input = |ws: &mut Workspace,
                         keys: &'static str,
                         w: &mut Window,
                         cx: &mut Context<Workspace>|
             -> Result<()> {
                for stroke in keys.split_ascii_whitespace() {
                    key(ws, stroke, false, w, cx)?;
                }
                Ok(())
            };
            input(ws, "c c", w, cx)?;
            let line = "one two three four five six seven";
            ws.deliver_typed_text(line, w, cx);
            input(ws, "escape 0 f8", w, cx)?;
            ensure!(ws.projects.active().editor.vim().doc.cursor == 4);
            input(ws, "0 d f8", w, cx)?;
            ensure!(ws.projects.active().editor.vim().doc.text == "two three four five six seven");
            input(ws, "u 0 2 d 3 f9", w, cx)?;
            ensure!(ws.projects.active().editor.vim().doc.text == "seven");
            input(ws, "u 0 w", w, cx)?;
            ensure!(ws.projects.active().editor.vim().doc.cursor == 4);
            input(ws, "0 i j j escape", w, cx)?;
            ensure!(
                ws.projects.active().editor.buffer().pinned()
                    && ws.projects.active().editor.vim().doc.text == line
            );
            ws.execute_command(
                "keymap.set_vim",
                json!({"enabled":false}),
                Call::user(Source::Menu),
                w,
                cx,
            )
            .into_ready()
            .unwrap()?;
            cx.write_to_clipboard(ClipboardItem::new_string("jj".into()));
            input(ws, "ctrl-home ctrl-v", w, cx)?;
            ensure!(ws.projects.active().editor.vim().doc.text == line);
            input(ws, "f8", w, cx)?;
            ensure!(ws.projects.active().editor.vim().doc.text == format!("jj{line}"));
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_guide_annotation_composite_executes_both_branches_and_projects_the_output() -> Result<()>
{
    let temp = tempfile::tempdir()?;
    let data = temp.path().join("profile/data");
    fs::create_dir_all(data.join("commands"))?;
    fs::create_dir_all(data.join("keymaps"))?;
    let examples = examples::shortcuts();
    fs::write(data.join("commands/user.toml"), examples.command)?;
    fs::write(data.join("keymaps/user.toml"), examples.invoke)?;
    run_config_test(temp.path(), async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            key(ws, "f8", false, w, cx)?;
            ensure!(ws.projects.active().editor.vim().doc.text == "TODO abcd");
            ensure!(ws.projects.active().editor.buffer().pinned());
            key(ws, "u", false, w, cx)?;
            ensure!(ws.projects.active().editor.vim().doc.text == "abcd");
            ws.execute_command("buffer.unpin", json!({}), Call::user(Source::Menu), w, cx)
                .into_ready()
                .unwrap()?;
            let result = ws
                .execute_command(
                    "user.annotate",
                    json!({"text":"?"}),
                    Call::user(Source::Direct),
                    w,
                    cx,
                )
                .into_ready()
                .unwrap()?;
            ensure!(
                result == json!({"pinned":false}) && !ws.projects.active().editor.buffer().pinned()
            );
            ensure!(ws.projects.active().editor.vim().doc.text == "?abcd");
            Ok(())
        })?
    })
}
