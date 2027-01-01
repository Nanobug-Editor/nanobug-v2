//! Exercise real native input, menu geometry and isolated filesystem operations.
mod filter;
mod hover;
mod prefix;

use super::{ManagerWindow, Workspace};
use crate::grid::workspace::{layout::Focus, native_test, viewport::CursorSpace};
use anyhow::{Context as _, Result, ensure};
use gpui::{
    AppContext, AsyncApp, Context, EntityInputHandler, KeyDownEvent, Keystroke, MouseButton,
    MouseDownEvent, Window, WindowHandle, px, size,
};
use nanobug::plugins::session::Options;
use std::{fs, time::Duration};

fn bind(
    ws: &mut Workspace,
    binding: serde_json::Value,
    w: &mut Window,
    cx: &mut Context<Workspace>,
) -> Result<()> {
    use nanobug::commands::{Call, Source};
    use serde_json::json;

    ws.execute_command(
        "keymap.edit",
        json!({"scope":"session","binding":binding}),
        Call::user(Source::Menu),
        w,
        cx,
    )
    .into_ready()
    .context("session edit")??;
    Ok(())
}

fn project() -> Result<(tempfile::TempDir, std::path::PathBuf, Options)> {
    let temp = tempfile::tempdir()?;
    let root = temp.path().join("project");
    fs::create_dir(&root)?;
    let options = Options::take(
        &mut vec![
            "--no-plugins".into(),
            "--plugin-profile".into(),
            temp.path().join("profile").into_os_string(),
        ],
        temp.path(),
    )?;
    Ok((temp, root.canonicalize()?, options))
}

fn press(
    ws: &mut Workspace,
    key: &'static str,
    w: &mut Window,
    cx: &mut Context<Workspace>,
) -> Result<()> {
    ws.key_down(
        &KeyDownEvent {
            keystroke: Keystroke::parse(key)?,
            is_held: false,
            prefer_character_input: false,
        },
        w,
        cx,
    );
    Ok(())
}

async fn settled(handle: WindowHandle<Workspace>, app: &mut AsyncApp) -> Result<()> {
    for _ in 0..200 {
        app.background_executor()
            .timer(Duration::from_millis(20))
            .await;
        if handle.update(app, |ws, _, _| ws.manager_dialog.is_none())? {
            return Ok(());
        }
    }
    anyhow::bail!("file action did not finish")
}

/// The first draw starts both transitions. Sample only after the outgoing menu or
/// dialog has actually left the native window, including when motion is reduced.
async fn draw_manager_state(
    handle: WindowHandle<Workspace>,
    app: &mut AsyncApp,
    locale: &str,
    rename: bool,
) -> Result<()> {
    app.update_window(handle.into(), |_, w, cx| w.draw(cx).clear(cx))?;
    let Some(dir) = std::env::var_os("NANOBUG_MANAGER_MENU_CAPTURE") else {
        return Ok(());
    };
    let (name, expected) = if rename {
        ("rename", (0., 1.))
    } else {
        ("menu", (1., 0.))
    };
    let started = std::time::Instant::now();
    loop {
        let alpha = app.update(|cx| -> Result<_> {
            let ws = handle.read(cx)?;
            ensure!(ws.manager_dialog.is_some() == rename && ws.vim_menu.is_none() == rename);
            Ok((
                ws.motion.menu.pose().opacity,
                ws.motion.dialog.pose().opacity,
            ))
        })?;
        if alpha == expected {
            break;
        }
        ensure!(
            started.elapsed() < Duration::from_secs(4),
            "{name} transition stalled with menu and dialog opacities {alpha:?}"
        );
        app.background_executor()
            .timer(Duration::from_millis(12))
            .await;
    }
    handle.update(app, |ws, w, cx| {
        ws.cursor
            .update(cx, |cursor, cx| cursor.settle_for_capture(w, cx));
    })?;
    fs::create_dir_all(&dir)?;
    app.update_window(handle.into(), |_, w, cx| -> Result<()> {
        w.draw(cx).clear(cx);
        w.render_to_image()?
            .save(std::path::Path::new(&dir).join(format!("{name}-{locale}.png")))?;
        Ok(())
    })?
}

