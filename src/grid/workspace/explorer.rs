//! Route Explorer commands and reconcile open buffers after filesystem transfers.

use crate::grid::windows::manager::ManagerWindow;

use super::{Workspace, keyboard::PendingPrefix};
use crate::grid::windows::manager::ManagerCommand;
use gpui::{Context, Window};
use nanobug::animation::scroll::ScrollInput;

impl Workspace {
    /// Apply manager transfer `key`, guarding and updating buffers across all projects.
    pub(super) fn transfer(&mut self, key: &str) {
        let dirty_paths = self.projects.dirty_paths().collect::<Vec<_>>();
        let active = self.projects.active_mut();
        let Some(manager) = &mut active.manager else {
            return;
        };
        let (changes, message) = manager.transfer(key, &active.root, &dirty_paths);
        if !changes.is_empty() {
            self.projects.apply_path_changes(&changes);
            self.last_cursor_space = None;
        }
        self.projects.active_mut().status = message;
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
        if prefix == Some('z') {
            let inset = match key {
                "t" => Some(0),
                "z" => Some(height.saturating_sub(1) / 2),
                "b" => Some(height.saturating_sub(1)),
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
            ManagerCommand::Open(path) => self.open(path, window, cx),
            ManagerCommand::Status(message) => self.set_status(message),
            ManagerCommand::Transfer(key) => self.transfer(key),
            ManagerCommand::Prefix(prefix) => {
                self.prefix = Some(PendingPrefix::Manager(prefix));
            }
        }
        Some(scroll)
    }
}
