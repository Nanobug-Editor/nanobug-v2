//! Declarative history list and nested comparison using shared native components.

use super::{HistoryWindow, Scope};
use crate::ui::components::comparison::{ComparisonPane, two_way};
use nanobug::{
    comparison,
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
        if let Some(label) = &self.label_prompt {
            return self.label_frame(label, focus);
        }
        let expanded = self.comparison.is_some();
        // The expanded header must not clip or reset the retained full list's viewport.
        let list_id = if expanded {
            "history-detail-header"
        } else {
            "history"
        };
        let entries: Vec<_> = self
            .entries
            .iter()
            .filter(|entry| !expanded || Some(&entry.id) == self.selected.as_ref())
            .collect();
        let mut header = vec![
            column("file_history.time", 2),
            column("file_history.source", 2),
        ];
        if self.scope != Scope::File {
            header.push(column("file_history.file", 3));
        }
        header.push(column("file_history.label", 3));
        let rows = entries
            .into_iter()
            .map(|entry| {
                let mut columns = vec![
                    ListColumn {
                        text: timestamp(entry.timestamp_ms),
                        weight: 2,
                    },
                    ListColumn {
                        text: source(entry).into(),
                        weight: 2,
                    },
                ];
                if self.scope != Scope::File {
                    columns.push(ListColumn {
                        text: entry
                            .path
                            .strip_prefix(&self.project)
                            .unwrap_or(&entry.path)
                            .display()
                            .to_string(),
                        weight: 3,
                    });
                }
                columns.push(ListColumn {
                    text: entry.label.clone().unwrap_or_default(),
                    weight: 3,
                });
                Row {
                    id: entry.id.clone(),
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
            bindings: bindings(),
        }];
        let child = if let Some(detail) = &self.comparison {
            let old = text(&detail.bytes);
            let current = text(&detail.current);
            let differences = comparison::compare(&old, &current);
            let source_pane = |id: &str, title: String, content: String| {
                let mut pane = ComparisonPane::new(
                    id,
                    title,
                    TextDocument {
                        id: format!("history:{}:{id}", detail.entry.id),
                        revision: self.revision,
                        text: content,
                        read_only: true,
                        path: Some(detail.path.to_string_lossy().into()),
                        ..Default::default()
                    },
                );
                pane.bindings = bindings();
                pane
            };
            let current_title = if detail.modified {
                "file_history.current_dirty"
            } else {
                "file_history.current"
            };
            let comparison = two_way(
                source_pane("current", i18n::text(current_title).into(), current),
                source_pane(
                    "snapshot",
                    format!(
                        "{} · {}",
                        i18n::text("file_history.snapshot"),
                        timestamp(detail.entry.timestamp_ms)
                    ),
                    old,
                ),
                &differences.rows,
                "file-history-comparison",
            )
            .append_to(&mut panes);
            panes.push(Pane {
                id: "actions".into(),
                title: String::new(),
                content: Content::Buttons {
                    items: vec![
                        item("file_history.open_snapshot", "open"),
                        item("file_history.restore", "restore"),
                    ],
                },
                on_focus: None,
                bindings: bindings(),
            });
            Layout::ExpandedRow {
                row: list_id.into(),
                next: None,
                child: Box::new(Layout::Frame {
                    title: i18n::text("file_history.compare_current").into(),
                    child: Box::new(Layout::Split {
                        axis: Axis::Vertical,
                        children: vec![
                            LayoutItem {
                                size: Size::Flex(1),
                                node: comparison,
                            },
                            LayoutItem {
                                size: Size::Fixed(1),
                                node: Layout::Inline {
                                    id: "actions".into(),
                                },
                            },
                        ],
                    }),
                }),
            }
        } else if self.entries.is_empty() {
            panes.push(Pane {
                id: "empty".into(),
                title: String::new(),
                content: Content::Label {
                    text: i18n::text("file_history.empty").into(),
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
        let title_path = match self.scope {
            Scope::File => self.path.as_path(),
            Scope::Directory => &self.directory,
            Scope::Project => &self.project,
        };
        let menu = if self.confirming {
            let title = if let Some(selection) = self
                .comparison
                .as_ref()
                .and_then(|detail| detail.selection.as_ref())
            {
                format!(
                    "{} {}–{}",
                    i18n::text("file_history.confirm_selection"),
                    selection.start + 1,
                    selection.end
                )
            } else {
                i18n::text("file_history.confirm_restore").into()
            };
            Some(Menu {
                title,
                items: vec![
                    item("file_history.cancel", "cancel"),
                    item("file_history.confirm", "confirm"),
                ],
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
                    item("file_history.refresh", "refresh"),
                ],
                on_close: Some("cancel".into()),
            })
        } else {
            None
        };
        Panel {
            id: "builtin-file-history".into(),
            revision: self.revision,
            layout: Layout::Frame {
                title: format!(
                    "{} · {}",
                    i18n::text("file_history.title"),
                    title_path.display()
                ),
                child: Box::new(child),
            },
            panes,
            focus: focus.map(str::to_owned),
            focus_revision: if focus.is_some() { self.revision } else { 0 },
            hints: i18n::text(if expanded {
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
                        }.into(),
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

/// Name the event represented by `entry`, preferring explicit move and deletion semantics.
fn source(entry: &HistoryEntry) -> &'static str {
    i18n::text(match entry.kind {
        ChangeKind::Moved => "file_history.moved",
        ChangeKind::Deleted => "file_history.deleted",
        _ => match entry.source {
            HistorySource::Baseline => "file_history.baseline",
            HistorySource::Saved => "file_history.saved",
            HistorySource::Checkpoint => "file_history.checkpoint",
            HistorySource::BeforeRestore => "file_history.before_restore",
            HistorySource::ExternalChange => "file_history.external",
            HistorySource::FileOperation => "file_history.operation",
            HistorySource::ManualLabel => "file_history.manual_source",
        },
    })
}

/// Decode supported UTF-8 snapshots for comparison without changing their stored bytes.
pub(super) fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(bytes))
        .replace("\r\n", "\n")
}

/// Render the local capture date, with UTC as a fallback when the OS has no offset.
fn timestamp(milliseconds: u64) -> String {
    let date = time::OffsetDateTime::from_unix_timestamp((milliseconds / 1000) as i64)
        .unwrap_or(time::OffsetDateTime::UNIX_EPOCH)
        .to_offset(time::UtcOffset::current_local_offset().unwrap_or(time::UtcOffset::UTC));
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
fn item(key: &'static str, action: &str) -> MenuItem {
    MenuItem {
        label: i18n::text(key).into(),
        action: action.into(),
        argument: Value::Null,
        disabled: false,
    }
}

/// Keep list and comparison commands consistent with the Git panel's native routing.
fn bindings() -> Vec<KeyBinding> {
    [("m", "menu"), ("r", "restore"), ("o", "open")]
        .into_iter()
        .map(|(key, action)| KeyBinding {
            key: key.into(),
            action: action.into(),
            argument: Value::Null,
        })
        .collect()
}
