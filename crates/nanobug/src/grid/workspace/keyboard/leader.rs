//! One effective Leader catalog for builtin commands, plugin mappings and clickable hints.

use super::{
    LEADER_BINDINGS, LeaderAvailability, LeaderPrefix, PendingPrefix, ShellShortcut, Workspace,
};
use crate::grid::workspace::plugins::shortcuts::{self, Binding};
use gpui::{Context, Window};
use nanobug::i18n;

/// A visible continuation and the action selected by its exact key.
pub(in crate::grid::workspace) struct LeaderRow {
    pub key: String,
    pub caption: String,
    pub group: bool,
    target: ShellShortcut,
}

/// Owned captions allow package-localized groups without static string allocation.
pub(in crate::grid::workspace) struct LeaderMenu {
    pub prefix: LeaderPrefix,
    pub title: String,
    pub rows: Vec<LeaderRow>,
}

/// Reserve builtin groups and leaves, while permitting new descendants of builtin groups.
pub(in crate::grid::workspace) fn conflicts_with_builtin_leader(sequence: &str) -> bool {
    sequence.contains('\\')
        || LEADER_BINDINGS.iter().any(|binding| {
            binding.sequence.starts_with(sequence)
                || !binding.is_group() && sequence.starts_with(binding.sequence)
        })
}

impl LeaderMenu {
    /// Collect builtins in their established display order.
    pub(in crate::grid::workspace) fn builtin(
        prefix: LeaderPrefix,
        availability: LeaderAvailability,
    ) -> Self {
        Self {
            prefix,
            title: prefix.group_description_key().map_or_else(
                || i18n::text("leader.space").into(),
                |key| format!("+{}", i18n::text(key)),
            ),
            rows: prefix
                .bindings(availability)
                .map(|(key, binding)| LeaderRow {
                    key: key.into(),
                    caption: i18n::text(binding.description_key).into(),
                    group: binding.is_group(),
                    target: binding.shortcut.unwrap_or_else(|| {
                        ShellShortcut::AwaitLeader(
                            LeaderPrefix::new(binding.sequence).expect("builtin leader length"),
                        )
                    }),
                })
                .collect(),
        }
    }

    /// Add available plugin descendants, preserving existing builtin groups and their order.
    fn append_plugins(&mut self, bindings: &[Binding], availability: LeaderAvailability) {
        let mut titled =
            self.prefix.group_description_key().is_some() || self.prefix == LeaderPrefix::ROOT;
        for binding in bindings.iter().filter(|binding| binding.issue.is_none()) {
            let Some(sequence) = shortcuts::leader_sequence(&binding.shortcut) else {
                continue;
            };
            if !plugin_path_available(&sequence, availability) {
                continue;
            }
            let Some(suffix) = sequence
                .strip_prefix(self.prefix.suffix())
                .filter(|suffix| !suffix.is_empty())
            else {
                continue;
            };
            let caption = |path: &str| {
                binding
                    .groups
                    .iter()
                    .find(|(keys, _)| keys == path)
                    .map_or(binding.plugin_title.as_str(), |(_, title)| title.as_str())
            };
            if !titled {
                self.title = format!("+{}", caption(self.prefix.suffix()));
                titled = true;
            }
            let key = &suffix[..1];
            if self.rows.iter().any(|row| row.key == key) {
                continue;
            }
            let path = format!("{}{key}", self.prefix.suffix());
            let prefix = LeaderPrefix::new(&path).expect("validated plugin leader length");
            let group = suffix.len() > 1;
            self.rows.push(LeaderRow {
                key: key.into(),
                caption: if group {
                    caption(&path).into()
                } else {
                    binding.title.clone()
                },
                group,
                target: if group {
                    ShellShortcut::AwaitLeader(prefix)
                } else {
                    ShellShortcut::PluginLeader(prefix)
                },
            });
        }
    }

    /// Resolve exactly the rows displayed by the hint, avoiding a second dispatch registry.
    pub(super) fn resolve(&self, key: &str) -> Option<ShellShortcut> {
        self.rows
            .iter()
            .find(|row| row.key == key)
            .map(|row| row.target)
    }
}

