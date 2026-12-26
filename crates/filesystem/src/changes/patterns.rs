//! Incremental repair snapshots only for file patterns explicitly registered by a consumer.

use super::{DiskVersion, ScopeChange, ScopeChangeKind};
use crate::display_path;
use std::{
    collections::{HashMap, HashSet, VecDeque},
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};

mod cache;
use cache::{Cached, Stamp};
mod rules;
use rules::{ProjectRules, Rules};

#[cfg(test)]
mod tests;

/// Project watch policy for automatic consumers that already know their candidate paths.
/// Explicit document reads, the explorer and dedicated plugin subscriptions stay independent.
#[derive(Default)]
pub struct ProjectFileFilter(ProjectRules);

impl ProjectFileFilter {
    /// Refresh once per background pass, retaining the last valid policy on a malformed edit.
    pub fn refresh(&mut self, project: &Path) -> Option<String> {
        self.0.refresh(project).1
    }

    /// Check a project-relative file including the built-in directory exclusions.
    pub fn allows(&self, relative: &Path) -> bool {
        self.0.rules.allows(relative, false, &[])
    }
}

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
    verify: bool,
    missing: Option<VecDeque<PathBuf>>,
}

struct Entry {
    // The first registration is the map key. Peers share traversal, reads and versions.
    members: Vec<(PatternInterest, globset::GlobMatcher)>,
    rules: Arc<Rules>,
    versions: HashMap<PathBuf, Cached>,
    scan: Option<Scan>,
    /// Initial baseline is silent; hints received during it are checked again afterwards.
    initialized: bool,
    again: bool,
    verify: bool,
    replay: bool,
}

#[derive(Default)]
pub(super) struct Patterns {
    entries: HashMap<PatternInterest, Entry>,
    projects: HashMap<PathBuf, ProjectRules>,
    cursor: usize,
    pub(super) excluded: Vec<PathBuf>,
    stats: super::stats::ScanStats,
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

