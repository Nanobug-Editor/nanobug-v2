//! Opt-in native panels: guests describe content; the host owns navigation and text editing.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

mod expanded;
mod icons;
mod layout;
mod lists;
mod navigation;
mod pagination;
mod publisher;
mod retained_rows;
pub use publisher::PanelPublisher;
mod resources;
mod rows;
mod shared;
pub use lists::ListSnapshotCache;
pub use resources::NativeResourceAdapter;
pub use rows::{RowSlice, Rows};
pub use shared::Shared;

/// Native panels with opt-in inline button panes in frame title bars.
pub const CONTRACT: &str = "native-panel-2026-12-19-1";
/// Native panels with host-owned complete comparison snapshots and compact row projections.
pub const COMPARISON_CONTRACT: &str = "native-panel-2026-12-08-1";
/// Column emphasis can change without republishing list data.
pub const COLUMN_EMPHASIS_CONTRACT: &str = "native-panel-2026-12-07-1";
/// Native panels with shared editable documents, file actions, and workspace services.
pub const SHARED_DOCUMENT_CONTRACT: &str = "native-panel-2026-12-06-2";
/// Native panels with fixed-target cascading context menus and pointer context events.
pub const CONTEXT_MENU_CONTRACT: &str = "native-panel-2026-12-06-1";
/// Native panels with bounded metadata-only action callbacks for navigation commands.
pub const METADATA_ACTIONS_CONTRACT: &str = "native-panel-2026-12-05-4";
/// Native panels with compact row-state projections and Canvas tri-state checkboxes.
pub const CHECKBOX_CONTRACT: &str = "native-panel-2026-12-05-3";
/// Earlier row-state overrides without Canvas tri-state checkboxes.
pub const ROW_STATES_CONTRACT: &str = "native-panel-2026-12-05-2";
/// Native panels with view-only placeholders for empty text documents.
pub const PLACEHOLDER_CONTRACT: &str = "native-panel-2026-12-05-1";
/// Native panels with host-owned synchronized unchanged-region folding.
pub const UNCHANGED_FOLDING_CONTRACT: &str = "native-panel-2026-12-04-3";
/// Native panels with opt-in navigation-only Normal mode for text fields.
pub const NORMAL_NAVIGATION_CONTRACT: &str = "native-panel-2026-12-04-2";
/// Native panels whose text panes can reclaim the entire line-number gutter.
pub const HIDDEN_GUTTER_CONTRACT: &str = "native-panel-2026-12-04-1";
/// Native panels with opt-in selection backgrounds retained independently of keyboard focus.
pub const RETAINED_SELECTION_CONTRACT: &str = "native-panel-2026-12-03-5";
/// Native panels with bounded automatic pagination and append-only list snapshots.
pub const PAGINATION_CONTRACT: &str = "native-panel-2026-12-03-4";
/// Native panels with opt-in soft wrapping for unaligned text panes.
pub const SOFT_WRAP_CONTRACT: &str = "native-panel-2026-12-03-3";
/// Native panels with compact tree-fold projections over immutable full-row baselines.
pub const TREE_PROJECTION_CONTRACT: &str = "native-panel-2026-12-03-2";
/// Native panels with bounded plugin-owned vector artwork for tree rows.
pub const SVG_ICONS_CONTRACT: &str = "native-panel-2026-12-03-1";
/// Native panels with explicitly selected host-owned tree icons.
pub const HOST_ICONS_CONTRACT: &str = "native-panel-2026-12-02-5";
/// Native panels with up to three following history rows below expanded details.
pub const FOLLOWING_ROWS_CONTRACT: &str = "native-panel-2026-12-02-4";
/// Native panels with details expanded between adjacent rows and continuous graph lanes.
pub const EXPANDED_CONTRACT: &str = "native-panel-2026-12-02-3";
/// Maximum complete following rows in an expanded detail's bottom list.
pub const MAX_EXPANDED_NEXT_ROWS: usize = 3;
/// Native panels with bounded topology graphs and immutable list-row references.
pub const GRAPH_CONTRACT: &str = "native-panel-2026-12-02-2";
/// Native panels with passive warnings and the bounded large-document transport.
pub const NOTICE_CONTRACT: &str = "native-panel-2026-12-02-1";
/// Native text panes with an internal action footer inside their ordinary window border.
pub const FOOTER_CONTRACT: &str = "native-panel-2026-12-01-4";
/// Native panels with file-tree metadata drawn using the host explorer components.
pub const FILE_TREE_CONTRACT: &str = "native-panel-2026-12-01-3";
/// Native panels with nested frames, inline content and fixed table headers.
pub const PREVIOUS_CONTRACT: &str = "native-panel-2026-12-01-2";
/// Earlier flat panels remain readable by hosts advertising the current contract.
pub const LEGACY_CONTRACT: &str = "native-panel-2026-12-01-1";

