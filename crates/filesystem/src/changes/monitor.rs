//! Coalesce platform hints, retain only demanded snapshots, and repair missed notifications.

use super::native_filter::NativeFilter;
use super::{DirectoryInterest, DirectoryObservation, DiskVersion, FileObservation};
use crate::normalized_path;
use notify::{Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use std::{
    collections::{HashMap, HashSet, VecDeque},
    path::PathBuf,
    sync::{
        Arc, RwLock,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, SyncSender},
    },
    time::{Duration, Instant},
};

/// Observation policy; fallback behavior can be exercised without relying on platform events.
#[derive(Clone, Copy)]
pub struct MonitorOptions {
    /// Enable platform hints; false uses internal receipts and controlled polling only.
    pub native_notifications: bool,
    /// Repair interval when native notifications are disabled or incomplete.
    pub poll_interval: Duration,
}

impl Default for MonitorOptions {
    /// Prefer native hints with a two-second fallback on failure.
    fn default() -> Self {
        Self {
            native_notifications: true,
            poll_interval: Duration::from_secs(2),
        }
    }
}

/// Confirmed observations in one subscription generation, not a global disk transaction.
#[derive(Default, Clone)]
pub struct ChangeBatch {
    /// Capture made before scheduling this pass; completion epochs may belong to earlier passes.
    pub request: u64,
    pub file_epochs: HashMap<PathBuf, u64>,
    pub directory_epochs: HashMap<DirectoryInterest, u64>,
    pub pending_epochs: Vec<u64>,
    /// Changes whenever the set of subscribed paths changes.
    pub generation: u64,
    /// Monotonic batch number within this monitor's lifetime.
    pub sequence: u64,
    /// Current states whose versions changed, or were explicitly requested again.
    pub files: Vec<FileObservation>,
    /// Shallow listings whose entries changed, distinct from document content changes.
    pub directories: Vec<DirectoryObservation>,
    /// Successful internal effects that prompted this check; observed versions may be newer.
    pub committed: Vec<super::CommittedChange>,
    /// Only explicit rename candidates corroborated by unique object identities.
    pub moves: Vec<super::VerifiedMove>,
    /// Explicit subscriber invalidations, separate from loaded document observations.
    pub scopes: Vec<super::ScopeObservation>,
    /// The only scope trigger was a timer on a complete, quiet native watch.
    /// Explicit subscribers still receive the normal periodic repair.
    pub idle_scope_refresh: bool,
    pub patterns: Vec<super::PatternObservation>,
}

/// Background-only observation state. Drop releases native watches and their bounded queue.
pub struct FileMonitor {
    readers: super::reader::Readers,
    queue: VecDeque<super::reader::Target>,
    queued: HashMap<super::reader::Target, bool>,
    next_directory: bool,
    request: u64,
    wanted_paths: HashSet<PathBuf>,
    wanted_directories: HashSet<DirectoryInterest>,
    patterns: super::pattern_worker::PatternWorker,
    pattern_interests: Vec<super::PatternInterest>,
    /// Last consumed internal-operation receipt, independent of platform event order.
    committed_cursor: u64,
    /// Native/polling policy, fixed for this monitor's lifetime.
    options: MonitorOptions,
    /// Optional native watcher; reconciliation still works when construction fails.
    watcher: Option<RecommendedWatcher>,
    filter: Arc<RwLock<NativeFilter>>,
    /// At most 256 hints; their paths are candidates rather than authoritative operations.
    events: Receiver<notify::Result<Event>>,
    sender: SyncSender<notify::Result<Event>>,
    /// Native setup/transport failures retry with a capped delay while scoped polling continues.
    retry_at: Instant,
    retry_delay: Duration,
    watches_dirty: bool,
    watches_complete: bool,
    /// Callback sets this flag instead of blocking or silently losing an overflowing queue.
    overflow: Arc<AtomicBool>,
    /// Nonrecursive directories watched for target and ancestor replacements.
    watched: HashMap<PathBuf, RecursiveMode>,
    scopes: HashSet<super::ScopeInterest>,
    scopes_changed: bool,
    scopes_poll_at: Instant,
    created: HashSet<PathBuf>,
    /// Version-only cache, never an unbounded cache of file contents.
    versions: HashMap<PathBuf, Result<DiskVersion, String>>,
    /// Only subscribed shallow directory snapshots, shared until a new observation replaces them.
    directories: HashMap<DirectoryInterest, Result<Arc<Vec<crate::DirectoryEntry>>, String>>,
    /// Hints accumulated until a short quiet period or the maximum coalescing delay.
    pending: HashSet<PathBuf>,
    /// First pending hint establishes the maximum waiting boundary.
    pending_since: Option<Instant>,
    /// Most recent hint establishes the quiet period.
    last_hint: Option<Instant>,
    /// Deadline for a scoped fallback check, including silent native failures.
    poll_at: Instant,
    /// Lifetime of the current demand set.
    generation: u64,
    /// Number of result publications and explicit rechecks, including asynchronous handoffs.
    sequence: u64,
    /// Identities of demanded files and watch ancestors, retained only while subscribed.
    identities: HashMap<PathBuf, super::identity::FileIdentity>,
    /// A verified destination retains its identity while the original consumer awaits adoption.
    relocations: HashMap<PathBuf, PathBuf>,
    /// Split platform rename notifications retained through the coalescing interval.
    rename_from: HashSet<PathBuf>,
    rename_to: HashSet<PathBuf>,
}

