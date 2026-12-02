//! Opt-in native panels: guests describe content; the host owns navigation and text editing.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

/// Native text panes with an internal action footer inside their ordinary window border.
pub const CONTRACT: &str = "native-panel-2026-12-01-4";
/// Native panels with file-tree metadata drawn using the host explorer components.
pub const FILE_TREE_CONTRACT: &str = "native-panel-2026-12-01-3";
/// Native panels with nested frames, inline content and fixed table headers.
pub const PREVIOUS_CONTRACT: &str = "native-panel-2026-12-01-2";
/// Earlier flat panels remain readable by hosts advertising the current contract.
pub const LEGACY_CONTRACT: &str = "native-panel-2026-12-01-1";

/// Accept only known panel generations no newer than the advertised host contract.
pub fn accepts_contract(host: &str, requested: &str) -> bool {
    match host {
        CONTRACT => matches!(
            requested,
            CONTRACT | FILE_TREE_CONTRACT | PREVIOUS_CONTRACT | LEGACY_CONTRACT
        ),
        FILE_TREE_CONTRACT => matches!(
            requested,
            FILE_TREE_CONTRACT | PREVIOUS_CONTRACT | LEGACY_CONTRACT
        ),
        PREVIOUS_CONTRACT => matches!(requested, PREVIOUS_CONTRACT | LEGACY_CONTRACT),
        LEGACY_CONTRACT => requested == LEGACY_CONTRACT,
        _ => false,
    }
}

/// A full workspace panel, leaving project tabs and the host footer visible.
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Panel {
    /// Stable identity for this panel's retained host state.
    pub id: String,
    /// Guest content revision; actions include this value and the host surface revision.
    pub revision: u64,
    /// Close the overlay without discarding retained native navigation or text.
    pub closed: bool,
    /// Native split allocation. A fixed one-row pane is rendered as a compact label.
    pub layout: Layout,
    /// Content referenced by layout leaves.
    pub panes: Vec<Pane>,
    /// Requested focused pane. Change `focus_revision` to explicitly move focus again.
    pub focus: Option<String>,
    /// Monotonic token for guest-requested focus changes.
    pub focus_revision: u64,
    /// Contextual shortcuts drawn by the host using its dimmed footer style.
    pub hints: String,
    /// Optional native action menu, layered over this panel.
    pub menu: Option<Menu>,
    /// Action to invoke when Escape is not consumed by a local editor mode or menu.
    pub on_escape: Option<String>,
    /// One explicit request to open a real file through the ordinary project editor.
    pub open_file: Option<OpenFileRequest>,
    /// Freeze named editable panes in the same native event that sends one of these actions.
    pub action_locks: BTreeMap<String, Vec<String>>,
    /// Continue freezes while guest asynchronous writes are outstanding; omitted panes unlock.
    pub locked_panes: Vec<String>,
}

/// Host file opening is project-bound, permission-checked and deduplicated by request ID.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct OpenFileRequest {
    pub id: u64,
    pub path: String,
}

/// Recursive arrangement using the same grid rectangles as ordinary windows.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum Layout {
    /// Native pane identified in `Panel::panes`.
    Pane { id: String },
    /// A text editor with a separately focusable button row inside the same window border.
    PaneWithFooter {
        /// Text pane supplying the title, retained document and editor focus.
        id: String,
        /// Buttons pane supplying actions and its own keyboard focus.
        footer: String,
        /// Reserved interior footer rows, from 1 to 8; clipped when the window is smaller.
        rows: usize,
    },
    /// List, label or buttons drawn directly inside a surrounding native window.
    Inline { id: String },
    /// A native window border enclosing a child layout with an inset content area.
    Frame {
        /// Container title, independent from its child pane titles.
        title: String,
        /// Nested content, clipped to the interior of this frame.
        child: Box<Layout>,
    },
    /// Ordered children allocated along an axis.
    Split {
        axis: Axis,
        children: Vec<LayoutItem>,
    },
}