/// Accept only known panel generations no newer than the advertised host contract.
pub fn accepts_contract(host: &str, requested: &str) -> bool {
    match host {
        CONTRACT => requested == CONTRACT || accepts_contract(COMPARISON_CONTRACT, requested),
        COMPARISON_CONTRACT => {
            requested == COMPARISON_CONTRACT
                || accepts_contract(COLUMN_EMPHASIS_CONTRACT, requested)
        }
        COLUMN_EMPHASIS_CONTRACT => {
            requested == COLUMN_EMPHASIS_CONTRACT
                || accepts_contract(SHARED_DOCUMENT_CONTRACT, requested)
        }
        SHARED_DOCUMENT_CONTRACT => {
            requested == SHARED_DOCUMENT_CONTRACT
                || accepts_contract(CONTEXT_MENU_CONTRACT, requested)
        }
        CONTEXT_MENU_CONTRACT => {
            requested == CONTEXT_MENU_CONTRACT
                || accepts_contract(METADATA_ACTIONS_CONTRACT, requested)
        }
        METADATA_ACTIONS_CONTRACT => {
            requested == METADATA_ACTIONS_CONTRACT || accepts_contract(CHECKBOX_CONTRACT, requested)
        }
        CHECKBOX_CONTRACT => {
            requested == CHECKBOX_CONTRACT || accepts_contract(ROW_STATES_CONTRACT, requested)
        }
        ROW_STATES_CONTRACT => {
            requested == ROW_STATES_CONTRACT || accepts_contract(PLACEHOLDER_CONTRACT, requested)
        }
        PLACEHOLDER_CONTRACT => {
            requested == PLACEHOLDER_CONTRACT
                || accepts_contract(UNCHANGED_FOLDING_CONTRACT, requested)
        }
        UNCHANGED_FOLDING_CONTRACT => {
            requested == UNCHANGED_FOLDING_CONTRACT
                || accepts_contract(NORMAL_NAVIGATION_CONTRACT, requested)
        }
        NORMAL_NAVIGATION_CONTRACT => {
            requested == NORMAL_NAVIGATION_CONTRACT
                || accepts_contract(HIDDEN_GUTTER_CONTRACT, requested)
        }
        HIDDEN_GUTTER_CONTRACT => {
            requested == HIDDEN_GUTTER_CONTRACT
                || accepts_contract(RETAINED_SELECTION_CONTRACT, requested)
        }
        RETAINED_SELECTION_CONTRACT => {
            requested == RETAINED_SELECTION_CONTRACT
                || accepts_contract(PAGINATION_CONTRACT, requested)
        }
        PAGINATION_CONTRACT => matches!(
            requested,
            PAGINATION_CONTRACT
                | SOFT_WRAP_CONTRACT
                | TREE_PROJECTION_CONTRACT
                | SVG_ICONS_CONTRACT
                | HOST_ICONS_CONTRACT
                | FOLLOWING_ROWS_CONTRACT
                | EXPANDED_CONTRACT
                | GRAPH_CONTRACT
                | NOTICE_CONTRACT
                | FOOTER_CONTRACT
                | FILE_TREE_CONTRACT
                | PREVIOUS_CONTRACT
                | LEGACY_CONTRACT
        ),
        SOFT_WRAP_CONTRACT => {
            accepts_contract(TREE_PROJECTION_CONTRACT, requested) || requested == SOFT_WRAP_CONTRACT
        }
        TREE_PROJECTION_CONTRACT => {
            accepts_contract(SVG_ICONS_CONTRACT, requested) || requested == TREE_PROJECTION_CONTRACT
        }
        SVG_ICONS_CONTRACT => {
            accepts_contract(HOST_ICONS_CONTRACT, requested) || requested == SVG_ICONS_CONTRACT
        }
        HOST_ICONS_CONTRACT => {
            accepts_contract(FOLLOWING_ROWS_CONTRACT, requested) || requested == HOST_ICONS_CONTRACT
        }
        FOLLOWING_ROWS_CONTRACT => matches!(
            requested,
            FOLLOWING_ROWS_CONTRACT
                | EXPANDED_CONTRACT
                | GRAPH_CONTRACT
                | NOTICE_CONTRACT
                | FOOTER_CONTRACT
                | FILE_TREE_CONTRACT
                | PREVIOUS_CONTRACT
                | LEGACY_CONTRACT
        ),
        EXPANDED_CONTRACT => matches!(
            requested,
            EXPANDED_CONTRACT
                | GRAPH_CONTRACT
                | NOTICE_CONTRACT
                | FOOTER_CONTRACT
                | FILE_TREE_CONTRACT
                | PREVIOUS_CONTRACT
                | LEGACY_CONTRACT
        ),
        GRAPH_CONTRACT => matches!(
            requested,
            GRAPH_CONTRACT
                | NOTICE_CONTRACT
                | FOOTER_CONTRACT
                | FILE_TREE_CONTRACT
                | PREVIOUS_CONTRACT
                | LEGACY_CONTRACT
        ),
        NOTICE_CONTRACT => matches!(
            requested,
            NOTICE_CONTRACT
                | FOOTER_CONTRACT
                | FILE_TREE_CONTRACT
                | PREVIOUS_CONTRACT
                | LEGACY_CONTRACT
        ),
        FOOTER_CONTRACT => matches!(
            requested,
            FOOTER_CONTRACT | FILE_TREE_CONTRACT | PREVIOUS_CONTRACT | LEGACY_CONTRACT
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

/// Whether `contract` includes the bounded large-document transport introduced with notices.
pub fn supports_large_documents(contract: &str) -> bool {
    matches!(
        contract,
        CONTRACT
            | COMPARISON_CONTRACT
            | COLUMN_EMPHASIS_CONTRACT
            | SHARED_DOCUMENT_CONTRACT
            | CONTEXT_MENU_CONTRACT
            | METADATA_ACTIONS_CONTRACT
            | CHECKBOX_CONTRACT
            | ROW_STATES_CONTRACT
            | PLACEHOLDER_CONTRACT
            | UNCHANGED_FOLDING_CONTRACT
            | NORMAL_NAVIGATION_CONTRACT
            | HIDDEN_GUTTER_CONTRACT
            | RETAINED_SELECTION_CONTRACT
            | PAGINATION_CONTRACT
            | SOFT_WRAP_CONTRACT
            | TREE_PROJECTION_CONTRACT
            | SVG_ICONS_CONTRACT
            | HOST_ICONS_CONTRACT
            | FOLLOWING_ROWS_CONTRACT
            | EXPANDED_CONTRACT
            | GRAPH_CONTRACT
            | NOTICE_CONTRACT
    )
}

/// A full workspace panel, leaving project tabs and the host footer visible.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq, Hash)]
#[serde(default, deny_unknown_fields)]
pub struct Panel {
    /// Command owning the visible activity when a module contributes multiple buttons.
    /// This only selects the button. It never invokes a command or changes panel identity.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub activity_command: Option<String>,
    /// Apply row-declared muted columns except on selected rows. This is a view-only preference.
    pub dim_column_styles: bool,
    /// Inline button bars docked on a frame's top edge, with an optional emphasized item index.
    /// The first child of a two-item vertical split reserves one fallback row for narrow frames.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub frame_toolbars: BTreeMap<String, Option<usize>>,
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
    /// Optional immutable list versions by pane ID; retained rows are resolved before publication.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub list_snapshots: BTreeMap<String, ListSnapshot>,
    /// At most 32 named, self-contained SVG icons (4096 bytes each); rows reference their keys.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub svg_icons: BTreeMap<String, String>,
    /// Requested focused pane. Change `focus_revision` to explicitly move focus again.
    pub focus: Option<String>,
    /// Monotonic token for guest-requested focus changes.
    pub focus_revision: u64,
    /// List pane IDs whose selected row keeps its background when unfocused; borders and cursors still follow focus.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub retained_selections: Vec<String>,
    /// List pane -> full baseline list. Related inline lists share one stable host-owned selection.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub selection_groups: BTreeMap<String, String>,
    /// Contextual shortcuts drawn by the host using its dimmed footer style.
    pub hints: String,
    /// Passive warning shown once for each notice identity, without allocating a content row.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub notice: Option<Notice>,
    /// Optional native action menu, layered over this panel.
    pub menu: Option<Menu>,
    /// Fixed-target cascading menu. Mutually exclusive with the legacy flat declaration.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub context_menu: Option<crate::menu::ContextMenu>,
    /// Action to invoke when Escape is not consumed by a local editor mode or menu.
    pub on_escape: Option<String>,
    /// Up to 64 action IDs whose callbacks omit document text but retain focus, identity and selection.
    /// Document on_change notifications always include their changed text independently of this policy.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub metadata_actions: Vec<String>,
    /// One explicit request to open a real file through the ordinary project editor.
    pub open_file: Option<OpenFileRequest>,
    /// Freeze named editable panes in the same native event that sends one of these actions.
    pub action_locks: BTreeMap<String, Vec<String>>,
    /// Continue freezes while guest asynchronous writes are outstanding; omitted panes unlock.
    pub locked_panes: Vec<String>,
    /// Validated sparse host projections; never a guest-encoded field or mutable row baseline.
    #[serde(skip)]
    pub row_overlays: BTreeMap<String, crate::RowOverlay>,
    /// Trusted (prior projection revision, prefix length) for extending a native table index.
    #[serde(skip)]
    pub row_appends: BTreeMap<String, (u64, usize)>,
}

/// A complete row baseline or a reference to the exact previous version of the same list pane.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq, Hash)]
#[serde(deny_unknown_fields)]
pub struct ListSnapshot {
    /// Monotonically increasing row version; changing metadata alone does not change this version.
    pub revision: u64,
    /// Reuse cached rows; `Content::List.rows` must be empty while other list metadata stays present.
    pub retain_rows: bool,
    /// Append `Content::List.rows` to this exact cached revision, producing the newer `revision`.
    /// Mutually exclusive with `retain_rows`; the host rejects stale bases or repeated row IDs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub append_from: Option<u64>,
    /// Collapse these directory IDs in the complete baseline without retransmitting its rows.
    /// The host applies folds after cache resolution and removes this declaration from the rendered pane.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub collapsed: Vec<String>,
    /// Complete live overrides by zero-based baseline row index; omitted rows keep baseline state.
    /// Applying overrides never changes the baseline revision or retained row data.
    #[serde(
        default,
        skip_serializing_if = "BTreeMap::is_empty",
        deserialize_with = "decode_row_states"
    )]
    pub row_states: BTreeMap<usize, ListRowState>,
}

/// Tagged wire envelopes buffer JSON map keys as strings before decoding their numeric indices.
fn decode_row_states<'de, D: serde::Deserializer<'de>>(
    decoder: D,
) -> Result<BTreeMap<usize, ListRowState>, D::Error> {
    let encoded = BTreeMap::<String, ListRowState>::deserialize(decoder)?;
    encoded
        .into_iter()
        .map(|(index, state)| {
            let value = index.parse::<usize>().map_err(serde::de::Error::custom)?;
            if value.to_string() != index {
                return Err(serde::de::Error::custom("Noncanonical native row index"));
            }
            Ok((value, state))
        })
        .collect()
}

/// Small visual state for an existing row. Identity, actions, file paths and geometry stay immutable.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq, Hash)]
#[serde(default, deny_unknown_fields)]
pub struct ListRowState {
    /// Persistent accent marker, independent of the browsing cursor.
    pub current: bool,
    /// Optional replacement for a file row's status annotation; other row types reject it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub decoration: Option<String>,
    /// Override an existing Canvas checkbox without changing its position or introducing a control.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub checkbox: Option<CheckState>,
}

/// Semantic selection for the host's one-column Canvas checkbox; guests own aggregation.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize, Hash)]
#[serde(rename_all = "snake_case")]
pub enum CheckState {
    /// Nothing selected in this file or subtree.
    Unchecked,
    /// Every change in this file or subtree is selected.
    Checked,
    /// Only some changes or descendants are selected.
    Mixed,
}

/// One bounded warning anchored to the upper-right of the panel's content viewport.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq, Hash)]
#[serde(deny_unknown_fields)]
pub struct Notice {
    /// Change for a new warning; retain across ordinary focus, selection and redraw publications.
    pub id: u64,
    /// Plain text warning, at most 8192 bytes; the host wraps and clips its passive popup.
    pub message: String,
}

/// Host file opening is project-bound, permission-checked and deduplicated by request ID.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq, Hash)]
#[serde(deny_unknown_fields)]
pub struct OpenFileRequest {
    pub id: u64,
    pub path: String,
}

/// Recursive arrangement using the same grid rectangles as ordinary windows.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq, Hash)]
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
    /// Expand details between one table row and its following rows, extending the leading graph lanes.
    ExpandedRow {
        /// One inline list row, optionally with column headings, at the top of the allocation.
        row: String,
        /// Optional list of 1–3 following rows without headings, anchored to the bottom.
        next: Option<String>,
        /// Detail panes occupy the intervening height to the right of the row's graph slot.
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
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum Axis {
    Horizontal,
    Vertical,
}

/// One sized child of a split.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq, Hash)]
#[serde(deny_unknown_fields)]
pub struct LayoutItem {
    /// Fixed cells or a relative share of remaining space.
    pub size: Size,
    /// Child layout.
    pub node: Layout,
}

/// Allocation policy, interpreted after fixed siblings have received their space.
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq, Hash)]
#[serde(tag = "type", content = "value", rename_all = "snake_case")]
pub enum Size {
    Fixed(usize),
    Flex(usize),
}

