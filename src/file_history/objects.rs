//! Compressed content-addressed objects preserving exact original file bytes.

use anyhow::{Result, ensure};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    io::{Read, Write},
    path::{Path, PathBuf},
};
use zip::{CompressionMethod, ZipArchive, ZipWriter, write::SimpleFileOptions};

/// Compute the canonical lowercase digest used for deduplication and validation.
pub(super) fn digest(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

/// Return the object location only after checking `digest` cannot escape the store.
pub(super) fn path(root: &Path, digest: &str) -> Result<PathBuf> {
    ensure!(
        digest.len() == 64
            && digest
                .bytes()
                .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase()),
        "Invalid history content digest"
    );
    Ok(root
        .join("objects")
        .join(&digest[..2])
        .join(format!("{digest}.zip")))
}

/// Durably publish `bytes` once and return their content-addressed identifier.
pub(super) fn put(root: &Path, bytes: &[u8]) -> Result<String> {
    let digest = digest(bytes);
    let destination = path(root, &digest)?;
    if destination.try_exists()? {
        read(root, &digest, bytes.len() as u64)?;
        return Ok(digest);
    }
    let parent = destination.parent().expect("object directory");
    fs::create_dir_all(parent)?;
    let mut staged = tempfile::Builder::new()
        .prefix("staged-")
        .tempfile_in(parent)?;
    {
        let mut archive = ZipWriter::new(staged.as_file_mut());
        archive.start_file(
            "content",
            SimpleFileOptions::default().compression_method(CompressionMethod::Deflated),
        )?;
        archive.write_all(bytes)?;
        archive.finish()?;
    }
    staged.as_file().sync_all()?;
    staged.persist_noclobber(&destination)?;
    #[cfg(unix)]
    File::open(parent)?.sync_all()?;
    Ok(digest)
}

/// Decompress one object and reject mismatched lengths, extra entries or damaged bytes.
pub(super) fn read(root: &Path, expected: &str, size: u64) -> Result<Vec<u8>> {
    let mut archive = ZipArchive::new(File::open(path(root, expected)?)?)?;
    ensure!(archive.len() == 1, "Invalid history content archive");
    let content = archive.by_index(0)?;
    ensure!(
        content.name() == "content" && content.size() == size,
        "History content length changed"
    );
    let mut bytes = Vec::new();
    bytes.try_reserve_exact(usize::try_from(size)?)?;
    content
        .take(size.saturating_add(1))
        .read_to_end(&mut bytes)?;
    ensure!(
        bytes.len() as u64 == size && digest(&bytes) == expected,
        "History content checksum failed"
    );
    Ok(bytes)
}
