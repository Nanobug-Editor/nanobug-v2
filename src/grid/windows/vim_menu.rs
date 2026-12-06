//! Adapt existing Vim definitions to the shared cascading-menu component.

use crate::{grid::render::Metrics, ui::components::grid_menu::GridMenu};
use gpui::{App, Task};
use nanobug::{
    i18n,
    vim::{MenuEntry, Register, Vim},
};
use nanobug_ui_model::menu::{
    MAX_MENU_DEPTH, MAX_MENU_ITEMS, MenuEntry as Item, MenuKind, MenuLevel, MenuTree,
};
use std::collections::BTreeMap;

/// A menu instance bound to its original Vim document and mode-specific action paths.
pub(in crate::grid) struct VimMenu {
    pub(in crate::grid) opening: u64,
    pub(in crate::grid) menu: GridMenu,
    /// At most one pending hover callback; replacing or dropping the menu cancels it.
    pub(in crate::grid) hover_task: Option<Task<()>>,
    entries: BTreeMap<String, MenuEntry>,
}

impl VimMenu {
    /// Resolve the bounded hierarchy once; navigation afterwards stays inside the host.
    pub(in crate::grid) fn new(
        vim: &Vim,
        register: &Register,
        path: Vec<String>,
        anchor: (usize, usize),
    ) -> Result<Self, String> {
        let root = serde_json::to_string(&path).expect("Vim menu path");
        let mut tree = MenuTree {
            root,
            levels: BTreeMap::new(),
        };
        let mut entries = BTreeMap::new();
        Self::collect(vim, register, path, 1, &mut tree, &mut entries)?;
        Ok(Self {
            opening: vim.doc.opening,
            hover_task: None,
            menu: GridMenu::new(tree, anchor, i18n::text("vim_menu.hint").into())?,
            entries,
        })
    }

    /// Preserve Vim's parsing, modes, separators, accelerators and canonical command paths.
    fn collect(
        vim: &Vim,
        register: &Register,
        path: Vec<String>,
        depth: usize,
        tree: &mut MenuTree,
        entries: &mut BTreeMap<String, MenuEntry>,
    ) -> Result<(), String> {
        if depth > MAX_MENU_DEPTH {
            return Err("Vim menu exceeds the menu depth budget".into());
        }
        let key = serde_json::to_string(&path).expect("Vim menu path");
        let mut items = Vec::new();
        for entry in vim.menu_entries(register, &path) {
            if entries.len() >= MAX_MENU_ITEMS {
                return Err("Vim menu exceeds the menu item budget".into());
            }
            let id = serde_json::to_string(&entry.path).expect("Vim menu item path");
            let kind = if entry.separator {
                MenuKind::Separator
            } else if entry.submenu {
                Self::collect(vim, register, entry.path.clone(), depth + 1, tree, entries)?;
                MenuKind::Submenu { menu: id.clone() }
            } else {
                MenuKind::Action {
                    action: id.clone(),
                    argument: serde_json::Value::Null,
                }
            };
            items.push(Item {
                id: id.clone(),
                label: entry.label.clone(),
                kind,
                enabled: entry.enabled,
                disabled_reason: None,
                icon: None,
                shortcut: entry.accelerator.clone(),
                mnemonic: entry.mnemonic,
                tooltip: entry.tooltip.clone(),
            });
            entries.insert(id, entry);
        }
        let title = if path.is_empty() {
            i18n::text("vim_menu.title").into()
        } else {
            path.join(" › ")
        };
        tree.levels.insert(key, MenuLevel { title, items });
        Ok(())
    }

    /// Resolve the component's stable identity back to the original Vim action.
    pub(in crate::grid) fn selected(&self) -> Option<&MenuEntry> {
        self.entries.get(&self.menu.selected()?.id)
    }

    pub(in crate::grid) fn scrolling(&self) -> bool {
        self.menu.scrolling()
    }

    pub(in crate::grid) fn set_appearance(&self, metrics: Metrics, cx: &mut App) {
        self.menu.set_appearance(metrics, cx);
    }
}
