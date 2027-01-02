//! Shortcut-help window state and its retained backdrop.

mod catalog;
mod input;
mod list;
mod view;

pub(in crate::grid) use input::{HELP_KEYS, HelpAction, HelpCommand, Move};
pub(in crate::grid) use list::Scope;

use crate::{
    grid::render::{Metrics, Panel},
    ui::ime::Composition,
};
use gpui::{App, AppContext, Entity};
use list::HelpList;

/// Active bindings shared by the shortcut footer and filter buttons.
#[derive(Default)]
pub(in crate::grid) struct HelpKeys {
    pub(in crate::grid) close: Option<String>,
    pub(in crate::grid) filter: Option<String>,
    pub(in crate::grid) clear: Option<String>,
    pub(in crate::grid) movement: [Option<String>; 2],
    pub(in crate::grid) tabs: [Option<String>; 2],
    pub(in crate::grid) buttons: [Option<String>; 2],
    pub(in crate::grid) backspace: Option<String>,
}

/// Help owns its modal list and retained panels.
pub(in crate::grid) struct HelpWindow {
    /// One browsing session; absent while the popup is closed.
    pub(in crate::grid) list: Option<HelpList>,
    /// Retained frame for the border and title.
    pub(in crate::grid) panel: Entity<Panel>,
    /// Clipped rows that move independently of the border.
    pub(in crate::grid) body: Entity<Panel>,
    /// Fixed shortcut hints above the bottom border.
    pub(in crate::grid) footer: Entity<Panel>,
    /// Search prompt and buttons, drawn only during filtering.
    pub(in crate::grid) search: Entity<Panel>,
    /// Native preedit for the filter prompt.
    pub(in crate::grid) composition: Composition,
    pub(in crate::grid) keys: HelpKeys,
    owner: Option<nanobug::shortcuts::bindings::Context>,
}

impl HelpWindow {
    /// Create a closed help window with shared `metrics` in the native application `cx`.
    pub(in crate::grid) fn new(metrics: Metrics, cx: &mut App) -> Self {
        Self {
            list: None,
            panel: cx.new(|_| Panel::new(metrics)),
            body: cx.new(|_| Panel::new(metrics)),
            footer: cx.new(|_| Panel::new(metrics)),
            search: cx.new(|_| Panel::new(metrics)),
            composition: Composition::default(),
            keys: HelpKeys::default(),
            owner: None,
        }
    }

    /// Start help for `manager` or show the editor shortcuts.
    /// `manager_available` controls the Explorer entries in the global list.
    pub(in crate::grid) fn open(&mut self, manager: bool, manager_available: bool) {
        self.list = Some(HelpList::new(manager, manager_available));
    }

    /// Show picker help for `text_preview` and `choosing_file`.
    /// `manager_available` controls the Explorer entries in global help.
    pub(in crate::grid) fn open_file_picker(
        &mut self,
        manager_available: bool,
        text_preview: bool,
        choosing_file: bool,
    ) {
        let title = if text_preview {
            "picker.preview_help_title"
        } else {
            "picker.help_title"
        };
        self.list = Some(HelpList::for_window(
            catalog::files(text_preview, choosing_file),
            title,
            manager_available,
        ));
    }

    pub(in crate::grid) fn owner(&self) -> Option<&nanobug::shortcuts::bindings::Context> {
        self.owner.as_ref().filter(|_| self.is_open())
    }

    /// Attach the workspace command registries without depending on workspace state.
    pub(in crate::grid) fn add_commands(
        &mut self,
        owner: nanobug::shortcuts::bindings::Context,
        replaced: &std::collections::HashSet<nanobug::shortcuts::bindings::Sequence>,
        vim: Vec<(String, String)>,
        editor: Vec<(String, String)>,
        global: Vec<(String, String)>,
    ) {
        if let Some(list) = &mut self.list {
            list.replace_commands(owner.vim, replaced, vim, editor, global);
            self.owner = Some(owner);
        }
    }

    /// Discard the browsing session and its transient text.
    pub(in crate::grid) fn close(&mut self) {
        self.list = None;
        self.owner = None;
        self.composition.clear();
    }

    /// Whether the popup currently owns the workspace's input.
    pub(in crate::grid) fn is_open(&self) -> bool {
        self.list.is_some()
    }

    /// Whether the popup's filter prompt currently accepts native text.
    pub(in crate::grid) fn is_filtering(&self) -> bool {
        self.list.as_ref().is_some_and(HelpList::is_filtering)
    }
}

#[cfg(test)]
mod tests;
