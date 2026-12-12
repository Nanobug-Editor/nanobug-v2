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

/// A declared plugin command bound to the project/file context captured when its menu opened.
#[derive(Clone)]
pub(in crate::grid) struct PluginCommand {
    pub key: nanobug::plugins::session::Key,
    pub id: String,
    pub title: String,
    pub argument: serde_json::Value,
}

/// A menu instance bound to its original Vim document and mode-specific action paths.
pub(in crate::grid) struct VimMenu {
    pub(in crate::grid) opening: u64,
    pub(in crate::grid) trust_scope: Option<u64>,
    pub(in crate::grid) menu: GridMenu,
    /// At most one pending hover callback; replacing or dropping the menu cancels it.
    pub(in crate::grid) hover_task: Option<Task<()>>,
    entries: BTreeMap<String, MenuEntry>,
    commands: BTreeMap<String, PluginCommand>,
}

impl VimMenu {
    /// A project tab has a host-only menu, independent of editor and plugin bindings.
    pub(in crate::grid) fn project(
        scope: u64,
        title: String,
        anchor: (usize, usize),
    ) -> Result<Self, String> {
        let (label, mnemonic) = crate::ui::components::grid_shortcut::GridShortcut::menu_parts(
            i18n::text("project_trust.menu"),
        );
        let root = String::from("project");
        let item = Item {
            id: "trust".into(),
            label,
            mnemonic,
            enabled: true,
            kind: MenuKind::Action {
                action: "trust".into(),
                argument: serde_json::Value::Null,
            },
            shortcut: Some(":trust".into()),
            disabled_reason: None,
            icon: None,
            tooltip: None,
        };
        let tree = MenuTree {
            levels: BTreeMap::from([(
                root.clone(),
                MenuLevel {
                    title,
                    items: vec![item],
                },
            )]),
            root,
        };
        Ok(Self {
            opening: 0,
            trust_scope: Some(scope),
            // The only row already shows its mnemonic and the equivalent Ex command.
            menu: GridMenu::new(tree, anchor, String::new())?,
            hover_task: None,
            entries: BTreeMap::new(),
            commands: BTreeMap::new(),
        })
    }

    /// Resolve the bounded hierarchy once; navigation afterwards stays inside the host.
    pub(in crate::grid) fn new(
        vim: &Vim,
        register: &Register,
        path: Vec<String>,
        anchor: (usize, usize),
    ) -> Result<Self, String> {
        Self::with_commands(vim,register,path,anchor,Vec::new(),true)
    }

    /// Extend the editor popup, or build an Explorer popup, using the same local menu renderer.
    pub(in crate::grid) fn with_commands(vim:&Vim,register:&Register,path:Vec<String>,anchor:(usize,usize),commands:Vec<PluginCommand>,include_vim:bool)->Result<Self,String> {
        let root = serde_json::to_string(&path).expect("Vim menu path");
        let mut tree = MenuTree {
            root,
            levels: BTreeMap::new(),
        };
        let mut entries = BTreeMap::new();
        if include_vim {Self::collect(vim, register, path, 1, &mut tree, &mut entries)?;}
        let root=tree.root.clone();
        let level=tree.levels.entry(root).or_insert_with(||MenuLevel{title:i18n::text("vim_menu.title").into(),items:vec![]});
        let commands:BTreeMap<_,_>=commands.into_iter().enumerate().map(|(index,command)|(format!("plugin:{index}"),command)).collect();
        for (id,command) in &commands {
            level.items.push(Item{id:id.clone(),label:command.title.clone(),kind:MenuKind::Action{action:id.clone(),argument:serde_json::Value::Null},enabled:true,
                disabled_reason:None,icon:None,shortcut:None,mnemonic:None,tooltip:None});
        }
        Ok(Self {
            opening: vim.doc.opening,
            trust_scope: None,
            hover_task: None,
            menu: GridMenu::new(tree, anchor, i18n::text("vim_menu.hint").into())?,
            entries,
            commands,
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

    pub(in crate::grid) fn selected_command(&self)->Option<&PluginCommand> {
        self.commands.get(&self.menu.selected()?.id)
    }

    pub(in crate::grid) fn scrolling(&self) -> bool {
        self.menu.scrolling()
    }

    pub(in crate::grid) fn set_appearance(&self, metrics: Metrics, cx: &mut App) {
        self.menu.set_appearance(metrics, cx);
    }
}
