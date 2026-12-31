//! Shared directory reads and reversible file transfers, independent of native windows.

pub mod changes;
mod history;
mod listing;
mod lock;
mod transfer;

pub use history::{HistoryOperation, TransferHistory};
pub use listing::{DirectoryEntry, DirectoryOptions, read_directory};
pub use lock::ExclusiveFileLock;
/// Durable raw-byte shelves shared with native helpers; restore decisions remain with each caller.
pub use nanobug_change_store as shelf;
pub use nanobug_ui_model::display_path;
pub use transfer::{FileTransfers, TransferKind, move_exclusive};

use std::path::{Path, PathBuf};

/// Exclude private staging paths from both listings and durable history.
pub fn is_transfer_staging(path: &Path) -> bool {
    path.components().any(|part| {
        part.as_os_str()
            .to_string_lossy()
            .starts_with(transfer::STASH_PREFIX)
    })
}

/// Private repository administration files are excluded from both history capture
/// and explicit plugin document bindings, including repositories with a marker file.
pub fn is_repository_metadata(path: &Path) -> bool {
    path.components()
        .any(|part| part.as_os_str().eq_ignore_ascii_case(".git"))
}

/// Shared ceiling for complete editable UTF-8 files and their recoverable disk snapshots.
/// Readers must reject oversized content rather than silently keeping a truncated prefix.
pub const MAX_TEXT_FILE_BYTES: usize = 64 * 1024 * 1024;

/// A visible filesystem change that open documents and listings must reconcile.
pub struct PathChange {
    /// Previous path, or a created path whose cached document is stale.
    pub from: PathBuf,
    /// Destination after a move; None closes stale documents at the previous path.
    pub to: Option<PathBuf>,
}

/// Give ordinary and verbatim Windows drive and UNC paths the same lexical spelling.
/// Callers opening a path must check that this spelling names the intended filesystem entry.
pub fn normalized_path(path: &Path) -> PathBuf {
    #[cfg(windows)]
    {
        use std::path::{Component, Prefix};
        let mut parts = path.components();
        if let Some(Component::Prefix(prefix)) = parts.next() {
            let mut normal = match prefix.kind() {
                Prefix::VerbatimDisk(drive) => PathBuf::from(format!("{}:\\", char::from(drive))),
                Prefix::VerbatimUNC(host, share) => {
                    let mut normal = std::ffi::OsString::from("\\\\");
                    normal.push(host);
                    normal.push("\\");
                    normal.push(share);
                    normal.push("\\");
                    PathBuf::from(normal)
                }
                _ => return path.components().collect(),
            };
            normal.extend(parts.filter(|part| *part != Component::RootDir));
            return normal;
        }
    }
    path.components().collect()
}
