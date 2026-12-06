//! Bounded, serializable cascading-menu declarations shared by host and plugins.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

/// Maximum open hierarchy and total entries accepted from an untrusted publisher.
pub const MAX_MENU_DEPTH: usize = 8;
pub const MAX_MENU_ITEMS: usize = 2048;

/// A menu graph with stable level and item identities; references may share a submenu.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct MenuTree {
    pub root: String,
    pub levels: BTreeMap<String, MenuLevel>,
}

/// One ordered menu level; the owner supplies already-localized display text.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct MenuLevel {
    pub title: String,
    pub items: Vec<MenuEntry>,
}

/// A stable menu row. Separators and disabled rows never receive keyboard selection.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct MenuEntry {
    pub id: String,
    pub label: String,
    pub kind: MenuKind,
    #[serde(default = "enabled")]
    pub enabled: bool,
    #[serde(default)]
    pub disabled_reason: Option<String>,
    #[serde(default)]
    pub icon: Option<String>,
    #[serde(default)]
    pub shortcut: Option<String>,
    #[serde(default)]
    pub mnemonic: Option<char>,
    #[serde(default)]
    pub tooltip: Option<String>,
}

fn enabled() -> bool {
    true
}

/// Business action data is opaque to the menu component; only owners execute it.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum MenuKind {
    Action {
        action: String,
        #[serde(default)]
        argument: Value,
    },
    Submenu {
        menu: String,
    },
    Separator,
}

/// One invocation, with the business target captured before any asynchronous publication.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ContextMenu {
    /// New monotonically increasing identity on each explicit open, never on a repaint.
    pub id: u64,
    /// Pane that supplied the target and receives focus again after dismissal.
    pub source: String,
    /// Opaque fixed target, bounded to 64 KiB. Owners revalidate it before side effects.
    pub target: Value,
    /// Placement intent, always clipped to the owner's current content viewport.
    pub anchor: MenuAnchor,
    pub tree: MenuTree,
    #[serde(default)]
    pub on_close: Option<String>,
}

/// Grid-cell pointer coordinates or a stable selected row; pixels remain host-owned.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum MenuAnchor {
    Selection { row: String },
    Pointer { column: usize, row: usize },
}

impl ContextMenu {
    /// Validate identities and bounded metadata before it can allocate a retained menu.
    pub fn validate(&self) -> Result<(), String> {
        self.tree.validate()?;
        if self.id == 0 || self.source.is_empty() || self.source.len() > 256
            || serde_json::to_vec(&self.target).map_err(|e| e.to_string())?.len() > 65536
            || serde_json::to_vec(self).map_err(|e| e.to_string())?.len() > 256 * 1024 {
            return Err("context menu identity or metadata exceeds its budget".into());
        }
        Ok(())
    }

    /// Keep actions valid through unrelated paints, but not changed targets or retired instances.
    pub fn validates_action(&self, action: &str, argument: &Value) -> bool {
        if argument.get("menu_instance").and_then(Value::as_u64) != Some(self.id)
            || argument.get("menu_target") != Some(&self.target) {
            return false;
        }
        if self.on_close.as_deref() == Some(action) { return true; }
        self.tree.levels.values().flat_map(|level| &level.items).any(|entry| {
            entry.selectable() && argument.get("menu_entry").and_then(Value::as_str) == Some(entry.id.as_str())
                && matches!(&entry.kind, MenuKind::Action { action: declared, argument: payload }
                    if declared == action && argument.get("menu_payload") == Some(payload))
        })
    }
}

impl MenuEntry {
    /// Whether this entry can be selected and activated in the current declaration.
    pub fn selectable(&self) -> bool {
        self.enabled && !matches!(self.kind, MenuKind::Separator)
    }
}

impl MenuTree {
    /// Reject dangling references, duplicate identities, cycles and excessive resources.
    pub fn validate(&self) -> Result<(), String> {
        if !self.levels.contains_key(&self.root) {
            return Err("menu root is missing".into());
        }
        let mut ids = BTreeSet::new();
        let mut count = 0usize;
        for level in self.levels.values() {
            count = count.saturating_add(level.items.len());
            if count > MAX_MENU_ITEMS || self.levels.len() > MAX_MENU_ITEMS {
                return Err("menu exceeds its item budget".into());
            }
            for entry in &level.items {
                if entry.id.is_empty() || !ids.insert(&entry.id) {
                    return Err("menu item identities must be unique and nonempty".into());
                }
            }
        }
        // Memoized subtree heights make even shared DAG validation linear in declarations.
        fn depth<'a>(
            tree: &'a MenuTree,
            key: &'a str,
            active: &mut BTreeSet<&'a str>,
            heights: &mut BTreeMap<&'a str, usize>,
        ) -> Result<usize, String> {
            if let Some(height) = heights.get(key) {
                return Ok(*height);
            }
            if active.len() >= MAX_MENU_DEPTH || !active.insert(key) {
                return Err("menu contains a cycle or exceeds its depth budget".into());
            }
            let level = tree.levels.get(key).ok_or("submenu reference is missing")?;
            let mut height = 1;
            for entry in &level.items {
                if let MenuKind::Submenu { menu } = &entry.kind {
                    height = height.max(1 + depth(tree, menu, active, heights)?);
                }
            }
            active.remove(key);
            if height > MAX_MENU_DEPTH {
                return Err("menu exceeds its depth budget".into());
            }
            heights.insert(key, height);
            Ok(height)
        }
        let mut heights = BTreeMap::new();
        for key in self.levels.keys() {
            depth(self, key, &mut BTreeSet::new(), &mut heights)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_levels_are_valid_but_recursive_or_missing_submenus_are_rejected() {
        let mut tree = MenuTree {
            root: "root".into(),
            levels: BTreeMap::from([("root".into(), MenuLevel::default())]),
        };
        assert!(tree.validate().is_ok());
        tree.levels.get_mut("root").unwrap().items.push(MenuEntry {
            id: "recursive".into(),
            label: "Cycle".into(),
            kind: MenuKind::Submenu {
                menu: "root".into(),
            },
            enabled: true,
            disabled_reason: None,
            icon: None,
            shortcut: None,
            mnemonic: None,
            tooltip: None,
        });
        assert!(tree.validate().is_err());
        tree.levels.get_mut("root").unwrap().items[0].kind = MenuKind::Submenu {
            menu: "missing".into(),
        };
        assert!(tree.validate().is_err());
    }
}
