//! A frozen draft/disk comparison with an optional merge derived from the document's real base.

use super::native_panel::{Effect, NativePanel};
use crate::ui::components::comparison::{ComparisonPane, three_way, two_way};
use nanobug::{comparison, i18n};
use nanobug_plugin_sdk::panel::{
    Axis, Content, Layout, LayoutItem, MenuItem, Pane, Panel, Size, TextDocument,
};

/// Native input and comparison presentation; the workspace retains the guarded document target.
pub(in crate::grid) struct ConflictWindow {
    /// Existing native renderer owns Vim, IME, focus, scrolling and merge text projections.
    pub panel: NativePanel,
    /// Semantic actions are applied through the workspace's version-checked adapter.
    pub pending: Vec<Effect>,
    /// Latest explicit merge draft, never written to disk by this window.
    pub result: Option<String>,
}

impl ConflictWindow {
    /// Show exact `ours` and verified `disk`, optionally merging their proven common `base`.
    pub fn new(ours: String, disk: Option<String>, base: Option<String>, title: String) -> Self {
        let pane = |id: &str, key: &'static str, text: String| {
            ComparisonPane::new(
                id,
                i18n::text(key),
                TextDocument {
                    id: id.into(),
                    text,
                    read_only: true,
                    ..Default::default()
                },
            )
        };
        let result = base
            .as_ref()
            .zip(disk.as_ref())
            .map(|(base, disk)| comparison::merge(base, &ours, disk).result);
        let ours_pane = pane("conflict-ours", "file_sync.ours", ours.clone());
        let disk_pane = pane(
            "conflict-disk",
            if disk.is_some() {
                "file_sync.disk"
            } else {
                "file_sync.missing"
            },
            disk.clone().unwrap_or_default(),
        );
        let view = if let Some(text) = &result {
            let mut result_pane = pane("conflict-result", "file_sync.result", text.clone());
            result_pane.document.read_only = false;
            result_pane.document.draft = true;
            three_way(ours_pane, result_pane, disk_pane, "file-conflict")
        } else {
            let rows = comparison::compare(disk.as_deref().unwrap_or_default(), &ours);
            two_way(ours_pane, disk_pane, &rows.rows, "file-conflict")
        };
        let mut panes = view.panes;
        let item = |key: &'static str, action: &str| MenuItem {
            label: i18n::text(key).into(),
            action: action.into(),
            argument: serde_json::Value::Null,
            disabled: false,
        };
        let mut items = vec![
            item("file_sync.keep", "keep"),
            item(
                if disk.is_some() {
                    "file_sync.reload"
                } else {
                    "file_sync.recreate"
                },
                "reload",
            ),
        ];
        if result.is_some() {
            items.push(item("file_sync.apply_merge", "apply-merge"));
        }
        panes.push(Pane {
            id: "conflict-actions".into(),
            title: String::new(),
            content: Content::Buttons { items },
            on_focus: None,
            bindings: Vec::new(),
        });
        let frame = Panel {
            id: "builtin-file-conflict".into(),
            revision: 1,
            layout: Layout::Frame {
                title,
                child: Box::new(Layout::Split {
                    axis: Axis::Vertical,
                    children: vec![
                        LayoutItem {
                            size: Size::Flex(1),
                            node: view.layout,
                        },
                        LayoutItem {
                            size: Size::Fixed(3),
                            node: Layout::Pane {
                                id: "conflict-actions".into(),
                            },
                        },
                    ],
                }),
            },
            panes,
            focus: Some(
                if result.is_some() {
                    "conflict-result"
                } else {
                    "conflict-ours"
                }
                .into(),
            ),
            focus_revision: 1,
            on_escape: Some("keep".into()),
            hints: i18n::text("file_sync.hints").into(),
            ..Default::default()
        };
        let panel = NativePanel::new(&frame, 1, result.as_deref().unwrap_or_default());
        Self {
            panel,
            pending: Vec::new(),
            result,
        }
    }
}
