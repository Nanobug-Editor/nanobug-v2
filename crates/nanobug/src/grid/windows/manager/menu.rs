//! File actions are bound to the paths displayed when the menu opens, never to a later row number.

use super::{ManagerWindow, TransferKind};
use crate::ui::components::grid_shortcut::GridShortcut;
use nanobug::{filesystem::changes::FileIdentity, i18n};
use nanobug_ui_model::menu::{MenuEntry, MenuKind, MenuLevel, MenuTree};
use std::{collections::BTreeMap, path::PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::grid) enum ManagerAction {
    Right,
    Below,
    NewFile,
    NewFolder,
    Cut,
    Copy,
    Paste,
    Rename,
    Trash,
    Absolute,
    Relative,
    Reveal,
    Terminal,
    Filter,
    Refresh,
}

pub(in crate::grid) struct ManagerMenu {
    pub scope: u64,
    pub directory: PathBuf,
    pub paths: Vec<PathBuf>,
    pub selected: Option<PathBuf>,
    pub folder: bool,
    identities: Vec<Option<FileIdentity>>,
    actions: BTreeMap<&'static str, ManagerAction>,
}

impl ManagerMenu {
    fn identities(&self) -> impl Iterator<Item = Option<FileIdentity>> + '_ {
        self.paths
            .iter()
            .chain(std::iter::once(&self.directory))
            .map(|path| FileIdentity::at(path))
    }

    pub(in crate::grid) fn capture_identities(&mut self) {
        self.identities = self.identities().collect();
    }

    pub(in crate::grid) fn identities_match(&self) -> bool {
        self.identities.iter().cloned().eq(self.identities())
    }
    pub(in crate::grid) fn allows(&self, action: ManagerAction) -> bool {
        self.actions.values().any(|item| *item == action)
    }

    pub(in crate::grid) fn action(&self, id: &str) -> Option<ManagerAction> {
        self.actions.get(id).copied()
    }

    pub(in crate::grid) fn separator(index: usize) -> MenuEntry {
        MenuEntry {
            id: format!("separator:{index}"),
            label: String::new(),
            kind: MenuKind::Separator,
            enabled: false,
            disabled_reason: None,
            icon: None,
            shortcut: None,
            mnemonic: None,
            tooltip: None,
        }
    }
}

fn menu_item(key: &'static str, kind: MenuKind) -> MenuEntry {
    let (label, mnemonic) = GridShortcut::menu_parts(i18n::text(key));
    MenuEntry {
        id: key.into(),
        label,
        mnemonic,
        kind,
        enabled: true,
        icon: None,
        tooltip: None,
        disabled_reason: None,
        shortcut: None,
    }
}

impl ManagerWindow {
    /// Right-clicking a member keeps the batch. A row outside it becomes the sole target.
    pub(in crate::grid) fn prepare_context_click(&mut self) {
        if let Some(entry) = self.tree.entries.get(self.tree.selected)
            && !self.tree.marked.contains(&entry.path)
        {
            self.tree.marked.clear();
        }
    }