impl FileMonitor {
    /// Start native hint collection, falling back to periodic scoped reads on failure.
    pub fn new() -> Self {
        Self::with_options(MonitorOptions::default())
    }

    /// Construct a monitor with `options`, preserving reconciliation if native setup fails.
    pub fn with_options(options: MonitorOptions) -> Self {
        let (sender, events) = mpsc::sync_channel(256);
        let overflow = Arc::new(AtomicBool::new(false));
        let filter = Arc::new(RwLock::new(NativeFilter::default()));
        let watcher = options
            .native_notifications
            .then(|| native_watcher(&sender, &overflow, &filter))
            .flatten();
        Self {
            readers: super::reader::Readers::new(),
            queue: VecDeque::new(),
            queued: HashMap::new(),
            next_directory: false,
            request: 0,
            wanted_paths: HashSet::new(),
            wanted_directories: HashSet::new(),
            patterns: Default::default(),
            pattern_interests: Vec::new(),
            committed_cursor: super::committed::current_sequence(),
            options,
            watcher,
            filter,
            events,
            sender,
            retry_at: Instant::now() + Duration::from_secs(2),
            retry_delay: Duration::from_secs(2),
            watches_dirty: false,
            watches_complete: false,
            overflow,
            watched: HashMap::new(),
            scopes: HashSet::new(),
            scopes_changed: false,
            scopes_poll_at: Instant::now(),
            created: HashSet::new(),
            versions: HashMap::new(),
            directories: HashMap::new(),
            pending: HashSet::new(),
            pending_since: None,
            last_hint: None,
            poll_at: Instant::now(),
            generation: 0,
            sequence: 0,
            identities: HashMap::new(),
            relocations: HashMap::new(),
            rename_from: HashSet::new(),
            rename_to: HashSet::new(),
        }
    }

    /// Ignore runtime state for bulk subscriptions only. Explicit file and directory
    /// requests still receive native hints and exact reads under these paths.
    pub fn set_runtime_roots(&mut self, roots: &[PathBuf]) {
        if self.patterns.excluded == roots {
            return;
        }
        self.patterns = Default::default();
        self.patterns.excluded = roots.to_vec();
        self.patterns.set(&self.pattern_interests);
        self.scopes_changed = true;
    }

    /// Replace explicit metadata scopes; closed owners release their watches on the next pass.
    pub fn set_scopes(&mut self, scopes: Vec<super::ScopeInterest>) {
        let scopes: HashSet<_> = scopes
            .into_iter()
            .map(|scope| super::ScopeInterest {
                path: normalized_path(&scope.path),
                recursive: scope.recursive,
            })
            .collect();
        self.scopes_changed |= self.scopes != scopes;
        self.scopes = scopes;
    }

    /// Only registered language patterns get bounded repair snapshots; ordinary plugins requery.
    pub fn set_patterns(&mut self, mut patterns: Vec<super::PatternInterest>) {
        for pattern in &mut patterns {
            pattern.base = normalized_path(&pattern.base);
            pattern.project_root = normalized_path(&pattern.project_root);
        }
        patterns.sort();
        patterns.dedup();
        if self.pattern_interests != patterns {
            self.patterns.set(&patterns);
            self.pattern_interests = patterns;
            self.scopes_changed = true;
        }
    }