/// Respect disabled builtin groups when a plugin extends their namespaces.
fn plugin_path_available(sequence: &str, availability: LeaderAvailability) -> bool {
    LEADER_BINDINGS
        .iter()
        .filter(|binding| binding.is_group() && sequence.starts_with(binding.sequence))
        .all(|binding| {
            let prefix = LeaderPrefix::new(binding.sequence).expect("builtin leader length");
            prefix.parent().is_some_and(|parent| {
                parent
                    .bindings(availability)
                    .any(|(_, available)| available.sequence == binding.sequence)
            })
        })
}

impl Workspace {
    /// Rebuild inexpensive metadata from the published plugin view and current input context.
    pub(in crate::grid::workspace) fn leader_menu(&self, prefix: LeaderPrefix) -> LeaderMenu {
        let availability = self.leader_availability();
        let mut menu = LeaderMenu::builtin(prefix, availability);
        if !self.modal_open()
            && !self.accepts_native_text()
            && !self.plugins.owns_input()
            && self.file_picker.is_none()
            && self.command_window.is_none()
            && availability.windows
        {
            menu.append_plugins(&self.plugin_bindings(), availability);
        }
        menu
    }

    /// Use the same current menu for key matching and the delayed popup.
    pub(super) fn pending_leader_menu(&self) -> Option<LeaderMenu> {
        match self.prefix {
            Some(PendingPrefix::Leader(prefix)) => Some(self.leader_menu(prefix)),
            _ => None,
        }
    }

    /// Recheck the command after consuming the prefix in case plugin availability changed.
    pub(super) fn run_plugin_leader(
        &mut self,
        prefix: LeaderPrefix,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(binding) = self.plugin_bindings().into_iter().find(|binding| {
            binding.issue.is_none()
                && shortcuts::leader_sequence(&binding.shortcut).as_deref() == Some(prefix.suffix())
        }) {
            self.plugin_command(binding.key, binding.command, window, cx);
        }
    }

