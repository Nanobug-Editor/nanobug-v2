//! Persistent local change grouping. Membership never stages files or selects them for a commit.
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{collections::BTreeSet, fs, io::Write, path::Path};

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Catalog {
    pub active: Option<String>,
    pub sets: Vec<ChangeSet>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ChangeSet {
    pub id: String,
    pub name: String,
    pub message: String,
    pub files: BTreeSet<String>,
    pub source: String,
    pub state: String,
}
impl Catalog {
    pub fn read(path: &Path) -> Result<Self> {
        if !path.exists() {
            return Ok(Self::default());
        }
        ensure!(
            fs::metadata(path)?.len() <= 1024 * 1024,
            "Change catalog exceeds 1 MiB"
        );
        Ok(serde_json::from_slice(&fs::read(path)?)?)
    }
    /// A stable name reuses the same group while preserving its previously assigned files.
    pub fn assign(
        &mut self,
        name: &str,
        message: &str,
        files: BTreeSet<String>,
        source: &str,
    ) -> Result<String> {
        ensure!(
            !name.trim().is_empty() && name.len() <= 1024,
            "Invalid change set name"
        );
        let id = format!("{:x}", Sha256::digest(name.as_bytes()));
        for set in &mut self.sets {
            if set.id != id {
                set.files.retain(|file| !files.contains(file));
            }
        }
        if let Some(set) = self.sets.iter_mut().find(|set| set.id == id) {
            set.files.extend(files);
            set.message = message.into();
            set.source = source.into();
            set.state = "prepared".into();
        } else {
            ensure!(self.sets.len() < 256, "Too many local change sets");
            self.sets.push(ChangeSet {
                id: id.clone(),
                name: name.into(),
                message: message.into(),
                files,
                source: source.into(),
                state: "prepared".into(),
            });
        }
        self.active = Some(id.clone());
        Ok(id)
    }
    pub fn save(&self, path: &Path) -> Result<()> {
        let parent = path
            .parent()
            .ok_or_else(|| anyhow::anyhow!("Invalid catalog path"))?;
        fs::create_dir_all(parent)?;
        let bytes = serde_json::to_vec(self)?;
        ensure!(bytes.len() <= 1024 * 1024, "Change catalog exceeds 1 MiB");
        let mut staged = tempfile::NamedTempFile::new_in(parent)?;
        staged.write_all(&bytes)?;
        staged.as_file().sync_all()?;
        staged.persist(path)?;
        Ok(())
    }
}
