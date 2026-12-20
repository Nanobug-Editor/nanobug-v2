//! Display names shared by file-row painting and picker matching.

use nanobug::filesystem::display_path;
use std::{borrow::Cow, path::Path};

/// Use the basename of an entry, retaining the display path for a volume root.
pub(crate) fn file_name(path: &Path) -> Cow<'_, str> {
    path.file_name()
        .map_or_else(|| display_path(path), |name| name.to_string_lossy())
}