#[test]
#[ignore = "requires the native Windows renderer"]
fn native_manager_menu_localized_rows_and_clicks() -> Result<()> {
    use nanobug::i18n::{self, Locale};
    struct Restore(Locale);
    impl Drop for Restore {
        fn drop(&mut self) {
            i18n::set_locale(self.0);
        }
    }
    let _restore = Restore(i18n::locale());
    let temp = tempfile::tempdir()?;
    let root = temp.path().canonicalize()?;
    let file = root.join("demo.rs");
    fs::write(&file, "fn main() {}")?;
    let options = Options::take(&mut vec!["--no-plugins".into()], &root)?;
    native_test::run_async_visible(
        root,
        options,
        |_| {},
        async move |handle, app| {
            let _temp = temp;
            app.update_window(handle.into(), |_, w, _| w.resize(size(px(900.), px(620.))))?;
            app.background_executor()
                .timer(Duration::from_millis(280))
                .await;
            for locale in [Locale::English, Locale::SimplifiedChinese] {
                i18n::set_locale(locale);
                handle.update(app, |ws, w, cx| -> Result<()> {
                    let project = ws.projects.active_mut();
                    project.focus_pane(Focus::Manager);
                    ensure!(project.manager.as_mut().unwrap().select_path(&file));
                    press(ws, "m", w, cx)?;
                    press(ws, "o", w, cx)?;
                    press(ws, "p", w, cx)?;
                    native_test::check_menu_cursor(ws, cx, 0)?;
                    let menu = ws.vim_menu.as_ref().context("empty paste stays disabled")?;
                    ensure!(
                        menu.menu.selected().context("split right")?.id == "manager_menu.right"
                    );
                    press(ws, "y", w, cx)?;
                    press(ws, "delete", w, cx)?;
                    ensure!(ws.manager_dialog.is_none());
                    native_test::check_menu_cursor(ws, cx, 0)?;
                    let menu = ws.cursor_menu().context("special copy")?;
                    ensure!(
                        menu.selected().context("copy absolute path")?.label
                            == if locale == Locale::English {
                                "Copy absolute path"
                            } else {
                                "复制绝对路径(A)"
                            }
                    );
                    Ok(())
                })??;
                draw_manager_state(handle, app, locale.tag(), false).await?;
                handle.update(app, |ws, w, cx| -> Result<()> {
                    let menu = ws.cursor_menu().context("special copy submenu")?;
                    let levels = menu.layers(
                        ws.vim_menu_viewport(),
                        &ws.spacing,
                        ws.vim_menu_metrics(),
                        w,
                        cx,
                    );
                    ensure!(
                        levels.len() == 4 && levels.iter().all(|layer| layer.feather.is_empty()),
                        "the special copy submenu must leave its parent border and rows intact"
                    );
                    press(ws, "j", w, cx)?;
                    native_test::check_menu_cursor(ws, cx, 1)?;
                    ensure!(
                        ws.cursor_menu()
                            .and_then(|m| m.selected())
                            .context("relative")?
                            .id
                            == "manager_menu.relative"
                    );
                    press(ws, "escape", w, cx)?;
                    native_test::check_menu_cursor(ws, cx, 8)?;
                    let parent = ws
                        .cursor_menu()
                        .and_then(|m| m.selected())
                        .context("parent")?;
                    ensure!(parent.id == "manager_menu.special_copy");
                    ensure!(
                        parent.label
                            == if locale == Locale::English {
                                "Copy Special"
                            } else {
                                "特殊复制(Y)"
                            }
                    );
                    for key in ["right", "enter"] {
                        press(ws, key, w, cx)?;
                        native_test::check_menu_cursor(ws, cx, 0)?;
                        press(ws, "left", w, cx)?;
                        native_test::check_menu_cursor(ws, cx, 8)?;
                    }
                    press(ws, "end", w, cx)?;
                    let menu = ws.vim_menu.as_ref().context("file actions")?;
                    let rows = menu.menu.cursor_viewport().context("menu body")?.rows;
                    native_test::check_menu_cursor(ws, cx, rows - 1)?;
                    ensure!(
                        menu.menu.selected().context("last entry")?.id == "manager_menu.refresh"
                    );
                    press(ws, "home", w, cx)?;
                    press(ws, "r", w, cx)?;
                    ensure!(ws.accepts_text_input(w, cx));
                    ensure!(ws.last_cursor_space == Some(CursorSpace::FilePickerInput));
                    Ok(())
                })??;
                draw_manager_state(handle, app, locale.tag(), true).await?;
                let hover_started = handle.update(app, |ws, w, cx| -> Result<_> {
                    press(ws, "escape", w, cx)?;
                    ensure!(!ws.accepts_text_input(w, cx));
                    press(ws, "m", w, cx)?;
                    let area = ws.vim_menu_area().context("file menu")?;
                    let position = ws.metrics.at(area.x as f32 + 2.5, area.y as f32 + 9.5);
                    let started = std::time::Instant::now();
                    ws.mouse_move(
                        &gpui::MouseMoveEvent {
                            position,
                            ..Default::default()
                        },
                        w,
                        cx,
                    );
                    let body = native_test::check_menu_cursor(ws, cx, 8)?;
                    ensure!(body.contains(&position));
                    ensure!(ws.projects.active().focus == Focus::Manager);
                    ensure!(ws.cursor_menu().context("hovered parent")?.root_active());
                    Ok(started)
                })??;
                // Observe the scheduled hover. No second pointer event or forced paint.
                hover::observe_hover(handle, app, hover_started, |_| true).await?;
                handle.update(app, |ws, w, cx| -> Result<()> {
                    let menu = ws.cursor_menu().context("hovered child")?;
                    let elapsed = hover_started.elapsed();
                    let row = menu.row_position(ws.vim_menu_viewport(), &ws.spacing).map(|(_, row, _)| row);
                    eprintln!(
                        "hover: {} after {elapsed:?}, focus {:?}, row {row:?}, scale {}, viewport {:?}",
                        locale.tag(), ws.projects.active().focus, w.scale_factor(), w.viewport_size()
                    );
                    ensure!(!menu.root_active());
                    ensure!(ws.projects.active().focus == Focus::Manager);
                    native_test::check_menu_cursor(ws, cx, 0)?;
                    press(ws, "left", w, cx)?;
                    let parent = native_test::check_menu_cursor(ws, cx, 8)?;
                    let position =
                        gpui::point(parent.center().x, parent.top() + px(8.5 * ws.metrics.lh));
                    ws.mouse_down(
                        &MouseDownEvent {
                            button: MouseButton::Left,
                            click_count: 1,
                            position,
                            ..Default::default()
                        },
                        w,
                        cx,
                    );
                    native_test::check_menu_cursor(ws, cx, 0)?;
                    let menu = &mut ws.vim_menu.as_mut().context("clicked parent")?.menu;
                    ensure!(!menu.root_active());
                    for (letter, id) in [
                        ('y', "manager_menu.relative"),
                        ('a', "manager_menu.absolute"),
                    ] {
                        ensure!(menu.select_mnemonic(letter));
                        ensure!(menu.selected().context("path command")?.id == id);
                    }
                    press(ws, "escape", w, cx)?;
                    press(ws, "escape", w, cx)?;
                    ensure!(ws.vim_menu.is_none() && ws.projects.active().focus == Focus::Manager);
                    Ok(())
                })??;
            }
            // Limit the viewport so that scrolling is required even without plugin entries.
            app.update_window(handle.into(), |_, w, _| w.resize(size(px(900.), px(330.))))?;
            app.background_executor()
                .timer(Duration::from_millis(200))
                .await;
            handle.update(app, |ws, w, cx| -> Result<()> {
                let project = ws.projects.active_mut();
                project.focus_pane(Focus::Manager);
                ensure!(project.manager.as_mut().unwrap().select_path(&file));
                press(ws, "m", w, cx)?;
                let bounds = native_test::check_menu_cursor(ws, cx, 0)?;
                let tree = ws.projects.active().manager.as_ref().unwrap();
                let initial = (tree.tree().selected, tree.scroll().target());
                for (delta, target) in [(-2., 2), (-1., 3), (10., 0)] {
                    ws.scroll(
                        &gpui::ScrollEvent {
                            position: bounds.center(),
                            delta: gpui::ScrollDelta::Lines(gpui::point(0., delta)),
                            ..Default::default()
                        },
                        w,
                        cx,
                    );
                    let body = ws
                        .cursor_menu()
                        .and_then(|m| m.cursor_viewport())
                        .context("menu rows")?;
                    ensure!(
                        body.scroll.target() == target,
                        "expected scroll {target} with {} visible rows",
                        body.area.h
                    );
                }
                press(ws, "end", w, cx)?;
                let body = ws
                    .cursor_menu()
                    .and_then(|m| m.cursor_viewport())
                    .context("last row")?;
                ensure!(body.scroll.position() > 0.);
                native_test::check_menu_cursor(ws, cx, body.rows - 1)?;
                press(ws, "home", w, cx)?;
                native_test::check_menu_cursor(ws, cx, 0)?;
                press(ws, "y", w, cx)?;
                native_test::check_menu_cursor(ws, cx, 0)?;
                press(ws, "escape", w, cx)?;
                native_test::check_menu_cursor(ws, cx, 8)?;
                press(ws, "escape", w, cx)?;
                let tree = ws.projects.active().manager.as_ref().unwrap();
                ensure!(initial == (tree.tree().selected, tree.scroll().target()));
                ensure!(ws.last_cursor_space == Some(CursorSpace::Manager));
                Ok(())
            })?
        },
    )
}

