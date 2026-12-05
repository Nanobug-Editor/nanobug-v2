//! Read exact disk versions in a background worker; unreadable never means absent.

use sha2::{Digest, Sha256};
use std::{
    fs,
    io::Read,
    path::{Path, PathBuf},
    sync::Arc,
};

/// Exact bytes at a named path, shared with the document's optimistic save guard.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
pub enum DiskVersion {
    /// A confirmed absent file, distinct from an unsuccessful read.
    Missing,
    /// Length and SHA-256 of the complete file, independent of its timestamps.
    Saved {
        /// Number of bytes, including BOM and original line endings.
        length: u64,
        /// Digest of the exact observed bytes.
        digest: [u8; 32],
    },
}

/// One successfully checked file version; bounded contents can be shared by its consumers.
#[derive(Clone, Debug)]
pub struct DiskSnapshot {
    /// Confirmed disk version or confirmed absence.
    pub version: DiskVersion,
    /// Exact contents when within the caller's byte limit; large files retain only their digest.
    pub bytes: Option<Arc<Vec<u8>>>,
}

/// The checked state of one subscribed path, including a readable diagnostic on failure.
#[derive(Clone, Debug)]
pub struct FileObservation {
    /// Lexically normalized path; no successful canonicalization is required for absence.
    pub path: PathBuf,
    /// Read failure is retained separately, never converted into `Missing`.
    pub result: Result<DiskSnapshot, String>,
}

impl FileObservation {
    /// Read `path` and hash all bytes, retaining at most `byte_limit` bytes for consumers.
    pub fn read(path: PathBuf, byte_limit: usize) -> Self {
        Self::read_cancellable(path, byte_limit, || false)
    }

    /// The worker can cancel a retiring owner's read between chunks without accepting partial bytes.
    pub(super) fn read_cancellable(
        path: PathBuf,
        byte_limit: usize,
        cancelled: impl Fn() -> bool,
    ) -> Self {
        let result = read_snapshot(&path, byte_limit, cancelled).map_err(|error| error.to_string());
        Self { path, result }
    }
}

/// Read stable bytes at `path`, rejecting concurrent replacement and preserving access errors.
fn read_snapshot(
    path: &Path,
    byte_limit: usize,
    cancelled: impl Fn() -> bool,
) -> std::io::Result<DiskSnapshot> {
    let mut file = match fs::File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Ok(DiskSnapshot {
                version: DiskVersion::Missing,
                bytes: None,
            });
        }
        Err(error) => return Err(error),
    };
    let before = file.metadata()?;
    if !before.is_file() {
        return Err(std::io::Error::other("not a regular file"));
    }
    let mut bytes =
        (before.len() <= byte_limit as u64).then(|| Vec::with_capacity(before.len() as usize));
    let mut digest = Sha256::new();
    let mut length = 0u64;
    let mut chunk = [0u8; 16 * 1024];
    loop {
        if cancelled() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::TimedOut,
                "file observation interrupted; retry pending",
            ));
        }
        let count = file.read(&mut chunk)?;
        if count == 0 {
            break;
        }
        length += count as u64;
        digest.update(&chunk[..count]);
        if length > byte_limit as u64 {
            bytes = None;
        }
        if let Some(bytes) = &mut bytes {
            bytes.extend_from_slice(&chunk[..count]);
        }
    }
    let after = file.metadata()?;
    let current = fs::metadata(path)?;
    if before.len() != length
        || after.len() != length
        || current.len() != length
        || before.modified().ok() != after.modified().ok()
        || after.modified().ok() != current.modified().ok()
        || before.created().ok() != current.created().ok()
        || super::identity::FileIdentity::of(&file)
            != super::identity::FileIdentity::target_at(path)
    {
        return Err(std::io::Error::other(
            "file changed while being read; retry pending",
        ));
    }
    Ok(DiskSnapshot {
        version: DiskVersion::Saved {
            length,
            digest: digest.finalize().into(),
        },
        bytes: bytes.map(Arc::new),
    })
}
