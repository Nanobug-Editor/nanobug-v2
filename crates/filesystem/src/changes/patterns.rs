//! Incremental repair snapshots only for file patterns explicitly registered by a consumer.

use super::{DiskVersion, FileObservation, ScopeChange, ScopeChangeKind};
use crate::display_path;
use std::{
    collections::{HashMap, HashSet, VecDeque},
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};

mod rules;
use rules::{ProjectRules, Rules};

#[cfg(test)]
mod tests;

/// A bounded relative glob below an authorized base, independent from display filters.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct PatternInterest {
    /// Authorized base of the consumer's glob.
    pub base: PathBuf,
    pub glob: String,
    /// Settings and consumer exclusions are relative to the project, not a nested LSP base.
    pub(super) project_root: PathBuf,
    /// Literal directories already excluded by this language consumer.
    exclude_dirs: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct PatternObservation {
    pub interest: PatternInterest,
    pub changes: Vec<ScopeChange>,
    /// Failed/incomplete repair never manufactures deletions from an incomplete listing.
    pub error: Option<String>,
}

struct Scan {
    pending: VecDeque<PathBuf>,
    reading: Option<std::fs::ReadDir>,
    seen: HashSet<PathBuf>,
    visited: usize,
    failed: Option<String>,
    replay: bool,
    missing: Option<VecDeque<PathBuf>>,
}

struct Entry {
    matcher: globset::GlobMatcher,
    rules: Arc<Rules>,
    versions: HashMap<PathBuf, DiskVersion>,
    scan: Option<Scan>,
    /// Initial baseline is silent; hints received during it are checked again afterwards.
    initialized: bool,
    again: bool,
    replay: bool,
}

#[derive(Default)]
pub(super) struct Patterns {
    entries: HashMap<PatternInterest, Entry>,
    projects: HashMap<PathBuf, ProjectRules>,
    cursor: usize,
}

impl PatternInterest {
    /// Subscribe to a bulk glob; dedicated file reads and ScopeInterest remain independent.
    pub fn new(base: PathBuf, glob: String) -> Self {
        let base = crate::normalized_path(&base);
        Self {
            project_root: base.clone(),
            base,
            glob,
            exclude_dirs: Vec::new(),
        }
    }

    /// Attach the owning project and its language-specific literal exclusion directories.
    pub fn with_project(mut self, root: &Path, exclude_dirs: &[String]) -> Self {
        self.project_root = crate::normalized_path(root);
        self.exclude_dirs = exclude_dirs.to_vec();
        self
    }

    pub fn matcher(&self) -> Result<globset::GlobMatcher, String> {
        if self.glob.len() > 4096 {
            return Err("File watch pattern is too long".into());
        }
        globset::GlobBuilder::new(&self.glob)
            .literal_separator(true)
            .backslash_escape(false)
            .build()
            .map(|glob| glob.compile_matcher())
            .map_err(|error| error.to_string())
    }
}

impl Patterns {
    pub(super) fn pending(&self) -> bool {
        self.entries
            .values()
            .any(|entry| entry.again || entry.scan.is_some())
    }
    pub(super) fn set(&mut self, wanted: &[PatternInterest]) {
        self.entries.retain(|key, _| wanted.contains(key));
        self.projects
            .retain(|root, _| wanted.iter().any(|key| key.project_root == *root));
        for key in wanted {
            if self.entries.contains_key(key) {
                continue;
            }
            if let Ok(matcher) = key.matcher() {
                let rules = self
                    .projects
                    .entry(key.project_root.clone())
                    .or_default()
                    .rules
                    .clone();
                self.entries.insert(
                    key.clone(),
                    Entry {
                        matcher,
                        rules,
                        versions: HashMap::new(),
                        scan: None,
                        initialized: false,
                        again: true,
                        replay: false,
                    },
                );
            }
        }
    }