/// One host-drawn native window.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq, Hash)]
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
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq, Hash)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum Content {
    /// A single-selection list or flattened tree with stable row identities.
    List {
        rows: Rows,
        /// Fixed column headings aligned with weighted row columns; empty keeps the legacy list.
        #[serde(default)]
        header: Vec<ListColumn>,
        #[serde(default)]
        selected: Option<String>,
        #[serde(default)]
        on_select: Option<String>,
        #[serde(default)]
        on_activate: Option<String>,
        /// Optional pagination action, rate-limited per loaded tail when input approaches its end.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        on_reach_end: Option<String>,
    },
    /// A real host-owned Vim document, editable or read-only.
    Text { document: Shared<TextDocument> },
    /// Read-only explanatory text without a caret.
    Label { text: String },
    /// Native character buttons with the same action objects as menu entries.
    Buttons { items: Vec<MenuItem> },
}

/// A semantic file-name foreground. Independent of focus, selection and badges.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize, Hash)]
#[serde(rename_all = "snake_case")]
pub enum FileStatus {
    Added,
    Modified,
    Deleted,
}

/// One selectable tree/list row. Depth is visual hierarchy, never a filesystem path.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize, Serialize, Hash)]
#[serde(default, deny_unknown_fields)]
pub struct Row {
    pub id: String,
    /// Plain-list label; file metadata supplies its own filename when present.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub text: String,
    /// Optional host artwork for a plain tree row; retains `text` as its display name.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub icon: Option<HostIcon>,
    /// Plugin SVG key from `Panel.svg_icons`, for ordinary tree rows without host/file icons.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub svg_icon: Option<String>,
    /// Empty keeps `text` as the whole row; otherwise each column receives an independent clip.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub columns: Vec<ListColumn>,
    /// Column indices to de-emphasize when the panel enables it; never disables the row.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub dimmed_columns: Vec<usize>,
    /// Optional topology in a separate leading slot; never changes this row's selectable identity.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub graph: Option<GraphRow>,
    /// Explorer presentation metadata; never reads a path or grants filesystem access.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file: Option<FileRow>,
    /// Local to this row, including historical paths that no longer exist.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file_status: Option<FileStatus>,
    pub depth: usize,
    /// `Some` draws a disclosure marker; guests own the expanded rows.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expanded: Option<bool>,
    /// `Some` draws a persistent checkbox, independent from cursor selection.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub checked: Option<bool>,
    /// Leading Canvas checkbox for tree rows. A `Checkbox` binding handles clicks on its cell.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub checkbox: Option<CheckState>,
    /// Highlight the actual current item independently from selected browsing.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub current: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub disabled: bool,
}

/// Host-owned artwork available to plugins without copying assets or granting file access.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize, Hash)]
#[serde(rename_all = "snake_case")]
pub enum HostIcon {
    /// Generic Explorer folder; `Row.expanded` chooses open or closed, ignoring the row name.
    Folder,
}

/// One topology row: incoming edges run from its top to midpoint, outgoing edges to its bottom.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize, Hash)]
#[serde(deny_unknown_fields)]
pub struct GraphRow {
    /// Display-only cuts in long connections, drawn as paired slash marks rather than ancestry edges.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cuts: Vec<GraphEdge>,
    /// Keep the original occupied width when display-only cuts remove strokes from this row.
    #[serde(default)]
    pub reserved_lanes: usize,
    /// A known shallow boundary terminates at a cap instead of implying filtered or unloaded ancestry.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub shallow: bool,
    /// A filtered-out parent terminates here; this is distinct from a solid off-page continuation.
    #[serde(default)]
    pub omitted: bool,
    /// This row's geometry bound, from 1–64 lanes; later pages may declare a larger bound.
    pub lanes: usize,
    /// Lane of this row's midpoint node, strictly below `lanes`.
    pub node: usize,
    /// Host palette index of the node, from 0 through 7.
    pub color: u8,
    /// At most 128 edges from the top boundary to the row midpoint.
    pub incoming: Vec<GraphEdge>,
    /// At most 128 edges from the row midpoint to its bottom boundary.
    pub outgoing: Vec<GraphEdge>,
}

/// Directed half-row connection between two lanes in a topology graph.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize, Hash)]
#[serde(deny_unknown_fields)]
pub struct GraphEdge {
    /// Starting lane at the half-row's upper boundary.
    pub from: usize,
    /// Ending lane at the half-row's lower boundary.
    pub to: usize,
    /// Host palette index from 0 through 7, stable along this branch.
    pub color: u8,
}

/// Display-only file identity and trailing annotation for native explorer-style rows.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize, Serialize, Hash)]
#[serde(default, deny_unknown_fields)]
pub struct FileRow {
    /// Nonempty, NUL-free path of at most 8192 bytes; supplies the filename and icon instead of `Row.text`.
    pub path: String,
    /// Optional trailing annotation, at most 256 bytes with no control characters.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub decoration: String,
}

/// A weighted native list column whose text cannot displace its neighboring columns.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize, Hash)]
#[serde(deny_unknown_fields)]
pub struct ListColumn {
    pub text: String,
    /// Relative share of row width after small per-column minima and separators are reserved.
    pub weight: usize,
}

/// A bounded, immutable plugin preview. Its type is matched against document_filetypes.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq, Hash)]
#[serde(deny_unknown_fields)]
pub struct PreviewDocument {
    pub bytes: Vec<u8>,
    pub format: String,
}

/// Retain source compatibility for existing snapshot producers.
pub type ImageDocument = PreviewDocument;

