//! Native declarations are shared with the host UI model; legacy wire shapes remain unchanged.
pub use nanobug_ui_model::menu::MenuEntry as ContextMenuEntry;
pub use nanobug_ui_model::menu::{ContextMenu, MenuAnchor, MenuKind, MenuLevel, MenuTree};
pub use nanobug_ui_model::panel::{
    Axis, CHECKBOX_CONTRACT, COLUMN_EMPHASIS_CONTRACT, CONTEXT_MENU_CONTRACT, CONTRACT, ChangeKind,
    CheckState, ComparisonSnapshot, Content, DocumentAnnotations, EXPANDED_CONTRACT,
    FILE_TREE_CONTRACT, FOLLOWING_ROWS_CONTRACT, FOOTER_CONTRACT, FileRow, FileStatus, GRAPH_CONTRACT,
    GraphEdge, GraphRow, GutterSide, HIDDEN_GUTTER_CONTRACT, HOST_ICONS_CONTRACT, HostIcon,
    ImageDocument, KeyBinding, LEGACY_CONTRACT, Layout, LayoutItem, LineMark, ListColumn,
    ListRowState, ListSnapshot, MAX_EXPANDED_NEXT_ROWS, METADATA_ACTIONS_CONTRACT, Menu, MenuItem,
    NORMAL_NAVIGATION_CONTRACT, NOTICE_CONTRACT, NormalMode, Notice, OpenFileRequest,
    PAGINATION_CONTRACT, PLACEHOLDER_CONTRACT, PREVIOUS_CONTRACT, Pane, Panel, PanelPublisher,
    PreviewDocument, RETAINED_SELECTION_CONTRACT, ROW_STATES_CONTRACT, Row, RowSlice, Rows,
    SHARED_DOCUMENT_CONTRACT, SOFT_WRAP_CONTRACT, SVG_ICONS_CONTRACT, Shared, Size,
    TREE_PROJECTION_CONTRACT, TextDocument, TextPresentation, TextRowSpan,
    UNCHANGED_FOLDING_CONTRACT, UnchangedFolding, accepts_contract, supports_large_documents,
};
