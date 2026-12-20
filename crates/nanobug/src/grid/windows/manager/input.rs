//! File-manager keyboard navigation and commands returned to the workspace.

use super::{ManagerWindow, TransferKind};
use nanobug::shortcuts::manager as cmd;
use nanobug::{animation::scroll::ScrollInput, i18n};
use std::path::PathBuf;

/// Effects that require cross-window coordination or delayed prefix handling.
pub(in crate::grid) enum ManagerCommand {
    /// The manager changed only its own navigation state.
    None,
    /// Open a file in the editing window.
    Open(PathBuf),
    /// Open the shared context menu beside the selected tree row.
    Menu,
    /// Replace the shared operation-feedback message.
    Status(String),
    /// Paste, undo or redo, reconciled against unsaved editor buffers.
    Transfer(&'static str),
    /// Await the second key without a timeout or filesystem side effect.
    Prefix(char),
}

#[cfg(test)]
mod tests {
    use super::*;

    /// All fold keys reset descendants durably without affecting sibling trees or transfer marks.
    #[test]
    fn collapse_commands_reset_descendants_and_persist() -> anyhow::Result<()> {
        let project = tempfile::tempdir()?;
        let root = project.path();
        let parent = root.join("parent");
        let child = parent.join("child");
        let deep = child.join("deep");
        let leaf = deep.join("file.rs");
        let sibling = root.join("parent-other/nested/file.rs");
        std::fs::create_dir_all(&deep)?;
        std::fs::create_dir(parent.join("closed"))?;
        std::fs::create_dir_all(sibling.parent().unwrap())?;
        for path in [&leaf, &sibling, &parent.join("direct.txt")] {
            std::fs::write(path, "")?;
        }

        for (key, selected) in [
            ("h", "parent"),
            ("left", "parent"),
            ("l", "parent"),
            ("enter", "parent"),
            ("h", "parent/direct.txt"),
            ("left", "parent/closed"),
        ] {
            let mut manager = ManagerWindow::new(root.into());
            assert!(manager.reveal_path(&leaf)?);
            manager.key("s", None);
            assert!(manager.reveal_path(&sibling)?);
            assert!(manager.select_path(&root.join(selected)));
            manager.key(key, None);
            assert_eq!(manager.tree.entries[manager.tree.selected].path, parent);
            assert!(!manager.select_path(&child));
            assert!(
                manager
                    .tree
                    .entries
                    .iter()
                    .any(|entry| entry.path == sibling)
            );

            let saved = serde_json::to_value(manager.project_snapshot())?;
            let mut reopened = ManagerWindow::new(root.into());
            reopened.restore_project_snapshot(serde_json::from_value(saved)?);
            assert_eq!(reopened.tree.entries[reopened.tree.selected].path, parent);
            reopened.key("right", None);
            assert!(reopened.select_path(&child));
            assert!(
                !reopened.select_path(&deep),
                "{key} on {selected} retained child expansion"
            );
            reopened.key("right", None);
            assert!(reopened.select_path(&deep));
            assert!(
                !reopened.select_path(&leaf),
                "{key} on {selected} retained deeper expansion"
            );
            reopened.key("right", None);
            assert!(reopened.select_path(&leaf));
            assert!(reopened.tree.marked.contains(&leaf));
            assert!(
                reopened
                    .tree
                    .entries
                    .iter()
                    .any(|entry| entry.path == sibling)
            );
        }
        Ok(())
    }
}

impl ManagerWindow {
    /// Interpret `key` after `prefix`, updating local state and returning scroll and host effects.
    pub(in crate::grid) fn key(
        &mut self,
        key: &str,
        prefix: Option<char>,
    ) -> Option<(ScrollInput, ManagerCommand)> {
        if let [digit @ b'0'..=b'9'] = key.as_bytes() {
            self.count = (self.count * 10 + usize::from(*digit - b'0')).min(9999);
            return Some((ScrollInput::Advance, ManagerCommand::None));
        }
        let count = std::mem::take(&mut self.count).max(1);
        let mut command = ManagerCommand::None;
        let mut scroll = ScrollInput::Reveal;
        match key {
            cmd::UP | cmd::ARROW_UP | cmd::DOWN | cmd::ARROW_DOWN => {
                let delta = if matches!(key, cmd::UP | cmd::ARROW_UP) {
                    -(count as isize)
                } else {
                    count as isize
                };
                self.tree.selected = self
                    .tree
                    .visible
                    .offset(self.tree.selected, delta)
                    .unwrap_or(0);
            }
            cmd::HOME | cmd::GOTO if key == cmd::HOME || prefix == cmd::GOTO.chars().next() => {
                self.tree.selected = 0;
                scroll = ScrollInput::Position(0);
            }
            cmd::GOTO => command = ManagerCommand::Prefix(cmd::GOTO.chars().next().unwrap()),
            cmd::LAST | cmd::END => self.tree.selected = self.tree.entries.len().saturating_sub(1),
            cmd::COLLAPSE | cmd::LEFT => self.tree.branch(false),
            cmd::EXPAND => self.tree.branch(true),
            cmd::MENU => command = ManagerCommand::Menu,
            cmd::OPEN | cmd::ACCEPT => {
                if let Some(path) = self.tree.activate() {
                    command = ManagerCommand::Open(path);
                }
            }
            cmd::MARK => {
                command = ManagerCommand::Status(i18n::format(
                    "manager.marked",
                    &[("count", &self.tree.toggle_mark())],
                ));
            }
            cmd::CLEAR => {
                self.tree.marked.clear();
                command = ManagerCommand::Status(String::new());
            }
            cmd::COPY | cmd::CUT => {
                let kind = if key == cmd::COPY {
                    TransferKind::Copy
                } else {
                    TransferKind::Cut
                };
                command =
                    ManagerCommand::Status(match self.transfers.capture(&self.tree.marked, kind) {
                        Ok(count) => i18n::format(
                            match kind {
                                TransferKind::Copy => "manager.copied",
                                TransferKind::Cut => "manager.cut",
                            },
                            &[("count", &count)],
                        ),
                        Err(error) => error.to_string(),
                    });
            }
            cmd::PASTE => command = ManagerCommand::Transfer(cmd::PASTE),
            cmd::UNDO => command = ManagerCommand::Transfer(cmd::UNDO),
            cmd::REDO => command = ManagerCommand::Transfer(cmd::REDO),
            cmd::POSITION => {
                command = ManagerCommand::Prefix(cmd::POSITION.chars().next().unwrap())
            }
            _ if prefix == cmd::POSITION.chars().next() => {}
            _ => return None,
        }
        Some((scroll, command))
    }
}
