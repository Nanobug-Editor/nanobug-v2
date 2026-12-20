//! LSP dynamic file registration. Matching and transport never create another OS watcher.

use super::*;
#[cfg(test)]
mod tests;
use crate::filesystem::{
    changes::{PatternInterest, ScopeChange, ScopeChangeKind},
    normalized_path,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::plugins) struct WatchPattern {
    pub interest: PatternInterest,
    pub kinds: u8,
}

/// One coalesced transport slot; overflow explicitly asks the common observer to republish.
#[derive(Default)]
pub(super) struct Mailbox {
    changes: Vec<ScopeChange>,
    overflow: bool,
}
pub(super) type Shared = Arc<Mutex<Mailbox>>;

impl Analyzer {
    pub(in crate::plugins) fn changed_files(&self, changes: Vec<ScopeChange>) {
        let mut pending = self.files.lock().unwrap();
        for change in changes {
            pending.changes.retain(|old| old.path != change.path);
            if pending.changes.len() >= 4096 {
                pending.overflow = true;
                break;
            }
            pending.changes.push(change);
        }
        self.worker.thread().unpark();
    }
}

impl Client {
    /// Apply the whole registration request atomically, without accepting unsupported methods.
    pub(super) fn register_files(
        &mut self,
        method: &str,
        params: &Value,
        event: &impl Fn(Event),
    ) -> Result<()> {
        let root = self.workspace[0]["uri"]
            .as_str()
            .and_then(uri_path)
            .context("Missing watched-file workspace")?;
        let root = normalized_path(&root);
        let mut registrations = self.file_registrations.clone();
        let mut restricted = 0usize;
        if method == "client/registerCapability" {
            for registration in params["registrations"]
                .as_array()
                .context("Missing registrations")?
            {
                anyhow::ensure!(
                    registration["method"] == "workspace/didChangeWatchedFiles",
                    "Unsupported dynamic registration"
                );
                let id = registration["id"]
                    .as_str()
                    .filter(|id| id.len() <= 256)
                    .context("Invalid registration ID")?;
                let mut patterns = Vec::new();
                for watch in registration["registerOptions"]["watchers"]
                    .as_array()
                    .context("Missing file watchers")?
                {
                    let pattern = &watch["globPattern"];
                    let (base, glob) = if let Some(glob) = pattern.as_str() {
                        (root.clone(), glob)
                    } else {
                        let base = pattern["baseUri"]
                            .as_str()
                            .or_else(|| pattern["baseUri"]["uri"].as_str())
                            .and_then(uri_path)
                            .context("Invalid relative-pattern base URI")?;
                        (
                            normalized_path(&base),
                            pattern["pattern"]
                                .as_str()
                                .context("Missing relative glob")?,
                        )
                    };
                    if !base.starts_with(&root)
                        || base
                            .components()
                            .any(|part| part == std::path::Component::ParentDir)
                    {
                        restricted += 1;
                        continue;
                    }
                    let glob_path = Path::new(glob);
                    let glob = if glob_path.is_absolute() {
                        let Ok(relative) = glob_path.strip_prefix(&root) else {
                            restricted += 1;
                            continue;
                        };
                        relative.to_string_lossy().replace('\\', "/")
                    } else {
                        glob.replace('\\', "/")
                    };
                    anyhow::ensure!(
                        !Path::new(&glob)
                            .components()
                            .any(|part| part == std::path::Component::ParentDir),
                        "Parent traversal is not a watch pattern"
                    );
                    let interest = PatternInterest::new(base, glob)
                        .with_project(&root, self.exclusions.directories());
                    interest.matcher().map_err(anyhow::Error::msg)?;
                    let kinds = watch["kind"].as_u64().unwrap_or(7);
                    anyhow::ensure!((1..=7).contains(&kinds), "Invalid watch kind");
                    patterns.push(WatchPattern {
                        interest,
                        kinds: kinds as u8,
                    });
                }
                registrations.insert(id.into(), patterns);
            }
        } else {
            // LSP 3.17 retains this historical misspelling on the wire.
            for registration in params["unregisterations"]
                .as_array()
                .or_else(|| params["unregistrations"].as_array())
                .context("Missing unregisterations")?
            {
                anyhow::ensure!(
                    registration["method"] == "workspace/didChangeWatchedFiles",
                    "Unsupported dynamic unregistration"
                );
                if let Some(id) = registration["id"].as_str() {
                    registrations.remove(id);
                }
            }
        }
        anyhow::ensure!(
            registrations.len() <= 128
                && registrations.values().map(Vec::len).sum::<usize>() <= 128,
            "Too many watched-file patterns"
        );
        self.file_registrations = registrations;
        if restricted > 0 {
            event(Event::FileWatchRestricted(restricted));
        }
        event(Event::FileWatches(
            self.file_registrations
                .values()
                .flatten()
                .cloned()
                .collect(),
        ));
        Ok(())
    }

    pub(super) fn forward_files(&mut self, shared: &Shared, event: &impl Fn(Event)) -> Result<()> {
        let packet = std::mem::take(&mut *shared.lock().unwrap());
        if packet.overflow {
            event(Event::FileWatchOverflow);
        }
        let patterns: Vec<_> = self
            .file_registrations
            .values()
            .flatten()
            .filter_map(|watch| Some((watch, watch.interest.matcher().ok()?)))
            .collect();
        let changes: Vec<_> = packet
            .changes
            .into_iter()
            .filter_map(|change| {
                let (kind, mask) = match change.kind {
                    ScopeChangeKind::Created => (1, 1),
                    ScopeChangeKind::Changed => (2, 2),
                    ScopeChangeKind::Removed => (3, 4),
                };
                if !patterns.iter().any(|(watch, matcher)| {
                    watch.kinds & mask != 0
                        && change
                            .path
                            .strip_prefix(&watch.interest.base)
                            .is_ok_and(|path| matcher.is_match(path))
                }) {
                    return None;
                }
                Some(json!({"uri":file_uri(&change.path)?,"type":kind}))
            })
            .collect();
        for changes in changes.chunks(256) {
            self.notify(
                "workspace/didChangeWatchedFiles",
                json!({"changes":changes}),
            )?;
        }
        Ok(())
    }
}
