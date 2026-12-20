use super::*;
use crate::grid::{
    render::Rect,
    workspace::{WorkspaceTabs, projects::SplitDocument},
};
use anyhow::Result;
#[cfg(windows)]
use anyhow::ensure;
use nanobug::document::Document;

fn target(project: &Project) -> TabTarget {
    TabTarget {
        scope: project.plugin_scope,
        pane: project.active_editor_id(),
        buffer: project.editor.buffer().id,
    }
}

#[test]
fn pin_and_move_preserve_identity_and_do_not_cross_projects() -> Result<()> {
    let root = tempfile::tempdir()?;
    let mut tabs = WorkspaceTabs::new(vec![root.path().to_owned()]);
    let project = tabs.active_mut();
    let area = Rect {
        w: 100,
        h: 32,
        ..Default::default()
    };
    let first = target(project);
    let second = project.editor.retain_document(Document::new("unsaved"));
    let id = project.editor.buffers()[second].id;
    project.editor.set_tab_pinned(id, true);
    assert_eq!(project.editor.buffer().id, first.buffer);
    assert_eq!(project.editor.buffers()[0].id, id);
    let pinned = TabTarget {
        buffer: id,
        ..first
    };
    assert!(!project.tab_options(first, area).unwrap().left);
    assert_eq!(
        BufferRange::All
            .indices(&project.editor, first.buffer)
            .collect::<Vec<_>>(),
        [1]
    );
    assert!(project.open_split(SplitAxis::Columns, false, SplitDocument::Empty, area, 0.)?);
    let destination = project.active_editor_id();
    assert!(!project.move_tab_to(
        TabTarget {
            scope: first.scope + 1,
            ..pinned
        },
        destination,
        0.
    ));
    assert!(project.move_tab_to(pinned, destination, 0.));
    assert_eq!(project.editor.buffer().id, id);
    assert!(project.editor.buffer().pinned());
    assert_eq!(project.editor.buffers()[0].vim.doc.text, "unsaved");
    assert!(project.tab_index(pinned).is_none());
    assert!(project.move_tab_to(first, destination, 0.));
    assert_eq!(project.split_count(), 1);
    assert_eq!(project.editor.buffer().id, first.buffer);
    assert_eq!(project.editor.buffers()[0].id, id);
    project.editor.set_tab_pinned(id, false);
    assert!(!project.editor.buffers()[0].pinned());
    Ok(())
}

#[test]
fn disabled_actions_and_submenu_mnemonics() -> Result<()> {
    let mut menu = VimMenu::editor_tabs(
        TabTarget {
            scope: 1,
            pane: 2,
            buffer: 3,
        },
        (5, 6),
        TabOptions {
            path: true,
            relative: true,
            columns: true,
            destinations: vec![(42, "file".into())],
            ..Default::default()
        },
    )
    .map_err(anyhow::Error::msg)?;
    assert!(!menu.menu.select_mnemonic('o'));
    assert!(!menu.menu.select_mnemonic('t'));
    for (group, key, action) in [
        ('p', 'r', TabAction::Relative),
        (
            'v',
            'd',
            TabAction::Split {
                stacked: false,
                first: false,
            },
        ),
        ('m', '1', TabAction::Move(42)),
    ] {
        assert!(menu.menu.select_mnemonic(group));
        assert!(menu.menu.open_submenu());
        assert!(menu.menu.select_mnemonic(key));
        assert_eq!(
            menu.tabs
                .as_ref()
                .unwrap()
                .action(&menu.menu.selected().unwrap().id),
            Some(action)
        );
        assert!(menu.menu.back());
    }
    Ok(())
}

#[test]
fn copy_uses_the_target_file_and_project_root() {
    use super::actions::copy_text;
    use TabAction::*;
    let root = std::path::Path::new("project");
    let relative = std::path::Path::new("src").join("文件.rs");
    let path = root.join(&relative);
    assert_eq!(copy_text(Name, &path, root).as_deref(), Some("文件.rs"));
    assert_eq!(copy_text(Absolute, &path, root).as_deref(), path.to_str());
    assert_eq!(
        copy_text(Relative, &path, root).as_deref(),
        relative.to_str()
    );
    assert_eq!(
        copy_text(Directory, &path, root).as_deref(),
        root.join("src").to_str()
    );
    assert!(copy_text(Relative, &relative, root).is_none());
}

