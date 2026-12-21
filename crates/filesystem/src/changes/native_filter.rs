//! Keep unrelated writes in shared ancestors out of the bounded native event queue.
//! The callback only checks path components. It never opens a file or waits for the coordinator.
use super::{DirectoryInterest, PatternInterest, ScopeInterest};
use notify::{Event, EventKind, event::ModifyKind};
use std::{collections::HashSet, path::PathBuf};

#[derive(Default)]
pub(super) struct NativeFilter {
    files: HashSet<PathBuf>,
    listings: HashSet<PathBuf>,
    roots: HashSet<PathBuf>,
    ancestors: HashSet<PathBuf>,
    excluded: Vec<PathBuf>,
}

impl NativeFilter {
    pub fn new(
        files: &HashSet<PathBuf>,
        directories: &HashSet<DirectoryInterest>,
        scopes: &HashSet<ScopeInterest>,
        patterns: &[PatternInterest],
        excluded: &[PathBuf],
    ) -> Self {
        let listings: HashSet<_> = directories.iter().map(|d| d.path.clone()).collect();
        let roots: HashSet<_> = scopes
            .iter()
            .map(|s| s.path.clone())
            .chain(patterns.iter().map(|p| p.base.clone()))
            .collect();
        let mut files = files.clone();
        // Nonrecursive subscriptions may refer to one metadata file (e.g. a repository index).
        files.extend(
            scopes
                .iter()
                .filter(|s| !s.recursive)
                .map(|s| s.path.clone()),
        );
        files.extend(patterns.iter().map(PatternInterest::config_path));
        let ancestors = files
            .iter()
            .chain(&listings)
            .chain(&roots)
            .flat_map(|path| path.ancestors().skip(1))
            .map(|p| p.to_owned())
            .collect();
        Self {
            files,
            listings,
            roots,
            ancestors,
            excluded: excluded.to_vec(),
        }
    }

    pub fn accepts(&self, event: &Event) -> bool {
        // The destination of a split rename may be outside every current demand.
        if event.need_rescan()
            || event.paths.is_empty()
            || matches!(event.kind, EventKind::Modify(ModifyKind::Name(_)))
        {
            return true;
        }
        event.paths.iter().any(|raw| {
            let path = crate::normalized_path(raw);
            if self.files.contains(&path)
                || self.listings.contains(&path)
                || path.parent().is_some_and(|p| self.listings.contains(p))
            {
                return true;
            }
            // Windows also reports last-write changes to parent directories for child writes.
            // The recursive watch supplies the actual child. Keep structural changes to ancestors.
            let parent_write =
                cfg!(windows) && matches!(event.kind, EventKind::Modify(ModifyKind::Any));
            if !parent_write && self.ancestors.contains(&path) {
                return true;
            }
            !self.excluded.iter().any(|root| path.starts_with(root))
                && path
                    .ancestors()
                    .skip(usize::from(parent_write))
                    .any(|p| self.roots.contains(p))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn native_queue_ignores_busy_siblings_but_keeps_replacements_and_rename_targets() {
        let root = std::env::temp_dir().join("watch").join("project");
        let filter = NativeFilter::new(
            &HashSet::new(),
            &HashSet::new(),
            &HashSet::new(),
            &[PatternInterest::new(root.clone(), "**/*.rs".into())],
            &[root.join("state")],
        );
        let event = |path| Event::new(EventKind::Modify(ModifyKind::Any)).add_path(path);
        let sibling = root.parent().unwrap().join("unrelated");
        assert!(!filter.accepts(&event(sibling.clone())));
        assert!(!filter.accepts(&event(root.join("state/log.rs"))));
        assert!(filter.accepts(&event(root.join("src/lib.rs"))));
        assert!(
            filter.accepts(
                &Event::new(EventKind::Remove(notify::event::RemoveKind::Folder))
                    .add_path(root.parent().unwrap().to_owned())
            )
        );
        assert!(
            filter.accepts(
                &Event::new(EventKind::Modify(ModifyKind::Name(
                    notify::event::RenameMode::To
                )))
                .add_path(sibling)
            )
        );
    }
}
