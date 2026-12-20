//! Bounded local decodes and explicit dependencies for live Markdown previews.

use nanobug::filesystem::display_path;
use super::*;
use nanobug::filesystem::normalized_path;
use std::collections::HashSet;

/// Local requests use unique serials so a replaced resource cannot accept an older decode.
#[derive(Default)]
pub(super) struct Requests {
    serial: u64,
    queue: VecDeque<(PathBuf, PathBuf, u64)>,
    running: HashSet<u64>,
    wanted: HashMap<PathBuf, u64>,
    failed: HashSet<PathBuf>,
    dependencies: HashMap<PathBuf, HashSet<PathBuf>>,
    /// Weak leases keep independent windows from retiring one another's live dependencies.
    owners: HashMap<usize, (std::sync::Weak<()>, HashSet<PathBuf>)>,
    documents: VecDeque<PathBuf>,
    revisions: HashMap<PathBuf, u64>,
    errors: VecDeque<(PathBuf, String)>,
}

/// Start a new full layout's resource set; no directory reads or decoding occur on the foreground.
pub(super) fn begin(document: Option<&Path>, cx: &mut App) {
    let Some(document) = document else {
        return;
    };
    let mut cache = cx.global::<ImageCache>().0.borrow_mut();
    let path = normalized_path(document);
    cache.local.begin(path);
}

/// Query dependencies only for currently retained live `documents`; fixed comparisons never register.
pub(in crate::grid) fn dependencies(
    documents: &[PathBuf],
    owner: &Arc<()>,
    cx: &App,
) -> Vec<PathBuf> {
    let Some(cache) = cx.try_global::<ImageCache>() else {
        return Vec::new();
    };
    let mut cache = cache.0.borrow_mut();
    cache.local.retain_owner(documents, owner);
    documents
        .iter()
        .flat_map(|document| {
            cache
                .local
                .dependencies
                .get(&normalized_path(document))
                .into_iter()
                .flatten()
                .cloned()
        })
        .collect()
}

impl Requests {
    /// Bound retained layout metadata, allowing a new document to replace an older cached layout.
    fn begin(&mut self, path: PathBuf) {
        self.documents.retain(|document| document != &path);
        self.documents.push_back(path.clone());
        if self.documents.len() > 256 {
            if let Some(retired) = self.documents.pop_front() {
                self.dependencies.remove(&retired);
                self.revisions.remove(&retired);
            }
        }
        self.dependencies.insert(path, HashSet::new());
    }

    /// Retire closed owners and their queued decodes; running jobs lose their acceptance serial.
    fn retain_owner(&mut self, documents: &[PathBuf], owner: &Arc<()>) {
        self.owners.insert(
            Arc::as_ptr(owner) as usize,
            (
                Arc::downgrade(owner),
                documents.iter().map(|path| normalized_path(path)).collect(),
            ),
        );
        self.owners
            .retain(|_, (lease, _)| lease.strong_count() != 0);
        let live: HashSet<_> = self
            .owners
            .values()
            .flat_map(|(_, documents)| documents.iter().cloned())
            .collect();
        self.dependencies.retain(|path, _| live.contains(path));
        self.documents.retain(|path| live.contains(path));
        self.revisions.retain(|path, _| live.contains(path));
        let resources: HashSet<_> = self.dependencies.values().flatten().cloned().collect();
        self.wanted.retain(|path, _| resources.contains(path));
        self.failed.retain(|path| resources.contains(path));
        self.errors.retain(|(path, _)| resources.contains(path));
        self.queue.retain(|(_, path, _)| resources.contains(path));
    }
}

/// Invalidate decoded data and each dependent layout after a verified disk change at `path`.
pub(in crate::grid) fn invalidate(path: &Path, cx: &mut App) {
    let Some(cache) = cx.try_global::<ImageCache>() else {
        return;
    };
    let retired = {
        let mut cache = cache.0.borrow_mut();
        cache.local.wanted.remove(path);
        cache.local.failed.remove(path);
        let documents: Vec<_> = cache
            .local
            .dependencies
            .iter()
            .filter(|(_, dependencies)| dependencies.contains(path))
            .map(|(document, _)| document.clone())
            .collect();
        for document in documents {
            *cache.local.revisions.entry(document).or_default() += 1;
        }
        let mut retired = Vec::new();
        let mut retained = VecDeque::new();
        while let Some(entry) = cache.entries.pop_front() {
            if matches!(&entry.key, ImageKey::Local(key) if normalized_path(&key.path) == path) {
                cache.bytes -= entry.bytes;
                retired.push(entry.image);
            } else {
                retained.push_back(entry);
            }
        }
        cache.entries = retained;
        retired
    };
    for image in retired {
        cx.drop_image(image, None);
    }
}

/// Read one newly reported failure whose path belongs to this workspace's current resources.
pub(in crate::grid) fn take_error(paths: &[PathBuf], cx: &App) -> Option<(Vec<PathBuf>, String)> {
    let cache = cx.try_global::<ImageCache>()?;
    let mut cache = cache.0.borrow_mut();
    let index = cache
        .local
        .errors
        .iter()
        .position(|(path, _)| paths.contains(path))?;
    let (path, error) = cache.local.errors.remove(index)?;
    let owners = cache
        .local
        .dependencies
        .iter()
        .filter(|(_, paths)| paths.contains(&path))
        .map(|(document, _)| document.clone())
        .collect();
    Some((owners, format!("{}: {error}", display_path(&path))))
}

