//! Capture Explorer context once, then dispatch keyboard and mouse choices identically.

use super::{ManagerWindow, Workspace};
use crate::grid::{
    render::MessageLevel,
    windows::{
        manager::{FileRequest, ManagerAction, ManagerDialog},
        vim_menu::VimMenu,
    },
    workspace::{layout::Focus, projects::SplitDocument},
};
use gpui::{ClipboardItem, Context, MouseDownEvent, Window};
use nanobug::{i18n, shortcuts::manager as cmd};

impl Workspace {
    pub(in crate::grid::workspace) fn open_manager_menu(
        &mut self,
        click: Option<&MouseDownEvent>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.modal_open() {
            return;
        }
        let area = self.layout.tree;
        let body = ManagerWindow::body(area);
        let Some(project) = self.projects.active_project_mut() else {
            return;
        };
        let Some(manager) = &mut project.manager else {
            return;
        };
        manager.clear_count();
        manager.clear_click();
        let (anchor, blank) = if let Some(event) = click {
            // Hit the published rows, including pinned ancestors, without arming a double-click.
            let hit = manager.press(
                &MouseDownEvent {
                    click_count: 0,
                    ..event.clone()
                },
                area,
                self.metrics,
                None,
                self.scroll_epoch.elapsed().as_secs_f64(),
            );
            if hit.is_some() {
                manager.prepare_context_click();
            }
            (self.metrics.cell(event.position), hit.is_none())
        } else {
            let selected = manager.tree().selected;
            let row = manager.viewport(area).row_y(selected).unwrap_or_default();
            (
                (body.x + 2, body.y + row.max(0.).floor() as usize + 1),
                false,
            )
        };
        let (target, items) = manager.context_menu(project.plugin_scope, blank);
        project.focus_pane(Focus::Manager);
        project.editor.stop_drag();
        self.prefix = None;
        self.dismiss_completion(cx);
        self.dismiss_definition_hover(cx);
        self.dismiss_sequence_hint(cx);
        self.activate_input_mappings();
        let commands = if blank {
            Vec::new()
        } else {
            self.plugin_context_commands()
        };
        match VimMenu::explorer(target, items, anchor, commands) {
            Ok(menu) => self.vim_menu = Some(menu),
            Err(error) => self.warn_file_change(error, window, cx),
        }
        self.sync(window, cx);
    }

    pub(in crate::grid::workspace) fn activate_manager_action(
        &mut self,
        action: ManagerAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use ManagerAction::*;
        let Some(target) = self.vim_menu.take().and_then(|menu| menu.manager) else {
            return;
        };
        let scope = target.scope;
        let Some(project) = self
            .projects
            .active_project()
            .filter(|project| project.plugin_scope == scope && project.manager.is_some())
        else {
            self.sync(window, cx);
            return;
        };
        let root = project.root.clone();
        // Splits and PTYs measure the visible editor before they create their contents.
        let reveal_editor = project.hidden_pane == Some(Focus::Editor)
            && matches!(action, Right | Below | Terminal);
        if reveal_editor {
            self.projects.active_mut().hidden_pane = None;
            self.update_layout(window, cx);
        }
        let paths = target.paths;
        let directory = target.directory;
        let mut notice = None;
        match action {
            Open if target.folder => {
                let manager = self.projects.active_mut().manager.as_mut().unwrap();
                if manager.select_path(&paths[0]) {
                    manager.key(cmd::OPEN, None);
                }
            }
            Open => self.open(paths[0].clone(), window, cx),
            Right | Below => self.open_editor_split_at(
                action == Below,
                false,
                SplitDocument::File(paths[0].clone(), None),
                None,
                window,
                cx,
            ),
            Cut | Copy => {
                let manager = self.projects.active_mut().manager.as_mut().unwrap();
                notice = Some(manager.capture_paths(paths, action == Cut));
            }
            Paste => self.transfer(cmd::PASTE, Some(directory), window, cx),
            NewFile | NewFolder | Rename | Trash => {
                let request = match action {
                    NewFile => FileRequest::NewFile,
                    NewFolder => FileRequest::NewFolder,
                    Rename => FileRequest::Rename(paths[0].clone(), target.folder),
                    Trash => FileRequest::trash(paths),
                    _ => unreachable!(),
                };
                self.manager_dialog = Some(ManagerDialog::new(scope, directory, request));
            }
            Absolute | Relative => {
                let text = paths
                    .iter()
                    .map(|path| {
                        let path = if action == Relative {
                            path.strip_prefix(&root).unwrap_or(path)
                        } else {
                            path
                        };
                        if path.as_os_str().is_empty() {
                            ".".into()
                        } else {
                            crate::ui::components::grid_file_row::display_path(path)
                        }
                    })
                    .collect::<Vec<_>>()
                    .join("\n");
                cx.write_to_clipboard(ClipboardItem::new_string(text));
                notice = Some(Ok(i18n::format(
                    "manager_menu.copied_paths",
                    &[("count", &paths.len())],
                )));
            }
            Reveal => cx.reveal_path(&paths[0]),
            Terminal => self.open_terminal_in(directory, None, window, cx),
            Refresh => {
                let manager = self.projects.active_mut().manager.as_mut().unwrap();
                notice = Some(
                    manager
                        .refresh()
                        .map(|()| i18n::text("workspace.project_refreshed").into()),
                );
            }
        }
        if reveal_editor
            && let Some(project) = self.projects.active_project_mut()
            && project.plugin_scope == scope
            && project.focus == Focus::Manager
        {
            project.hidden_pane = Some(Focus::Editor);
        }
        if let Some(result) = notice {
            let (level, text) = match result {
                Ok(text) => (MessageLevel::Info, text),
                Err(error) => (MessageLevel::Error, format!("{error:#}")),
            };
            self.manager_notice(scope, level, text, window, cx);
        }
        self.sync(window, cx);
    }
}
