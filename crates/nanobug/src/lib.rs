//! Document and editing models plus deterministic animation, without native window ownership.

// Keep a single set of types and state for existing nanobug::* callers and direct crate users.
pub use nanobug_animation as animation;
pub use nanobug_app_data as app_data;
pub use nanobug_commands as commands;
pub use nanobug_comparison as comparison;
pub use nanobug_document as document;
pub use nanobug_file_history as file_history;
pub use nanobug_i18n as i18n;
pub use nanobug_shortcuts as shortcuts;
pub use nanobug_syntax as syntax;
pub use nanobug_vim as vim;

/// Host transfers use the durable recorder while the filesystem library stays storage-independent.
pub mod filesystem {
    pub use nanobug_file_history::{OperationHistory, PreparedHistory};
    pub(crate) use nanobug_filesystem::is_repository_metadata;
    pub use nanobug_filesystem::{
        DirectoryEntry, DirectoryOptions, ExclusiveFileLock, HistoryOperation, MAX_TEXT_FILE_BYTES,
        PathChange, TransferKind, changes, display_path, move_exclusive, normalized_path,
        read_directory, shelf,
    };
    pub type FileTransfers = nanobug_filesystem::FileTransfers<OperationHistory>;
}

pub mod comparison_service;
#[path = "ui/path.rs"]
pub mod path;
pub mod plugins;
pub mod view;
