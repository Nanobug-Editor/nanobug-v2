//! Incremental repair snapshots only for file patterns explicitly registered by a consumer.

use super::{DiskVersion, FileObservation, ScopeChange, ScopeChangeKind};
use std::{
    collections::{HashMap, HashSet, VecDeque},
    path::PathBuf,
    time::{Duration, Instant},
};

/// A bounded relative glob below an authorized base, independent from display filters.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct PatternInterest {
    pub base: PathBuf,
    pub glob: String,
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
    cursor: usize,
}

impl PatternInterest {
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
        for key in wanted {
            if self.entries.contains_key(key) {
                continue;
            }
            if let Ok(matcher) = key.matcher() {
                self.entries.insert(
                    key.clone(),
                    Entry {
                        matcher,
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
        let mut result = Vec::new();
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
                || hints
                    .iter()
                    .any(|path| path.starts_with(&key.base) || key.base.starts_with(path))
            {
                entry.again = true;
            }
            // Hinted files are checked before bulk repair, including edits during initial scan.
            let hinted: Vec<_> = hints
                .iter()
                .filter(|path| {
                    path.strip_prefix(&key.base)
                        .is_ok_and(|relative| entry.matcher.is_match(relative))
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
                    pending: VecDeque::from([key.base.clone()]),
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
                            path.display()
                        ));
                        continue;
                    }
                    match std::fs::read_dir(&path) {
                        Ok(reading) => scan.reading = Some(reading),
                        Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
                        Err(error) => {
                            scan.failed = Some(format!("{}: {error}", path.display()));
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
                    scan.failed = Some(
                        "File watch repair exceeds its scan budget; narrow the registered pattern"
                            .into(),
                    );
                    done = true;
                    break;
                }
                let path = crate::filesystem::normalized_path(&item.path());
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
