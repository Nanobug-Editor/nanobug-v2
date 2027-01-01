//! Host-independent, durable shelves. Callers own diff formats, Git operations and restore decisions.
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs,
    io::Write,
    path::{Path, PathBuf},
};
pub mod change_sets;

/// Immutable provenance and content hashes for a shelved set of changes.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Bundle {
    pub scope: String,
    pub operation: String,
    pub source: String,
    pub created_unix_ms: u64,
    pub files: Vec<String>,
    pub blobs: BTreeMap<String, String>,
}
/// Owns only shelf artifacts. Publication is atomic; reads verify their original hashes.
pub struct Store {
    root: PathBuf,
}
impl Store {
    pub fn new(root: impl AsRef<Path>) -> Self {
        Self {
            root: root.as_ref().to_owned(),
        }
    }
    pub fn create(
        &self,
        id: &str,
        mut metadata: Bundle,
        payloads: BTreeMap<String, Vec<u8>>,
    ) -> Result<Bundle> {
        name(id)?;
        ensure!(payloads.len() <= 16, "Too many shelf payloads");
        fs::create_dir_all(self.root.join("blobs"))?;
        metadata.blobs.clear();
        for (key, bytes) in payloads {
            name(&key)?;
            ensure!(
                bytes.len() <= 32 * 1024 * 1024,
                "Shelf payload exceeds 32 MiB"
            );
            let hash = format!("{:x}", Sha256::digest(&bytes));
            let path = self.root.join("blobs").join(&hash);
            if !path.exists() {
                let mut staged = tempfile::NamedTempFile::new_in(self.root.join("blobs"))?;
                staged.write_all(&bytes)?;
                staged.as_file().sync_all()?;
                if let Err(error) = staged.persist_noclobber(&path) {
                    ensure!(
                        error.error.kind() == std::io::ErrorKind::AlreadyExists,
                        "{error}"
                    );
                }
            }
            ensure!(
                fs::read(&path)? == bytes,
                "Shelf content collision or corrupt existing blob"
            );
            metadata.blobs.insert(key, hash);
        }
        let bytes = serde_json::to_vec(&metadata)?;
        ensure!(bytes.len() <= 1024 * 1024, "Shelf metadata exceeds 1 MiB");
        let mut staged = tempfile::NamedTempFile::new_in(&self.root)?;
        staged.write_all(&bytes)?;
        staged.as_file().sync_all()?;
        staged.persist_noclobber(self.root.join(format!("{id}.json")))?;
        Ok(metadata)
    }
    pub fn read(&self, id: &str) -> Result<Bundle> {
        name(id)?;
        let path = self.root.join(format!("{id}.json"));
        ensure!(
            fs::metadata(&path)?.len() <= 1024 * 1024,
            "Shelf metadata too large"
        );
        Ok(serde_json::from_slice(&fs::read(path)?)?)
    }
    pub fn bytes(&self, bundle: &Bundle, key: &str) -> Result<Vec<u8>> {
        let hash = bundle.blobs.get(key).context("Missing shelf payload")?;
        ensure!(
            hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit()),
            "Invalid shelf hash"
        );
        let path = self.root.join("blobs").join(hash);
        ensure!(
            fs::metadata(&path)?.len() <= 32 * 1024 * 1024,
            "Shelf payload too large"
        );
        let bytes = fs::read(path)?;
        ensure!(
            format!("{:x}", Sha256::digest(&bytes)) == *hash,
            "Shelf payload is corrupt"
        );
        Ok(bytes)
    }
}
fn name(value: &str) -> Result<()> {
    ensure!(
        !value.is_empty()
            && value.len() <= 96
            && value
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-'),
        "Invalid shelf identity"
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn immutable_binary_shelf_reopens_and_detects_corruption() -> Result<()> {
        let root = tempfile::tempdir()?;
        let store = Store::new(root.path());
        let metadata = Bundle {
            scope: "project".into(),
            operation: "checkout".into(),
            source: "main".into(),
            created_unix_ms: 1,
            files: vec!["binary".into()],
            blobs: BTreeMap::new(),
        };
        let bundle = store.create(
            "one",
            metadata.clone(),
            BTreeMap::from([("worktree".into(), b"\0\xffbytes".to_vec())]),
        )?;
        assert_eq!(
            store.bytes(&store.read("one")?, "worktree")?,
            b"\0\xffbytes"
        );
        assert!(store.create("one", metadata, BTreeMap::new()).is_err());
        assert!(store.read("../outside").is_err());
        fs::write(
            root.path().join("blobs").join(&bundle.blobs["worktree"]),
            b"damaged",
        )?;
        assert!(store.bytes(&bundle, "worktree").is_err());
        Ok(())
    }
}