/// Get a cached image or enqueue a bounded background read of `path` within its allowed `directory`.
pub(super) fn request(
    document: &Path,
    directory: PathBuf,
    path: PathBuf,
    cx: &mut App,
) -> ImageState {
    let state = {
        let mut cache = cx.global::<ImageCache>().0.borrow_mut();
        let document = normalized_path(document);
        let Some(dependencies) = cache.local.dependencies.get_mut(&document) else {
            return ImageState::Failed;
        };
        if dependencies.len() >= IMAGE_LIMIT && !dependencies.contains(&path) {
            return ImageState::Failed;
        }
        dependencies.insert(path.clone());
        if let Some(entry) = cache.entries.iter().rev().find(|entry| matches!(&entry.key, ImageKey::Local(key) if normalized_path(&key.path) == path)) {
            return ImageState::Ready(entry.image.clone());
        }
        if cache.local.failed.contains(&path) {
            return ImageState::Failed;
        }
        if !cache.local.wanted.contains_key(&path) {
            if cache.local.queue.len() >= 128 {
                return ImageState::Failed;
            }
            cache.local.serial += 1;
            let serial = cache.local.serial;
            cache.local.wanted.insert(path.clone(), serial);
            cache.local.queue.push_back((directory, path, serial));
        }
        ImageState::Pending
    };
    start(cx);
    state
}

/// Launch at most four independent local readers and decoders; older generations remain bounded.
fn start(cx: &mut App) {
    loop {
        let next = {
            let mut cache = cx.global::<ImageCache>().0.borrow_mut();
            if cache.local.running.len() >= 4 {
                return;
            }
            let Some((directory, path, serial)) = cache.local.queue.pop_front() else {
                return;
            };
            if cache.local.wanted.get(&path) != Some(&serial) {
                continue;
            }
            cache.local.running.insert(serial);
            (directory, path, serial)
        };
        let (directory, path, serial) = next;
        let requested = path.clone();
        let task = cx.background_executor().spawn(async move {
            let canonical = requested.canonicalize().ok()?;
            if !canonical.starts_with(directory.canonicalize().ok()?) {
                return None;
            }
            let observation = nanobug::filesystem::changes::FileObservation::read(
                requested,
                ENCODED_LIMIT as usize,
            );
            let snapshot = observation.result.ok()?;
            let (image, bytes) = decode(snapshot.bytes.as_deref()?)?;
            let metadata = fs::metadata(&canonical).ok()?;
            Some((
                LocalImageKey {
                    path: canonical,
                    len: metadata.len(),
                    modified: metadata.modified().ok()?,
                },
                image,
                bytes,
            ))
        });
        cx.spawn(async move |cx| {
            let result = task.await;
            cx.update(|cx| {
                let retired = {
                    let mut cache = cx.global::<ImageCache>().0.borrow_mut();
                    cache.local.running.remove(&serial);
                    if cache.local.wanted.get(&path) != Some(&serial) {
                        drop(cache);
                        start(cx);
                        return;
                    }
                    cache.local.wanted.remove(&path);
                    let (ready, retired) =
                        result.map_or((false, Vec::new()), |(key, image, bytes)| {
                            cache.insert(ImageKey::Local(key), Arc::new(image), bytes)
                        });
                    if !ready {
                        if cache.local.failed.len() >= 256 {
                            cache.local.failed.clear();
                        }
                        cache.local.failed.insert(path.clone());
                        if cache.local.errors.len() >= 64 {
                            cache.local.errors.pop_front();
                        }
                        cache.local.errors.push_back((
                            path.clone(),
                            nanobug::i18n::text("file_sync.resource_failed").into(),
                        ));
                    }
                    let documents: Vec<_> = cache
                        .local
                        .dependencies
                        .iter()
                        .filter(|(_, dependencies)| dependencies.contains(&path))
                        .map(|(document, _)| document.clone())
                        .collect();
                    for document in documents {
                        *cache.local.revisions.entry(document).or_default() += 1;
                    }
                    retired
                };
                for image in retired {
                    cx.drop_image(image, None);
                }
                cx.refresh_windows();
                start(cx);
            });
        })
        .detach();
    }
}

/// Version of local dependencies for this exact document's current layout.
pub(super) fn revision(document: Option<&Path>, cx: &App) -> u64 {
    document
        .and_then(|path| {
            cx.try_global::<ImageCache>()?
                .0
                .borrow()
                .local
                .revisions
                .get(&normalized_path(path))
                .copied()
        })
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_sync_image_dependencies_release_closed_owners_and_accept_new_documents() {
        let mut requests = Requests::default();
        let first = Arc::new(());
        let second = Arc::new(());
        let a = normalized_path(Path::new("first.md"));
        let b = normalized_path(Path::new("second.md"));
        requests.begin(a.clone());
        requests.begin(b.clone());
        requests.retain_owner(&[a.clone(), b.clone()], &first);
        requests.retain_owner(&[b.clone()], &second);
        requests.retain_owner(&[], &first);
        assert!(!requests.dependencies.contains_key(&a));
        assert!(requests.dependencies.contains_key(&b));
        drop(second);
        requests.retain_owner(&[], &first);
        assert!(requests.dependencies.is_empty());
        for index in 0..300 {
            requests.begin(PathBuf::from(format!("doc-{index}.md")));
        }
        assert_eq!(requests.dependencies.len(), 256);
        assert!(requests.dependencies.contains_key(Path::new("doc-299.md")));
    }
}
