//! Associate explicit native rename hints only when a unique object identity proves the move.

use super::identity::FileIdentity;
use crate::filesystem::normalized_path;
use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
};

/// Verified external relocation; the destination retains canonical spelling for future saves.
#[derive(Clone, Debug)]
pub struct VerifiedMove {
    /// Previous normalized path, confirmed absent when the association was checked.
    pub from: PathBuf,
    /// Existing destination identified as the same filesystem object.
    pub to: PathBuf,
}

impl VerifiedMove {
    /// Resolve a moved file or descendant without rewriting unrelated path aliases.
    pub fn destination(&self, path: &Path) -> Option<PathBuf> {
        let path = normalized_path(path);
        let relative = path.strip_prefix(&self.from).ok()?;
        Some(if relative.as_os_str().is_empty() {
            self.to.clone()
        } else {
            self.to.join(relative)
        })
    }
}

/// Check bounded `from`/`to` candidates against identities remembered before their rename hints.
pub(super) fn verify(
    from: &HashSet<PathBuf>,
    to: &HashSet<PathBuf>,
    known: &HashMap<PathBuf, FileIdentity>,
) -> Vec<VerifiedMove> {
    let destinations: Vec<_> = to
        .iter()
        .filter_map(|path| FileIdentity::at(path).map(|identity| (path, identity)))
        .collect();
    let mut result = Vec::new();
    for old in from {
        let Some(identity) = known.get(old) else {
            continue;
        };
        if !std::fs::symlink_metadata(old)
            .is_err_and(|error| error.kind() == std::io::ErrorKind::NotFound)
        {
            continue;
        }
        let matches: Vec<_> = destinations
            .iter()
            .filter(|(_, actual)| actual == identity)
            .collect();
        if matches.len() != 1
            || from
                .iter()
                .filter(|path| known.get(*path) == Some(identity))
                .count()
                != 1
        {
            continue;
        }
        if let Ok(destination) = std::fs::canonicalize(matches[0].0) {
            result.push(VerifiedMove {
                from: old.clone(),
                to: destination,
            });
        }
    }
    result.sort_by_key(|change| change.from.components().count());
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn file_sync_moves_require_unique_identity_and_preserve_descendant_paths() -> anyhow::Result<()>
    {
        let temp = tempfile::tempdir()?;
        let from = temp.path().join("before");
        let to = temp.path().join("after");
        fs::create_dir(&from)?;
        fs::write(from.join("child.txt"), "content")?;
        let known = HashMap::from([(from.clone(), FileIdentity::at(&from).unwrap())]);
        fs::rename(&from, &to)?;
        let moves = verify(
            &HashSet::from([from.clone()]),
            &HashSet::from([to.clone()]),
            &known,
        );
        assert_eq!(moves.len(), 1);
        assert_eq!(
            moves[0].destination(&from.join("child.txt")),
            Some(to.canonicalize()?.join("child.txt"))
        );
        fs::create_dir(&from)?;
        assert!(
            verify(&HashSet::from([from]), &HashSet::from([to]), &known).is_empty(),
            "a replacement at the old path is not a proven move"
        );
        Ok(())
    }

    #[test]
    fn file_sync_identical_copy_and_ambiguous_links_never_rebind_a_draft() -> anyhow::Result<()> {
        let temp = tempfile::tempdir()?;
        let from = temp.path().join("before.txt");
        let copy = temp.path().join("copy.txt");
        let moved = temp.path().join("moved.txt");
        let link = temp.path().join("link.txt");
        fs::write(&from, "same bytes")?;
        fs::copy(&from, &copy)?;
        let known = HashMap::from([(from.clone(), FileIdentity::at(&from).unwrap())]);
        fs::rename(&from, &moved)?;
        assert!(
            verify(
                &HashSet::from([from.clone()]),
                &HashSet::from([copy]),
                &known
            )
            .is_empty()
        );
        fs::hard_link(&moved, &link)?;
        assert!(
            verify(
                &HashSet::from([from]),
                &HashSet::from([moved, link]),
                &known
            )
            .is_empty()
        );
        Ok(())
    }
}