/// Host-owned native text and its optional view-only presentation.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq, Hash)]
#[serde(default, deny_unknown_fields)]
pub struct TextDocument {
    /// Generation-scoped host comparison snapshot; never grants writes or filesystem access.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub snapshot: Option<ComparisonSnapshot>,
    /// Immutable snapshot bytes for a preview provider, never treated as editable text.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub image: Option<PreviewDocument>,
    /// Opaque host grant for a shared project document; a syntax path alone grants no access.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub binding: Option<u64>,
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
    /// Single-line hint (at most 1024 bytes), drawn at 50% opacity only while host text and IME preedit are empty; never document content.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub placeholder: String,
    pub read_only: bool,
    /// Normal-mode key policy; insertion and explicit pane bindings remain independent.
    #[serde(skip_serializing_if = "NormalMode::is_vim")]
    pub normal_mode: NormalMode,
    /// Reuse this pane's exact read-only document ID and revision without resending text or presentation.
    pub retain_content: bool,
    /// Bind this text to the existing project-scoped durable module draft.
    pub draft: bool,
    /// Optional language filename for syntax and actual-file actions; never implies write access.
    pub path: Option<String>,
    /// Optional syntax filetype for virtual or extensionless source; overrides filename matching.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub filetype: Option<String>,
    pub presentation: TextPresentation,
    /// Receive edits with document identity, native revision and complete text.
    pub on_change: Option<String>,
}

/// Reference to complete immutable source text already captured by the host.
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq, Hash)]
#[serde(deny_unknown_fields)]
pub struct ComparisonSnapshot {
    /// Opaque grant bound to its plugin, project and runtime generation.
    pub handle: u64,
    /// New/left source is 0; old/right source is 1.
    pub side: u8,
}

/// Command vocabulary for a native text pane outside insertion mode.
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum NormalMode {
    /// Complete Vim commands, including counts, operators and mappings.
    #[default]
    Vim,
    /// Basic cursor/page motion and i/Insert; no counts, operators or Normal-mode mappings.
    Navigation,
}

impl NormalMode {
    /// Omit the legacy default so existing plugin declarations keep their wire shape.
    fn is_vim(&self) -> bool {
        matches!(self, Self::Vim)
    }
}

/// Pure view metadata: alignment rows never become document text.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq, Hash)]
#[serde(default, deny_unknown_fields)]
pub struct TextPresentation {
    /// Compact alternative to `rows`; contiguous runs are queried only for visible rows.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub row_spans: Vec<TextRowSpan>,
    /// Ask the host background comparison service to align the two complete source documents.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub host_compare: bool,
    /// Dense physical-source-row labels displayed beside the existing number/sign gutter.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub annotations: Option<Shared<Vec<String>>>,
    /// Line-number placement; `Hidden` removes the complete gutter instead of blanking digits.
    pub gutter: GutterSide,
    /// Wrap source text at the pane width without changing its bytes; incompatible with alignment rows or scroll groups.
    pub soft_wrap: bool,
    /// Display row to physical zero-based source line; `None` is a blank spacer.
    pub rows: Vec<Option<usize>>,
    /// Per-source-line diff decorations.
    pub marks: Vec<LineMark>,
    /// Panes in one group share vertical display-row scroll, with independent columns.
    pub scroll_group: Option<String>,
    /// Optional host command for synchronized read-only comparison folds; omitted for legacy panes.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unchanged_folding: Option<UnchangedFolding>,
}

/// Consecutive aligned rows, with no text duplication for padding or unchanged paragraphs.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq, Hash)]
#[serde(deny_unknown_fields)]
pub struct TextRowSpan {
    /// Number of aligned rows in this run.
    pub len: usize,
    /// First physical line, incremented per row; absent means view-only padding.
    pub start: Option<usize>,
    /// Unchanged real rows have no mark; changed and padding rows retain their diff role.
    pub kind: Option<ChangeKind>,
}

impl TextPresentation {
    /// Complete aligned row count without expanding compact runs.
    pub fn row_count(&self) -> usize {
        if self.row_spans.is_empty() {
            self.rows.len()
        } else {
            self.row_spans.iter().map(|span| span.len).sum()
        }
    }
    /// Resolve a single aligned row into its physical source line.
    pub fn row_at(&self, mut row: usize) -> Option<usize> {
        if self.row_spans.is_empty() {
            return self.rows.get(row).copied().flatten();
        }
        for span in &self.row_spans {
            if row < span.len {
                return span.start.map(|start| start + row);
            }
            row -= span.len;
        }
        None
    }
}

/// Exact document-bound row labels; empty rows remove a provider's previous annotations.
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct DocumentAnnotations {
    pub opening: u64,
    pub revision: u64,
    pub rows: Shared<Vec<String>>,
}

/// Declarative comparison shortcut; the host retains the folding state and original text.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize, Hash)]
#[serde(deny_unknown_fields)]
pub struct UnchangedFolding {
    /// Native key token, for example `Alt+z`; active only in this comparison's text panes.
    pub key: String,
    /// Equal rows kept at each end of an unchanged run, at most 1000.
    pub context: usize,
}

/// Placement of the native line-number gutter, including its sign and fold reserve.
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum GutterSide {
    #[default]
    Left,
    Right,
    /// Omit the entire gutter so prose, editing and pointer hit testing use its columns.
    Hidden,
}

/// A half-open physical line range with one diff color role.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq, Hash)]
#[serde(deny_unknown_fields)]
pub struct LineMark {
    pub start: usize,
    pub end: usize,
    pub kind: ChangeKind,
}

/// Low-opacity difference colors supplied by the host theme.
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum ChangeKind {
    Added,
    Deleted,
    Modified,
}

/// A pane action enabled only outside text insertion and command/search prompts.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq, Hash)]
#[serde(deny_unknown_fields)]
pub struct KeyBinding {
    /// Vim-like single-key name, for example `m`, `s`, `Space` or `Ctrl+j`.
    pub key: String,
    pub action: String,
    #[serde(default)]
    pub argument: Value,
}

/// Native popup action list. Escape closes it before leaving the underlying pane.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq, Hash)]
#[serde(deny_unknown_fields)]
pub struct Menu {
    pub title: String,
    pub items: Vec<MenuItem>,
    #[serde(default)]
    pub on_close: Option<String>,
}