impl Default for Layout {
    fn default() -> Self {
        Self::Pane { id: String::new() }
    }
}

/// Direction in which a split distributes available cells.
#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Axis {
    Horizontal,
    Vertical,
}

/// One sized child of a split.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct LayoutItem {
    /// Fixed cells or a relative share of remaining space.
    pub size: Size,
    /// Child layout.
    pub node: Layout,
}

/// Allocation policy, interpreted after fixed siblings have received their space.
#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[serde(tag = "type", content = "value", rename_all = "snake_case")]
pub enum Size {
    Fixed(usize),
    Flex(usize),
}

/// One host-drawn native window.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Pane {
    /// Stable identity used for focus, retained scroll and callbacks.
    pub id: String,
    /// Border title or compact single-row label.
    pub title: String,
    /// Native component content.
    pub content: Content,
    /// Notify the guest after this pane gains focus, including compact accordion headers.
    #[serde(default)]
    pub on_focus: Option<String>,
    /// Commands available in this pane's command/visual modes.
    #[serde(default)]
    pub bindings: Vec<KeyBinding>,
}

/// Content supported by the first native-panel contract.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum Content {
    /// A single-selection list or flattened tree with stable row identities.
    List {
        rows: Vec<Row>,
        /// Fixed column headings aligned with weighted row columns; empty keeps the legacy list.
        #[serde(default)]
        header: Vec<ListColumn>,
        #[serde(default)]
        selected: Option<String>,
        #[serde(default)]
        on_select: Option<String>,
        #[serde(default)]
        on_activate: Option<String>,
    },
    /// A real host-owned Vim document, editable or read-only.
    Text { document: TextDocument },
    /// Read-only explanatory text without a caret.
    Label { text: String },
    /// Native character buttons with the same action objects as menu entries.
    Buttons { items: Vec<MenuItem> },
}

/// One selectable tree/list row. Depth is visual hierarchy, never a filesystem path.
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Row {
    pub id: String,
    /// Plain-list label; file metadata supplies its own filename when present.
    pub text: String,
    /// Empty keeps `text` as the whole row; otherwise each column receives an independent clip.
    pub columns: Vec<ListColumn>,
    /// Explorer presentation metadata; never reads a path or grants filesystem access.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file: Option<FileRow>,
    pub depth: usize,
    /// `Some` draws a disclosure marker; guests own the expanded rows.
    pub expanded: Option<bool>,
    /// `Some` draws a persistent checkbox, independent from cursor selection.
    pub checked: Option<bool>,
    /// Highlight the actual current item independently from selected browsing.
    pub current: bool,
    pub disabled: bool,
}

/// Display-only file identity and trailing annotation for native explorer-style rows.
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct FileRow {
    /// Nonempty, NUL-free path of at most 8192 bytes; supplies the filename and icon instead of `Row.text`.
    pub path: String,
    /// Optional trailing annotation, at most 256 bytes with no control characters.
    pub decoration: String,
}

/// A weighted native list column whose text cannot displace its neighboring columns.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ListColumn {
    pub text: String,
    /// Relative share of row width after small per-column minima and separators are reserved.
    pub weight: usize,
}

/// Host-owned native text and its optional view-only presentation.
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct TextDocument {
    /// Stable identity distinct from the pane and any backing file.
    pub id: String,
    /// Revision of guest-provided text. Editable replacements require acknowledgement.
    pub revision: u64,
    /// Editable replacement applies only if this native document revision is still current.
    pub expected_revision: Option<u64>,
    /// Physical line to reveal when `reveal_revision` changes, independent of text refresh.
    pub reveal_line: Option<usize>,
    pub reveal_revision: u64,
    pub text: String,
    pub read_only: bool,
    /// Bind this text to the existing project-scoped durable module draft.
    pub draft: bool,
    /// Optional language filename for syntax and actual-file actions; never implies write access.
    pub path: Option<String>,
    pub presentation: TextPresentation,
    /// Receive edits with document identity, native revision and complete text.
    pub on_change: Option<String>,
}

