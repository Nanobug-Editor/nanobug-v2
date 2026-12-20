//! Fold adjacent operations for browsing without rewriting their durable identities.
use super::{HistoryEntry, HistoryWindow, Scope};
use nanobug::file_history::{ChangeKind, HistorySource};
use std::{collections::HashSet, ops::Range};

const EXTERNAL_GAP_MS: u64 = 3_000;
const CHECKPOINT_GAP_MS: u64 = 5 * 60_000;

/// A summary spans the original operations immediately below it in the list.
pub(super) struct Record {
    pub id: String,
    pub range: Range<usize>,
    pub files: usize,
    pub parent: Option<usize>,
    pub expanded: Option<bool>,
    pub operations: usize,
}

fn continues(newer: &[HistoryEntry], older: &[HistoryEntry]) -> bool {
    let a = &newer[0];
    let b = &older[0];
    if a.source != b.source || a.label.is_some() || b.label.is_some() || a.scope != b.scope {
        return false;
    }
    let Some(gap) = a.timestamp_ms.checked_sub(b.timestamp_ms) else {
        return false;
    };
    (match a.source {
        HistorySource::ExternalChange => gap < EXTERNAL_GAP_MS,
        HistorySource::Checkpoint => {
            // A project checkpoint may cover several open buffers. A different set of
            // edited files is a new editing session even when the timestamps are close.
            gap < CHECKPOINT_GAP_MS
                && newer
                    .iter()
                    .map(|e| &e.file_id)
                    .eq(older.iter().map(|e| &e.file_id))
        }
        _ => false,
    }) && newer
        .iter()
        .chain(older)
        .all(|e| e.kind == ChangeKind::Snapshot)
}

impl HistoryWindow {
    /// Preserve multi-file operations first. Only whole operations can enter a time group.
    pub(super) fn index_records(&mut self) {
        let operations: Vec<_> = self
            .entries
            .chunk_by(|a, b| self.scope != Scope::File && a.change_set == b.change_set)
            .collect();
        let mut records = Vec::with_capacity(operations.len());
        let mut start = 0;
        for group in operations.chunk_by(|a, b| continues(a, b)) {
            let parent = if group.len() > 1 {
                let end = start + group.iter().map(|items| items.len()).sum::<usize>();
                let span = &self.entries[start..end];
                let files = span
                    .iter()
                    .map(|e| &e.file_id)
                    .collect::<HashSet<_>>()
                    .len();
                let index = records.len();
                records.push(Record {
                    id: format!("group:{}", span[0].id),
                    range: start..end,
                    files,
                    parent: None,
                    expanded: Some(false),
                    operations: group.len(),
                });
                Some(index)
            } else {
                None
            };
            for items in group {
                let end = start + items.len();
                records.push(Record {
                    id: items[0].id.clone(),
                    range: start..end,
                    files: items.len(),
                    parent,
                    expanded: None,
                    operations: 1,
                });
                start = end;
            }
        }
        self.records = records;
        let selected = self.selected.as_deref().and_then(|id| {
            self.records.iter().position(|r| r.id == id).or_else(|| {
                let entry_id = id.strip_prefix("group:").unwrap_or(id);
                self.records.iter().position(|r| {
                    self.entries[r.range.clone()]
                        .iter()
                        .any(|e| e.id == entry_id)
                })
            })
        });
        if let Some(parent) = selected.and_then(|i| self.records[i].parent) {
            self.records[parent].expanded = Some(true);
        }
        self.selected = self
            .records
            .get(selected.unwrap_or(0))
            .map(|r| r.id.clone());
    }

    pub(super) fn visible_records(&self) -> impl Iterator<Item = &Record> {
        self.records.iter().filter(|r| {
            r.parent
                .is_none_or(|parent| self.records[parent].expanded == Some(true))
        })
    }

    pub(super) fn selected_record(&self) -> Option<&Record> {
        let id = self.selected.as_deref()?;
        self.visible_records().find(|row| row.id == id)
    }

    pub(super) fn toggle_group(&mut self, click: bool) {
        let Some(index) = self
            .records
            .iter()
            .position(|r| Some(&r.id) == self.selected.as_ref())
        else {
            return;
        };
        let target = match self.records[index].parent {
            Some(_) if click => return,
            Some(parent) => parent,
            None => index,
        };
        let record = &mut self.records[target];
        if let Some(open) = &mut record.expanded {
            *open = !*open;
            self.selected = Some(record.id.clone());
            self.rebuild(Some("history"));
        }
    }
}
