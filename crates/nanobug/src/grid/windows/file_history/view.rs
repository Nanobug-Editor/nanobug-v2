//! Declarative history list and nested comparison using shared native components.

use super::{HistoryWindow, Scope};
use crate::ui::components::comparison::{ComparisonPane, two_way_async};
use nanobug::filesystem::display_path;
use nanobug::{
    file_history::{ChangeKind, HistoryEntry, HistorySource},
    i18n,
};
use nanobug_plugin_sdk::panel::{
    Axis, Content, KeyBinding, Layout, LayoutItem, ListColumn, Menu, MenuItem, Pane, Panel, Row,
    Size, TextDocument,
};
use serde_json::Value;

impl HistoryWindow {
    /// Describe the table or its nested detail while preserving the surrounding history frame.
    pub(super) fn frame(&self, focus: Option<&str>) -> Panel {
        if let Some(review) = &self.review {
            return self.review_frame(review, focus);
        }
        if let Some(draft) = &self.filter_draft {
            return self.filter_frame(draft, focus);
        }
        if let Some(label) = &self.label_prompt {
            return self.label_frame(label, focus);
        }
        let expanded = self.comparison.is_some()
            || self.changes.is_some()
            || matches!(self.loading, Some(super::Loading::Detail(_)));
        // The expanded header must not clip or reset the retained full list's viewport.
        let list_id = if expanded {
            "history-detail-header"
        } else {
            "history"
        };
        let mut header = vec![
            column("file_history.time", 25),
            column("file_history.source", 12),
        ];
        if self.scope != Scope::File {
            header.push(column("file_history.file", 25));
        }
        header.push(column("file_history.label", 13));
        let root = nanobug::filesystem::normalized_path(self.target());
        let rows = self
            .visible_records()
            .filter(|row| !expanded || Some(&row.id) == self.selected.as_ref())
            .map(|row| {
                let entry = &self.entries[row.members[0]];
                let mut columns = vec![
                    ListColumn {
                        text: timestamp(entry.timestamp_ms),
                        weight: header[0].weight,
                    },
                    ListColumn {
                        text: source(entry).into(),
                        weight: header[1].weight,
                    },
                ];
                if self.scope != Scope::File {
                    columns.push(ListColumn {
                        text: row.summary.clone(),
                        weight: header[2].weight,
                    });
                }
                columns.push(ListColumn {
                    text: entry.label.clone().unwrap_or_default(),
                    weight: header[columns.len()].weight,
                });
                Row {
                    id: row.id.clone(),
                    columns,
                    ..Default::default()
                }
            })
            .collect();
        let mut panes = vec![Pane {
            id: list_id.into(),
            title: String::new(),
            content: Content::List {
                rows,
                header,
                selected: self.selected.clone(),
                on_select: Some("select".into()),
                on_activate: Some("compare".into()),
                on_reach_end: None,
            },
            on_focus: None,
            bindings: {
                let mut keys = bindings();
                if !expanded {
                    keys.push(KeyBinding {
                        key: "/".into(),
                        action: "filter".into(),
                        argument: Value::Null,
                    });
                    keys.push(KeyBinding {
                        key: "DoubleClick".into(),
                        action: "compare".into(),
                        argument: Value::Null,
                    });
                }
                keys
            },
        }];
        let child = if let Some(detail) = &self.comparison {
            let deleted = detail.entry.kind == ChangeKind::Deleted;
            let (left, right, title) = if detail.live {
                (
                    text(&detail.current),
                    text(&detail.bytes),
                    "file_history.compare_current",
                )
            } else {
                (
                    text(detail.before.as_deref().unwrap_or_default()),
                    if deleted {
                        String::new()
                    } else {
                        text(&detail.bytes)
                    },
                    "file_history.compare_operation",
                )
            };
            let source_pane = |id: &str, title: String, content: String| {
                let mut pane = ComparisonPane::new(
                    id,
                    title,
                    TextDocument {
                        id: format!("history:{}:{id}", detail.entry.id),
                        revision: self.revision,
                        text: content,
                        read_only: true,
                        // The comparison uses the original document identity for syntax and lookup.
                        path: Some(detail.path.to_string_lossy().into()),
                        ..Default::default()
                    },
                );
                pane.bindings = bindings();
                pane
            };
            let current_title = if !detail.live {
                if detail.entry.before == nanobug::file_history::Before::Absent {
                    "file_history.absent"
                } else {
                    "file_history.before"
                }
            } else if detail.modified {
                "file_history.current_dirty"
            } else {
                "file_history.current"
            };
            let right_title = if detail.live {
                "file_history.snapshot"
            } else if deleted {
                "file_history.absent"
            } else {
                "file_history.after"
            };
            let mut comparison = two_way_async(
                source_pane("current", i18n::text(current_title).into(), left),
                source_pane("snapshot", i18n::text(right_title).into(), right),
                "file-history-comparison",
            )
            .with_unchanged_folding("Alt+z", 3);
            // Keep the old text on the left and the gutters facing each other. The host
            // aligns sources in declaration order (new, old), independently of layout.
            if !detail.live {
                comparison.panes.reverse();
            }
            let comparison = comparison.append_to(&mut panes);
            let mut items = vec![
                item("file_history.open_snapshot", "open"),
                item(
                    if detail.before.is_some() && !deleted {
                        "file_history.restore_after"
                    } else {
                        "file_history.restore"
                    },
                    "restore",
                ),
            ];
            if detail.before.is_some() {
                if !deleted {
                    items.push(item("file_history.restore_before", "restore_before"));
                }
                items.push(item(
                    if detail.live {
                        "file_history.switch_operation"
                    } else {
                        "file_history.switch_current"
                    },
                    "toggle_compare",
                ));
            }
            if let Some(changes) = &self.changes {
                if changes.marked() > 0 {
                    items[1] = item("file_history.restore_checked", "restore");
                    items.retain(|item| item.action != "restore_before");
                    items.push(item("file_history.checked_before", "restore_before"));
                }
                items.push(item("file_history.restore_all", "restore_all"));
                items.push(item(
                    "file_history.restore_before_all",
                    "restore_before_all",
                ));
            }
            if let Some(changes) = &self.changes
                && changes.switchable()
            {
                items.push(item(
                    if changes.all {
                        "file_history.scoped_changes"
                    } else {
                        "file_history.all_changes"
                    },
                    "change_scope",
                ));
            }
            panes.push(Pane {
                id: "actions".into(),
                title: String::new(),
                content: Content::Buttons { items },
                on_focus: None,
                bindings: bindings(),
            });
            Layout::Frame {
                title: if self.changes.is_some() {
                    format!(
                        "{} · {}",
                        detail
                            .entry
                            .path
                            .file_name()
                            .unwrap_or_default()
                            .to_string_lossy(),
                        i18n::text(title)
                    )
                } else {
                    i18n::text(title).into()
                },
                child: Box::new(Layout::Split {
                    axis: Axis::Vertical,
                    children: vec![
                        LayoutItem {
                            size: Size::Flex(1),
                            node: comparison,
                        },
                        LayoutItem {
                            size: Size::Fixed(if self.changes.is_some() { 2 } else { 1 }),
                            node: Layout::Inline {
                                id: "actions".into(),
                            },
                        },
                    ],
                }),
            }
        } else if expanded {
            panes.push(Pane {
                id: "choose-change".into(),
                title: String::new(),
                content: Content::Label {
                    text: i18n::text(if self.loading() {
                        "file_history.loading"
                    } else {
                        "file_history.choose_change"
                    })
                    .into(),
                },
                on_focus: None,
                bindings: vec![],
            });
            Layout::Pane {
                id: "choose-change".into(),
            }
        } else if self.records.is_empty() {
            panes.push(Pane {
                id: "empty".into(),
                title: String::new(),
                content: Content::Label {
                    text: i18n::text(if self.loading() {
                        "file_history.loading"
                    } else {
                        "file_history.empty"
                    })
                    .into(),
                },
                on_focus: None,
                bindings: bindings(),
            });
            Layout::Split {
                axis: Axis::Vertical,
                children: vec![
                    LayoutItem {
                        size: Size::Fixed(1),
                        node: Layout::Inline {
                            id: "history".into(),
                        },
                    },
                    LayoutItem {
                        size: Size::Flex(1),
                        node: Layout::Inline { id: "empty".into() },
                    },
                ],
            }
        } else {
            Layout::Inline {
                id: "history".into(),
            }
        };
        let child = if expanded {
            let detail = if let Some(changes) = &self.changes {
                beside(changes.pane(), child, &mut panes)
            } else {
                child
            };
            Layout::ExpandedRow {
                row: list_id.into(),
                next: None,
                child: Box::new(detail),
            }
        } else {
            child
        };
        let menu = if self.confirming {
            let title = if let Some(selection) = self
                .comparison
                .as_ref()
                .and_then(|detail| detail.selection.as_ref())
            {
                format!(
                    "{} · {} {}–{}",
                    i18n::text(
                        if self.comparison.as_ref().is_some_and(|c| c.restore_before) {
                            "file_history.before"
                        } else {
                            "file_history.after"
                        }
                    ),
                    i18n::text("file_history.confirm_selection"),
                    selection.start + 1,
                    selection.end
                )
            } else {
                let target = self
                    .comparison
                    .as_ref()
                    .map_or("file_history.snapshot", |d| {
                        if d.restore_before || d.entry.kind == ChangeKind::Deleted {
                            "file_history.before"
                        } else if d.before.is_some() {
                            "file_history.after"
                        } else {
                            "file_history.snapshot"
                        }
                    });
                format!(
                    "{} · {}",
                    i18n::text(target),
                    i18n::text("file_history.confirm_restore")
                )
            };
            let title = if let Some(detail) = &self.comparison
                && detail.restore_before
                && detail.entry.before == nanobug::file_history::Before::Absent
            {
                format!(
                    "{} · {}",
                    i18n::text(if self.options.remove {
                        "file_history.restore_delete"
                    } else {
                        "file_history.restore_keep"
                    }),
                    display_path(&detail.path)
                )
            } else if let Some(detail) = &self.comparison
                && detail.disk.is_none()
            {
                format!("{} · {}", i18n::text("file_history.restore_create"), title)
            } else {
                title
            };
            Some(Menu {
                title,
                items: self.restore_buttons(),
                on_close: Some("cancel".into()),
            })
        } else if self.menu {
            Some(Menu {
                title: i18n::text("file_history.title").into(),
                items: vec![
                    item("file_history.scope_file", "scope_file"),
                    item("file_history.scope_directory", "scope_directory"),
                    item("file_history.scope_project", "scope_project"),
                    item("file_history.manual", "label"),
                    item(
                        if self.all_snapshots {
                            "file_history.formal_only"
                        } else {
                            "file_history.all_snapshots"
                        },
                        "toggle_snapshots",
                    ),
                    item("file_history.refresh", "refresh"),
                ],
                on_close: Some("cancel".into()),
            })
        } else {
            None
        };
        let project = nanobug::filesystem::normalized_path(&self.project);
        let title_path = if self.explorer.is_some() {
            project
                .parent()
                .and_then(|parent| root.strip_prefix(parent).ok())
                .unwrap_or(&root)
        } else {
            &root
        };
        let mut frame_toolbars = std::collections::BTreeMap::new();
        let child = if expanded {
            child
        } else {
            let mut tools = vec![item("file_history.filter", "filter")];
            if self.filter.active() {
                tools.push(item("file_history.filter_clear", "filter_clear"));
            }
            tools.push(item(
                if self.all_snapshots {
                    "file_history.formal_only"
                } else {
                    "file_history.all_snapshots"
                },
                "toggle_snapshots",
            ));
            frame_toolbars.insert("history-tools".into(), self.filter.active().then_some(0));
            panes.push(Pane {
                id: "history-tools".into(),
                title: String::new(),
                content: Content::Buttons { items: tools },
                on_focus: None,
                bindings: vec![],
            });
            Layout::Split {
                axis: Axis::Vertical,
                children: vec![
                    LayoutItem {
                        size: Size::Fixed(1),
                        node: Layout::Inline {
                            id: "history-tools".into(),
                        },
                    },
                    LayoutItem {
                        size: Size::Flex(1),
                        node: child,
                    },
                ],
            }
        };
        let history = Layout::Frame {
            title: format!(
                "{} · {}",
                i18n::text(if self.all_snapshots {
                    "file_history.snapshots"
                } else {
                    "file_history.title"
                }),
                display_path(title_path)
            ),
            child: Box::new(child),
        };
        let layout = if !expanded && let Some(explorer) = &self.explorer {
            beside(explorer.pane(), history, &mut panes)
        } else {
            history
        };
        Panel {
            id: "builtin-file-history".into(),
            frame_toolbars,
            retained_selections: panes
                .iter()
                .filter(|pane| matches!(pane.id.as_str(), "explorer" | "changes" | "history"))
                .map(|pane| pane.id.clone())
                .collect(),
            revision: self.revision,
            layout,
            panes,
            focus: focus.map(str::to_owned),
            focus_revision: if focus.is_some() { self.revision } else { 0 },
            hints: i18n::text(if self.changes.is_some() {
                "file_history.changes_hints"
            } else if expanded {
                "file_history.compare_hints"
            } else {
                "file_history.list_hints"
            })
            .into(),
            on_escape: Some("back".into()),
            menu,
            ..Default::default()
        }
    }

