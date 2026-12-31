//! Stage synced data beside the intended file before publishing it.

use std::{
    io::{self, Write},
    path::{Path, PathBuf},
};
use tempfile::NamedTempFile;

/// A pending write to one fixed destination. Dropping it discards the temporary file.
#[must_use]
pub struct StagedFile {
    file: NamedTempFile,
    destination: PathBuf,
}

impl StagedFile {
    /// The parent directory must already exist. Callers own locking and version checks.
    pub fn new(path: &Path, bytes: &[u8]) -> io::Result<Self> {
        let destination = super::native_path(path)?;
        let parent = destination.parent().ok_or(io::ErrorKind::InvalidInput)?;
        // tempfile adds the private staging path to errors. Report the caller's
        // destination instead, keeping the native error category.
        let mut file = NamedTempFile::new_in(parent).map_err(|error| {
            let kind = error.kind();
            io::Error::new(
                kind,
                format!("{}: {kind}", nanobug_ui_model::display_path(path)),
            )
        })?;
        file.as_file_mut().write_all(bytes)?;
        file.as_file().sync_all()?;
        Ok(Self { file, destination })
    }

    /// Atomically publish the data, replacing an existing destination.
    pub fn replace(self) -> io::Result<()> {
        self.file.persist(self.destination)?;
        Ok(())
    }

    /// Publish only if the destination is absent at the instant of publication.
    pub fn create_new(self) -> io::Result<()> {
        self.file.persist_noclobber(self.destination)?;
        Ok(())
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn missing_directory_reports_the_requested_path_without_system_prefixes() -> io::Result<()> {
        let temp = tempfile::tempdir()?;
        let path = temp
            .path()
            .join("missing".repeat(20))
            .join("folder".repeat(22))
            .join("keys.json");
        let error = StagedFile::new(&path, b"data").err().unwrap();
        assert_eq!(error.kind(), io::ErrorKind::NotFound);
        assert!(error.to_string().contains("keys.json"), "{error}");
        assert!(!error.to_string().contains(r"\\?\"), "{error}");
        Ok(())
    }
}
