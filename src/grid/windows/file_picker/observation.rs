//! Refresh the open picker from checked listings without resetting its input or scroll state.

use super::{FilePicker, PickerEntry};
use nanobug::filesystem::{changes::DirectoryObservation, normalized_path};

impl FilePicker {
    /// Apply `observations` to this current listing, respecting file `extensions` and local prompts.
    pub(in crate::grid) fn observe_directories(
        &mut self,
        observations: &[DirectoryObservation],
        extensions: &[&str],
    ) -> bool {
        let Some(directory) = self.directory().map(|path| path.to_owned()) else {
            return false;
        };
        let selected = self.entry().map(|entry| entry.path.clone());
        let old_selected = self.selected;
        let row = self.views[1].y().first_cell();
        let anchor = self.entry_at(row).map(|entry| entry.path.clone());
        let parent_row = self.views[0].y().first_cell();
        let parent_anchor = self
            .listing
            .as_ref()
            .and_then(|listing| listing.parent.get(parent_row))
            .map(|entry| entry.path.clone());
        let mut changed = false;
        let listing = self.listing.as_mut().expect("checked listing");
        for observed in observations {
            if !observed.interest.follow_directory_links {
                continue;
            }
            let is_current = observed.interest.path == normalized_path(&directory);
            let is_parent = directory
                .parent()
                .is_some_and(|parent| observed.interest.path == normalized_path(parent));
            if !is_current && !is_parent {
                continue;
            }
            let Ok(entries) = &observed.result else {
                continue;
            };
            let parent = if is_current {
                directory.as_path()
            } else {
                directory.parent().expect("checked parent")
            };
            let entries: Vec<_> = entries
                .iter()
                .filter(|entry| {
                    entry.directory
                        || extensions.is_empty()
                        || entry.path.extension().is_some_and(|extension| {
                            extensions
                                .iter()
                                .any(|kind| extension.eq_ignore_ascii_case(kind))
                        })
                })
                .filter_map(|entry| {
                    Some(PickerEntry {
                        path: parent.join(entry.path.file_name()?),
                        directory: entry.directory,
                    })
                })
                .collect();
            if is_current {
                self.marked.retain(|path| {
                    path.parent() != Some(directory.as_path())
                        || entries.iter().any(|entry| entry.path == *path)
                });
                listing.entries = entries;
            } else {
                listing.parent = entries;
            }
            changed = true;
        }
        if changed {
            self.refilter(selected.as_deref());
            if selected
                .as_ref()
                .is_some_and(|selected| self.entry().is_none_or(|entry| entry.path != *selected))
            {
                self.selected = old_selected.min(self.visible.len().saturating_sub(1));
            }
            if row > 0
                && let Some(index) = anchor.and_then(|path| {
                    (0..self.visible.len())
                        .find(|&row| self.entry_at(row).is_some_and(|entry| entry.path == path))
                })
            {
                self.views[1].y_mut().rebase(index as isize - row as isize);
            }
            if parent_row > 0
                && let Some(index) = parent_anchor.and_then(|path| {
                    self.listing
                        .as_ref()?
                        .parent
                        .iter()
                        .position(|entry| entry.path == path)
                })
            {
                self.views[0]
                    .y_mut()
                    .rebase(index as isize - parent_row as isize);
            }
            // Current and parent listings may complete in different worker polls.
            // Only navigation/explicit rescans invalidate those captured requests.
        }
        changed
    }
}