    /// A temporary bordered native input frame retains text editing and IME in the host.
    fn label_frame(&self, label: &str, focus: Option<&str>) -> Panel {
        let buttons = vec![
            item("file_history.label_save", "label_confirm"),
            item("file_history.cancel", "cancel"),
        ];
        Panel {
            id: "builtin-file-history-label".into(),
            revision: self.revision,
            layout: Layout::Frame {
                title: i18n::text("file_history.label_prompt").into(),
                child: Box::new(Layout::Split {
                    axis: Axis::Vertical,
                    children: vec![
                        LayoutItem {
                            size: Size::Fixed(3),
                            node: Layout::Pane {
                                id: "label-input".into(),
                            },
                        },
                        LayoutItem {
                            size: Size::Fixed(1),
                            node: Layout::Inline {
                                id: "label-actions".into(),
                            },
                        },
                    ],
                }),
            },
            panes: vec![
                Pane {
                    id: "label-input".into(),
                    title: i18n::text("file_history.label").into(),
                    content: Content::Text {
                        document: TextDocument {
                            id: format!("history-label:{}", self.revision),
                            revision: self.revision,
                            text: label.into(),
                            read_only: false,
                            on_change: Some("label_changed".into()),
                            ..Default::default()
                        }
                        .into(),
                    },
                    on_focus: None,
                    bindings: vec![],
                },
                Pane {
                    id: "label-actions".into(),
                    title: String::new(),
                    content: Content::Buttons { items: buttons },
                    on_focus: None,
                    bindings: vec![],
                },
            ],
            focus: focus.map(str::to_owned),
            focus_revision: self.revision,
            hints: i18n::text("file_history.label_hints").into(),
            on_escape: Some("cancel".into()),
            ..Default::default()
        }
    }
}

