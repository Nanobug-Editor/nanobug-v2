//! Coordinate durable revisions and the built-in history window with live editor buffers.

mod actions;
mod recording;
#[cfg(all(test, windows))] mod tests;

use super::Workspace;
use crate::grid::windows::{file_history::HistoryWindow, native_panel::NativePanel};
use nanobug::file_history::HistoryStore;
use std::{collections::HashMap, path::PathBuf, sync::Arc};

/// Application-owned local history, separate from plugin instances and crash recovery drafts.
pub(super) struct State {
    /// Current full-workspace history browser, absent in the ordinary editor.
    pub(super) window: Option<HistoryWindow>,
    /// Shared store; document and background writers synchronize through its public operations.
    pub(super) store: Option<Arc<HistoryStore>>,
    /// Last observed loaded buffer revisions, avoiding redundant checkpoint encoding.
    recorded: HashMap<u64, (u64, u64, Option<PathBuf>)>,
    /// Latest storage failure, reported through the normal passive window notification.
    error: Option<String>,
    /// Startup failures are shown once even when no store could be opened.
    unavailable_reported: bool,
}

impl State {
    /// Open the portable history root only for nonisolated production workspaces.
    pub(super) fn new(enabled: bool) -> Self {
        let (store, error) = if enabled {
            match nanobug::app_data::file_history_directory().and_then(HistoryStore::open) {
                Ok(store) => (Some(Arc::new(store)), None),
                Err(error) => (None, Some(format!("{error:#}"))),
            }
        } else { (None, None) };
        Self { window: None, store, recorded: HashMap::new(), error, unavailable_reported: false }
    }
}

impl Workspace {
    /// Select the active built-in or plugin native surface without transferring ownership.
    pub(super) fn native_overlay(&self) -> Option<&NativePanel> {
        if let Some(conflict) = &self.file_changes.conflict { Some(&conflict.window.panel) }
        else if let Some(history) = &self.file_history.window { Some(&history.panel) }
        else { self.plugins.surface.native() }
    }

    /// Mutably access the active native surface for its own input and rendering operations.
    pub(super) fn native_overlay_mut(&mut self) -> Option<&mut NativePanel> {
        if let Some(conflict) = &mut self.file_changes.conflict { Some(&mut conflict.window.panel) }
        else if let Some(history) = &mut self.file_history.window { Some(&mut history.panel) }
        else { self.plugins.surface.native_mut() }
    }

    /// Built-in history owns input until it closes; plugin input retains its existing focus flag.
    pub(super) fn native_overlay_focused(&self) -> bool {
        self.builtin_native_open() || self.plugins.surface.focused
    }

    /// Application-owned native windows retain input independently from plugin surface focus.
    pub(super) fn builtin_native_open(&self) -> bool {
        self.file_changes.conflict.is_some() || self.file_history.window.is_some()
    }
}
