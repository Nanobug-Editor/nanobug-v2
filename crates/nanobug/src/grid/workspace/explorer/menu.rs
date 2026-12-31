//! Capture Explorer context once, then dispatch keyboard and mouse choices identically.

use super::{ManagerWindow, Workspace};
use crate::grid::{
    render::MessageLevel,
    windows::{
        manager::{ManagerAction, ManagerMenu},
        vim_menu::VimMenu,
    },
    workspace::layout::Focus,
};
use gpui::{Context, MouseDownEvent, Window};
use nanobug::commands::{Call, Source, Target};
use serde_json::{Value, json};

fn operation(action: ManagerAction, root: bool, single: bool) -> (&'static str, Value) {
    use ManagerAction::*;
    match action {
        Cut | Copy => (
            if action == Cut {
                "files.cut"
            } else {
                "files.copy"
            },
            json!({"current":single}),
        ),
        Paste => ("files.paste", json!({"root":root})),
        NewFile | NewFolder => (
            "files.create",
            json!({"folder":action==NewFolder,"root":root}),
        ),
        Rename => ("files.rename", json!({})),
        Trash => ("files.trash", json!({})),
        Absolute | Relative => (
            "file.copy_path",
            json!({"format":if action==Relative{"relative"}else{"absolute"}}),
        ),
        Reveal => ("file.reveal_system", json!({})),
        Filter => ("explorer.filter", json!({})),
        Refresh => ("explorer.refresh", json!({})),
        Right | Below => (
            if action == Right {
                "workspace.split_vertical"
            } else {
                "workspace.split_horizontal"
            },
            json!({"source":"explorer"}),
        ),
        Terminal => ("terminal.open_in", json!({"source":"explorer","root":root})),
    }
}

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
        self.finish_text_input(window, cx);
        let Some(project) = self
            .projects
            .active_project_mut()
            .filter(|p| p.manager.is_some())
        else {
            return;
        };
        project.focus_pane(Focus::Manager);
        let manager = project.manager.as_mut().unwrap();
        let (args, source) = if let Some(event) = click {
            // Hit published rows (including pinned ancestors) without arming a double-click.
            let hit = manager.press(
                &MouseDownEvent {
                    click_count: 0,
                    ..event.clone()
                },
                self.layout.tree,
                self.metrics,
                None,
                self.scroll_epoch.elapsed().as_secs_f64(),
            );
            let (x, y) = self.metrics.cell(event.position);
            let mut args = json!({"blank":hit.is_none(),"column":x,"line":y});
            if let Some(hit) = hit {
                args["row"] = json!(hit.row);
            }
            (args, Source::Pointer)
        } else {
            (json!({}), Source::Menu)
        };
        self.run_user_command("explorer.menu", args, Call::user(source), window, cx);
    }

    pub(super) fn show_manager_menu(
        &mut self,
        blank: bool,
        click: Option<(usize, usize)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.finish_text_input(window, cx);
        let area = self.layout.tree;
        let body = ManagerWindow::body(area);
        let project = self.projects.active_mut();
        let manager = project.manager.as_mut().unwrap();
        manager.clear_count();
        manager.clear_click();
        if click.is_some() && !blank {
            manager.prepare_context_click();
        }
        let anchor = click.unwrap_or_else(|| {
            let selected = manager.tree().selected;
            let row = manager.viewport(area).row_y(selected).unwrap_or_default();
            (body.x + 2, body.y + row.max(0.).floor() as usize + 1)
        });
        let (mut target, tree) = manager.context_menu(project.plugin_scope, blank);
        target.capture_identities();
        project.editor.stop_drag();
        self.dismiss_completion(cx);
        self.dismiss_definition_hover(cx);
        self.dismiss_sequence_hint(cx);
        self.activate_input_mappings();
        let commands = if blank {
            Vec::new()
        } else {
            self.plugin_context_commands()
        };
        match VimMenu::explorer(target, tree, anchor, commands) {
            Ok(mut menu) => {
                self.apply_menu_shortcuts(&mut menu);
                self.vim_menu = Some(menu);
            }
            Err(error) => self.warn_file_change(error, window, cx),
        }
        self.sync(window, cx);
    }

    pub(in crate::grid::workspace) fn explorer_menu_shortcuts(&self, menu: &mut VimMenu) {
        let Some(target) = &menu.manager else {
            return;
        };
        let single = self
            .projects
            .active_project()
            .and_then(|p| p.manager.as_ref())
            .is_some_and(|m| m.tree().marked.is_empty());
        let hints = self.command_hints();
        let mut context = self.shortcut_context();
        context.focus = "menu";
        context.modal = Some("menu");
        context
            .variables
            .set_host("explorer_menu", true)
            .expect("valid host variable");
        let menu_keys = self.command_hints_for(&context);
        menu.menu.update_shortcuts(|key| {
            let action = target.action(key)?;
            let (id, args) = operation(action, target.paths.is_empty(), single);
            if action == ManagerAction::Trash {
                menu_keys.primary_for(id, &args)
            } else {
                hints.primary_for(id, &args)
            }
        });
    }

    fn current_manager_target(&self, target: &ManagerMenu) -> bool {
        let Some(project) = self
            .projects
            .active_project()
            .filter(|p| p.plugin_scope == target.scope && p.focus == Focus::Manager)
        else {
            return false;
        };
        let Some(manager) = &project.manager else {
            return false;
        };
        let tree = manager.tree();
        if target.paths.is_empty() {
            return target.directory == tree.root;
        }
        let Some(entry) = tree.entries.get(tree.selected) else {
            return false;
        };
        target.folder == entry.directory
            && target.directory == tree.directory()
            && target.selected.as_ref() == Some(&entry.path)
            && if tree.marked.is_empty() {
                target.paths.as_slice() == std::slice::from_ref(&entry.path)
            } else {
                target.paths.len() == tree.marked.len()
                    && target.paths.iter().all(|path| tree.marked.contains(path))
            }
    }

    pub(in crate::grid::workspace) fn manager_delete_available(&self) -> bool {
        self.vim_menu
            .as_ref()
            .filter(|m| m.menu.root_active())
            .and_then(|m| m.manager.as_ref())
            .is_some_and(|target| {
                target.action("manager_menu.trash").is_some() && self.current_manager_target(target)
            })
    }

    pub(in crate::grid::workspace) fn activate_manager_action(
        &mut self,
        action: ManagerAction,
        call: Call,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(target) = self.vim_menu.take().and_then(|menu| menu.manager) else {
            return;
        };
        let scope = target.scope;
        if !self.current_manager_target(&target)
            || !target.identities_match()
            || !target.allows(action)
        {
            self.manager_notice(
                scope,
                MessageLevel::Warning,
                nanobug::i18n::text("picker.path_changed").into(),
                window,
                cx,
            );
            self.sync(window, cx);
            return;
        }
        let single = self
            .projects
            .active()
            .manager
            .as_ref()
            .unwrap()
            .tree()
            .marked
            .is_empty();
        let (id, args) = operation(action, target.paths.is_empty(), single);
        let call = call.with_target(Target {
            project: Some(scope),
            ..Target::default()
        });
        self.run_user_command(id, args, call, window, cx);
        self.sync(window, cx);
    }
}
