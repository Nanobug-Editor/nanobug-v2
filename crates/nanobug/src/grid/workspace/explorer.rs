//! Route Explorer commands and reconcile open buffers after filesystem transfers.

mod commands;
mod destinations;
mod filter;
pub(super) use commands::{default_bindings, register_commands};
pub(super) mod dialog;
mod menu;
#[cfg(all(test, windows))]
mod tests;

use super::{Workspace, file_operations::guard_move};
use crate::grid::{
    render::MessageLevel,
    windows::manager::{ManagerWindow, Transfer},
};
use gpui::{Context, Window};
use std::path::PathBuf;

impl Workspace {
    /// Apply a manager transfer, guarding and updating buffers across all projects.
    pub(super) fn transfer(
        &mut self,
        action: Transfer,
        directory: Option<PathBuf>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let dirty_paths = self.projects.dirty_paths().collect::<Vec<_>>();
        let roots = self.file_operation_roots();
        let active = self.projects.active_mut();
        let scope = active.plugin_scope;
        let Some(manager) = &mut active.manager else {
            return false;
        };
        if action == Transfer::Paste
            && let Err(error) = manager
                .cut_paths()
                .iter()
                .try_for_each(|path| guard_move(path, &roots))
        {
            self.manager_notice(scope, MessageLevel::Error, error.to_string(), window, cx);
            return false;
        }
        let (changes, message, level) =
            manager.transfer(action, &active.root, &dirty_paths, directory);
        if !changes.is_empty() {
            self.projects.apply_path_changes(&changes);
            self.last_cursor_space = None;
        }
        self.manager_notice(scope, level, message, window, cx);
        level != MessageLevel::Error
    }
}