#[test]
#[ignore = "requires the native Windows renderer"]
fn native_manager_menu_mouse_keyboard_and_file_actions() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let project = temp.path().join("project");
    fs::create_dir(&project)?;
    let root = project.canonicalize()?;
    fs::write(root.join("a.txt"), "one")?;
    fs::write(root.join("b.txt"), "two")?;
    let options = Options::take(
        &mut vec![
            "--no-plugins".into(),
            "--plugin-profile".into(),
            temp.path().join("profile").into_os_string(),
        ],
        temp.path(),
    )?;
    native_test::run_async_visible(
        root.clone(),
        options,
        |_| {},
        async move |handle, app| {
            let _temp = temp;
            app.update_window(handle.into(), |_, w, _| w.resize(size(px(1120.), px(740.))))?;
            app.background_executor()
                .timer(Duration::from_millis(280))
                .await;
            app.update_window(handle.into(), |_, w, cx| w.draw(cx).clear(cx))?;
            handle.update(app, |ws, w, cx| -> Result<()> {
                let body = ManagerWindow::body(ws.layout.tree);
                let rows = &ws
                    .projects
                    .active()
                    .manager
                    .as_ref()
                    .unwrap()
                    .tree()
                    .entries;
                let a = rows
                    .iter()
                    .position(|row| row.path == root.join("a.txt"))
                    .context("a.txt row")?;
                let blank_row = rows.len() + 1;
                let click = |ws: &mut Workspace,
                             row: usize,
                             w: &mut Window,
                             cx: &mut Context<Workspace>| {
                    ws.right_mouse_down(
                        &MouseDownEvent {
                            position: ws
                                .metrics
                                .at(body.x as f32 + 2.5, (body.y + row) as f32 + 0.5),
                            button: MouseButton::Right,
                            click_count: 1,
                            ..Default::default()
                        },
                        w,
                        cx,
                    );
                };
                click(ws, a, w, cx);
                ensure!(ws.projects.active().focus == Focus::Manager);
                let menu = ws.vim_menu.as_ref().context("file menu")?;
                let paths = &menu.manager.as_ref().context("manager")?.paths;
                ensure!(
                    paths == &[root.join("a.txt")],
                    "clicked row {a} got {paths:?}"
                );
                ensure!(menu.menu.selected().context("default action")?.id == "manager_menu.right");
                native_test::check_menu_cursor(ws, cx, 0)?;
                press(ws, "j", w, cx)?;
                native_test::check_menu_cursor(ws, cx, 1)?;
                ensure!(
                    ws.vim_menu.as_ref().unwrap().menu.selected().unwrap().id
                        == "manager_menu.below"
                );
                press(ws, "k", w, cx)?;
                let bounds = native_test::check_menu_cursor(ws, cx, 0)?;
                // Separators and disabled Paste must leave the cursor on the last enabled row.
                for row in [1, 2, 9] {
                    ws.mouse_move(
                        &gpui::MouseMoveEvent {
                            position: gpui::point(
                                bounds.center().x,
                                bounds.top() + px((row as f32 + 0.5) * ws.metrics.lh),
                            ),
                            ..Default::default()
                        },
                        w,
                        cx,
                    );
                    native_test::check_menu_cursor(ws, cx, 1)?;
                }
                press(ws, "escape", w, cx)?;
                ensure!(ws.vim_menu.is_none() && ws.projects.active().focus == Focus::Manager);
                ensure!(ws.last_cursor_space == Some(CursorSpace::Manager));
                press(ws, "s", w, cx)?;
                press(ws, "j", w, cx)?;
                press(ws, "s", w, cx)?;
                click(ws, a, w, cx);
                let targets = ws
                    .vim_menu
                    .as_ref()
                    .context("batch menu")?
                    .manager
                    .as_ref()
                    .unwrap();
                ensure!(
                    targets.paths.len() == 2 && targets.action("manager_menu.rename").is_none()
                );
                press(ws, "delete", w, cx)?;
                ensure!(ws.manager_dialog.is_some() && !ws.accepts_text_input(w, cx));
                press(ws, "escape", w, cx)?;
                ensure!(root.join("a.txt").exists() && root.join("b.txt").exists());
                press(ws, "m", w, cx)?;
                press(ws, "c", w, cx)?;
                click(ws, blank_row, w, cx);
                let blank = ws
                    .vim_menu
                    .as_ref()
                    .context("blank menu")?
                    .manager
                    .as_ref()
                    .unwrap();
                ensure!(blank.paths.is_empty() && blank.directory == root);
                press(ws, "delete", w, cx)?;
                ensure!(ws.vim_menu.is_some() && ws.manager_dialog.is_none());
                press(ws, "d", w, cx)?;
                ensure!(ws.accepts_text_input(w, cx));
                ws.replace_and_mark_text_in_range(None, "mu", Some(2..2), w, cx);
                ensure!(ws.marked_text_range(w, cx) == Some(0..2));
                ws.replace_text_in_range(None, "目录", w, cx);
                press(ws, "enter", w, cx)
            })??;
            settled(handle, app).await?;
            handle.update(app, |ws, w, cx| -> Result<()> {
                ensure!(root.join("目录").is_dir() && !ws.accepts_text_input(w, cx));
                press(ws, "m", w, cx)?;
                press(ws, "p", w, cx)?;
                ensure!(fs::read_to_string(root.join("目录/a.txt"))? == "one");
                ensure!(fs::read_to_string(root.join("目录/b.txt"))? == "two");
                press(ws, "escape", w, cx)?;
                press(ws, "m", w, cx)?;
                press(ws, "n", w, cx)?;
                ws.replace_text_in_range(None, "测试.txt", w, cx);
                press(ws, "enter", w, cx)
            })??;
            settled(handle, app).await?;
            handle.update(app, |ws, w, cx| -> Result<()> {
                ensure!(root.join("目录/测试.txt").exists());
                press(ws, "m", w, cx)?;
                press(ws, "r", w, cx)?;
                ensure!(ws.accepts_text_input(w, cx));
                ws.replace_text_in_range(None, "新名", w, cx);
                press(ws, "enter", w, cx)
            })??;
            settled(handle, app).await?;
            handle.update(app, |ws, w, cx| -> Result<()> {
                let renamed = root.join("目录/新名.txt");
                ensure!(renamed.is_file() && !root.join("目录/测试.txt").exists());
                ws.projects.active_mut().hidden_pane = Some(Focus::Editor);
                ws.update_layout(w, cx);
                press(ws, "m", w, cx)?;
                press(ws, "v", w, cx)?;
                ensure!(ws.projects.active().split_count() == 2);
                ensure!(ws.projects.active().hidden_pane.is_none());
                ensure!(ws.projects.active().editor.vim().doc.path.as_ref() == Some(&renamed));
                ws.projects.active_mut().focus_pane(Focus::Manager);
                press(ws, "m", w, cx)?;
                press(ws, "s", w, cx)?;
                ensure!(ws.projects.active().split_count() == 3);
                ensure!(ws.projects.active().editor.vim().doc.path.as_ref() == Some(&renamed));
                ws.projects.active_mut().focus_pane(Focus::Manager);
                press(ws, "m", w, cx)?;
                press(ws, "t", w, cx)?;
                ensure!(ws.projects.active().editor.terminal().is_some());
                ensure!(ws.projects.active().focus == Focus::Editor);
                Ok(())
            })?
        },
    )
}