    /// Clicked continuations re-resolve current state before using the normal shell action path.
    pub(in crate::grid::workspace) fn activate_leader_entry(
        &mut self,
        prefix: LeaderPrefix,
        key: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.prefix != Some(PendingPrefix::Leader(prefix)) {
            return;
        }
        if let Some(shortcut) = self.leader_menu(prefix).resolve(key) {
            self.hint_page = 0;
            if !matches!(shortcut, ShellShortcut::AwaitLeader(_)) {
                self.dismiss_leader_hint(cx);
            }
            self.apply_shell_shortcut(shortcut, key, window, cx);
            self.sync_text_input(window, cx);
            self.sync_sequence_hint_delay(cx);
            cx.notify();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::ShortcutContext;
    use super::*;
    use nanobug::plugins::session::View;
    use nanobug::plugins::{
        package::Installed,
        session::{ConfigScope, ConfigView, Key, State},
    };
    use nanobug_plugin_sdk::Instance;
    use serde_json::json;
    use std::{collections::BTreeMap, sync::Arc};

    /// A ready mapped plugin exercises the same metadata path as installed packages.
    fn fixture(keys: &str) -> View {
        let record: Installed = serde_json::from_value(json!({
            "release": {
                "manifest": {
                    "name": "Git", "id": "git", "version": "1.0.0",
                    "engines": {"nanobug": "*"},
                    "commands": [{"id": "open", "title": "Legacy title", "module": "main", "key": "F10", "contexts": ["editor_normal"]}]
                },
                "keymaps": {"version":1, "groups":[{"keys":"<leader>g","title":"Git group"}],
                    "bindings":[{"keys":keys,"command":"open","title":"Open Git"}]},
                "digest":"fixture", "source":"fixture.zip", "files":{}
            },
            "grants":[], "enabled":true, "shortcut_order":{"open":1}
        })).unwrap();
        let key = Key {
            namespace: record.release.manifest.identity().namespace(),
            instance: Instance {
                project: 1,
                module: "main".into(),
            },
        };
        View {
            installed: Arc::new(vec![record]),
            modules: BTreeMap::from([(key, State::Ready)]),
            ..Default::default()
        }
    }

    /// Construct the visible catalog from exactly the dispatch resolver's effective mappings.
    fn menu(view: &View, suffix: &str) -> LeaderMenu {
        let prefix = LeaderPrefix::new(suffix).unwrap();
        let availability = LeaderAvailability {
            editor: true,
            windows: true,
            ..Default::default()
        };
        let mut menu = LeaderMenu::builtin(prefix, availability);
        let bindings = shortcuts::bindings(
            view,
            Some(1),
            Some(nanobug::plugins::package::CommandContext::EditorNormal),
        );
        menu.append_plugins(&bindings, availability);
        menu
    }

    #[test]
    fn mapped_groups_and_leaves_share_hint_and_dispatch() {
        let view = fixture("<leader>gg");
        let root = menu(&view, "");
        let group = root.rows.iter().find(|row| row.key == "g").unwrap();
        assert!(group.group);
        assert_eq!(group.caption, "Git group");
        assert_eq!(
            root.resolve("g"),
            Some(ShellShortcut::AwaitLeader(LeaderPrefix::new("g").unwrap()))
        );
        let git = menu(&view, "g");
        assert_eq!(git.title, "+Git group");
        assert_eq!(git.rows[0].caption, "Open Git");
        assert_eq!(
            git.resolve("g"),
            Some(ShellShortcut::PluginLeader(
                LeaderPrefix::new("gg").unwrap()
            ))
        );
        assert_eq!(git.prefix.parent(), Some(LeaderPrefix::ROOT));
        assert_eq!(LeaderPrefix::new("abcdefghi"), None);
        let key = gpui::Keystroke::parse("g").unwrap();
        let resolve = |mode| {
            ShellShortcut::resolve(
                ShortcutContext {
                    focus: Some(crate::grid::workspace::layout::Focus::Editor),
                    mode,
                    hidden_pane: None,
                    split: (false, false),
                },
                LeaderAvailability::default(),
                Some(PendingPrefix::Leader(git.prefix)),
                &key,
                Some("g"),
                Some(&git),
            )
        };
        assert_eq!(resolve(nanobug::vim::Mode::Normal), git.resolve("g"));
        assert_eq!(resolve(nanobug::vim::Mode::Insert), None);
    }

    #[test]
    fn overrides_move_the_group_and_disabled_commands_leave_no_hint() {
        let mut view = fixture("<leader>gg");
        let owner = view.installed[0].release.manifest.identity().namespace();
        let mut config = ConfigView::default();
        config.applied.shortcuts.insert(
            owner.clone(),
            BTreeMap::from([("open".into(), "<leader>zz".into())]),
        );
        view.configurations = Arc::new(BTreeMap::from([(ConfigScope::AllProjects, config)]));
        assert!(menu(&view, "").resolve("g").is_none());
        assert!(menu(&view, "").resolve("z").is_some());
        assert_eq!(menu(&view, "z").rows[0].caption, "Open Git");
        Arc::make_mut(&mut view.configurations)
            .get_mut(&ConfigScope::AllProjects)
            .unwrap()
            .applied
            .shortcuts
            .get_mut(&owner)
            .unwrap()
            .insert("open".into(), String::new());
        assert!(menu(&view, "").resolve("z").is_none());
        view.configurations = Default::default();
        Arc::make_mut(&mut view.installed)[0].enabled = false;
        assert!(menu(&view, "").resolve("g").is_none());
        Arc::make_mut(&mut view.installed)[0].enabled = true;
        view.modules.clear();
        assert!(menu(&view, "").resolve("g").is_none());
    }

    #[test]
    fn builtin_leaves_cannot_be_shadowed_and_groups_can_be_extended() {
        for key in ["e", "eg", "c", "cd", "cdg", "p", "\\g"] {
            assert!(conflicts_with_builtin_leader(key), "{key}");
            assert!(
                menu(&fixture(&format!("<leader>{key}")), "")
                    .resolve("g")
                    .is_none()
            );
        }
        assert!(!conflicts_with_builtin_leader("cZ"));
        let view = fixture("<leader>cZ");
        assert!(menu(&view, "c").resolve("Z").is_some());
        assert!(!plugin_path_available("cZ", LeaderAvailability::default()));
        assert!(plugin_path_available("gg", LeaderAvailability::default()));
    }
}