/// Keep both trees resizable and use the same native grid allocation as the comparison.
fn beside(tree: Pane, right: Layout, panes: &mut Vec<Pane>) -> Layout {
    let id = tree.id.clone();
    let (tree_width, body_width) = if id == "changes" { (2, 5) } else { (1, 3) };
    panes.push(tree);
    Layout::Split {
        axis: Axis::Horizontal,
        children: vec![
            LayoutItem {
                size: Size::Flex(tree_width),
                node: Layout::Pane { id },
            },
            LayoutItem {
                size: Size::Flex(body_width),
                node: right,
            },
        ],
    }
}

/// Name the event represented by `entry`, preferring explicit move and deletion semantics.
fn source(entry: &HistoryEntry) -> &'static str {
    i18n::text(match entry.kind {
        ChangeKind::Moved => "file_history.moved",
        ChangeKind::Deleted => "file_history.deleted",
        _ => return source_name(entry.source),
    })
}

pub(super) fn source_name(source: HistorySource) -> &'static str {
    i18n::text(match source {
        HistorySource::Baseline => "file_history.baseline",
        HistorySource::Saved => "file_history.saved",
        HistorySource::Checkpoint => "file_history.checkpoint",
        HistorySource::Protection => "file_history.protection",
        HistorySource::BeforeRestore => "file_history.before_restore",
        HistorySource::ExternalChange => "file_history.external",
        HistorySource::FileOperation => "file_history.operation",
        HistorySource::ManualLabel => "file_history.manual_source",
    })
}