#[cfg(windows)]
#[test]
fn copied_paths_use_the_same_drive_and_share_spelling_as_titles() {
    use super::actions::copy_text;
    use std::path::Path;
    let root = Path::new(r"\\?\C:\repo");
    let file = root.join(r"src\文件.rs");
    assert_eq!(
        copy_text(TabAction::Absolute, &file, root).as_deref(),
        Some(r"C:\repo\src\文件.rs")
    );
    let remote = Path::new(r"\\?\UNC\server\share\dir\file.rs");
    assert_eq!(
        copy_text(TabAction::Directory, remote, root).as_deref(),
        Some(r"\\server\share\dir")
    );
}

#[test]
fn all_enabled_mnemonics_select_the_intended_action() -> Result<()> {
    use TabAction::*;
    let mut tabs = VimMenu::editor_tabs(
        TabTarget {
            scope: 1,
            pane: 2,
            buffer: 3,
        },
        (1, 1),
        TabOptions {
            save: true,
            save_as: true,
            path: true,
            relative: true,
            reveal: true,
            system: true,
            columns: true,
            rows: true,
            destinations: vec![(4, "file".into())],
            left: true,
            right: true,
            saved: true,
            all: true,
            reopen: true,
            ..Default::default()
        },
    )
    .map_err(anyhow::Error::msg)?;
    for (letter, action) in [
        ('s', Save),
        ('a', SaveAs),
        ('n', Name),
        ('e', Reveal),
        ('f', System),
        ('i', Pin(true)),
        ('d', Close),
        ('o', Others),
        ('b', Left),
        ('r', Right),
        ('u', Saved),
        ('c', All),
        ('t', Reopen),
        ('g', Settings),
    ] {
        assert!(tabs.menu.select_mnemonic(letter), "{letter}");
        let id = &tabs.menu.selected().unwrap().id;
        assert_eq!(tabs.tabs.as_ref().unwrap().action(id), Some(action));
    }
    Ok(())
}