    /// Schedule demanded paths and return completed reads, each with its original request epoch.
    /// Retain at most min(byte_limit, 64 MiB) per file and 128 MiB per publication. `force` queues rechecks.
    pub fn observe(
        &mut self,
        paths: &[PathBuf],
        directories: &[DirectoryInterest],
        byte_limit: usize,
        force: bool,
    ) -> ChangeBatch {
        self.observe_at(paths, directories, byte_limit, force, Instant::now())
    }

    /// Private time seam for deterministic loss/recovery checks, sharing the production path.
    fn observe_at(
        &mut self,
        paths: &[PathBuf],
        directories: &[DirectoryInterest],
        byte_limit: usize,
        force: bool,
        now: Instant,
    ) -> ChangeBatch {
        let paths: HashSet<_> = paths.iter().map(|path| normalized_path(path)).collect();
        let directories: HashSet<_> = directories.iter().cloned().collect();
        self.request += 1;
        let changed = self.wanted_paths != paths || self.wanted_directories != directories;
        self.wanted_paths = paths.clone();
        self.wanted_directories = directories.clone();
        let wanted = |target: &super::reader::Target| match target {
            super::reader::Target::File(path) => paths.contains(path),
            super::reader::Target::Directory(interest) => directories.contains(interest),
        };
        self.queue.retain(&wanted);
        self.queued.retain(|target, _| wanted(target));
        if paths.is_empty() && directories.is_empty() {
            self.readers.release();
        }
        if changed {
            self.generation += 1;
        }
        self.versions.retain(|path, _| paths.contains(path));
        self.directories
            .retain(|interest, _| directories.contains(interest));
        if self.watcher.is_none() && self.options.native_notifications && now >= self.retry_at {
            self.watcher = native_watcher(&self.sender, &self.overflow, &self.filter);
            self.retry_delay = if self.watcher.is_some() {
                Duration::from_secs(2)
            } else {
                (self.retry_delay * 2).min(Duration::from_secs(30))
            };
            self.retry_at = now + self.retry_delay;
            self.watches_dirty = true;
        }
        if self.options.native_notifications && (changed || self.scopes_changed) {
            let filter = NativeFilter::new(
                &paths,
                &directories,
                &self.scopes,
                &self.pattern_interests,
                &self.patterns.excluded,
            );
            *self.filter.write().unwrap() = filter;
        }
        if changed || self.watches_dirty || self.scopes_changed || force || now >= self.poll_at {
            self.update_watches(&paths, &directories, now);
        }
        let mut rescan = force || self.overflow.swap(false, Ordering::AcqRel);
        let (committed, gap) = super::committed::since(&mut self.committed_cursor);
        rescan |= gap;
        let committed: Vec<_> = committed
            .into_iter()
            .filter(|entry| {
                std::iter::once(&entry.path)
                    .chain(entry.destination.iter())
                    .any(|changed| {
                        self.pattern_interests.iter().any(|pattern| {
                            changed.starts_with(&pattern.base) || pattern.base.starts_with(changed)
                        }) || self
                            .scopes
                            .iter()
                            .any(|scope| scope.contains(changed) || scope.path.starts_with(changed))
                            || paths.iter().any(|path| path.starts_with(changed))
                            || directories.iter().any(|directory| {
                                directory.path.starts_with(changed)
                                    || changed.parent() == Some(directory.path.as_path())
                            })
                    })
            })
            .collect();
        for entry in &committed {
            self.pending.insert(entry.path.clone());
            self.pending.extend(entry.destination.iter().cloned());
        }
        for event in self.events.try_iter().take(256) {
            match event {
                Ok(event) => {
                    if event.need_rescan() {
                        rescan = true;
                    }
                    if matches!(
                        event.kind,
                        EventKind::Remove(_)
                            | EventKind::Modify(notify::event::ModifyKind::Name(_))
                    ) && event.paths.iter().any(|path| {
                        self.watched
                            .keys()
                            .any(|watched| watched.starts_with(normalized_path(path)))
                    }) {
                        self.watches_dirty = true;
                    }
                    use notify::event::{ModifyKind, RenameMode};
                    match event.kind {
                        EventKind::Modify(ModifyKind::Name(RenameMode::From)) => self
                            .rename_from
                            .extend(event.paths.iter().map(|path| normalized_path(path))),
                        EventKind::Modify(ModifyKind::Name(RenameMode::To)) => self
                            .rename_to
                            .extend(event.paths.iter().map(|path| normalized_path(path))),
                        EventKind::Modify(ModifyKind::Name(RenameMode::Both))
                            if event.paths.len() == 2 =>
                        {
                            self.rename_from.insert(normalized_path(&event.paths[0]));
                            self.rename_to.insert(normalized_path(&event.paths[1]));
                        }
                        _ => (),
                    }
                    if matches!(
                        event.kind,
                        EventKind::Create(_)
                            | EventKind::Modify(ModifyKind::Name(
                                RenameMode::To | RenameMode::Both
                            ))
                    ) {
                        self.created
                            .extend(event.paths.iter().map(|path| normalized_path(path)));
                    }
                    self.pending
                        .extend(event.paths.iter().map(|path| normalized_path(path)));
                    self.pending_since.get_or_insert(now);
                    self.last_hint = Some(now);
                }
                Err(_) => {
                    rescan = true;
                    self.watcher = None;
                    self.watched.clear();
                    self.retry_at = now + self.retry_delay;
                }
            }
        }
        if self.watcher.is_none() && self.watches_complete {
            self.watches_complete = false;
            self.poll_at = now;
        }
        if self.pending.len() > 4096 {
            self.pending.clear();
            self.rename_from.clear();
            self.rename_to.clear();
            rescan = true;
        }
        let native = self.watcher.is_some() && self.watches_complete;
        let exact_repair = rescan || !native;
        let repair_scopes = rescan || self.scopes_changed || now >= self.scopes_poll_at;
        // Classify before the independent file/directory poll sets rescan.
        // A hint at the deadline must still invalidate the subscriber.
        let idle_scope_refresh = repair_scopes
            && native
            && !rescan
            && !self.scopes_changed
            && !self.watches_dirty
            && self.pending.is_empty()
            && committed.is_empty();
        if repair_scopes {
            self.scopes_poll_at = now
                + if native {
                    Duration::from_secs(60)
                } else {
                    self.options.poll_interval.max(Duration::from_millis(100))
                };
        }
        if now >= self.poll_at {
            rescan = true;
            self.poll_at = now
                + if native {
                    Duration::from_secs(30)
                } else {
                    self.options.poll_interval.max(Duration::from_millis(100))
                };
        }
        let ready = rescan
            || repair_scopes
            || !committed.is_empty()
            || self
                .last_hint
                .is_some_and(|at| now.duration_since(at) >= Duration::from_millis(70))
            || self
                .pending_since
                .is_some_and(|at| now.duration_since(at) >= Duration::from_millis(250));
        let moves = if ready {
            super::moves::verify(&self.rename_from, &self.rename_to, &self.identities)
        } else {
            Vec::new()
        };
        for change in &moves {
            let anchor = self
                .relocations
                .remove(&change.from)
                .unwrap_or_else(|| change.from.clone());
            if self.relocations.len() < 4096 {
                self.relocations.insert(normalized_path(&change.to), anchor);
            }
        }
        let bulk =
            (ready && !self.pending.is_empty() && !self.patterns.excluded.is_empty()).then(|| {
                self.pending
                    .iter()
                    .filter(|path| {
                        !self
                            .patterns
                            .excluded
                            .iter()
                            .any(|root| path.starts_with(root))
                    })
                    .cloned()
                    .collect::<HashSet<_>>()
            });
        let scope_observations = if ready {
            super::scopes::observe(
                &self.scopes,
                bulk.as_ref().unwrap_or(&self.pending),
                &self.created,
                &committed,
                repair_scopes,
            )
        } else {
            Vec::new()
        };
        let mut batch = ChangeBatch {
            request: self.request,
            file_epochs: HashMap::new(),
            directory_epochs: HashMap::new(),
            pending_epochs: Vec::new(),
            generation: self.generation,
            sequence: self.sequence,
            files: Vec::new(),
            directories: Vec::new(),
            committed,
            moves,
            patterns: Vec::new(),
            scopes: scope_observations,
            idle_scope_refresh,
        };
        // Drain before adding new work so a slow target does not delay other completed reads.
        let mut retained = 0usize;
        for _ in 0..32 {
            // Reserve one maximum-size file; the batch can never exceed two text snapshots.
            if retained > crate::MAX_TEXT_FILE_BYTES {
                break;
            }
            let Some(done) = self.readers.take() else {
                break;
            };
            if !wanted(&done.request.target) {
                continue;
            }
            match done.observation {
                super::reader::Observation::File(observed) => {
                    let path = observed.path.clone();
                    let version = observed
                        .result
                        .as_ref()
                        .map(|snapshot| snapshot.version)
                        .map_err(Clone::clone);
                    if let Ok(version) = version
                        && let Some(receipt) = super::committed::matching_write(&path, version)
                        && !batch
                            .committed
                            .iter()
                            .any(|old| old.sequence == receipt.sequence)
                    {
                        batch.committed.push(receipt);
                    }
                    if done.request.force || self.versions.get(&path) != Some(&version) {
                        retained += observed
                            .result
                            .as_ref()
                            .ok()
                            .and_then(|snapshot| snapshot.bytes.as_ref())
                            .map_or(0, |bytes| bytes.len());
                        batch.file_epochs.insert(path.clone(), done.request.epoch);
                        batch.files.push(observed);
                    }
                    self.versions.insert(path, version);
                }
                super::reader::Observation::Directory(observed) => {
                    if done.request.force
                        || self.directories.get(&observed.interest) != Some(&observed.result)
                    {
                        batch
                            .directory_epochs
                            .insert(observed.interest.clone(), done.request.epoch);
                        batch.directories.push(observed.clone());
                    }
                    self.directories.insert(observed.interest, observed.result);
                }
            }
        }
        for path in &paths {
            let target = super::reader::Target::File(path.clone());
            let initial = !self.versions.contains_key(path) && !self.readers.contains(&target);
            let hinted = ready
                && self
                    .pending
                    .iter()
                    .any(|hint| hint == path || path.starts_with(hint));
            if initial || rescan || hinted {
                self.enqueue(target, force || initial);
            }
        }
        for interest in &directories {
            let target = super::reader::Target::Directory(interest.clone());
            let initial =
                !self.directories.contains_key(interest) && !self.readers.contains(&target);
            let hinted = ready
                && self.pending.iter().any(|hint| {
                    interest.path.starts_with(hint)
                        || hint.parent() == Some(interest.path.as_path())
                });
            if initial || rescan || hinted {
                self.enqueue(target, force || initial);
            }
        }
        for _ in 0..self.queue.len() {
            if !self.readers.available() {
                break;
            }
            let prefer_directory = self.next_directory;
            self.next_directory = !self.next_directory;
            let index = self
                .queue
                .iter()
                .position(|target| {
                    matches!(target, super::reader::Target::Directory(_)) == prefer_directory
                })
                .unwrap_or(0);
            let Some(target) = self.queue.remove(index) else {
                break;
            };
            if self.readers.contains(&target) {
                self.queue.push_back(target);
                continue;
            }
            let force = self.queued.remove(&target).unwrap_or(false);
            self.readers.submit(super::reader::Request {
                target,
                epoch: self.request,
                bytes: byte_limit.min(crate::MAX_TEXT_FILE_BYTES),
                force,
            });
        }
        batch.pending_epochs = self.readers.epochs().collect();
        let empty = HashSet::new();
        if repair_scopes && exact_repair {
            self.patterns.verify_next();
        }
        batch.patterns = self.patterns.advance(
            if ready {
                bulk.as_ref().unwrap_or(&self.pending)
            } else {
                &empty
            },
            repair_scopes,
            force,
        );
        if ready {
            self.pending.clear();
            self.pending_since = None;
            self.last_hint = None;
            self.rename_from.clear();
            self.rename_to.clear();
            self.created.clear();
            self.scopes_changed = false;
        }
        if ready || changed {
            let mut known: HashSet<_> = paths
                .iter()
                .cloned()
                .chain(self.watched.keys().cloned())
                .chain(directories.iter().map(|interest| interest.path.clone()))
                .collect();
            self.relocations.retain(|destination, anchor| {
                !known.contains(destination)
                    && (paths.iter().any(|path| path.starts_with(&*anchor))
                        || directories
                            .iter()
                            .any(|interest| interest.path.starts_with(&*anchor))
                        || self
                            .scopes
                            .iter()
                            .any(|scope| scope.path.starts_with(&*anchor)))
            });
            known.extend(self.relocations.keys().cloned());
            self.identities.retain(|path, _| known.contains(path));
            for path in known {
                if let Some(identity) = super::identity::FileIdentity::at(&path) {
                    self.identities.insert(path, identity);
                }
            }
        }
        if force
            || !batch.files.is_empty()
            || !batch.directories.is_empty()
            || !batch.committed.is_empty()
            || !batch.moves.is_empty()
            || !batch.scopes.is_empty()
            || !batch.patterns.is_empty()
        {
            self.sequence += 1;
            batch.sequence = self.sequence;
        }
        batch
    }