#[test]
#[ignore = "uses an isolated native Windows workspace"]
fn native_explorer_bindings_consume_counts_and_mask_old_routes() -> Result<()> {
    use nanobug::commands::{Call, Source, Status};
    use serde_json::json;
    let temp = tempfile::tempdir()?;
    let root = temp.path().join("project");
    fs::create_dir(&root)?;
    for name in ["a", "b", "c"] {
        fs::write(root.join(name), name)?;
    }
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
        |ws| ws.projects.active_mut().focus_pane(Focus::Manager),
        async move |handle, app| {
            native_test::prepare_project_layout(handle, app).await?;
            handle.update(app, |ws,w,cx| -> Result<()> {
                let row = |ws: &Workspace| ws.projects.active().manager.as_ref().unwrap().tree().selected;
                let call = Call::user(Source::Palette);
                ws.execute_command("explorer.move", json!({"to":"down"}), call.clone(),w,cx).into_ready().unwrap()?;
                ensure!(row(ws) == 1);
                for binding in [
                    json!({"keys":"j","unbind":true,"focus":"explorer"}),
                    json!({"keys":"F8","command":"explorer.down","focus":"explorer","primary":true}),
                    json!({"keys":"s","unbind":true,"focus":"explorer"}),
                    json!({"keys":"F9","command":"explorer.mark","focus":"explorer"}),
                ] {
                    ws.execute_command("keymap.edit",json!({"scope":"session","binding":binding}),call.clone(),w,cx).into_ready().unwrap()?;
                }
                ensure!(ws.command_hints().primary_for("explorer.move",&json!({"to":"down"})).as_deref() == Some("F8"));
                for key in ["j","s"] {press(ws,key,w,cx)?;}
                ensure!(row(ws)==1 && ws.projects.active().manager.as_ref().unwrap().tree().marked.is_empty());
                for key in ["2","f8","f9"] {press(ws,key,w,cx)?;}
                let tree = ws.projects.active().manager.as_ref().unwrap().tree();
                ensure!(tree.selected==3 && tree.marked.contains(&tree.entries[3].path));
                for key in ["g","g","right","j"] {press(ws,key,w,cx)?;}
                ensure!(row(ws)==0);
                ws.projects.active_mut().focus_pane(Focus::Editor);
                ensure!(ws.execute_command("explorer.down", json!({}),call,w,cx).status()==Status::Unavailable);
                ensure!(row(ws)==0);
                Ok(())
            })?
        },
    )
}