/// Pure view metadata: alignment rows never become document text.
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct TextPresentation {
    pub gutter: GutterSide,
    /// Display row to physical zero-based source line; `None` is a blank spacer.
    pub rows: Vec<Option<usize>>,
    /// Per-source-line diff decorations.
    pub marks: Vec<LineMark>,
    /// Panes in one group share vertical display-row scroll, with independent columns.
    pub scroll_group: Option<String>,
}

/// Side carrying native line numbers.
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum GutterSide {
    #[default]
    Left,
    Right,
}

/// A half-open physical line range with one diff color role.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct LineMark {
    pub start: usize,
    pub end: usize,
    pub kind: ChangeKind,
}

/// Low-opacity difference colors supplied by the host theme.
#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ChangeKind {
    Added,
    Deleted,
    Modified,
}

/// A pane action enabled only outside text insertion and command/search prompts.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct KeyBinding {
    /// Vim-like single-key name, for example `m`, `s`, `Space` or `Ctrl+j`.
    pub key: String,
    pub action: String,
    #[serde(default)]
    pub argument: Value,
}

/// Native popup action list. Escape closes it before leaving the underlying pane.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Menu {
    pub title: String,
    pub items: Vec<MenuItem>,
    #[serde(default)]
    pub on_close: Option<String>,
}

/// Menu item shared by pointer activation and keyboard Enter.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct MenuItem {
    pub label: String,
    pub action: String,
    #[serde(default)]
    pub argument: Value,
    #[serde(default)]
    pub disabled: bool,
}