    /// Blank space refers to the project directory without borrowing a previous row's actions.
    pub(in crate::grid) fn context_menu(&self, scope: u64, blank: bool) -> (ManagerMenu, MenuTree) {
        use ManagerAction::*;
        let tree = &self.tree;
        let entry = tree.entries.get(tree.selected).filter(|_| !blank);
        let paths = if entry.is_none() {
            vec![]
        } else if tree.marked.is_empty() {
            entry.map(|e| vec![e.path.clone()]).unwrap_or_default()
        } else {
            let mut batch: Vec<_> = tree.marked.iter().cloned().collect();
            batch.sort();
            batch
        };
        let single = entry.is_some_and(|e| paths.as_slice() == std::slice::from_ref(&e.path));
        let folder = entry.is_some_and(|e| e.directory);
        let has_rows = !paths.is_empty();
        let mutable = has_rows && !paths.contains(&tree.root);
        let directory = if blank {
            tree.root.clone()
        } else {
            tree.directory().to_owned()
        };
        let mut actions = BTreeMap::new();
        let mut row = |action, key: &'static str| {
            let enabled = action != Paste || self.transfers.can_paste();
            if enabled {
                actions.insert(key, action);
            }
            let mut entry = menu_item(
                key,
                MenuKind::Action {
                    action: key.into(),
                    argument: serde_json::Value::Null,
                },
            );
            entry.enabled = enabled;
            entry
        };
        let mut menu = MenuTree {
            root: "explorer".into(),
            ..Default::default()
        };
        let mut items = Vec::new();
        if single && !folder {
            items.push(row(Right, "manager_menu.right"));
            items.push(row(Below, "manager_menu.below"));
            items.push(ManagerMenu::separator(items.len()));
        }
        items.push(row(NewFile, "manager_menu.file"));
        items.push(row(NewFolder, "manager_menu.folder"));
        items.push(ManagerMenu::separator(items.len()));
        if mutable {
            items.push(row(Cut, "manager_menu.cut"));
            items.push(row(Copy, "manager_menu.copy"));
        }
        if has_rows {
            items.push(menu_item(
                "manager_menu.special_copy",
                MenuKind::Submenu {
                    menu: "paths".into(),
                },
            ));
            menu.levels.insert(
                "paths".into(),
                MenuLevel {
                    title: String::new(),
                    items: vec![
                        row(Absolute, "manager_menu.absolute"),
                        row(Relative, "manager_menu.relative"),
                    ],
                },
            );
        }
        items.push(row(Paste, "manager_menu.paste"));
        if single && mutable {
            items.push(row(Rename, "manager_menu.rename"));
        }
        if mutable {
            items.push(row(Trash, "manager_menu.trash"));
        }
        items.push(ManagerMenu::separator(items.len()));
        if single {
            items.push(row(Reveal, "manager_menu.reveal"));
        }
        items.push(row(Terminal, "manager_menu.terminal"));
        items.push(row(Filter, "manager_menu.filter"));
        items.push(row(Refresh, "manager_menu.refresh"));
        menu.levels.insert(
            menu.root.clone(),
            MenuLevel {
                title: i18n::text("manager_menu.title").into(),
                items,
            },
        );
        (
            ManagerMenu {
                scope,
                directory,
                paths,
                folder,
                selected: entry.map(|entry| entry.path.clone()),
                identities: Vec::new(),
                actions,
            },
            menu,
        )
    }

    /// Use the same private file clipboard as the c/x/v commands, including nested marks.
    pub(in crate::grid) fn capture_paths(
        &mut self,
        paths: Vec<PathBuf>,
        cut: bool,
    ) -> anyhow::Result<String> {
        let kind = if cut {
            TransferKind::Cut
        } else {
            TransferKind::Copy
        };
        let count = self.transfers.capture(&paths.into_iter().collect(), kind)?;
        Ok(i18n::format(
            if cut { "manager.cut" } else { "manager.copied" },
            &[("count", &count)],
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::grid::windows::manager::FileRequest;

    #[test]
    fn manager_menu_protects_root_and_blank_space_and_disables_empty_paste() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path().canonicalize()?;
        let path = root.join("file.txt");
        std::fs::write(&path, "test")?;
        let mut manager = ManagerWindow::new(root.clone());
        for blank in [false, true] {
            let (menu, tree) = manager.context_menu(1, blank);
            let items = &tree.levels[&tree.root].items;
            assert_eq!(menu.directory, root);
            assert!(!items.iter().any(|item| item.id == "manager_menu.open"));
            assert_eq!(
                items
                    .iter()
                    .any(|item| item.id == "manager_menu.special_copy"),
                !blank
            );
            assert_eq!(tree.levels.contains_key("paths"), !blank);
            for key in ["trash", "cut", "rename", "right", "below", "paste"] {
                assert!(menu.action(&format!("manager_menu.{key}")).is_none());
            }
            assert!(
                items
                    .iter()
                    .any(|item| item.id == "manager_menu.paste" && !item.enabled)
            );
        }
        assert!(manager.select_path(&path));
        manager.capture_paths(vec![path.clone()], true)?;
        let (menu, tree) = manager.context_menu(1, false);
        tree.validate().map_err(anyhow::Error::msg)?;
        let items = &tree.levels[&tree.root].items;
        assert_eq!(menu.paths, [path]);
        assert_eq!(items.first().unwrap().id, "manager_menu.right");
        assert_eq!(items.last().unwrap().id, "manager_menu.refresh");
        assert!(!items.iter().any(|item| matches!(
            item.id.as_str(),
            "manager_menu.open" | "manager_menu.absolute" | "manager_menu.relative"
        )));
        let special = items
            .iter()
            .find(|item| item.id == "manager_menu.special_copy")
            .unwrap();
        let MenuKind::Submenu { menu: key } = &special.kind else {
            panic!("expected submenu")
        };
        let paths = &tree.levels[key].items;
        assert_eq!(paths.len(), 2);
        assert_eq!(menu.action(&paths[0].id), Some(ManagerAction::Absolute));
        assert_eq!(menu.action(&paths[1].id), Some(ManagerAction::Relative));
        assert_eq!(menu.action("manager_menu.copy"), Some(ManagerAction::Copy));
        assert_eq!(
            menu.action("manager_menu.paste"),
            Some(ManagerAction::Paste)
        );
        let mut keys: Vec<_> = items
            .iter()
            .filter_map(|entry| entry.mnemonic)
            .map(|key| key.to_ascii_lowercase())
            .collect();
        keys.sort_unstable();
        assert_eq!(keys.into_iter().collect::<String>(), "cdefinprstvxy");
        Ok(())
    }

    #[test]
    fn manager_menu_preserves_a_clicked_batch_and_recycles_parent_only() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path().canonicalize()?;
        let folder = root.join("folder");
        let child = folder.join("child");
        let other = root.join("other");
        std::fs::create_dir(&folder)?;
        std::fs::write(&child, "")?;
        std::fs::write(&other, "")?;
        let mut manager = ManagerWindow::new(root);
        assert!(manager.reveal_path(&child)?);
        manager.tree.marked.extend([folder.clone(), child]);
        manager.prepare_context_click();
        let (menu, tree) = manager.context_menu(1, false);
        assert_eq!(menu.paths.len(), 2);
        assert_eq!(tree.levels["paths"].items.len(), 2);
        assert!(menu.action("manager_menu.rename").is_none());
        let FileRequest::Trash(paths) = FileRequest::trash(menu.paths) else {
            unreachable!()
        };
        assert_eq!(paths, [folder]);
        assert!(manager.select_path(&other));
        manager.prepare_context_click();
        let (menu, _) = manager.context_menu(1, false);
        assert_eq!(menu.paths, [other]);
        Ok(())
    }
}