#[test]
#[ignore = "uses an isolated native Windows workspace"]
fn native_explorer_commands_transfer_paths_without_history_fallback_or_partial_conflicts()
-> Result<()> {
    use nanobug::commands::{Call, Source, Status, Target};
    use serde_json::json;
    let temp = tempfile::tempdir()?;
    let root = temp.path().join("project");
    fs::create_dir(&root)?;
    let root = root.canonicalize()?;
    let (a, b, dst) = (root.join("a"), root.join("b"), root.join("dst"));
    fs::write(&a, "A")?;
    fs::write(&b, "B")?;
    fs::create_dir(&dst)?;
    fs::write(dst.join("b"), "occupied")?;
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
        |ws| ws.projects.active_mut().focus_pane(Focus::Manager),
        async move |handle, app| {
            native_test::prepare_project_layout(handle, app).await?;
            handle.update(app, |ws, w, cx| -> Result<()> {
                let call = Call::user(Source::Direct);
                for path in [&a, &b] {
                    ws.execute_command(
                        "explorer.select",
                        json!({"path":path}),
                        call.clone(),
                        w,
                        cx,
                    )
                    .into_ready()
                    .unwrap()?;
                    press(ws, "s", w, cx)?;
                }
                ws.execute_command(
                    "file.copy_path",
                    json!({"format":"relative"}),
                    call.clone(),
                    w,
                    cx,
                )
                .into_ready()
                .unwrap()?;
                ensure!(cx.read_from_clipboard().and_then(|c| c.text()).as_deref() == Some("a\nb"));
                ensure!(
                    ws.execute_command(
                        "files.cut",
                        json!({}),
                        Call::background(["files.cut"]),
                        w,
                        cx
                    )
                    .status()
                        == Status::Denied
                );
                ws.execute_command("files.copy", json!({}), call.clone(), w, cx)
                    .into_ready()
                    .unwrap()?;
                press(ws, "escape", w, cx)?;
                ws.execute_command("explorer.select", json!({"path":dst}), call.clone(), w, cx)
                    .into_ready()
                    .unwrap()?;
                ensure!(
                    ws.execute_command("files.paste", json!({}), call.clone(), w, cx)
                        .status()
                        == Status::Failed
                );
                ensure!(
                    !dst.join("a").exists() && fs::read_to_string(dst.join("b"))? == "occupied"
                );
                fs::remove_file(dst.join("b"))?;
                let stale = call.clone().with_target(Target {
                    project: Some(u64::MAX),
                    ..Default::default()
                });
                ensure!(
                    ws.execute_command("files.paste", json!({}), stale, w, cx)
                        .status()
                        == Status::Unavailable
                );
                ensure!(!dst.join("a").exists());
                press(ws, "v", w, cx)?;
                ensure!(
                    fs::read_to_string(dst.join("a"))? == "A"
                        && fs::read_to_string(dst.join("b"))? == "B"
                );
                ws.execute_command("files.undo_transfer", json!({}), call.clone(), w, cx)
                    .into_ready()
                    .unwrap()?;
                ensure!(!dst.join("a").exists() && !dst.join("b").exists());
                ws.execute_command("files.redo_transfer", json!({}), call.clone(), w, cx)
                    .into_ready()
                    .unwrap()?;
                ensure!(
                    fs::read_to_string(&a)? == "A" && fs::read_to_string(dst.join("a"))? == "A"
                );
                ws.projects.active_mut().focus_pane(Focus::Editor);
                ensure!(
                    ws.execute_command("files.undo_transfer", json!({}), call, w, cx)
                        .status()
                        == Status::Unavailable
                );
                ensure!(dst.join("b").exists());
                Ok(())
            })?
        },
    )
}

