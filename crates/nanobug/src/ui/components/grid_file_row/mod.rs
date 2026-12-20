//! A measured filesystem entry for tree rows, picker columns and read-only previews.

mod name;
mod row;

use crate::ui::theme::{DIFF_ADDED, DIFF_DELETED, DIFF_MODIFIED};

pub(crate) use name::file_name;
pub(crate) use row::{FileRowLabel, FileRowState, GridFileRow};

pub(crate) use nanobug_plugin_sdk::panel::FileStatus;

/// Theme color and half-opacity flag for Explorer, native file lists and document titles.
pub(crate) fn name_ink(status: Option<FileStatus>, fallback: u32) -> (u32, bool) {
    match status {
        Some(FileStatus::Added) => (DIFF_ADDED, false),
        Some(FileStatus::Modified) => (DIFF_MODIFIED, false),
        Some(FileStatus::Deleted) => (DIFF_DELETED, true),
        None => (fallback, false),
    }
}