    /// Fair bounded slices; slow storage remains off the foreground and scan queues stay bounded.
    pub(super) fn advance(
        &mut self,
        hints: &HashSet<PathBuf>,
        repair: bool,
        force: bool,
        cancelled: &impl Fn() -> bool,
    ) -> Vec<PatternObservation> {
        let deadline = Instant::now() + Duration::from_millis(40);
        let mut result = self.refresh_rules(hints, repair);
        let keys: Vec<_> = self.entries.keys().cloned().collect();
        let mut total_versions: usize = self
            .entries
            .values()
            .map(|entry| entry.versions.len())
            .sum();
        let mut total_directories: usize = self
            .entries
            .values()
            .filter_map(|entry| entry.scan.as_ref())
            .map(|scan| scan.pending.len())
            .sum();
        let mut total_seen: usize = self
            .entries
            .values()
            .filter_map(|entry| entry.scan.as_ref())
            .map(|scan| scan.seen.len())
            .sum();
        for offset in 0..keys.len() {
            let key = &keys[(self.cursor + offset) % keys.len()];
            let entry = self.entries.get_mut(key).expect("retained scope");
            let before_versions = entry.versions.len();
            let before_directories = entry.scan.as_ref().map_or(0, |scan| scan.pending.len());
            let before_seen = entry.scan.as_ref().map_or(0, |scan| scan.seen.len());
            let mut changes = Vec::new();
            entry.replay |= force;
            if repair
                || hints.iter().any(|path| {
                    key.base.starts_with(path)
                        || path.starts_with(&key.base)
                            && path.strip_prefix(&key.project_root).is_ok_and(|relative| {
                                entry.rules.descends(relative, &key.exclude_dirs)
                            })
                })
            {
                entry.again = true;
            }
            // Hinted files are checked before bulk repair, including edits during initial scan.
            let hinted: Vec<_> = hints
                .iter()
                .filter(|path| {
                    path.strip_prefix(&key.base)
                        .is_ok_and(|relative| entry.matcher.is_match(relative))
                        && path.strip_prefix(&key.project_root).is_ok_and(|relative| {
                            entry.rules.allows(relative, false, &key.exclude_dirs)
                        })
                })
                .take(256)
                .cloned()
                .collect();
            for path in &hinted {
                if std::fs::symlink_metadata(path).is_ok_and(|meta| meta.is_dir()) {
                    continue;
                }
                // A registration may name an ordinary path; native hints must not turn a link
                // created there into permission to read outside the registered project.
                if path.exists() && super::identity::FileIdentity::at(path).is_none() {
                    continue;
                }
                if cancelled() {
                    return Vec::new();
                }
                if total_versions - before_versions + entry.versions.len() >= 32_768 {
                    entry.again = true;
                    break;
                }
                if let Ok(snapshot) =
                    FileObservation::read_cancellable(path.clone(), 0, cancelled).result
                {
                    update(
                        entry,
                        path.clone(),
                        snapshot.version,
                        &mut changes,
                        true,
                        true,
                    );
                }
            }
            if entry.scan.is_none() && entry.again {
                entry.again = false;
                entry.scan = Some(Scan {
                    pending: if key
                        .base
                        .strip_prefix(&key.project_root)
                        .is_ok_and(|relative| entry.rules.descends(relative, &key.exclude_dirs))
                    {
                        VecDeque::from([key.base.clone()])
                    } else {
                        VecDeque::new()
                    },
                    reading: None,
                    seen: HashSet::new(),
                    visited: 0,
                    failed: None,
                    replay: std::mem::take(&mut entry.replay),
                    missing: None,
                });
            }
            let mut done = false;
            for _ in 0..256 {
                if Instant::now() >= deadline || cancelled() {
                    break;
                }
                let Some(scan) = &mut entry.scan else {
                    break;
                };
                if scan.reading.is_none() {
                    let Some(path) = scan.pending.pop_front() else {
                        if scan.failed.is_some() {
                            done = true;
                            break;
                        }
                        let missing = scan.missing.get_or_insert_with(|| {
                            entry
                                .versions
                                .keys()
                                .filter(|path| !scan.seen.contains(*path))
                                .cloned()
                                .collect()
                        });
                        let Some(path) = missing.pop_front() else {
                            done = true;
                            break;
                        };
                        let replay = scan.replay;
                        match FileObservation::read_cancellable(path.clone(), 0, cancelled).result {
                            Ok(snapshot) => update(
                                entry,
                                path,
                                snapshot.version,
                                &mut changes,
                                entry.initialized,
                                replay,
                            ),
                            Err(error) => {
                                entry.scan.as_mut().expect("active scan").failed = Some(error)
                            }
                        }
                        continue;
                    };
                    if super::identity::FileIdentity::at(&path).is_none() && path.exists() {
                        scan.failed = Some(format!(
                            "{}: linked or inaccessible watch directory",
                            display_path(&path)
                        ));
                        continue;
                    }
                    match std::fs::read_dir(&path) {
                        Ok(reading) => scan.reading = Some(reading),
                        Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
                        Err(error) => {
                            scan.failed = Some(format!("{}: {error}", display_path(&path)));
                            continue;
                        }
                    }
                }
                let next = scan.reading.as_mut().and_then(Iterator::next);
                let Some(next) = next else {
                    scan.reading = None;
                    continue;
                };
                let item = match next {
                    Ok(item) => item,
                    Err(error) => {
                        scan.failed = Some(error.to_string());
                        continue;
                    }
                };
                scan.visited += 1;
                if scan.visited > 131_072
                    || total_directories - before_directories + scan.pending.len() >= 4096
                    || total_versions - before_versions + entry.versions.len() >= 32_768
                    || total_seen - before_seen + scan.seen.len() >= 32_768
                {
                    scan.failed = Some(format!(
                        "File watch repair exceeds its scan budget for {} ({:?}); narrow the registered pattern or configure {}",
                        display_path(&key.base),
                        key.glob,
                        display_path(&key.project_root.join(rules::CONFIG_PATH))
                    ));
                    done = true;
                    break;
                }
                let path = crate::normalized_path(&item.path());
                let Ok(relative) = path.strip_prefix(&key.project_root) else {
                    continue;
                };
                // A cheap type check permits pruning before metadata, identity checks, or hashing.
                let is_directory = item.file_type().is_ok_and(|kind| kind.is_dir());
                if if is_directory {
                    !entry.rules.descends(relative, &key.exclude_dirs)
                } else {
                    !entry.rules.allows(relative, false, &key.exclude_dirs)
                } {
                    continue;
                }
                let meta = match item.metadata() {
                    Ok(meta) => meta,
                    Err(error) => {
                        scan.failed = Some(error.to_string());
                        continue;
                    }
                };
                #[cfg(windows)]
                {
                    use std::os::windows::fs::MetadataExt;
                    if meta.file_attributes() & 0x400 != 0 {
                        continue;
                    }
                }
                if meta.is_symlink() {
                    continue;
                }
                if meta.is_dir() {
                    scan.pending.push_back(path);
                    continue;
                }
                if !path
                    .strip_prefix(&key.base)
                    .is_ok_and(|relative| entry.matcher.is_match(relative))
                {
                    continue;
                }
                scan.seen.insert(path.clone());
                match FileObservation::read_cancellable(path.clone(), 0, cancelled).result {
                    Ok(snapshot) => {
                        let replay = entry.scan.as_ref().unwrap().replay;
                        update(
                            entry,
                            path,
                            snapshot.version,
                            &mut changes,
                            entry.initialized || replay,
                            replay,
                        );
                    }
                    Err(error) => entry.scan.as_mut().expect("active scan").failed = Some(error),
                }
            }
            let mut error = None;
            if done {
                let scan = entry.scan.take().expect("completed scan");
                error = scan.failed;
                if error.is_none() {
                    entry.initialized = true;
                }
            }
            if !changes.is_empty() || error.is_some() {
                result.push(PatternObservation {
                    interest: key.clone(),
                    changes,
                    error,
                });
            }
            total_versions = total_versions - before_versions + entry.versions.len();
            total_directories = total_directories - before_directories
                + entry.scan.as_ref().map_or(0, |scan| scan.pending.len());
            total_seen =
                total_seen - before_seen + entry.scan.as_ref().map_or(0, |scan| scan.seen.len());
        }
        if !keys.is_empty() {
            self.cursor = (self.cursor + 1) % keys.len();
        }
        result
    }

