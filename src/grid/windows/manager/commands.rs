//! Filesystem actions and feedback owned by the file-manager window.

use super::{ManagerWindow, PathChange};
use nanobug::{i18n, shortcuts::manager as cmd};
use std::path::{Path, PathBuf};

impl ManagerWindow {
    /// Allow the workspace to protect other open projects from a pending move.
    pub(in crate::grid) fn cut_paths(&self) -> &[PathBuf] {
        self.transfers.cut_paths()
    }

    /// Apply paste/undo/redo from `key` within `project`, protecting unsaved `dirty` paths.
    /// A menu paste keeps its captured destination even if the tree was refreshed.
    pub(in crate::grid) fn transfer(
        &mut self,
        key: &str,
        project: &Path,
        dirty: &[PathBuf],
        directory: Option<PathBuf>,
    ) -> (Vec<PathChange>, String, crate::grid::render::MessageLevel) {
        use crate::grid::render::MessageLevel;
        let directory = directory.unwrap_or_else(|| self.tree.directory().to_owned());
        let mut level = MessageLevel::Info;
        let result = if key == cmd::PASTE {
            self.transfers.paste(project, &directory, dirty)
        } else {
            self.transfers.replay(key == cmd::REDO, dirty)
        };
        let mut changes_applied = Vec::new();
        let mut message: String = match result {
            Ok(changes) => {
                changes_applied = changes;
                if key == cmd::PASTE && directory != project {
                    self.tree.expanded.insert(directory);
                }
                i18n::text(match key {
                    cmd::PASTE => "manager.pasted",
                    cmd::UNDO => "manager.paste_undone",
                    _ => "manager.paste_redone",
                })
                .into()
            }
            Err(error) => {
                level = MessageLevel::Error;
                format!("{error:#}")
            }
        };
        if let Err(error) = self.refresh() {
            level = MessageLevel::Error;
            message.push_str(" · ");
            message.push_str(&i18n::format(
                "manager.refresh_failed",
                &[("error", &format_args!("{error:#}"))],
            ));
        }
        if let Some(warning) = self.transfers.take_history_warning() {
            if level == MessageLevel::Info {
                level = MessageLevel::Warning;
            }
            message.push_str(" · ");
            message.push_str(&warning);
        }
        (changes_applied, message, level)
    }
}
