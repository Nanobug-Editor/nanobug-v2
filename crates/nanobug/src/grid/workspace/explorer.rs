//! Route Explorer commands and reconcile open buffers after filesystem transfers.

mod dialog;
mod menu;
#[cfg(all(test, windows))]
mod tests;

use super::{Workspace, file_operations::guard_move, keyboard::PendingPrefix};
use crate::grid::{
    render::MessageLevel,
    windows::manager::{ManagerCommand, ManagerWindow},
};
use gpui::{Context, Window};
use nanobug::{animation::scroll::ScrollInput, shortcuts::manager as cmd};
use std::path::PathBuf;

impl Workspace {
    /// Apply manager transfer `key`, guarding and updating buffers across all projects.
    fn transfer(
        &mut self,
        key: &str,
        directory: Option<PathBuf>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let dirty_paths = self.projects.dirty_paths().collect::<Vec<_>>();
        let roots = self.file_operation_roots();
        let active = self.projects.active_mut();
        let scope = active.plugin_scope;
        let Some(manager) = &mut active.manager else {
            return;
        };
        if key == cmd::PASTE
            && let Err(error) = manager
                .cut_paths()
                .iter()
                .try_for_each(|path| guard_move(path, &roots))
        {
            self.manager_notice(scope, MessageLevel::Error, error.to_string(), window, cx);
            return;
        }
        let (changes, message, level) =
            manager.transfer(key, &active.root, &dirty_paths, directory);
        if !changes.is_empty() {
            self.projects.apply_path_changes(&changes);
            self.last_cursor_space = None;
        }
        self.manager_notice(scope, level, message, window, cx);
    }

    /// Interpret a manager `key` after a possible `prefix`, returning its viewport intent.
    /// `window` and `cx` apply file-open effects; prefixes wait for explicit continuation or cancellation.
    pub(super) fn manager_key(
        &mut self,
        key: &str,
        prefix: Option<char>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<ScrollInput> {
        let height = ManagerWindow::body(self.layout.tree).h;
        if prefix == cmd::POSITION.chars().next() {
            let inset = match key {
                cmd::TOP_KEY => Some(0),
                cmd::POSITION => Some(height.saturating_sub(1) / 2),
                cmd::BOTTOM_KEY => Some(height.saturating_sub(1)),
                _ => None,
            };
            if let Some(inset) = inset {
                return Some(ScrollInput::Position(
                    self.projects
                        .active()
                        .manager
                        .as_ref()?
                        .tree()
                        .selected
                        .saturating_sub(inset),
                ));
            }
        }
        let (scroll, command) = self
            .projects
            .active_mut()
            .manager
            .as_mut()?
            .key(key, prefix)?;
        match command {
            ManagerCommand::None => {}
            ManagerCommand::Menu => self.open_manager_menu(None, window, cx),
            ManagerCommand::Open(path) => self.open(path, window, cx),
            ManagerCommand::Status(message) => self.set_status(message),
            ManagerCommand::Transfer(key) => self.transfer(key, None, window, cx),
            ManagerCommand::Prefix(prefix) => {
                self.prefix = Some(PendingPrefix::Manager(prefix));
            }
        }
        Some(scroll)
    }
}