#[cfg(windows)]
#[test]
#[ignore = "opens an offscreen Windows workspace"]
fn native_editor_tab_menu_inputs_and_actions() -> Result<()> {
    use crate::grid::workspace::native_test;
    use gpui::{AppContext, KeyDownEvent, Keystroke, MouseButton, MouseDownEvent, px, size};
    use nanobug::plugins::session::Options;
    let temp = tempfile::tempdir()?;
    let root = temp.path().join("project");
    std::fs::create_dir(&root)?;
    let a = root.join("a.txt");
    let b = root.join("b.txt");
    std::fs::write(&a, "aaa")?;
    std::fs::write(&b, "bbb")?;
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
        |workspace| workspace.projects.active_mut().focus_pane(Focus::Editor),
        async move |handle, app| {
            let _temp = temp;
            app.update_window(handle.into(), |_, window, _| {
                window.resize(size(px(1550.), px(960.)))
            })?;
            app.background_executor()
                .timer(std::time::Duration::from_millis(80))
                .await;
            handle.update(app, |ws, window, cx| -> Result<()> {
                let key = |ws: &mut Workspace,
                           raw: &'static str,
                           window: &mut Window,
                           cx: &mut Context<Workspace>|
                 -> Result<()> {
                    ws.key_down(
                        &KeyDownEvent {
                            keystroke: Keystroke::parse(raw)?,
                            is_held: false,
                            prefer_character_input: false,
                        },
                        window,
                        cx,
                    );
                    Ok(())
                };
                let p = ws.projects.active_mut();
                p.open_editor_file(a, 0.)?;
                let first = target(p);
                p.open_editor_file(b, 0.)?;
                let second = target(p);
                ws.sync(window, cx);
                let hit = |ws: &Workspace| {
                    ws.vim_menu
                        .as_ref()
                        .and_then(|menu| menu.tabs.as_ref())
                        .map(|t| t.target)
                };
                for raw in ["space", "b", "m"] {
                    key(ws, raw, window, cx)?;
                }
                ensure!(
                    hit(ws) == Some(second),
                    "leader did not open the active tab menu"
                );
                let pane = ws.active_editor_area();
                let active = ws.projects.active().editor
                    .header(pane, &ws.spacing, ws.layout.visible_cols)
                    .tab_anchor(second.buffer);
                let menu = ws.vim_menu_area().unwrap();
                ensure!(
                    active == Some((menu.x, menu.y)),
                    "keyboard menu must align below the active tab"
                );
                key(ws, "p", window, cx)?;
                ensure!(
                    ws.vim_menu.as_ref().unwrap().menu.selected().unwrap().id
                        == "tab_menu.absolute"
                );
                key(ws, "escape", window, cx)?;
                ensure!(hit(ws) == Some(second));
                key(ws, "escape", window, cx)?;
                ensure!(hit(ws).is_none());
                let area = ws.active_editor_area();
                let header =
                    ws.projects
                        .active()
                        .editor
                        .header(area, &ws.spacing, ws.layout.visible_cols);
                let (x, y) = header.tab_anchor(first.buffer).unwrap();
                ws.right_mouse_down(
                    &MouseDownEvent {
                        button: MouseButton::Right,
                        position: ws.metrics.at(x as f32 + 1., y as f32 - 0.5),
                        click_count: 1,
                        ..Default::default()
                    },
                    window,
                    cx,
                );
                ensure!(
                    hit(ws) == Some(first),
                    "right click did not select the background tab"
                );
                ensure!(target(ws.projects.active()) == second);
                let popup = ws.vim_menu_area().unwrap();
                ensure!(
                    (popup.x, popup.y) == (x, y),
                    "menu must align below the clicked tab"
                );
                key(ws, "i", window, cx)?;
                ensure!(ws.projects.active().editor.buffers()[0].pinned());
                ensure!(target(ws.projects.active()) == second);
                key(ws, "shift-f10", window, cx)?;
                ensure!(hit(ws) == Some(second), "Shift+F10 failed");
                key(ws, "c", window, cx)?;
                ensure!(
                    target(ws.projects.active()) == first,
                    "batch close removed pinned file"
                );
                key(ws, "menu", window, cx)?;
                ensure!(hit(ws) == Some(first), "menu key failed");
                key(ws, "t", window, cx)?;
                ensure!(
                    ws.projects.active().editor.vim().doc.text == "bbb",
                    "reopen failed"
                );
                for raw in ["menu", "v", "d"] {
                    key(ws, raw, window, cx)?;
                }
                ensure!(ws.projects.active().split_count() == 2, "split failed");
                for raw in ["menu", "m", "1"] {
                    key(ws, raw, window, cx)?;
                }
                ensure!(
                    ws.projects.active().split_count() == 1
                        && ws.projects.active().editor.buffers().len() == 2,
                    "move into existing view failed"
                );
                let reopened = target(ws.projects.active());
                let old = ws.projects.active().root.join("b.txt");
                let renamed = ws.projects.active().root.join("renamed.txt");
                ws.projects.active_mut().editor.edit(|vim, register| {
                    vim.text("i!", register);
                    vim.key("Escape", register)
                });
                for raw in ["menu", "c"] {
                    key(ws, raw, window, cx)?;
                }
                ensure!(
                    ws.editor_close.is_some(),
                    "missing unsaved file confirmation"
                );
                key(ws, "escape", window, cx)?;
                ensure!(
                    ws.editor_close.is_none() && ws.projects.active().editor.vim().doc.modified()
                );
                ensure!(
                    ws.projects.active().closed_tabs.is_empty(),
                    "cancel entered close history"
                );
                ensure!(
                    ws.save_tab(reopened, Some(ws.projects.active().root.join("a.txt")))
                        .is_err()
                );
                for raw in ["menu", "s"] {
                    key(ws, raw, window, cx)?;
                }
                ensure!(std::fs::read_to_string(&old)? == "!bbb");
                ws.save_tab(reopened, Some(renamed.clone()))?;
                ensure!(std::fs::read_to_string(&renamed)? == "!bbb");
                ensure!(ws.projects.active().editor.vim().doc.path.as_ref() == Some(&renamed));
                for raw in ["menu", "e"] {
                    key(ws, raw, window, cx)?;
                }
                ensure!(ws.projects.active().focus == Focus::Manager);
                ws.projects.active_mut().focus_pane(Focus::Editor);
                for raw in ["menu", "g"] {
                    key(ws, raw, window, cx)?;
                }
                ensure!(
                    ws.settings
                        .as_ref()
                        .is_some_and(|s| s.selected_page_id() == "core.appearance.editor_tabs"),
                    "settings deep link failed"
                );
                Ok(())
            })?
        },
    )
}