/// Menu item shared by pointer activation and keyboard Enter.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq, Hash)]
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
    /// Resolve one visible row's validated visual state without changing the immutable baseline.
    pub fn row<'a>(&self, pane: &str, index: usize, row: &'a Row) -> std::borrow::Cow<'a, Row> {
        self.row_overlays.get(pane).map_or_else(
            || std::borrow::Cow::Borrowed(row),
            |overlay| overlay.row(index, row),
        )
    }
    /// Recheck the prepared host boundary without scanning immutable rows or document contents.
    /// The raw packet must already have passed `validate` and the reference resolvers.
    pub fn validate_prepared(&self) -> Result<(), String> {
        layout::validate(self)?;
        if self.list_snapshots.values().any(|snapshot| {
            snapshot.retain_rows
                || snapshot.append_from.is_some()
                || !snapshot.collapsed.is_empty()
                || !snapshot.row_states.is_empty()
        }) || self.panes.iter().any(|pane| {
            matches!(&pane.content,
                Content::Text { document } if document.retain_content)
        }) {
            return Err("Native content references must be resolved before UI publication".into());
        }
        Ok(())
    }

    /// Reject malformed or unbounded native layouts before they reach host state.
    pub fn validate(&self) -> Result<(), String> {
        self.validate_inner(false, 16 * 1024 * 1024)
    }

    /// Validate resource metadata before row hydration. Expanded graph relationships are checked
    /// by the native adapter against the complete immutable rows, before accepting the transaction.
    pub(crate) fn validate_template(&self) -> Result<(), String> {
        self.validate_inner(true, 16 * 1024 * 1024)
    }

    /// Resolved views may reference several bounded transfers within the owner's retained budget.
    pub(crate) fn validate_resources(&self) -> Result<(), String> {
        self.validate_inner(false, 64 * 1024 * 1024)
    }

    fn validate_inner(&self, template: bool, limit: usize) -> Result<(), String> {
        if self
            .activity_command
            .as_ref()
            .is_some_and(|id| id.is_empty() || id.len() > 256 || id.chars().any(char::is_control))
        {
            return Err("Invalid activity command ID".into());
        }
        if self.id.is_empty()
            || self.id.len() > 256
            || self.panes.is_empty()
            || self.panes.len() > 64
        {
            return Err("Native panel needs a bounded identity and 1–64 panes".into());
        }
        if self.notice.as_ref().is_some_and(|notice| {
            notice.message.trim().is_empty()
                || notice.message.len() > 8192
                || notice.message.contains('\0')
        }) {
            return Err("Native panel warnings need 1–8192 bytes without NUL".into());
        }
        if self.metadata_actions.len() > 64
            || self.metadata_actions.iter().any(|action| {
                action.is_empty() || action.len() > 256 || action.chars().any(char::is_control)
            })
        {
            return Err("Metadata-only actions need at most 64 bounded action IDs".into());
        }
        if let Some(menu) = &self.context_menu {
            menu.validate()?;
            if self.menu.is_some() || !self.panes.iter().any(|pane| pane.id == menu.source) {
                return Err("Context menu needs an existing source pane and cannot coexist with a flat menu".into());
            }
        }
        for (id, active) in &self.frame_toolbars {
            if !self.panes.iter().any(|pane| pane.id == *id
                && matches!(&pane.content, Content::Buttons { items } if active.is_none_or(|i| i < items.len())))
            {
                return Err("Frame toolbars require a buttons pane and a valid optional item index".into());
            }
        }
        for (source, baseline) in &self.selection_groups {
            if ![source, baseline].iter().all(|id| {
                self.panes
                    .iter()
                    .any(|pane| &pane.id == *id && matches!(pane.content, Content::List { .. }))
            }) {
                return Err("Selection groups must reference existing list panes".into());
            }
        }
        if self.list_snapshots.len() > 64
            || self.list_snapshots.keys().any(|id| {
                id.len() > 256
                    || !self
                        .panes
                        .iter()
                        .any(|pane| &pane.id == id && matches!(pane.content, Content::List { .. }))
            })
        {
            return Err("Native list snapshots must identify at most 64 current list panes".into());
        }
        if self.retained_selections.len() > 64
            || self.retained_selections.iter().any(|id| {
                id.len() > 256
                    || !self
                        .panes
                        .iter()
                        .any(|pane| &pane.id == id && matches!(pane.content, Content::List { .. }))
            })
        {
            return Err("Retained selections must identify at most 64 current list panes".into());
        }
        for snapshot in self.list_snapshots.values() {
            if snapshot.row_states.len() > 100_000
                || snapshot.row_states.iter().any(|(index, state)| {
                    *index >= 100_000
                        || state.decoration.as_ref().is_some_and(|text| {
                            text.len() > 8192 || text.chars().any(char::is_control)
                        })
                })
            {
                return Err(
                    "Native row state overrides need bounded indices and single-line decorations"
                        .into(),
                );
            }
            if snapshot
                .append_from
                .is_some_and(|base| snapshot.retain_rows || base >= snapshot.revision)
            {
                return Err(
                    "Native list append needs a newer revision and cannot retain rows".into(),
                );
            }
            let mut ids = BTreeSet::new();
            if snapshot.collapsed.len() > 100_000
                || snapshot
                    .collapsed
                    .iter()
                    .any(|id| id.is_empty() || id.len() > 8192 || !ids.insert(id.as_str()))
            {
                return Err("Native tree folds must name distinct bounded directory IDs".into());
            }
        }
        let mut ids = BTreeSet::new();
        let mut bytes = self
            .notice
            .as_ref()
            .map_or(0, |notice| notice.message.len());
        bytes += self
            .retained_selections
            .iter()
            .map(String::len)
            .sum::<usize>();
        bytes += self
            .list_snapshots
            .values()
            .flat_map(|snapshot| &snapshot.collapsed)
            .map(String::len)
            .sum::<usize>();
        bytes += self
            .list_snapshots
            .values()
            .flat_map(|snapshot| &snapshot.row_states)
            .map(|(_, state)| state.decoration.as_ref().map_or(0, String::len))
            .sum::<usize>();
        bytes += icons::validate(&self.svg_icons)?;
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
                    let retained = self
                        .list_snapshots
                        .get(&pane.id)
                        .is_some_and(|snapshot| snapshot.retain_rows);
                    let appended = self
                        .list_snapshots
                        .get(&pane.id)
                        .is_some_and(|snapshot| snapshot.append_from.is_some());
                    if retained && !rows.is_empty() {
                        return Err("Retained native lists cannot contain replacement rows".into());
                    }
                    // Long repository paths commonly share a prefix. Hash each identity once
                    // instead of repeatedly comparing that prefix during cold tree validation.
                    let mut row_ids =
                        std::collections::HashSet::with_capacity(rows.len().min(100_000));
                    if rows.len() > 100_000
                        || rows.iter().any(|r| {
                            r.id.is_empty() || r.depth > 128 || !row_ids.insert(r.id.as_str())
                        })
                    {
                        return Err("Native list rows exceed bounds or repeat identities".into());
                    }
                    if !retained
                        && !appended
                        && selected
                            .as_ref()
                            .is_some_and(|id| !row_ids.contains(id.as_str()))
                    {
                        return Err("Native list selection is not a row".into());
                    }
                    if rows.iter().any(|row| {
                        row.file.is_some()
                            || row.icon.is_some()
                            || row.svg_icon.is_some()
                            || row.checkbox.is_some()
                    }) {
                        validate_file_rows(rows, header)?;
                    }
                    for row in rows {
                        if row.checkbox.is_some()
                            && (row.checked.is_some()
                                || row.graph.is_some()
                                || !row.columns.is_empty()
                                || !header.is_empty())
                        {
                            return Err("Canvas checkboxes require non-tabular tree rows without legacy checks".into());
                        }
                        if let Some(key) = &row.svg_icon {
                            if !self.svg_icons.contains_key(key)
                                || row.icon.is_some()
                                || row.file.is_some()
                                || row.graph.is_some()
                                || !row.columns.is_empty()
                                || !header.is_empty()
                            {
                                return Err(
                                    "Plugin SVG icons require a declared key and a plain tree row"
                                        .into(),
                                );
                            }
                            bytes += key.len();
                        }
                        if row.icon.is_some()
                            && (row.file.is_some()
                                || row.graph.is_some()
                                || !row.columns.is_empty()
                                || !header.is_empty()
                                || row.expanded.is_none())
                        {
                            return Err("Host folder icons require plain directory rows with an expanded state".into());
                        }
                        if let Some(graph) = &row.graph {
                            if !(1..=64).contains(&graph.lanes)
                                || graph.node >= graph.lanes
                                || graph.color > 7
                                || graph.incoming.len() > 128
                                || graph.cuts.len() > 128
                                || graph.reserved_lanes > graph.lanes
                                || graph.outgoing.len() > 128
                                || row.file.is_some()
                                || row.depth != 0
                                || row.expanded.is_some()
                                || graph
                                    .incoming
                                    .iter()
                                    .chain(&graph.outgoing)
                                    .chain(&graph.cuts)
                                    .any(|edge| {
                                        edge.from >= graph.lanes
                                            || edge.to >= graph.lanes
                                            || edge.color > 7
                                    })
                            {
                                return Err("Native topology rows need 1–64 lanes, bounded edges and palette indexes".into());
                            }
                            bytes +=
                                (graph.incoming.len() + graph.outgoing.len() + graph.cuts.len())
                                    * std::mem::size_of::<GraphEdge>();
                        }
                    }
                    bytes += rows
                        .iter()
                        .map(|r| {
                            r.id.len()
                                + r.text.len()
                                + r.file
                                    .as_ref()
                                    .map_or(0, |file| file.path.len() + file.decoration.len())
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
                                || row.dimmed_columns.len() > 16
                                || row
                                    .dimmed_columns
                                    .iter()
                                    .any(|index| *index >= row.columns.len())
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
                    if document.placeholder.len() > 1024
                        || document.placeholder.chars().any(char::is_control)
                    {
                        return Err(
                            "Native text placeholder must be a single line of at most 1024 bytes"
                                .into(),
                        );
                    }
                    bytes += document.placeholder.len();
                    if document
                        .filetype
                        .as_ref()
                        .is_some_and(|s| s.is_empty() || s.len() > 64)
                    {
                        return Err("Native syntax filetype must contain 1–64 bytes".into());
                    }
                    bytes += document.filetype.as_ref().map_or(0, String::len);
                    if document.id.is_empty() || document.draft && document.read_only {
                        return Err("Native text needs an identity; drafts must be editable".into());
                    }
                    if let Some(labels) = &document.presentation.annotations {
                        if labels.len() > 50_000
                            || labels.iter().any(|label| {
                                label.len() > 256 || label.contains(['\n', '\r', '\0'])
                            })
                        {
                            return Err("Native row annotations exceed bounds".into());
                        }
                        bytes += labels.iter().map(String::len).sum::<usize>();
                    }
                    if document.image.as_ref().is_some_and(|image| {
                        image.bytes.len() > 1024 * 1024
                            || image.format.is_empty()
                            || image.format.len() > 64
                            || !image
                                .format
                                .bytes()
                                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
                            || !document.read_only
                            || document.binding.is_some()
                            || document.draft
                            || !document.text.is_empty()
                    }) {
                        return Err("Invalid immutable preview document".into());
                    }
                    if document
                        .snapshot
                        .is_some_and(|snapshot| snapshot.side > 1 || snapshot.handle == 0)
                        || document.snapshot.is_some()
                            && (!document.text.is_empty()
                                || document.draft
                                || document.on_change.is_some()
                                || document.expected_revision.is_some()
                                || !document.read_only && document.binding.is_none())
                    {
                        return Err("invalid host comparison snapshot".into());
                    }
                    if document.binding.is_some()
                        && (document.draft
                            || !document.text.is_empty()
                            || document.on_change.is_some()
                            || document.expected_revision.is_some())
                    {
                        return Err(
                            "Bound documents cannot carry replacement text or draft callbacks"
                                .into(),
                        );
                    }
                    if document.retain_content
                        && (!document.read_only
                            || document.draft
                            || !document.text.is_empty()
                            || !document.presentation.rows.is_empty()
                            || !document.presentation.row_spans.is_empty()
                            || !document.presentation.marks.is_empty())
                    {
                        return Err("Retained native text must reference a read-only document without replacement content".into());
                    }
                    if document.presentation.soft_wrap
                        && (!document.presentation.rows.is_empty()
                            || !document.presentation.row_spans.is_empty()
                            || document.presentation.scroll_group.is_some())
                    {
                        return Err(
                            "Soft wrapping cannot be combined with aligned rows or a scroll group"
                                .into(),
                        );
                    }
                    if let Some(folding) = &document.presentation.unchanged_folding
                        && ((!document.read_only && document.binding.is_none())
                            || document.presentation.soft_wrap
                            || document
                                .presentation
                                .scroll_group
                                .as_ref()
                                .is_none_or(String::is_empty)
                            || folding.key.is_empty()
                            || folding.key.len() > 64
                            || folding.context > 1000)
                    {
                        return Err("Unchanged folding requires a read-only scroll group, a key and bounded context".into());
                    }
                    let lines = if document.binding.is_some() || document.snapshot.is_some() {
                        2_000_000
                    } else {
                        document.text.bytes().filter(|b| *b == b'\n').count() + 1
                    };
                    let mut span_rows = 0usize;
                    let mut span_end = 0usize;
                    for span in &document.presentation.row_spans {
                        span_rows = span_rows
                            .checked_add(span.len)
                            .ok_or("comparison row count overflow")?;
                        if span.len == 0 || span_rows > 4_000_000 {
                            return Err("comparison row spans exceed bounds".into());
                        }
                        if let Some(start) = span.start {
                            let end = start
                                .checked_add(span.len)
                                .ok_or("comparison source span overflow")?;
                            if start < span_end || end > lines {
                                return Err("comparison source span is outside document".into());
                            }
                            span_end = end;
                        }
                    }
                    if !document.presentation.row_spans.is_empty()
                        && !document.presentation.rows.is_empty()
                    {
                        return Err("comparison must use one row representation".into());
                    }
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
        if bytes > limit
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
        bytes += if template {
            layout::validate_template(self)?
        } else {
            layout::validate(self)?
        };
        if bytes > limit {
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
            if let Some(menu) = &self.context_menu {
                return menu.on_close.as_deref() == Some(action) || menu.tree.levels.values()
                    .flat_map(|level| &level.items).any(|entry| entry.selectable()
                        && matches!(&entry.kind, crate::menu::MenuKind::Action { action: declared, .. } if declared == action));
            }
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
                            on_reach_end,
                            ..
                        } => {
                            on_select.as_deref() == Some(action)
                                || on_activate.as_deref() == Some(action)
                                || on_reach_end.as_deref() == Some(action)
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
fn validate_file_rows(rows: &Rows, header: &[ListColumn]) -> Result<(), String> {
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
                return Err(
                    "Native file annotations need at most 256 bytes without controls".into(),
                );
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod column_tests {
    use super::*;

    /// Compact tree transfers retain explicit false/empty legacy values and checked states.
    #[test]
    fn sparse_tree_rows_round_trip_legacy_defaults_and_explicit_states() {
        let legacy = serde_json::json!({
            "id":"src/lib.rs", "text":"", "columns":[], "depth":1,
            "file":{"path":"src/lib.rs","decoration":""},
            "expanded":null, "checked":null, "current":false, "disabled":false
        });
        let row: Row = serde_json::from_value(legacy.clone()).unwrap();
        let compact = serde_json::to_value(&row).unwrap();
        assert_eq!(
            compact,
            serde_json::json!({
                "id":"src/lib.rs", "depth":1, "file":{"path":"src/lib.rs"}
            })
        );
        assert_eq!(serde_json::from_value::<Row>(compact).unwrap(), row);
        let mut state = row;
        state.expanded = Some(false);
        state.checked = Some(false);
        state.current = true;
        state.disabled = true;
        state.checkbox = Some(CheckState::Mixed);
        assert_eq!(
            serde_json::from_value::<Row>(serde_json::to_value(&state).unwrap()).unwrap(),
            state
        );
    }

    /// Placeholders stay optional on the wire and cannot inject control text or unbounded metadata.
    #[test]
    fn text_placeholder_validates_metadata_and_contract() {
        let mut panel: Panel = serde_json::from_value(serde_json::json!({
            "id":"input", "layout":{"type":"pane","id":"draft"},
            "panes":[{"id":"draft","title":"Commit","content":{"type":"text",
                "document":{"id":"message","draft":true}}}]
        }))
        .unwrap();
        let Content::Text { document } = &panel.panes[0].content else {
            panic!()
        };
        assert!(document.placeholder.is_empty());
        assert!(
            serde_json::to_value(document)
                .unwrap()
                .get("placeholder")
                .is_none()
        );
        for (hint, valid) in [
            ("请输入描述".to_string(), true),
            ("x".repeat(1024), true),
            ("x".repeat(1025), false),
            ("one\ntwo".into(), false),
            ("\0".into(), false),
        ] {
            let Content::Text { document } = &mut panel.panes[0].content else {
                panic!()
            };
            document.placeholder = hint;
            assert!(document.text.is_empty());
            assert_eq!(panel.validate().is_ok(), valid);
        }
        assert!(accepts_contract(CONTRACT, UNCHANGED_FOLDING_CONTRACT));
        assert!(!accepts_contract(UNCHANGED_FOLDING_CONTRACT, CONTRACT));
        assert!(supports_large_documents(UNCHANGED_FOLDING_CONTRACT));
    }

    #[test]
    fn activity_command_is_optional_and_bounded() {
        let mut frame = panel(vec![]);
        let legacy = serde_json::to_value(&frame).unwrap();
        assert!(legacy.get("activity_command").is_none());
        assert!(
            serde_json::from_value::<Panel>(legacy)
                .unwrap()
                .activity_command
                .is_none()
        );
        frame.activity_command = Some("edit-files".into());
        frame.validate().unwrap();
        let received: Panel =
            serde_json::from_value(serde_json::to_value(&frame).unwrap()).unwrap();
        assert_eq!(received.activity_command, frame.activity_command);
        for invalid in [String::new(), "open\nfile".into(), "x".repeat(257)] {
            frame.activity_command = Some(invalid);
            assert!(frame.validate().is_err());
        }
    }

    /// Retained selection is opt-in, list-bound and unavailable to older contract generations.
    #[test]
    fn retained_selection_validates_list_identity_and_legacy_default() {
        let value = serde_json::json!({"id":"selection", "layout":{"type":"pane","id":"tree"},
            "panes":[{"id":"tree","title":"Branches","content":{"type":"list","rows":[]}}]});
        let mut panel: Panel = serde_json::from_value(value).unwrap();
        assert!(panel.retained_selections.is_empty());
        assert!(
            serde_json::to_value(&panel)
                .unwrap()
                .get("retained_selections")
                .is_none()
        );
        panel.retained_selections.push("tree".into());
        panel.validate().unwrap();
        panel.retained_selections.push("missing".into());
        assert!(panel.validate().is_err());
        panel.retained_selections.pop();
        panel.panes[0].content = Content::Label {
            text: String::new(),
        };
        assert!(panel.validate().is_err());
        assert!(accepts_contract(CONTRACT, PAGINATION_CONTRACT));
        assert!(!accepts_contract(PAGINATION_CONTRACT, CONTRACT));
        assert!(supports_large_documents(PAGINATION_CONTRACT));
    }

    /// Hiding a gutter is explicit, and preexisting hosts must not accept the new enum value.
    #[test]
    fn hidden_gutter_contract_preserves_legacy_default() {
        let legacy: TextPresentation = serde_json::from_value(serde_json::json!({})).unwrap();
        assert!(matches!(legacy.gutter, GutterSide::Left));
        let hidden: TextPresentation =
            serde_json::from_value(serde_json::json!({"gutter":"hidden"})).unwrap();
        assert!(matches!(hidden.gutter, GutterSide::Hidden));
        assert_eq!(serde_json::to_value(hidden).unwrap()["gutter"], "hidden");
        assert!(accepts_contract(CONTRACT, RETAINED_SELECTION_CONTRACT));
        assert!(!accepts_contract(RETAINED_SELECTION_CONTRACT, CONTRACT));
        assert!(accepts_contract(
            RETAINED_SELECTION_CONTRACT,
            PAGINATION_CONTRACT
        ));
        assert!(supports_large_documents(RETAINED_SELECTION_CONTRACT));
    }

    /// Navigation-only input is opt-in and cannot be enabled on an unaware host.
    #[test]
    fn normal_navigation_contract_preserves_legacy_wire_shape() {
        let document: TextDocument =
            serde_json::from_value(serde_json::json!({"id":"draft"})).unwrap();
        assert!(matches!(document.normal_mode, NormalMode::Vim));
        assert!(
            serde_json::to_value(document)
                .unwrap()
                .get("normal_mode")
                .is_none()
        );
        let document: TextDocument =
            serde_json::from_value(serde_json::json!({"id":"draft","normal_mode":"navigation"}))
                .unwrap();
        assert!(matches!(document.normal_mode, NormalMode::Navigation));
        assert_eq!(
            serde_json::to_value(document).unwrap()["normal_mode"],
            "navigation"
        );
        assert!(accepts_contract(CONTRACT, HIDDEN_GUTTER_CONTRACT));
        assert!(!accepts_contract(HIDDEN_GUTTER_CONTRACT, CONTRACT));
        assert!(supports_large_documents(HIDDEN_GUTTER_CONTRACT));
    }

    /// Host folders are semantic directories, with old hosts rejecting the new contract.
    #[test]
    fn host_folder_icon_contract_and_directory_validation() {
        let value = serde_json::json!({"id":"folders", "layout":{"type":"pane","id":"tree"},
        "panes":[{"id":"tree","title":"Branches","content":{"type":"list","rows":[{
            "id":"dir:src", "text":"src", "icon":"folder", "expanded":false
        }]}}]});
        let panel: Panel = serde_json::from_value(value.clone()).unwrap();
        panel.validate().unwrap();
        assert!(accepts_contract(CONTRACT, FOLLOWING_ROWS_CONTRACT));
        assert!(!accepts_contract(FOLLOWING_ROWS_CONTRACT, CONTRACT));
        assert!(supports_large_documents(FOLLOWING_ROWS_CONTRACT));
        let mut invalid = value.clone();
        invalid["panes"][0]["content"]["rows"][0]["expanded"] = Value::Null;
        assert!(
            serde_json::from_value::<Panel>(invalid)
                .unwrap()
                .validate()
                .is_err()
        );
        let mut unknown = value;
        unknown["panes"][0]["content"]["rows"][0]["icon"] =
            Value::String("arbitrary-path.svg".into());
        assert!(serde_json::from_value::<Panel>(unknown).is_err());
    }

    /// Graph rows accept bounded geometry and preserve legacy lists without a graph field.
    #[test]
    fn topology_rows_validate_lanes_edges_palette_and_legacy_shape() {
        let value = serde_json::json!({"id":"graph", "layout":{"type":"pane","id":"history"},
        "panes":[{"id":"history","title":"History","content":{"type":"list","rows":[{
            "id":"commit", "columns":[{"text":"message", "weight":5}],
            "graph":{"lanes":2,"node":0,"color":1,
                "incoming":[{"from":0,"to":0,"color":1}],
                "outgoing":[{"from":0,"to":0,"color":1},{"from":0,"to":1,"color":2}]}
        }]}}]});
        let panel: Panel = serde_json::from_value(value.clone()).unwrap();
        panel.validate().unwrap();
        let mut mixed = value.clone();
        let mut second = mixed["panes"][0]["content"]["rows"][0].clone();
        second["id"] = serde_json::json!("second");
        second["graph"]["lanes"] = serde_json::json!(3);
        mixed["panes"][0]["content"]["rows"]
            .as_array_mut()
            .unwrap()
            .push(second);
        serde_json::from_value::<Panel>(mixed)
            .unwrap()
            .validate()
            .unwrap();
        for (field, invalid) in [
            ("depth", serde_json::json!(1)),
            ("expanded", serde_json::json!(true)),
            ("file", serde_json::json!({"path":"file.rs"})),
        ] {
            let mut mixed = value.clone();
            mixed["panes"][0]["content"]["rows"][0][field] = invalid;
            assert!(
                serde_json::from_value::<Panel>(mixed)
                    .unwrap()
                    .validate()
                    .is_err()
            );
        }
        for (field, invalid) in [
            ("lanes", serde_json::json!(0)),
            ("lanes", serde_json::json!(65)),
            ("node", serde_json::json!(2)),
            ("color", serde_json::json!(8)),
            ("incoming", serde_json::json!([{"from":2,"to":0,"color":1}])),
            ("outgoing", serde_json::json!([{"from":0,"to":2,"color":1}])),
            ("outgoing", serde_json::json!([{"from":0,"to":0,"color":8}])),
            (
                "incoming",
                serde_json::json!(vec![
                    GraphEdge {
                        from: 0,
                        to: 0,
                        color: 0
                    };
                    129
                ]),
            ),
        ] {
            let mut invalid_value = value.clone();
            invalid_value["panes"][0]["content"]["rows"][0]["graph"][field] = invalid;
            assert!(
                serde_json::from_value::<Panel>(invalid_value)
                    .unwrap()
                    .validate()
                    .is_err(),
                "accepted invalid graph {field}"
            );
        }
        let mut legacy = value;
        legacy["panes"][0]["content"]["rows"][0]
            .as_object_mut()
            .unwrap()
            .remove("graph");
        let parsed: Panel = serde_json::from_value(legacy).unwrap();
        parsed.validate().unwrap();
        assert!(!accepts_contract(NOTICE_CONTRACT, CONTRACT));
        assert!(accepts_contract(CONTRACT, NOTICE_CONTRACT));
        assert!(supports_large_documents(NOTICE_CONTRACT));
    }

    /// Wrapping is opt-in prose presentation and cannot break a comparison's shared row geometry.
    #[test]
    fn native_soft_wrap_preserves_legacy_defaults_and_rejects_aligned_rows() {
        let value = serde_json::json!({
            "id":"prose", "layout":{"type":"pane","id":"message"},
            "panes":[{"id":"message","title":"Message","content":{"type":"text","document":{
                "id":"commit-a","read_only":true,"text":"Long commit message"
            }}}]
        });
        let panel: Panel = serde_json::from_value(value.clone()).unwrap();
        let Content::Text { document } = &panel.panes[0].content else {
            panic!()
        };
        assert!(!document.presentation.soft_wrap);
        let mut wrapped = value;
        wrapped["panes"][0]["content"]["document"]["presentation"] =
            serde_json::json!({"soft_wrap":true});
        serde_json::from_value::<Panel>(wrapped.clone())
            .unwrap()
            .validate()
            .unwrap();
        for (field, invalid) in [
            ("rows", serde_json::json!([0])),
            ("scroll_group", serde_json::json!("diff")),
        ] {
            let mut aligned = wrapped.clone();
            aligned["panes"][0]["content"]["document"]["presentation"][field] = invalid;
            assert!(
                serde_json::from_value::<Panel>(aligned)
                    .unwrap()
                    .validate()
                    .is_err()
            );
        }
        assert!(accepts_contract(CONTRACT, TREE_PROJECTION_CONTRACT));
        assert!(!accepts_contract(TREE_PROJECTION_CONTRACT, CONTRACT));
        assert!(supports_large_documents(TREE_PROJECTION_CONTRACT));
    }

    #[test]
    fn retained_text_requires_an_empty_immutable_reference() {
        let value = serde_json::json!({
            "id":"retained", "layout":{"type":"pane","id":"text"},
            "panes":[{"id":"text","title":"Text","content":{"type":"text","document":{
                "id":"version-a","revision":12,"read_only":true,"retain_content":true
            }}}]
        });
        let panel: Panel = serde_json::from_value(value.clone()).unwrap();
        panel.validate().unwrap();
        for (field, invalid) in [
            ("read_only", serde_json::json!(false)),
            ("draft", serde_json::json!(true)),
            ("text", serde_json::json!("replacement")),
            ("presentation", serde_json::json!({"rows":[0]})),
            (
                "presentation",
                serde_json::json!({"marks":[{"start":0,"end":1,"kind":"added"}]}),
            ),
            ("id", serde_json::json!("")),
        ] {
            let mut invalid_value = value.clone();
            invalid_value["panes"][0]["content"]["document"][field] = invalid;
            assert!(
                serde_json::from_value::<Panel>(invalid_value)
                    .unwrap()
                    .validate()
                    .is_err(),
                "invalid retained text field {field} was accepted"
            );
        }
        let mut legacy = value;
        legacy["panes"][0]["content"]["document"]
            .as_object_mut()
            .unwrap()
            .remove("retain_content");
        let parsed: Panel = serde_json::from_value(legacy).unwrap();
        let Content::Text { document } = &parsed.panes[0].content else {
            panic!()
        };
        assert!(
            !document.retain_content,
            "omitted flag keeps legacy replacement semantics"
        );
    }

    #[test]
    fn native_warnings_are_bounded_and_legacy_contracts_remain_compatible() {
        let mut panel = panel(vec![]);
        let legacy = serde_json::to_value(&panel).unwrap();
        assert!(legacy.get("notice").is_none());
        panel.notice = Some(Notice {
            id: 4,
            message: "Binary file cannot show text differences".into(),
        });
        assert!(panel.validate().is_ok());
        let restored: Panel =
            serde_json::from_value(serde_json::to_value(&panel).unwrap()).unwrap();
        assert_eq!(restored.notice.unwrap().id, 4);
        for message in [
            String::new(),
            " \n ".into(),
            "bad\0message".into(),
            "x".repeat(8193),
        ] {
            panel.notice.as_mut().unwrap().message = message;
            assert!(panel.validate().is_err());
        }
        for previous in [
            NOTICE_CONTRACT,
            FOOTER_CONTRACT,
            FILE_TREE_CONTRACT,
            PREVIOUS_CONTRACT,
            LEGACY_CONTRACT,
        ] {
            assert!(accepts_contract(CONTRACT, previous));
            assert!(!accepts_contract(previous, CONTRACT));
        }
    }

    /// Opt-in payload policy survives serialization while prior declarations remain unchanged.
    #[test]
    fn metadata_action_policy_is_bounded_and_contract_gated() {
        let mut panel = panel(vec![]);
        assert!(
            serde_json::to_value(&panel)
                .unwrap()
                .get("metadata_actions")
                .is_none()
        );
        panel.metadata_actions = vec!["close".into()];
        let restored: Panel =
            serde_json::from_value(serde_json::to_value(&panel).unwrap()).unwrap();
        assert_eq!(restored.metadata_actions, ["close"]);
        restored.validate().unwrap();
        assert!(accepts_contract(CONTRACT, CHECKBOX_CONTRACT));
        assert!(!accepts_contract(CHECKBOX_CONTRACT, CONTRACT));
        assert!(supports_large_documents(CHECKBOX_CONTRACT));
        for invalid in [
            vec!["close".into(); 65],
            vec![String::new()],
            vec!["x".repeat(257)],
            vec!["bad\n".into()],
        ] {
            panel.metadata_actions = invalid;
            assert!(panel.validate().is_err());
        }
    }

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
        serde_json::from_value::<Panel>(grouped.clone())
            .unwrap()
            .validate()
            .unwrap();
        grouped["panes"][0]["content"]["rows"][0]["expanded"] = serde_json::json!(false);
        assert!(
            serde_json::from_value::<Panel>(grouped)
                .unwrap()
                .validate()
                .is_err()
        );
        let mut plain = value.clone();
        for row in plain["panes"][0]["content"]["rows"].as_array_mut().unwrap() {
            row["file"] = serde_json::Value::Null;
            row["depth"] = serde_json::json!(4);
            row["expanded"] = serde_json::Value::Null;
        }
        // Legacy lists use depth only for indentation, without requiring real tree ancestors.
        serde_json::from_value::<Panel>(plain)
            .unwrap()
            .validate()
            .unwrap();
        for (pointer, invalid) in [
            ("/panes/0/content/rows/0/depth", serde_json::json!(1)),
            ("/panes/0/content/rows/1/depth", serde_json::json!(2)),
            ("/panes/0/content/rows/0/expanded", serde_json::Value::Null),
            ("/panes/0/content/rows/0/expanded", serde_json::json!(false)),
            ("/panes/0/content/rows/1/file/path", serde_json::json!("")),
            (
                "/panes/0/content/rows/1/file/path",
                serde_json::json!("bad\0name"),
            ),
            (
                "/panes/0/content/rows/1/file/path",
                serde_json::json!("x".repeat(8193)),
            ),
            (
                "/panes/0/content/rows/1/file/decoration",
                serde_json::json!("x".repeat(257)),
            ),
            (
                "/panes/0/content/rows/1/file/decoration",
                serde_json::json!("M\nA"),
            ),
        ] {
            let mut invalid_value = value.clone();
            // The first row defaults to depth zero in legacy payloads.
            if pointer.ends_with("/0/depth") {
                invalid_value["panes"][0]["content"]["rows"][0]["depth"] = invalid;
            } else {
                *invalid_value.pointer_mut(pointer).unwrap() = invalid;
            }
            let invalid_panel: Panel = serde_json::from_value(invalid_value).unwrap();
            assert!(
                invalid_panel.validate().is_err(),
                "invalid metadata accepted: {pointer}"
            );
        }
        let mut columns = value.clone();
        columns["panes"][0]["content"]["rows"][1]["columns"] =
            serde_json::json!([{"text":"conflicting column", "weight":1}]);
        assert!(
            serde_json::from_value::<Panel>(columns)
                .unwrap()
                .validate()
                .is_err()
        );
        let mut heading = value.clone();
        heading["panes"][0]["content"]["header"] =
            serde_json::json!([{"text":"conflicting header", "weight":1}]);
        assert!(
            serde_json::from_value::<Panel>(heading)
                .unwrap()
                .validate()
                .is_err()
        );
        let mut oversized = value.clone();
        oversized["panes"][0]["title"] = serde_json::json!("x".repeat(16 * 1024 * 1024 - 20));
        assert!(
            serde_json::from_value::<Panel>(oversized)
                .unwrap()
                .validate()
                .is_err()
        );
        let legacy: Row =
            serde_json::from_str(r#"{"id":"legacy","text":"ordinary list"}"#).unwrap();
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
            }
            .into(),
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
                    }]
                    .into(),
                    selected: None,
                    on_select: None,
                    on_activate: None,
                    on_reach_end: None,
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