#[test]
#[ignore = "uses an isolated native Windows workspace"]
fn native_file_commands_bind_real_dialog_targets_until_completion() -> Result<()> {
    use nanobug::commands::{Call, Source, Status};
    use serde_json::json;
    let temp = tempfile::tempdir()?;
    let root = temp.path().join("project");
    fs::create_dir(&root)?;
    let root = root.canonicalize()?;
    let options = Options::take(
        &mut vec![
            "--no-plugins".into(),
            "--plugin-profile".into(),
            temp.path().join("profile").into_os_string(),
        ],
        temp.path(),
    )?;
    native_test::run_async(
        root.clone(),
        options,
        |ws| ws.projects.active_mut().focus_pane(Focus::Manager),
        async move |handle, app| {
            native_test::prepare_project_layout(handle, app).await?;
            let pending = handle.update(app, |ws, w, cx| {
                ws.execute_command(
                    "files.create",
                    json!({"name":"初稿.txt"}),
                    Call::user(Source::Direct),
                    w,
                    cx,
                )
            })?;
            ensure!(
                pending.status() == Status::Running,
                "create must wait for disk, got {:?}",
                pending.status()
            );
            pending.wait().await?;
            let original = root.join("初稿.txt");
            ensure!(original.is_file());
            fs::write(&original, "keep")?;
            let pending = handle.update(app, |ws, w, cx| -> Result<_> {
                for binding in [
                    json!({"keys":"Enter","modal":"explorer_dialog","unbind":true}),
                    json!({"keys":"F9","modal":"explorer_dialog","command":"files.confirm"}),
                ] {
                    ws.execute_command(
                        "keymap.edit",
                        json!({"scope":"session","binding":binding}),
                        Call::user(Source::Menu),
                        w,
                        cx,
                    )
                    .into_ready()
                    .unwrap()?;
                }
                let pending = ws.execute_command(
                    "files.rename",
                    json!({}),
                    Call::user(Source::Palette),
                    w,
                    cx,
                );
                ensure!(pending.status() == Status::Running && ws.accepts_text_input(w, cx));
                ws.replace_text_in_range(None, "新名", w, cx);
                let buttons = ws.popup_panel.read(cx).row_labels(3).concat();
                ensure!(
                    buttons.contains("F9") && !buttons.contains("Enter"),
                    "manager hints: {buttons}"
                );
                press(ws, "enter", w, cx)?;
                ensure!(
                    pending.status() == Status::Running
                        && ws.accepts_text_input(w, cx)
                        && original.is_file()
                );
                ensure!(
                    ws.execute_command(
                        "files.confirm",
                        json!({}),
                        Call::user(Source::Direct),
                        w,
                        cx
                    )
                    .status()
                        == Status::Denied
                );
                press(ws, "f9", w, cx)?;
                Ok(pending)
            })??;
            pending.wait().await?;
            let renamed = root.join("新名.txt");
            ensure!(!original.exists() && fs::read_to_string(&renamed)? == "keep");
            fs::write(root.join("exists"), "occupied")?;
            let pending = handle.update(app, |ws, w, cx| {
                ws.execute_command(
                    "files.rename",
                    json!({"name":"exists"}),
                    Call::user(Source::Direct),
                    w,
                    cx,
                )
            })?;
            ensure!(pending.wait().await.unwrap_err().status == Status::Failed);
            ensure!(
                fs::read_to_string(&renamed)? == "keep"
                    && fs::read_to_string(root.join("exists"))? == "occupied"
            );
            let cancelled = handle.update(app, |ws, w, cx| -> Result<_> {
                ensure!(
                    ws.manager_dialog.is_none() && ws.projects.active().focus == Focus::Manager
                );
                let pending = ws.execute_command(
                    "files.trash",
                    json!({}),
                    Call::user(Source::Keyboard),
                    w,
                    cx,
                );
                ensure!(ws.manager_dialog.is_some() && pending.status() == Status::Running);
                press(ws, "escape", w, cx)?;
                Ok(pending)
            })??;
            ensure!(
                cancelled.wait().await.unwrap_err().status == Status::Cancelled && renamed.exists()
            );
            Ok(())
        },
    )
}