impl Panel {
    /// Reject malformed or unbounded native layouts before they reach host state.
    pub fn validate(&self) -> Result<(), String> {
        if self.id.is_empty()
            || self.id.len() > 256
            || self.panes.is_empty()
            || self.panes.len() > 64
        {
            return Err("Native panel needs a bounded identity and 1–64 panes".into());
        }
        let mut ids = BTreeSet::new();
        let mut bytes = 0usize;
        for pane in &self.panes {
            if pane.id.is_empty() || !ids.insert(pane.id.as_str()) || pane.bindings.len() > 64 {
                return Err("Native panel pane identities must be unique".into());
            }
            bytes += pane.title.len();
            match &pane.content {
                Content::List {
                    rows,
                    selected,
                    header,
                    ..
                } => {
                    let mut row_ids = BTreeSet::new();
                    if rows.len() > 100_000
                        || rows.iter().any(|r| {
                            r.id.is_empty() || r.depth > 128 || !row_ids.insert(r.id.as_str())
                        })
                    {
                        return Err("Native list rows exceed bounds or repeat identities".into());
                    }
                    if selected
                        .as_ref()
                        .is_some_and(|id| !row_ids.contains(id.as_str()))
                    {
                        return Err("Native list selection is not a row".into());
                    }
                    if rows.iter().any(|row| row.file.is_some()) {
                        validate_file_rows(rows, header)?;
                    }
                    bytes += rows
                        .iter()
                        .map(|r| {
                            r.id.len()
                                + r.text.len()
                                + r.file.as_ref().map_or(0, |file| {
                                    file.path.len() + file.decoration.len()
                                })
                                + r.columns
                                    .iter()
                                    .map(|column| column.text.len())
                                    .sum::<usize>()
                        })
                        .sum::<usize>();
                    bytes += header.iter().map(|column| column.text.len()).sum::<usize>();
                    if header.len() > 16
                        || header
                            .iter()
                            .any(|column| !(1..=1000).contains(&column.weight))
                        || rows.iter().any(|row| {
                            row.columns.len() > 16
                                || row
                                    .columns
                                    .iter()
                                    .any(|column| !(1..=1000).contains(&column.weight))
                        })
                    {
                        return Err(
                            "Native list columns need at most 16 columns with weights 1–1000"
                                .into(),
                        );
                    }
                }
                Content::Text { document } => {
                    if document.id.is_empty() || document.draft && document.read_only {
                        return Err("Native text needs an identity; drafts must be editable".into());
                    }
                    let lines = document.text.bytes().filter(|b| *b == b'\n').count() + 1;
                    if document.presentation.rows.len() > 1_000_000
                        || document
                            .presentation
                            .rows
                            .iter()
                            .flatten()
                            .any(|line| *line >= lines)
                    {
                        return Err("Native text row mapping is outside the document".into());
                    }
                    if document
                        .presentation
                        .marks
                        .iter()
                        .any(|mark| mark.start > mark.end || mark.end > lines)
                    {
                        return Err("Native text decoration is outside the document".into());
                    }
                    bytes += document.text.len();
                }
                Content::Label { text } => bytes += text.len(),
                Content::Buttons { items } => {
                    if items.len() > 64 {
                        return Err("Native button row exceeds 64 items".into());
                    }
                    bytes += items.iter().map(|item| item.label.len()).sum::<usize>();
                }
            }
        }
        if bytes > 16 * 1024 * 1024
            || self
                .focus
                .as_ref()
                .is_some_and(|id| !ids.contains(id.as_str()))
        {
            return Err("Native panel content or focus is invalid".into());
        }
        if self.action_locks.len() > 64 || self.locked_panes.len() > 64
            || self.action_locks.values().any(|panes| panes.len() > 64)
            || self.locked_panes.iter().chain(self.action_locks.values().flatten()).any(|id| !self.panes.iter().any(|pane| pane.id == *id && matches!(&pane.content, Content::Text { document } if !document.read_only)))
        {
            return Err("Native action locks must name bounded editable panes".into());
        }
        let mut leaves = BTreeSet::new();
        fn walk<'a>(
            node: &'a Layout,
            depth: usize,
            ids: &BTreeSet<&str>,
            leaves: &mut BTreeSet<&'a str>,
            panes: &[Pane],
            bytes: &mut usize,
        ) -> Result<(), String> {
            if depth > 16 {
                return Err("Native layout nesting exceeds 16".into());
            }
            match node {
                Layout::PaneWithFooter { id, footer, rows } => {
                    if !(1..=8).contains(rows)
                        || !panes.iter().any(|pane| {
                            pane.id == *id && matches!(pane.content, Content::Text { .. })
                        })
                        || !panes.iter().any(|pane| {
                            pane.id == *footer && matches!(pane.content, Content::Buttons { .. })
                        })
                    {
                        return Err(
                            "Native window footers require a text pane, buttons and 1–8 rows"
                                .into(),
                        );
                    }
                    for pane in [id, footer] {
                        if !ids.contains(pane.as_str()) || !leaves.insert(pane.as_str()) {
                            return Err("Native layout has an unknown or repeated pane".into());
                        }
                    }
                }
                Layout::Pane { id } | Layout::Inline { id } => {
                    if !ids.contains(id.as_str()) || !leaves.insert(id.as_str()) {
                        return Err("Native layout has an unknown or repeated pane".into());
                    }
                    if matches!(node, Layout::Inline { .. })
                        && panes.iter().any(|pane| {
                            pane.id == *id && matches!(pane.content, Content::Text { .. })
                        })
                    {
                        return Err("Native text editors require their ordinary pane frame".into());
                    }
                }
                Layout::Frame { title, child } => {
                    *bytes += title.len();
                    walk(child, depth + 1, ids, leaves, panes, bytes)?;
                }
                Layout::Split { children, .. } => {
                    if children.is_empty() || children.len() > 64 {
                        return Err("Native split needs 1–64 children".into());
                    }
                    for child in children {
                        if matches!(child.size, Size::Fixed(0) | Size::Flex(0)) {
                            return Err("Native split size must be positive".into());
                        }
                        walk(&child.node, depth + 1, ids, leaves, panes, bytes)?;
                    }
                }
            }
            Ok(())
        }
        walk(&self.layout, 0, &ids, &mut leaves, &self.panes, &mut bytes)?;
        if bytes > 16 * 1024 * 1024 {
            return Err("Native panel content exceeds its text budget".into());
        }
        if self
            .menu
            .as_ref()
            .is_some_and(|menu| menu.items.len() > 128)
        {
            return Err("Native menu exceeds 128 items".into());
        }
        Ok(())
    }

    /// Check the action against the currently published pane/menu declaration.
    pub fn validated_action(&self, pane: &str, action: &str) -> bool {
        if pane == "@panel" {
            return self.on_escape.as_deref() == Some(action);
        }
        if pane == "@menu" {
            return self.menu.as_ref().is_some_and(|menu| {
                menu.on_close.as_deref() == Some(action)
                    || menu
                        .items
                        .iter()
                        .any(|item| !item.disabled && item.action == action)
            });
        }
        self.panes
            .iter()
            .find(|p| p.id == pane)
            .is_some_and(|pane| {
                pane.on_focus.as_deref() == Some(action)
                    || pane.bindings.iter().any(|binding| binding.action == action)
                    || match &pane.content {
                        Content::List {
                            on_select,
                            on_activate,
                            ..
                        } => {
                            on_select.as_deref() == Some(action)
                                || on_activate.as_deref() == Some(action)
                        }
                        Content::Text { document } => document.on_change.as_deref() == Some(action),
                        Content::Label { .. } => false,
                        Content::Buttons { items } => items
                            .iter()
                            .any(|item| !item.disabled && item.action == action),
                    }
            })
    }
}

