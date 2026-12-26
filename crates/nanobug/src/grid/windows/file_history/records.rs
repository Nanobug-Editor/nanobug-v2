//! Project durable operation identities into rows without using presentation-time heuristics.
use super::{HistoryEntry, HistoryWindow, Scope};
use crate::grid::windows::native_panel::ColumnInk;
use nanobug::{
    file_history::{Before, ChangeKind, HistorySource},
    filesystem::display_path,
    i18n,
};
use nanobug_plugin_sdk::panel::FileStatus;
use std::collections::{HashMap, HashSet};
use std::path::Path;

/// Entries can be interleaved with other operations or with short-lived protection snapshots.
pub(super) struct Record {
    pub id: String,
    pub members: Vec<usize>,
    pub outside: Vec<usize>,
    pub summary: String,
}

pub(super) fn status(entry: &HistoryEntry) -> FileStatus {
    match entry.kind {
        ChangeKind::Deleted => FileStatus::Deleted,
        ChangeKind::Moved => FileStatus::Modified,
        ChangeKind::Snapshot
            if entry.before == Before::Absent
                || (entry.before == Before::Unknown
                    && entry.source == HistorySource::FileOperation) =>
        {
            FileStatus::Added
        }
        ChangeKind::Snapshot => FileStatus::Modified,
    }
}

impl Record {
    fn describe(&mut self, entries: &[HistoryEntry], root: &Path) -> ColumnInk {
        let mut ink = ColumnInk {
            column: 2,
            spans: Vec::new(),
        };
        let entry = &entries[self.members[0]];
        if self.members.len() == 1 {
            let path = entry
                .path
                .strip_prefix(root)
                .ok()
                .or_else(|| entry.previous_path.as_ref()?.strip_prefix(root).ok())
                .unwrap_or(&entry.path);
            self.summary = display_path(path).into_owned();
            ink.spans.push((0..self.summary.len(), status(entry)));
        } else {
            let mut counts = [0usize; 3];
            for &i in &self.members {
                counts[match status(&entries[i]) {
                    FileStatus::Added => 0,
                    FileStatus::Modified => 1,
                    FileStatus::Deleted => 2,
                }] += 1;
            }
            self.summary =
                i18n::format("file_history.file_count", &[("count", &self.members.len())]);
            self.summary.push(' ');
            for ((symbol, kind), count) in [
                ('+', FileStatus::Added),
                ('~', FileStatus::Modified),
                ('-', FileStatus::Deleted),
            ]
            .into_iter()
            .zip(counts)
            {
                if count == 0 {
                    continue;
                }
                self.summary.push(' ');
                let start = self.summary.len();
                self.summary.push(symbol);
                self.summary.push_str(&count.to_string());
                ink.spans.push((start..self.summary.len(), kind));
            }
        }
        ink
    }
}

impl HistoryWindow {
    pub(super) fn index_records(&mut self) {
        self.summary_locale = nanobug::i18n::locale();
        let mut records: Vec<Record> = Vec::new();
        let target = nanobug::filesystem::normalized_path(self.target());
        let mut positions = HashMap::new();
        let mut files = HashSet::new();
        for (index, entry) in self.entries.iter().enumerate() {
            if !self.all_snapshots && entry.is_intermediate() {
                continue;
            }
            let identity = if self.all_snapshots {
                &entry.id
            } else {
                &entry.change_set
            };
            let file = (self.scope == Scope::File).then_some(&entry.file_id);
            let position = *positions.entry((identity, file)).or_insert_with(|| {
                records.push(Record {
                    id: entry.id.clone(),
                    members: Vec::new(),
                    outside: Vec::new(),
                    summary: String::new(),
                });
                records.len() - 1
            });
            let record = &mut records[position];
            if files.insert((position, &entry.file_id)) {
                if self.scope == Scope::Directory && !entry.touches(&target) {
                    record.outside.push(index);
                } else {
                    if record.members.is_empty() {
                        record.id.clone_from(&entry.id);
                    }
                    record.members.push(index);
                }
            }
        }
        records.retain(|record| !record.members.is_empty());
        if self.filter.active() {
            let project = nanobug::filesystem::normalized_path(&self.project);
            records.retain(|record| {
                record
                    .members
                    .iter()
                    .any(|&index| self.filter.matches(&self.entries[index], &project))
            });
        }
        records.sort_by_key(|row| std::cmp::Reverse(self.entries[row.members[0]].timestamp_ms));
        let mut ink = HashMap::new();
        if self.scope != Scope::File {
            for row in &mut records {
                ink.insert(row.id.clone(), row.describe(&self.entries, &target));
            }
        }
        self.ink = std::sync::Arc::new(ink);
        self.records = records;
        self.selected = self
            .selected
            .as_ref()
            .and_then(|id| {
                self.records
                    .iter()
                    .find(|r| r.members.iter().any(|&index| &self.entries[index].id == id))
            })
            .or_else(|| self.records.first())
            .map(|r| r.id.clone());
    }

    pub(super) fn visible_records(&self) -> impl Iterator<Item = &Record> {
        self.records.iter()
    }

    pub(super) fn selected_record(&self) -> Option<&Record> {
        let id = self.selected.as_deref()?;
        self.visible_records().find(|row| row.id == id)
    }
}
