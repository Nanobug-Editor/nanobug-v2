//! Adapt existing Vim definitions to the shared cascading-menu component.

use nanobug::filesystem::display_path;
pub(in crate::grid) mod tabs;
use super::manager::ManagerMenu;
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
use std::path::PathBuf;

pub(in crate::grid) struct UpdateCaption {
    pub(in crate::grid) label: String,
    pub(in crate::grid) action: Option<(&'static str, String)>,
}

/// Caption choices retain the project identity or path captured on opening.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::grid) enum CaptionAction {
    Current(u64),
    All,
    Update(&'static str, String),
    Quit,
    Open(PathBuf),
    Command(&'static str),
}

/// A declared plugin command bound to the project/file context captured when its menu opened.
#[derive(Clone)]
pub(in crate::grid) struct PluginCommand {
    pub key: nanobug::plugins::session::Key,
    pub id: String,
    pub registration: Option<nanobug::plugins::session::RegisteredCommand>,
    pub target: nanobug::commands::Target,
    pub title: String,
    pub argument: serde_json::Value,
}

/// A menu instance bound to its original Vim document and mode-specific action paths.
pub(in crate::grid) struct VimMenu {
    pub(in crate::grid) opening: u64,
    pub(in crate::grid) trust_scope: Option<u64>,
    pub(in crate::grid) manager: Option<ManagerMenu>,
    caption: Option<CaptionMenu>,
    pub(in crate::grid) tabs: Option<tabs::TabMenu>,
    pub(in crate::grid) menu: GridMenu,
    /// At most one pending hover callback; replacing or dropping the menu cancels it.
    pub(in crate::grid) hover_task: Option<Task<()>>,
    entries: BTreeMap<String, MenuEntry>,
    commands: BTreeMap<String, PluginCommand>,
}

struct CaptionMenu {
    recent: bool,
    actions: BTreeMap<String, CaptionAction>,
}

impl VimMenu {
    pub(in crate::grid) fn shows_navigation_hint(&self) -> bool {
        self.caption.is_none()
            && self.trust_scope.is_none()
            && self.manager.is_none()
            && self.tabs.is_none()
    }

    pub(in crate::grid) fn has_vim_entries(&self) -> bool {
        !self.entries.is_empty()
    }

    pub(in crate::grid) fn update_shortcuts(
        &mut self,
        command: impl Fn(&str) -> Option<String>,
        tab: impl Fn(tabs::TabAction) -> Option<String>,
    ) {
        if let Some(caption) = &self.caption {
            self.menu
                .update_shortcuts(|id| match caption.actions.get(id) {
                    Some(
                        CaptionAction::Command(command_id) | CaptionAction::Update(command_id, _),
                    ) => command(command_id),
                    Some(CaptionAction::Current(_)) => command("project.close_tab"),
                    Some(CaptionAction::All) => command("project.close_all"),
                    Some(CaptionAction::Quit) => command("app.quit"),
                    _ => None,
                });
        } else if self.trust_scope.is_some() {
            self.menu.update_shortcuts(|_| command("trust.manage"));
        } else if let Some(tabs) = &self.tabs {
            self.menu
                .update_shortcuts(|id| tabs.action(id).and_then(&tab));
        }
    }

    pub(in crate::grid) fn caption_recent(&self) -> Option<bool> {
        self.caption.as_ref().map(|menu| menu.recent)
    }

    pub(in crate::grid) fn caption(
        anchor: (usize, usize),
        current: Option<u64>,
        has_projects: bool,
        recent: Option<&[PathBuf]>,
        update: Option<UpdateCaption>,
        commands: &[(&'static str, &'static str)],
    ) -> Result<Self, String> {
        let mut caption = BTreeMap::new();
        let mut items = Vec::new();
        let mut add = |label: String, mnemonic, choice: Option<CaptionAction>, tooltip| {
            let id = format!("caption:{}", items.len());
            let enabled = choice.is_some();
            if let Some(choice) = choice {
                caption.insert(id.clone(), choice);
            }
            items.push(Item {
                id: id.clone(),
                label,
                mnemonic,
                enabled,
                tooltip,
                kind: MenuKind::Action {
                    action: id,
                    argument: serde_json::Value::Null,
                },
                disabled_reason: None,
                icon: None,
                shortcut: None,
            });
        };
        let title = if let Some(roots) = recent {
            if roots.is_empty() {
                add(i18n::text("caption.empty").into(), None, None, None);
            }
            for path in roots.iter().take(MAX_MENU_ITEMS) {
                let name = crate::ui::components::grid_file_row::file_name(path);
                let full = display_path(path).into_owned();
                add(
                    name.into_owned(),
                    None,
                    Some(CaptionAction::Open(path.clone())),
                    Some(full),
                );
            }
            i18n::text("caption.recent")
        } else {
            for (key, action) in [
                ("caption.current", current.map(CaptionAction::Current)),
                ("caption.all", has_projects.then_some(CaptionAction::All)),
            ] {
                let (label, mnemonic) =
                    crate::ui::components::grid_shortcut::GridShortcut::menu_parts(i18n::text(key));
                add(label, mnemonic, action, None);
            }
            for (key, id) in commands {
                let (label, mnemonic) =
                    crate::ui::components::grid_shortcut::GridShortcut::menu_parts(i18n::text(key));
                add(label, mnemonic, Some(CaptionAction::Command(id)), None);
            }
            if let Some(UpdateCaption {
                label: text,
                action,
            }) = update
            {
                let (label, mnemonic) =
                    crate::ui::components::grid_shortcut::GridShortcut::menu_parts(&text);
                add(
                    label,
                    mnemonic,
                    action.map(|(id, version)| CaptionAction::Update(id, version)),
                    None,
                );
            }
            let (label, mnemonic) = crate::ui::components::grid_shortcut::GridShortcut::menu_parts(
                i18n::text("caption.quit"),
            );
            add(label, mnemonic, Some(CaptionAction::Quit), None);
            i18n::text("caption.menu")
        };
        let root = String::from("caption");
        let tree = MenuTree {
            levels: BTreeMap::from([(
                root.clone(),
                MenuLevel {
                    title: title.into(),
                    items,
                },
            )]),
            root,
        };
        Ok(Self {
            opening: 0,
            trust_scope: None,
            manager: None,
            tabs: None,
            caption: Some(CaptionMenu {
                recent: recent.is_some(),
                actions: caption,
            }),
            hover_task: None,
            menu: GridMenu::new(tree, anchor, String::new())?,
            entries: BTreeMap::new(),
            commands: BTreeMap::new(),
        })
    }

    pub(in crate::grid) fn selected_caption(&self) -> Option<&CaptionAction> {
        self.caption
            .as_ref()?
            .actions
            .get(&self.menu.selected()?.id)
    }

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
            shortcut: None,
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
            manager: None,
            tabs: None,
            caption: None,
            menu: GridMenu::new(tree, anchor, String::new())?,
            hover_task: None,
            entries: BTreeMap::new(),
            commands: BTreeMap::new(),
        })
    }

    /// Bind Explorer actions and contributed commands to one shared grid menu.
    pub(in crate::grid) fn explorer(
        manager: ManagerMenu,
        mut tree: MenuTree,
        anchor: (usize, usize),
        commands: Vec<PluginCommand>,
    ) -> Result<Self, String> {
        let items = &mut tree
            .levels
            .get_mut(&tree.root)
            .expect("Explorer root")
            .items;
        if !commands.is_empty() {
            items.push(ManagerMenu::separator(items.len()));
        }
        let commands = Self::append_commands(items, commands);
        Ok(Self {
            opening: 0,
            tabs: None,
            caption: None,
            trust_scope: None,
            manager: Some(manager),
            hover_task: None,
            menu: GridMenu::new(tree, anchor, String::new())?,
            entries: BTreeMap::new(),
            commands,
        })
    }

    fn append_commands(
        items: &mut Vec<Item>,
        commands: Vec<PluginCommand>,
    ) -> BTreeMap<String, PluginCommand> {
        let mut bindings = BTreeMap::new();
        let remaining = MAX_MENU_ITEMS.saturating_sub(items.len());
        for (index, command) in commands.into_iter().take(remaining).enumerate() {
            let id = format!("plugin:{index}");
            items.push(Item {
                id: id.clone(),
                label: command.title.clone(),
                kind: MenuKind::Action {
                    action: id.clone(),
                    argument: serde_json::Value::Null,
                },
                enabled: true,
                disabled_reason: None,
                icon: None,
                shortcut: None,
                mnemonic: None,
                tooltip: None,
            });
            bindings.insert(id, command);
        }
        bindings
    }

    /// Resolve the bounded hierarchy once; navigation afterwards stays inside the host.
    pub(in crate::grid) fn with_commands(
        vim: &Vim,
        register: &Register,
        path: Vec<String>,
        anchor: (usize, usize),
        commands: Vec<PluginCommand>,
    ) -> Result<Self, String> {
        let root = serde_json::to_string(&path).expect("Vim menu path");
        let mut tree = MenuTree {
            root,
            levels: BTreeMap::new(),
        };
        let mut entries = BTreeMap::new();
        Self::collect(vim, register, path, 1, &mut tree, &mut entries)?;
        let level = tree.levels.get_mut(&tree.root).expect("collected root");
        let commands = Self::append_commands(&mut level.items, commands);
        Ok(Self {
            opening: vim.doc.opening,
            manager: None,
            tabs: None,
            caption: None,
            trust_scope: None,
            hover_task: None,
            menu: GridMenu::new(tree, anchor, String::new())?,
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

    pub(in crate::grid) fn selected_command(&self) -> Option<&PluginCommand> {
        self.commands.get(&self.menu.selected()?.id)
    }

    pub(in crate::grid) fn scrolling(&self) -> bool {
        self.menu.scrolling()
    }

    pub(in crate::grid) fn set_appearance(&self, metrics: Metrics, cx: &mut App) {
        self.menu.set_appearance(metrics, cx);
    }
}