    /// Reload once per project on repair or a config hint, then retire stale scans without deletions.
    fn refresh_rules(&mut self, hints: &HashSet<PathBuf>, repair: bool) -> Vec<PatternObservation> {
        let mut notices = Vec::new();
        for (root, project) in &mut self.projects {
            let config = root.join(rules::CONFIG_PATH);
            if project.checked && !repair && !hints.iter().any(|path| config.starts_with(path)) {
                continue;
            }
            let (changed, error) = project.refresh(root);
            let mut error = error;
            for (key, entry) in &mut self.entries {
                if key.project_root != *root {
                    continue;
                }
                if let Some(error) = error.take() {
                    notices.push(PatternObservation {
                        interest: key.clone(),
                        changes: Vec::new(),
                        error: Some(error),
                    });
                }
                if changed {
                    entry.rules = project.rules.clone();
                    entry.scan = None;
                    entry.versions.retain(|path, _| {
                        path.strip_prefix(root).is_ok_and(|relative| {
                            entry.rules.allows(relative, false, &key.exclude_dirs)
                        })
                    });
                    entry.again = true;
                    entry.replay = true;
                }
            }
        }
        notices
    }
}

fn update(
    entry: &mut Entry,
    path: PathBuf,
    version: DiskVersion,
    changes: &mut Vec<ScopeChange>,
    publish: bool,
    replay: bool,
) {
    let previous = entry
        .versions
        .get(&path)
        .copied()
        .unwrap_or(DiskVersion::Missing);
    if publish && (previous != version || replay) {
        let kind = if version == DiskVersion::Missing {
            ScopeChangeKind::Removed
        } else if previous == DiskVersion::Missing {
            ScopeChangeKind::Created
        } else {
            ScopeChangeKind::Changed
        };
        changes.push(ScopeChange {
            path: path.clone(),
            kind,
        });
    }
    entry.versions.insert(path, version);
}
