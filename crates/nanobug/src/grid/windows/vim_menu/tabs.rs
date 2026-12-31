//! File tab actions capture identities at menu opening, independently of the active editor.
use super::{GridMenu, Item, MenuKind, MenuLevel, MenuTree, VimMenu};
use crate::ui::components::grid_shortcut::GridShortcut;
use nanobug::i18n;
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::grid) struct TabTarget {
    pub scope: u64,
    pub pane: usize,
    pub buffer: u64,
}

impl From<TabTarget> for nanobug::commands::Target {
    fn from(target: TabTarget) -> Self {
        Self {
            project: Some(target.scope),
            pane: Some(target.pane),
            buffer: Some(target.buffer),
            ..Default::default()
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::grid) enum TabAction {
    Save,
    SaveAs,
    Name,
    Absolute,
    Relative,
    Directory,
    Reveal,
    System,
    Split { stacked: bool, first: bool },
    Move(usize),
    Pin(bool),
    Close,
    Others,
    Left,
    Right,
    Saved,
    All,
    Reopen,
    Settings,
}

pub(in crate::grid) struct TabMenu {
    pub target: TabTarget,
    pub command_target: nanobug::commands::Target,
    pub first_row: usize,
    actions: BTreeMap<String, TabAction>,
}

impl TabMenu {
    pub(in crate::grid) fn action(&self, id: &str) -> Option<TabAction> {
        self.actions.get(id).copied()
    }
}

#[derive(Default)]
pub(in crate::grid) struct TabOptions {
    pub save: bool,
    pub save_as: bool,
    pub path: bool,
    pub relative: bool,
    pub reveal: bool,
    pub system: bool,
    pub columns: bool,
    pub rows: bool,
    pub destinations: Vec<(usize, String)>,
    pub pinned: bool,
    pub pin_disabled: bool,
    pub left: bool,
    pub right: bool,
    pub saved: bool,
    pub all: bool,
    pub reopen: bool,
}

fn item(key: &'static str, enabled: bool, shortcut: Option<&str>, kind: MenuKind) -> Item {
    let (label, mnemonic) = GridShortcut::menu_parts(i18n::text(key));
    Item {
        id: key.into(),
        label,
        mnemonic,
        enabled,
        kind,
        shortcut: shortcut.map(str::to_owned),
        disabled_reason: None,
        icon: None,
        tooltip: None,
    }
}

impl VimMenu {
    pub(in crate::grid) fn editor_tabs(
        target: TabTarget,
        anchor: (usize, usize),
        options: TabOptions,
    ) -> Result<Self, String> {
        use TabAction::*;
        let mut actions = BTreeMap::new();
        let mut row = |key: &'static str, enabled: bool, action, shortcut: Option<&str>| {
            if enabled {
                actions.insert(key.to_owned(), action);
            }
            item(
                key,
                enabled,
                shortcut,
                MenuKind::Action {
                    action: key.into(),
                    argument: Default::default(),
                },
            )
        };
        let sub = |key, enabled, menu: &str| {
            item(key, enabled, None, MenuKind::Submenu { menu: menu.into() })
        };
        let mut tree = MenuTree {
            root: "tabs".into(),
            ..Default::default()
        };
        let mut level = |id: &str, items| {
            tree.levels.insert(
                id.into(),
                MenuLevel {
                    title: String::new(),
                    items,
                },
            );
        };
        level(
            "paths",
            vec![
                row("tab_menu.absolute", options.path, Absolute, None),
                row("tab_menu.relative", options.relative, Relative, None),
                row("tab_menu.directory", options.path, Directory, None),
            ],
        );
        level(
            "splits",
            vec![
                row(
                    "tab_menu.split_left",
                    options.columns,
                    Split {
                        stacked: false,
                        first: true,
                    },
                    None,
                ),
                row(
                    "tab_menu.split_right",
                    options.columns,
                    Split {
                        stacked: false,
                        first: false,
                    },
                    None,
                ),
                row(
                    "tab_menu.split_above",
                    options.rows,
                    Split {
                        stacked: true,
                        first: true,
                    },
                    None,
                ),
                row(
                    "tab_menu.split_below",
                    options.rows,
                    Split {
                        stacked: true,
                        first: false,
                    },
                    None,
                ),
            ],
        );
        let can_move = !options.destinations.is_empty();
        let sep = super::ManagerMenu::separator;
        let items = vec![
            row("tab_menu.save", options.save, Save, None),
            row("tab_menu.save_as", options.save_as, SaveAs, None),
            sep(0),
            row("tab_menu.name", options.path, Name, None),
            sub("tab_menu.paths", options.path, "paths"),
            row("tab_menu.reveal", options.reveal, Reveal, None),
            row("tab_menu.system", options.system, System, None),
            sep(1),
            sub("tab_menu.split", options.columns || options.rows, "splits"),
            sub("tab_menu.move", can_move, "destinations"),
            row(
                if options.pinned {
                    "tab_menu.unpin"
                } else {
                    "tab_menu.pin"
                },
                !options.pin_disabled,
                Pin(!options.pinned),
                None,
            ),
            sep(2),
            row("tab_menu.close", true, Close, None),
            row(
                "tab_menu.others",
                options.left || options.right,
                Others,
                None,
            ),
            row("tab_menu.left", options.left, Left, None),
            row("tab_menu.right", options.right, Right, None),
            row("tab_menu.saved", options.saved, Saved, None),
            row("tab_menu.all", options.all, All, None),
            sep(3),
            row("tab_menu.reopen", options.reopen, Reopen, None),
            row("tab_menu.settings", true, Settings, None),
        ];
        let destinations = options
            .destinations
            .into_iter()
            .enumerate()
            .map(|(i, (pane, name))| {
                let id = format!("move:{pane}");
                actions.insert(id.clone(), Move(pane));
                let mut entry = item(
                    "tab_menu.pane",
                    true,
                    None,
                    MenuKind::Action {
                        action: id.clone(),
                        argument: Default::default(),
                    },
                );
                entry.label = format!("{} {} · {}", entry.label, i + 1, name);
                entry.mnemonic =
                    (i < 10).then(|| char::from_digit(((i + 1) % 10) as u32, 10).unwrap());
                entry.id = id;
                entry
            })
            .collect();
        level("destinations", destinations);
        level("tabs", items);
        Ok(Self {
            opening: 0,
            trust_scope: None,
            manager: None,
            caption: None,
            tabs: Some(TabMenu {
                target,
                command_target: target.into(),
                first_row: anchor.1,
                actions,
            }),
            menu: GridMenu::new(tree, anchor, String::new())?,
            hover_task: None,
            entries: BTreeMap::new(),
            commands: BTreeMap::new(),
        })
    }
}