/// File trees share one explorer layout, so every row must form a valid visible preorder.
fn validate_file_rows(rows: &[Row], header: &[ListColumn]) -> Result<(), String> {
    if !header.is_empty() || rows.iter().any(|row| !row.columns.is_empty()) {
        return Err("Native file rows cannot use list columns or fixed headers".into());
    }
    let mut ancestors = Vec::new();
    for row in rows {
        if row.depth > ancestors.len() {
            return Err("Native file trees must start at depth zero and cannot skip levels".into());
        }
        ancestors.truncate(row.depth);
        if row.depth > 0 && ancestors.last() != Some(&true) {
            return Err("Native file tree children need an expanded parent row".into());
        }
        ancestors.push(row.expanded == Some(true));
        if let Some(file) = &row.file {
            if file.path.is_empty() || file.path.len() > 8192 || file.path.contains('\0') {
                return Err("Native file paths need 1–8192 bytes without NUL".into());
            }
            if file.decoration.len() > 256 || file.decoration.chars().any(char::is_control) {
                return Err("Native file annotations need at most 256 bytes without controls".into());
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod column_tests {
    use super::*;

    #[test]
    fn native_file_rows_validate_metadata_and_visible_preorder() {
        let value = serde_json::json!({
            "id":"files", "layout":{"type":"pane", "id":"list"},
            "panes":[{"id":"list", "title":"Files", "content":{
                "type":"list", "rows":[
                    {"id":"dir", "text":"src", "expanded":true,
                        "file":{"path":"src", "decoration":""}},
                    {"id":"file", "text":"main.rs", "depth":1,
                        "file":{"path":"src/main.rs", "decoration":"M [2]"}}
                ]
            }}]
        });
        let parsed: Panel = serde_json::from_value(value.clone())
            .expect("native file metadata is supported on visible tree rows");
        parsed.validate().unwrap();
        let mut grouped = value.clone();
        grouped["panes"][0]["content"]["rows"][0]["file"] = serde_json::Value::Null;
        serde_json::from_value::<Panel>(grouped.clone()).unwrap().validate().unwrap();
        grouped["panes"][0]["content"]["rows"][0]["expanded"] = serde_json::json!(false);
        assert!(serde_json::from_value::<Panel>(grouped).unwrap().validate().is_err());
        let mut plain = value.clone();
        for row in plain["panes"][0]["content"]["rows"].as_array_mut().unwrap() {
            row["file"] = serde_json::Value::Null;
            row["depth"] = serde_json::json!(4);
            row["expanded"] = serde_json::Value::Null;
        }
        // Legacy lists use depth only for indentation, without requiring real tree ancestors.
        serde_json::from_value::<Panel>(plain).unwrap().validate().unwrap();
        for (pointer, invalid) in [
            ("/panes/0/content/rows/0/depth", serde_json::json!(1)),
            ("/panes/0/content/rows/1/depth", serde_json::json!(2)),
            ("/panes/0/content/rows/0/expanded", serde_json::Value::Null),
            ("/panes/0/content/rows/0/expanded", serde_json::json!(false)),
            ("/panes/0/content/rows/1/file/path", serde_json::json!("")),
            ("/panes/0/content/rows/1/file/path", serde_json::json!("bad\0name")),
            ("/panes/0/content/rows/1/file/path", serde_json::json!("x".repeat(8193))),
            ("/panes/0/content/rows/1/file/decoration", serde_json::json!("x".repeat(257))),
            ("/panes/0/content/rows/1/file/decoration", serde_json::json!("M\nA")),
        ] {
            let mut invalid_value = value.clone();
            // The first row defaults to depth zero in legacy payloads.
            if pointer.ends_with("/0/depth") {
                invalid_value["panes"][0]["content"]["rows"][0]["depth"] = invalid;
            } else {
                *invalid_value.pointer_mut(pointer).unwrap() = invalid;
            }
            let invalid_panel: Panel = serde_json::from_value(invalid_value).unwrap();
            assert!(invalid_panel.validate().is_err(), "invalid metadata accepted: {pointer}");
        }
        let mut columns = value.clone();
        columns["panes"][0]["content"]["rows"][1]["columns"] =
            serde_json::json!([{"text":"conflicting column", "weight":1}]);
        assert!(serde_json::from_value::<Panel>(columns).unwrap().validate().is_err());
        let mut heading = value.clone();
        heading["panes"][0]["content"]["header"] =
            serde_json::json!([{"text":"conflicting header", "weight":1}]);
        assert!(serde_json::from_value::<Panel>(heading).unwrap().validate().is_err());
        let mut oversized = value.clone();
        oversized["panes"][0]["title"] = serde_json::json!("x".repeat(16 * 1024 * 1024 - 20));
        assert!(serde_json::from_value::<Panel>(oversized).unwrap().validate().is_err());
        let legacy: Row = serde_json::from_str(r#"{"id":"legacy","text":"ordinary list"}"#).unwrap();
        assert!(legacy.file.is_none());
        assert!(serde_json::to_value(legacy).unwrap().get("file").is_none());
    }

    #[test]
    fn text_window_footer_validates_identity_content_and_bounded_rows() {
        let value = serde_json::json!({
            "id":"compose", "layout":{"type":"pane_with_footer", "id":"text", "footer":"actions", "rows":2},
            "panes":[
                {"id":"text", "title":"Commit", "content":{"type":"text", "document":{"id":"draft"}}},
                {"id":"actions", "title":"", "content":{"type":"buttons", "items":[{"label":"&Commit", "action":"commit"}]}}
            ]
        });
        let parsed: Panel =
            serde_json::from_value(value.clone()).expect("text panes support an internal footer");
        parsed.validate().unwrap();
        for (field, invalid) in [
            ("rows", serde_json::json!(0)),
            ("rows", serde_json::json!(9)),
            ("footer", serde_json::json!("missing")),
            ("footer", serde_json::json!("text")),
            ("id", serde_json::json!("actions")),
        ] {
            let mut invalid_value = value.clone();
            invalid_value["layout"][field] = invalid;
            assert!(
                serde_json::from_value::<Panel>(invalid_value)
                    .unwrap()
                    .validate()
                    .is_err()
            );
        }
        let mut invalid_value = value;
        invalid_value["panes"][1]["content"] =
            serde_json::json!({"type":"label", "text":"not buttons"});
        assert!(
            serde_json::from_value::<Panel>(invalid_value)
                .unwrap()
                .validate()
                .is_err()
        );
    }

    #[test]
    fn nested_native_windows_accept_inline_table_headers_without_changing_legacy_lists() {
        let value = serde_json::json!({
            "id": "history",
            "layout": {"type":"frame", "title":"History", "child":{
                "type":"frame", "title":"Details", "child":{"type":"inline", "id":"list"}
            }},
            "panes":[{"id":"list", "title":"", "content":{
                "type":"list", "header":[{"text":"Subject", "weight":5}],
                "rows":[{"id":"commit", "text":"Selected commit"}]
            }}]
        });
        let parsed = serde_json::from_value::<Panel>(value)
            .expect("nested windows and inline table headers are a supported native composition");
        parsed.validate().unwrap();
        let legacy = serde_json::from_str::<Content>(r#"{"type":"list","rows":[]}"#).unwrap();
        assert!(matches!(legacy, Content::List { header, .. } if header.is_empty()));
    }

    #[test]
    fn native_nested_window_titles_and_headers_obey_content_limits() {
        let mut panel = panel(vec![]);
        panel.layout = Layout::Frame {
            title: "History".into(),
            child: Box::new(Layout::Inline { id: "list".into() }),
        };
        let Content::List { header, .. } = &mut panel.panes[0].content else {
            unreachable!()
        };
        header.push(ListColumn {
            text: "Subject".into(),
            weight: 0,
        });
        assert!(panel.validate().is_err());
        let Content::List { header, .. } = &mut panel.panes[0].content else {
            unreachable!()
        };
        header[0].weight = 1;
        assert!(panel.validate().is_ok());
        let Layout::Frame { title, .. } = &mut panel.layout else {
            unreachable!()
        };
        *title = "x".repeat(16 * 1024 * 1024 + 1);
        assert!(panel.validate().is_err());
        panel.layout = Layout::Inline { id: "list".into() };
        panel.panes[0].content = Content::Text {
            document: TextDocument {
                id: "editor".into(),
                ..Default::default()
            },
        };
        assert!(
            panel.validate().is_err(),
            "inline strips must not bypass editor window geometry"
        );
    }

    fn panel(columns: Vec<ListColumn>) -> Panel {
        Panel {
            id: "columns".into(),
            layout: Layout::Pane { id: "list".into() },
            panes: vec![Pane {
                id: "list".into(),
                title: String::new(),
                on_focus: None,
                bindings: vec![],
                content: Content::List {
                    header: vec![],
                    rows: vec![Row {
                        id: "row".into(),
                        columns,
                        ..Default::default()
                    }],
                    selected: None,
                    on_select: None,
                    on_activate: None,
                },
            }],
            ..Default::default()
        }
    }

    #[test]
    fn native_list_columns_validate_shape_and_total_text_budget() {
        assert!(
            panel(vec![ListColumn {
                text: "visible".into(),
                weight: 5
            }])
            .validate()
            .is_ok()
        );
        assert!(
            panel(
                (0..17)
                    .map(|_| ListColumn {
                        text: String::new(),
                        weight: 1
                    })
                    .collect()
            )
            .validate()
            .is_err()
        );
        for weight in [0, 1001, usize::MAX] {
            assert!(
                panel(vec![ListColumn {
                    text: String::new(),
                    weight
                }])
                .validate()
                .is_err()
            );
        }
        assert!(
            panel(vec![ListColumn {
                text: "x".repeat(16 * 1024 * 1024 + 1),
                weight: 1
            }])
            .validate()
            .is_err()
        );
        assert!(
            serde_json::from_str::<ListColumn>(r#"{"text":"x","weight":1,"unknown":true}"#)
                .is_err()
        );
        assert!(
            serde_json::from_str::<Row>(r#"{"id":"old","text":"legacy"}"#)
                .unwrap()
                .columns
                .is_empty()
        );
    }
}