    pub(super) fn config_path(&self) -> PathBuf {
        self.project_root.join(rules::CONFIG_PATH)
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
    pub(super) fn with_exclusions(excluded: Vec<PathBuf>) -> Self {
        Self {
            excluded,
            ..Self::default()
        }
    }

    pub(super) fn pending(&self) -> bool {
        self.entries
            .values()
            .any(|entry| entry.again || entry.scan.is_some())
    }
    pub(super) fn set(&mut self, wanted: &[PatternInterest]) {
        self.projects
            .retain(|root, _| wanted.iter().any(|key| key.project_root == *root));
        let mut groups = HashMap::new();
        for key in wanted {
            let group = (&key.project_root, &key.base, &key.exclude_dirs);
            groups.entry(group).or_insert_with(Vec::new).push(key);
        }
        let mut old = std::mem::take(&mut self.entries);
        for group in groups.into_values() {
            let key = group[0];
            if let Some(entry) = old.remove(key)
                && entry
                    .members
                    .iter()
                    .map(|(k, _)| k)
                    .eq(group.iter().copied())
            {
                self.entries.insert(key.clone(), entry);
                continue;
            }
            let members: Vec<_> = group
                .into_iter()
                .filter_map(|k| k.matcher().ok().map(|m| (k.clone(), m)))
                .collect();
            if members.is_empty() {
                continue;
            }
            let rules = self
                .projects
                .entry(key.project_root.clone())
                .or_default()
                .rules
                .clone();
            self.entries.insert(
                key.clone(),
                Entry {
                    members,
                    rules,
                    versions: HashMap::new(),
                    scan: None,
                    initialized: false,
                    again: true,
                    replay: false,
                    verify: false,
                },
            );
        }
    }

    /// A lost native event or fallback polling requires exact reads, even for equal timestamps.
    pub(super) fn verify_next(&mut self) {
        for entry in self.entries.values_mut() {
            entry.verify = true;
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
            entry.again |= repair || force;
            let mut hinted = Vec::new();
            for path in hints {
                if self.excluded.iter().any(|root| path.starts_with(root)) {
                    continue;
                }
                if key.base.starts_with(path) {
                    entry.again = true;
                    continue;
                }
                let (Ok(name), Ok(relative)) = (
                    path.strip_prefix(&key.base),
                    path.strip_prefix(&key.project_root),
                ) else {
                    continue;
                };
                if !entry.rules.descends(relative, &key.exclude_dirs)
                    && !entry.rules.allows(relative, false, &key.exclude_dirs)
                {
                    continue;
                }
                let metadata = std::fs::symlink_metadata(path);
                match &metadata {
                    Ok(meta) if meta.is_dir() => {
                        entry.again |= entry.rules.descends(relative, &key.exclude_dirs);
                        continue;
                    }
                    Err(_)
                        if entry
                            .versions
                            .keys()
                            .any(|p| p != path && p.starts_with(path)) =>
                    {
                        entry.again = true;
                        continue;
                    }
                    _ => {}
                }
                if entry
                    .members
                    .iter()
                    .any(|(_, matcher)| matcher.is_match(name))
                    && entry.rules.allows(relative, false, &key.exclude_dirs)
                {
                    if hinted.len() >= 256 {
                        entry.again = true;
                        entry.verify = true;
                        break;
                    }
                    hinted.push((path, metadata.as_ref().ok().and_then(Stamp::new)));
                }
            }
            for (path, stamp) in hinted {
                // A registration may name an ordinary path; native hints must not turn a link
                // created there into permission to read outside the registered project.
                if path.exists() && super::identity::FileIdentity::at(path).is_none() {
                    continue;
                }
                if cancelled() {
                    return Vec::new();
                }
                if !entry.versions.contains_key(path)
                    && total_versions - before_versions + entry.versions.len() >= 32_768
                {
                    entry.again = true;
                    break;
                }
                match self.stats.read(path, cancelled) {
                    Ok(snapshot) => update(
                        entry,
                        path.clone(),
                        snapshot.version,
                        stamp,
                        &mut changes,
                        true,
                        true,
                    ),
                    Err(_) => entry.again = true,
                }
            }
            if entry.scan.is_none() && entry.again {
                entry.again = false;
                self.stats.scans += 1;
                entry.scan = Some(Scan {
                    pending: if !self.excluded.iter().any(|root| key.base.starts_with(root))
                        && key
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
                    verify: std::mem::take(&mut entry.verify),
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
                        match self.stats.read(&path, cancelled) {
                            Ok(snapshot) => update(
                                entry,
                                path,
                                snapshot.version,
                                None,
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
                    self.stats.directories += 1;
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
                if self.excluded.iter().any(|root| path.starts_with(root)) {
                    continue;
                }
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
                if !is_directory
                    && !path
                        .strip_prefix(&key.base)
                        .is_ok_and(|name| entry.members.iter().any(|(_, m)| m.is_match(name)))
                {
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
                if !meta.is_file() {
                    continue;
                }
                scan.seen.insert(path.clone());
                let stamp = Stamp::new(&meta);
                if !scan.replay
                    && !scan.verify
                    && entry
                        .versions
                        .get(&path)
                        .is_some_and(|cached| cached.fresh(stamp))
                {
                    self.stats.hits += 1;
                    continue;
                }
                match self.stats.read(&path, cancelled) {
                    Ok(snapshot) => {
                        let replay = entry.scan.as_ref().unwrap().replay;
                        update(
                            entry,
                            path,
                            snapshot.version,
                            stamp,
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
                for (interest, matcher) in &entry.members {
                    let matching: Vec<_> = changes
                        .iter()
                        .filter(|change| {
                            change
                                .path
                                .strip_prefix(&interest.base)
                                .is_ok_and(|name| matcher.is_match(name))
                        })
                        .cloned()
                        .collect();
                    if !matching.is_empty() || error.is_some() {
                        result.push(PatternObservation {
                            interest: interest.clone(),
                            changes: matching,
                            error: error.clone(),
                        });
                    }
                }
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
        self.stats.report_if_due(false);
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
    stamp: Option<Stamp>,
    changes: &mut Vec<ScopeChange>,
    publish: bool,
    replay: bool,
) {
    let previous = entry
        .versions
        .get(&path)
        .map(|cached| cached.version)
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
    if version == DiskVersion::Missing {
        entry.versions.remove(&path);
    } else {
        entry.versions.insert(
            path,
            Cached {
                version,
                stamp,
                verified: Instant::now(),
            },
        );
    }
}
