//! Native directory notifications for local preferences. Unlike document subscriptions,
//! these have no polling fallback and perform no content reads.
use notify::{Config, Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use std::path::Path;

/// Keep the lease until the consumer closes. An empty slice requests a rescan.
pub struct DirectoryHints {
    _watcher: RecommendedWatcher,
}

impl DirectoryHints {
    /// Watch the given directories, optionally including descendants. The callback runs
    /// on the native notification thread and must hand off work without blocking.
    /// The flag identifies structural events (create, remove and rename). A changed
    /// directory timestamp alone does not establish that the subscription moved.
    pub fn new(
        directories: &[(&Path, bool)],
        changed: impl Fn(&[std::path::PathBuf], bool) + Send + 'static,
    ) -> anyhow::Result<Self> {
        let mut watcher = RecommendedWatcher::new(
            move |event: notify::Result<Event>| match event {
                Ok(event) if event.need_rescan() => changed(&[], false),
                Ok(event) if matches!(event.kind, EventKind::Access(_)) => {}
                Ok(event) => changed(
                    &event.paths,
                    matches!(
                        event.kind,
                        EventKind::Create(_)
                            | EventKind::Remove(_)
                            | EventKind::Modify(notify::event::ModifyKind::Name(_))
                    ),
                ),
                Err(_) => changed(&[], false),
            },
            Config::default().with_follow_symlinks(false),
        )?;
        for &(directory, recursive) in directories {
            watcher.watch(
                directory,
                if recursive {
                    RecursiveMode::Recursive
                } else {
                    RecursiveMode::NonRecursive
                },
            )?;
        }
        Ok(Self { _watcher: watcher })
    }
}
