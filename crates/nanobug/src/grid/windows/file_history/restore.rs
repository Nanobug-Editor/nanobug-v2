//! A scrollable, cancel-by-default review of the visible restore targets.
use super::{HistoryWindow, view::item};
use nanobug::{
    filesystem::{display_path, normalized_path},
    i18n,
};
use nanobug_plugin_sdk::panel::{
    Axis, Content, KeyBinding, Layout, LayoutItem, ListColumn, Pane, Panel, Row, Size,
};

#[derive(Default, Clone, Copy)]
pub(in crate::grid) struct Options {
    pub paths: bool,
    pub remove: bool,
}

pub(in crate::grid) struct ReviewItem {
    pub path: std::path::PathBuf,
    pub destination: Option<std::path::PathBuf>,
    pub effect: &'static str,
    pub conflict: Option<String>,
}

pub(in crate::grid) struct Review {
    pub items: Vec<ReviewItem>,
    pub before: bool,
    pub has_moves: bool,
    pub has_creations: bool,
}

impl HistoryWindow {
    pub(super) fn restore_buttons(&self) -> Vec<nanobug_plugin_sdk::panel::MenuItem> {
        let mut items = vec![item("file_history.cancel", "cancel")];
        let (paths, remove, conflicts, eligible) = if let Some(review) = &self.review {
            let count = review.items.iter().filter(|i| i.conflict.is_some()).count();
            (
                review.has_moves,
                review.has_creations,
                count,
                count < review.items.len(),
            )
        } else if let Some(detail) = &self.comparison {
            let original = if detail.restore_before {
                detail
                    .entry
                    .previous_path
                    .as_ref()
                    .unwrap_or(&detail.entry.path)
            } else {
                &detail.entry.path
            };
            let paths = nanobug::filesystem::normalized_path(original)
                != nanobug::filesystem::normalized_path(&detail.path);
            let added = detail.restore_before
                && detail.entry.before == nanobug::file_history::Before::Absent;
            (
                paths && detail.selection.is_none() && !added,
                added && detail.selection.is_none(),
                0,
                true,
            )
        } else {
            return items;
        };
        for (enabled, checked, key, action) in [
            (
                paths,
                self.options.paths,
                "file_history.restore_paths",
                "restore_paths",
            ),
            (
                remove,
                self.options.remove,
                "file_history.restore_remove",
                "restore_remove",
            ),
        ] {
            if enabled {
                let mut option = item(key, action);
                option.label = format!("{} {}", if checked { "☑" } else { "☐" }, option.label);
                items.push(option);
            }
        }
        if eligible {
            if conflicts == 0 {
                items.push(item("file_history.confirm", "confirm"));
                items.push(item("file_history.restore_save", "confirm_save"));
            } else {
                items.push(item("file_history.restore_skip", "skip"));
                items.push(item("file_history.restore_skip_save", "skip_save"));
            }
        }
        items
    }

    pub(in crate::grid) fn review_restore(&mut self, mut review: Review) {
        review.items.sort_by_key(|i| i.conflict.is_none());
        self.review = Some(review);
        self.confirming = true;
        self.rebuild(Some("restore-plan"));
    }

    pub(super) fn review_frame(&self, review: &Review, focus: Option<&str>) -> Panel {
        let conflicts = review.items.iter().filter(|i| i.conflict.is_some()).count();
        let total = review.items.len();
        let title = format!(
            "{} · {} ({}) · {} {}",
            i18n::text("file_history.restore_plan"),
            i18n::text(if review.before {
                "file_history.before"
            } else {
                "file_history.after"
            }),
            total,
            i18n::text("file_history.restore_conflict"),
            conflicts
        );
        // Explorer roots can use a verbatim drive or UNC prefix while stored paths do not.
        // Keep the real paths in the plan, using a common spelling only to render the list.
        let project = normalized_path(&self.project);
        let relative = |path: &std::path::Path| {
            let path = normalized_path(path);
            display_path(path.strip_prefix(&project).unwrap_or(&path)).into_owned()
        };
        let rows = review
            .items
            .iter()
            .enumerate()
            .map(|(index, entry)| {
                let mut description = relative(&entry.path);
                if let Some(destination) = &entry.destination {
                    description.push_str(" → ");
                    description.push_str(&relative(destination));
                }
                let effect = if entry.conflict.is_some() {
                    "file_history.restore_conflict"
                } else {
                    entry.effect
                };
                let mut columns = vec![
                    ListColumn {
                        text: i18n::text(effect).into(),
                        weight: 22,
                    },
                    ListColumn {
                        text: description,
                        weight: 56,
                    },
                ];
                if conflicts > 0 {
                    columns.push(ListColumn {
                        text: entry.conflict.clone().unwrap_or_default(),
                        weight: 30,
                    });
                }
                Row {
                    id: index.to_string(),
                    columns,
                    ..Row::default()
                }
            })
            .collect();
        let items = self.restore_buttons();
        let bindings = items
            .iter()
            .map(|button| {
                let key = match button.action.as_str() {
                    "confirm" => "y",
                    "confirm_save" => "w",
                    "skip" => "s",
                    "skip_save" => "v",
                    "restore_paths" => "p",
                    "restore_remove" => "d",
                    _ => "c",
                };
                KeyBinding {
                    key: key.into(),
                    action: button.action.clone(),
                    argument: serde_json::Value::Null,
                }
            })
            .collect();
        Panel {
            id: "builtin-file-history-review".into(),
            revision: self.revision,
            layout: Layout::Frame {
                title,
                child: Box::new(Layout::Split {
                    axis: Axis::Vertical,
                    children: vec![
                        LayoutItem {
                            size: Size::Flex(1),
                            node: Layout::Inline {
                                id: "restore-plan".into(),
                            },
                        },
                        LayoutItem {
                            size: Size::Fixed(2),
                            node: Layout::Inline {
                                id: "restore-buttons".into(),
                            },
                        },
                    ],
                }),
            },
            panes: vec![
                Pane {
                    id: "restore-plan".into(),
                    title: String::new(),
                    content: Content::List {
                        rows,
                        header: vec![],
                        selected: Some("0".into()),
                        on_select: None,
                        on_activate: Some("cancel".into()),
                        on_reach_end: None,
                    },
                    on_focus: None,
                    bindings,
                },
                Pane {
                    id: "restore-buttons".into(),
                    title: String::new(),
                    content: Content::Buttons { items },
                    on_focus: None,
                    bindings: vec![],
                },
            ],
            focus: focus.map(str::to_owned),
            focus_revision: self.revision,
            hints: i18n::text("file_history.restore_hints").into(),
            on_escape: Some("cancel".into()),
            ..Default::default()
        }
    }
}