/// Decode supported UTF-8 snapshots for comparison without changing their stored bytes.
pub(super) fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(bytes))
        .replace("\r\n", "\n")
}

/// Render the local capture date, with UTC as a fallback when the OS has no offset.
fn timestamp(milliseconds: u64) -> String {
    let date = super::filter::local_time(milliseconds);
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02}:{:02}",
        date.year(),
        u8::from(date.month()),
        date.day(),
        date.hour(),
        date.minute(),
        date.second()
    )
}

/// Build one translated table header with the relative `weight` used by its rows.
fn column(key: &'static str, weight: usize) -> ListColumn {
    ListColumn {
        text: i18n::text(key).into(),
        weight,
    }
}

/// Build a translated mnemonic action whose execution stays with the history owner.
pub(super) fn item(key: &'static str, action: &str) -> MenuItem {
    MenuItem {
        label: i18n::text(key).into(),
        action: action.into(),
        argument: Value::Null,
        disabled: false,
    }
}

/// Keep list and comparison commands consistent with the Git panel's native routing.
fn bindings() -> Vec<KeyBinding> {
    [
        ("m", "menu"),
        ("r", "restore"),
        ("b", "restore_before"),
        ("o", "open"),
        ("t", "toggle_compare"),
    ]
    .into_iter()
    .map(|(key, action)| KeyBinding {
        key: key.into(),
        action: action.into(),
        argument: Value::Null,
    })
    .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn history_titles_format_every_scope_without_changing_the_target() {
        let project = Path::new(r"\\?\C:\Projects\nanobug");
        for (scope, path, expected) in [
            (
                Scope::File,
                r"\\?\C:\Projects\nanobug\AGENTS.md",
                r"C:\Projects\nanobug\AGENTS.md",
            ),
            (
                Scope::Directory,
                r"\\?\UNC\server\share\文档",
                r"\\server\share\文档",
            ),
            (
                Scope::Project,
                r"\\?\C:\Projects\nanobug",
                r"C:\Projects\nanobug",
            ),
        ] {
            let window = HistoryWindow::new(project.into(), path.into(), vec![], scope, 1);
            let Layout::Frame { title, .. } = window.frame(None).layout else {
                panic!("expected a history frame");
            };
            assert_eq!(
                title,
                format!("{} · {expected}", i18n::text("file_history.title"))
            );
            assert_eq!(window.path, Path::new(path));
            assert_eq!(window.project, project);
        }
    }
}
