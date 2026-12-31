use super::*;

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_center_mouse_only_restore_after_losing_escape_save_and_vim_keys() -> Result<()> {
    use super::super::palette::{capture, click as press, visible_palette};
    use gpui::{point, px};
    let temp = tempfile::tempdir()?;
    let data = temp.path().join("profile/data");
    fs::create_dir_all(data.join("keymaps/profiles"))?;
    fs::write(
        data.join("settings.toml"),
        "[keymap]\nprofile='travel'\nvim=true\n",
    )?;
    fs::write(
        data.join("keymaps/profiles/travel.toml"),
        "[[bindings]]\nkeys='F8'\ncommand='buffer.pin'\n",
    )?;
    fs::write(
        data.join("keymaps/user.toml"),
        ["Escape", "Ctrl+s", "x", "Ctrl+Shift+p"]
            .map(|key| format!("[[bindings]]\nkeys='{key}'\nunbind=true\n"))
            .join("")
            + "[[bindings]]\nkeys='Escape'\nmodal='keymap'\nunbind=true\n",
    )?;
    run_config_test(temp.path(), async move |handle, app| {
        let menu = handle.update(app, |ws, w, cx| -> Result<_> {
            input(ws, "x ctrl-s ctrl-shift-p i escape", w, cx)?;
            ensure!(!ws.modal_open() && ws.shortcut_context().mode == "insert");
            ensure!(ws.projects.active().editor.vim().doc.text == "abcd");
            Ok(point(
                ws.layout.tree.pixels(ws.metrics).left() + px(ws.metrics.cw / 2.),
                px(12.),
            ))
        })??;
        press(handle, app, menu)?;
        let settings = handle.update(app, |ws, _, cx| -> Result<_> {
            let body = native_test::check_menu_cursor(ws, cx, 0)?;
            Ok(point(
                body.left() + px(8.),
                body.top() + px(3.5 * ws.vim_menu_metrics().lh),
            ))
        })??;
        press(handle, app, settings)?;
        if std::env::var_os("NANOBUG_PALETTE_SCREENSHOTS").is_some() {
            // Offscreen GPUI does not deliver a continuous native frame clock.
            app.background_executor()
                .timer(std::time::Duration::from_millis(750))
                .await;
            handle.update(app, |ws, w, cx| {
                ws.cursor.update(cx, |cursor, cx| cursor.activity(w, cx))
            })?;
        }
        capture(handle, app, "center-home").await?;
        let reset = handle.update(app, |ws, _, cx| -> Result<_> {
            let page = visible_palette(ws, cx);
            ensure!(
                page.contains(nanobug::i18n::text("palette.settings")),
                "menu could not open shortcut settings"
            );
            let area = ws.palette_area().unwrap();
            Ok(ws.metrics.at((area.x + 3) as f32, area.y as f32 + 1.5))
        })??;
        press(handle, app, reset)?;
        capture(handle, app, "center-restore").await?;
        let button = handle.update(app, |ws, _, cx| -> Result<_> {
            ensure!(
                {
                    let labels = visible_palette(ws, cx);
                    labels.contains("5")
                        && labels.contains("Ctrl+S")
                        && labels.contains("Ctrl+Shift+P")
                        && labels.contains("modal=keymap")
                },
                "reset preview does not disambiguate modals or display the canonical shortcut"
            );
            ensure!(fs::read_to_string(data.join("keymaps/user.toml"))?.contains("unbind"));
            let area = ws.palette_area().unwrap();
            Ok(ws
                .metrics
                .at((area.x + 3) as f32, (area.y + area.h - 3) as f32 + 0.5))
        })??;
        press(handle, app, button)?;
        let close = handle.update(app, |ws, _, _| -> Result<_> {
            ensure!(
                !fs::read_to_string(data.join("keymaps/user.toml"))?.contains("unbind"),
                "mouse restore did not remove masks"
            );
            let area = ws.palette_area().unwrap();
            Ok(ws
                .metrics
                .at((area.x + 3) as f32, (area.y + area.h - 3) as f32 + 0.5))
        })??;
        press(handle, app, close)?;
        handle.update(app, |ws, w, cx| -> Result<()> {
            ensure!(!ws.modal_open() && ws.shortcut_context().profile.as_ref() == "builtin");
            input(ws, "escape x ctrl-s", w, cx)?;
            ensure!(ws.shortcut_context().mode == "normal");
            ensure!(fs::read_to_string(ws.projects.active().root.join("README.md"))? == "bcd");
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_center_rebinds_the_exact_diagnosed_row_and_preserves_its_context() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let folder = temp.path().join("profile/data/keymaps");
    fs::create_dir_all(&folder)?;
    fs::write(
        folder.join("user.toml"),
        r#"
[[bindings]]
keys="F8"
command="buffer.pin" # retain
[[bindings]]
keys="F9"
command="buffer.pin"
when='focus == "editor"'
mode="normal"
args={pinned=false}
"#,
    )?;
    run_config_test(temp.path(), async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            input(ws, "f8", w, cx)?;
            ensure!(ws.projects.active().editor.buffer().pinned());
            ws.execute_command(
                "keymap.diagnose",
                json!({}),
                Call::user(Source::Menu),
                w,
                cx,
            )
            .into_ready()
            .unwrap()?;
            input(ws, "f9 enter enter r f10", w, cx)?;
            click(ws, 3, 2, w, cx)?;
            input(ws, "ctrl-s escape f9", w, cx)?;
            ensure!(
                ws.projects.active().editor.buffer().pinned(),
                "old binding survived replacement"
            );
            input(ws, "i f10 escape", w, cx)?;
            ensure!(
                ws.projects.active().editor.buffer().pinned(),
                "lost binding context"
            );
            input(ws, "f10", w, cx)?;
            ensure!(
                !ws.projects.active().editor.buffer().pinned(),
                "lost binding arguments"
            );
            ensure!(fs::read_to_string(folder.join("user.toml"))?.contains("# retain"));
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_center_manages_multiple_shortcuts_and_restores_an_inherited_binding() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            let primary = |ws: &Workspace| {
                ws.command_hints()
                    .primary_for("workspace.toggle_fullscreen", &json!({"mode":"content"}))
            };
            let show =
                |ws: &mut Workspace, keys: &str, w: &mut Window, cx: &mut Context<Workspace>| {
                    open(
                        ws,
                        json!({"command":"workspace.toggle_fullscreen","keys":keys}),
                        w,
                        cx,
                    )?;
                    input(ws, "tab", w, cx)
                };
            show(ws, "Alt+f", w, cx)?;
            input(ws, "a r f8", w, cx)?;
            click(ws, 3, 2, w, cx)?;
            input(ws, "ctrl-s escape alt-f", w, cx)?;
            ensure!(
                ws.fullscreen_editor().is_some(),
                "adding a shortcut removed the default"
            );
            input(ws, "f8", w, cx)?;
            ensure!(
                ws.fullscreen_editor().is_none(),
                "additional shortcut not added"
            );
            show(ws, "Alt+f", w, cx)?;
            input(ws, "p escape", w, cx)?;
            ensure!(
                primary(ws).as_deref() == Some("Alt+F"),
                "failed to promote an inherited shortcut"
            );
            show(ws, "F8", w, cx)?;
            input(ws, "p escape", w, cx)?;
            ensure!(
                primary(ws).as_deref() == Some("F8"),
                "old primary still wins"
            );
            for enabled in [false, true] {
                show(ws, "F8", w, cx)?;
                input(ws, "t escape f8", w, cx)?;
                ensure!(
                    ws.fullscreen_editor().is_some() == enabled,
                    "toggle did not change dispatch"
                );
            }
            show(ws, "Alt+f", w, cx)?;
            input(ws, "u escape alt-f", w, cx)?;
            ensure!(
                ws.fullscreen_editor().is_some(),
                "explicit unbind fell through to default"
            );
            open(ws, json!({"keys":"Alt+f"}), w, cx)?;
            input(ws, "tab d escape alt-f", w, cx)?;
            ensure!(
                ws.fullscreen_editor().is_none(),
                "deleting the mask did not restore the old shortcut"
            );
            show(ws, "F8", w, cx)?;
            input(ws, "d escape f8", w, cx)?;
            ensure!(
                ws.fullscreen_editor().is_none(),
                "deleted shortcut still active"
            );
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_center_switches_global_and_project_preferences_without_losing_inheritance() -> Result<()>
{
    let temp = tempfile::tempdir()?;
    let dir = temp.path().join("profile/data/keymaps/profiles");
    fs::create_dir_all(&dir)?;
    fs::write(
        dir.join("travel.toml"),
        "[[bindings]]\nkeys='F8'\ncommand='buffer.pin'\n",
    )?;
    let other = temp.path().join("second");
    fs::create_dir(&other)?;
    for first in [true, false] {
        let other = other.clone();
        run_config_test(temp.path(), async move |handle, app| {
            handle.update(app, |ws, w, cx| -> Result<()> {
                if first {
                    open(ws, json!({}), w, cx)?;
                    input(ws, "tab f down enter v down enter escape", w, cx)?;
                    ensure!(
                        ws.shortcut_context().mode == "plain"
                            && ws.shortcut_context().profile.as_ref() == "travel",
                        "global preference not applied"
                    );
                    open(ws, json!({}), w, cx)?;
                    input(ws, "tab j f down enter v down enter escape", w, cx)?;
                }
                ensure!(
                    ws.shortcut_context().mode == "normal"
                        && ws.shortcut_context().profile.as_ref() == "builtin",
                    "project preference not applied"
                );
                ws.open_project(&other, w, cx);
                ws.projects.active_mut().focus_pane(Focus::Editor);
                ensure!(
                    ws.shortcut_context().mode == "plain"
                        && ws.shortcut_context().profile.as_ref() == "travel",
                    "project override leaked"
                );
                input(ws, "f8", w, cx)?;
                ensure!(ws.projects.active().editor.buffer().pinned());
                Ok(())
            })?
        })?;
    }
    Ok(())
}
