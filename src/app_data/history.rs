//! Keep file revisions beside the executable and isolate installed Windows users.

use anyhow::{Context, Result};
use std::path::{Path, PathBuf};

#[cfg(windows)]
mod windows;

/// Resolve history for `editor`, retaining the portable layout unless Setup marks the installation.
pub(super) fn directory_for(editor: &Path) -> Result<PathBuf> {
    let directory = editor
        .parent()
        .context("Editor installation directory is unavailable")?;
    let root = directory.join("data").join("history");
    #[cfg(windows)]
    if directory.join("nanobug.installed").try_exists()? {
        return windows::private_directory(&root);
    }
    Ok(root)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Portable history remains in the exact data/history location next to the executable.
    #[test]
    fn portable_history_stays_beside_executable() -> Result<()> {
        let root = tempfile::tempdir()?;
        assert_eq!(
            directory_for(&root.path().join("Nanobug.exe"))?,
            root.path().join("data/history")
        );
        Ok(())
    }

    /// An installed history remains under the install root but has a private per-account leaf.
    #[cfg(windows)]
    #[test]
    fn installed_history_is_private_and_reopens_the_same_user_store() -> Result<()> {
        let root = tempfile::tempdir()?;
        let history = root.path().join("data/history");
        std::fs::create_dir_all(&history)?;
        std::fs::write(root.path().join("nanobug.installed"), b"")?;
        let editor = root.path().join("Nanobug.exe");
        let private = directory_for(&editor)?;
        assert_eq!(private.parent(), Some(history.as_path()));
        assert!(
            private
                .file_name()
                .unwrap()
                .to_string_lossy()
                .starts_with("S-1-")
        );
        std::fs::write(private.join("retained.txt"), b"private history")?;
        assert_eq!(directory_for(&editor)?, private);
        assert_eq!(
            std::fs::read(private.join("retained.txt"))?,
            b"private history"
        );
        windows::verify_private_acl(&private)?;
        Ok(())
    }
}
