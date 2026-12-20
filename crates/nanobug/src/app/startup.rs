//! Filter explicit file preview requests before startup creates any editing tabs or panes.

use nanobug::filesystem::display_path;
use super::{Restart, RestartTab};
use crate::grid::WorkspaceTabs;
use nanobug::{document::is_preview_path, plugins::session::Options};
use std::path::{Path, PathBuf};

/// Open allowed `paths` or `restart` tabs with the chosen Session policy and plugin `options`.
/// Return workspace tabs, an eligible restart command, and rejected paths awaiting UI warnings.
pub(crate) fn prepare(
    paths: Vec<PathBuf>,
    restart: Option<Restart>,
    restore_sessions: bool,
    options: &Options,
) -> (WorkspaceTabs, Option<String>, Vec<PathBuf>) {
    if options.enabled
        && let Ok(installed) = options.clone().store().and_then(|store| store.list())
    {
        nanobug::plugins::preview::bind_extensions(&installed);
    } else {
        nanobug::plugins::preview::bind_extensions(&[]);
    }
    let mut blocked = Vec::new();
    let allowed = |path: &Path, blocked: &mut Vec<PathBuf>| {
        if !is_preview_path(path) || path.is_dir() {
            return true;
        }
        let supported = options.can_preview_file(path).unwrap_or_else(|error| {
            eprintln!("{}: {error:#}", display_path(path));
            false
        });
        if !supported {
            blocked.push(path.to_owned());
        }
        supported
    };
    if let Some(mut restart) = restart {
        let old_selected = restart.selected;
        let mut selected = None;
        let mut tabs = Vec::new();
        for (index, tab) in restart.tabs.into_iter().enumerate() {
            if let RestartTab::File(path) = &tab
                && !allowed(path, &mut blocked)
            {
                continue;
            }
            if index == old_selected {
                selected = Some(tabs.len());
            }
            tabs.push(tab);
        }
        restart.tabs = tabs;
        // A removed target must not send its startup Ex command to another surviving tab.
        restart.selected = selected.unwrap_or(usize::MAX);
        let (tabs, command) = WorkspaceTabs::restore_restart(restart, restore_sessions);
        (tabs, command, blocked)
    } else {
        let paths = paths
            .into_iter()
            .filter(|path| allowed(path, &mut blocked))
            .collect();
        (
            WorkspaceTabs::with_project_sessions(paths, restore_sessions),
            None,
            blocked,
        )
    }
}
