//! Files shared by the host's project-local plugin settings.

use crate::filesystem::display_path;
use super::package::{read_limited, valid_id};
use anyhow::{Context, Result, ensure};
use std::{
    io,
    path::{Path, PathBuf},
};

/// Resolve the project settings for `plugin_id` under `root`.
pub(super) fn path(root: &Path, plugin_id: &str) -> Result<PathBuf> {
    ensure!(valid_id(plugin_id), "Invalid plugin ID");
    super::project_path(root, &format!(".nb/plugin-setting/{plugin_id}.toml"))
}

/// Read bounded TOML from `path`, allowing the project to omit the file.
pub(super) fn read(path: &Path) -> Result<Option<toml_edit::DocumentMut>> {
    match read_limited(path, 64 * 1024) {
        Ok(bytes) => std::str::from_utf8(&bytes)?
            .parse()
            .map(Some)
            .with_context(|| format!("Invalid TOML in {}", display_path(path))),
        Err(error)
            if error
                .downcast_ref::<io::Error>()
                .is_some_and(|error| error.kind() == io::ErrorKind::NotFound) =>
        {
            Ok(None)
        }
        Err(error) => Err(error),
    }
}