    fn enqueue(&mut self, target: super::reader::Target, force: bool) {
        if let Some(previous) = self.queued.get_mut(&target) {
            *previous |= force;
        } else {
            self.queued.insert(target.clone(), force);
            self.queue.push_back(target);
        }
    }

    /// Watch existing ancestors of demanded `paths` nonrecursively, releasing obsolete handles.
    fn update_watches(
        &mut self,
        paths: &HashSet<PathBuf>,
        directories: &HashSet<DirectoryInterest>,
        now: Instant,
    ) {
        let mut wanted: HashMap<_, _> = paths
            .iter()
            .flat_map(|path| path.ancestors().skip(1))
            .chain(
                directories
                    .iter()
                    .flat_map(|interest| interest.path.ancestors()),
            )
            .chain(self.scopes.iter().flat_map(|scope| scope.path.ancestors()))
            .chain(
                self.pattern_interests
                    .iter()
                    .flat_map(|interest| interest.base.ancestors()),
            )
            .filter(|path| path.is_dir())
            .map(|path| (path.to_path_buf(), RecursiveMode::NonRecursive))
            .collect();
        for scope in &self.scopes {
            if scope.recursive && scope.path.is_dir() {
                wanted.insert(scope.path.clone(), RecursiveMode::Recursive);
            }
        }
        for interest in &self.pattern_interests {
            if interest.base.is_dir() {
                wanted.insert(interest.base.clone(), RecursiveMode::Recursive);
            }
        }
        let Some(watcher) = &mut self.watcher else {
            return;
        };
        if std::mem::take(&mut self.watches_dirty) {
            for path in self.watched.keys() {
                let _ = watcher.unwatch(path);
            }
            self.watched.clear();
        }
        self.watched.retain(|path, mode| {
            if wanted.get(path) == Some(mode) {
                true
            } else {
                let _ = watcher.unwatch(path);
                false
            }
        });
        let complete = self.watches_complete;
        self.watches_complete = true;
        for (path, mode) in wanted {
            if let std::collections::hash_map::Entry::Vacant(slot) = self.watched.entry(path) {
                if watcher.watch(slot.key(), mode).is_ok() {
                    slot.insert(mode);
                } else {
                    self.watches_complete = false;
                }
            }
        }
        if complete != self.watches_complete {
            self.scopes_changed = true;
            self.poll_at = now;
        }
    }
}

/// Construction is retriable, and the native callback never blocks on consumer I/O.
fn native_watcher(
    sender: &SyncSender<notify::Result<Event>>,
    overflow: &Arc<AtomicBool>,
    filter: &Arc<RwLock<NativeFilter>>,
) -> Option<RecommendedWatcher> {
    let sender = sender.clone();
    let overflow = overflow.clone();
    let filter = filter.clone();
    RecommendedWatcher::new(
        move |event: notify::Result<Event>| {
            if matches!(&event, Ok(event) if matches!(event.kind, EventKind::Access(_))) {
                return;
            }
            if let Ok(event) = &event
                && let Ok(current) = filter.try_read()
                && !current.accepts(event)
            {
                return;
            }
            if sender.try_send(event).is_err() {
                overflow.store(true, Ordering::Release);
            }
        },
        notify::Config::default().with_follow_symlinks(false),
    )
    .ok()
}

impl Default for FileMonitor {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
#[path = "monitor_tests.rs"]
mod tests;