#[test]
#[ignore = "uses an isolated native Windows workspace"]
fn native_explorer_menu_rejects_changed_paths_and_rebinds_delete() -> Result<()> {
    use nanobug::commands::{Call, Source, Status};
    use serde_json::json;
    let temp = tempfile::tempdir()?;
    let root = temp.path().join("project");
    fs::create_dir(&root)?;
    let root = root.canonicalize()?;
    let a = root.join("a");
    let b = root.join("b");
    fs::write(&a, "original")?;
    fs::write(&b, "other")?;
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
        |ws| ws.projects.active_mut().focus_pane(Focus::Manager),
        async move |handle, app| {
            native_test::prepare_project_layout(handle, app).await?;
            handle.update(app, |ws, w, cx| -> Result<()> {
                let call = Call::user(Source::Keyboard);
                ws.execute_command("explorer.select", json!({"path":a}), call.clone(), w, cx)
                    .into_ready()
                    .unwrap()?;
                press(ws, "m", w, cx)?;
                ws.projects.active_mut().focus_pane(Focus::Editor);
                press(ws, "v", w, cx)?;
                ensure!(ws.projects.active().split_count() == 1 && ws.vim_menu.is_none());
                ws.projects.active_mut().focus_pane(Focus::Manager);
                press(ws, "m", w, cx)?;
                fs::rename(&a, a.with_extension("old"))?;
                fs::write(&a, "replacement")?;
                press(ws, "v", w, cx)?;
                ensure!(
                    ws.projects.active().split_count() == 1 && ws.vim_menu.is_none(),
                    "stale file opened in a split"
                );
                for binding in [
                    json!({"keys":"Delete","modal":"menu","unbind":true}),
                    json!({"keys":"F7","modal":"menu","command":"files.trash","primary":true}),
                ] {
                    ws.execute_command(
                        "keymap.edit",
                        json!({"scope":"session","binding":binding}),
                        Call::user(Source::Menu),
                        w,
                        cx,
                    )
                    .into_ready()
                    .unwrap()?;
                }
                press(ws, "m", w, cx)?;
                ensure!(ws.command_hints().primary("files.trash").as_deref() == Some("F7"));
                press(ws, "delete", w, cx)?;
                ensure!(ws.vim_menu.is_some() && ws.manager_dialog.is_none());
                press(ws, "f7", w, cx)?;
                ensure!(ws.manager_dialog.is_some() && ws.vim_menu.is_none());
                fs::write(&a, "changed while confirming")?;
                press(ws, "enter", w, cx)?;
                ensure!(
                    ws.manager_dialog.is_none()
                        && fs::read_to_string(&a)? == "changed while confirming"
                );
                ensure!(
                    ws.execute_command("files.trash", json!({}), Call::user(Source::Direct), w, cx)
                        .status()
                        != Status::Running
                );
                ws.execute_command(
                    "workspace.split_vertical",
                    json!({"source":"explorer"}),
                    call,
                    w,
                    cx,
                )
                .into_ready()
                .unwrap()?;
                ensure!(
                    ws.projects.active().split_count() == 2
                        && ws.projects.active().editor.vim().doc.path.as_ref() == Some(&a)
                );
                Ok(())
            })?
        },
    )
}
