//! Global alignment stored by contiguous spans; consumers request only the visible rows.
use crate::{Change, ChangeKind, DiffRow};
use std::ops::Range;

/// A contiguous alignment segment, independent of viewport position and folding.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ComparisonSpan {
    /// Aligned display rows occupied by this span.
    pub rows: Range<usize>,
    /// Exact physical source lines on the old side.
    pub old: Range<usize>,
    /// Exact physical source lines on the new side.
    pub new: Range<usize>,
    /// Role shared by every row in this span.
    pub kind: ChangeKind,
    /// First canonical selectable change, absent for equal text.
    pub change: Option<usize>,
}

/// Complete global comparison with constant-size storage for a long unchanged run.
#[derive(Clone, Debug, Default)]
pub struct CompactComparison {
    spans: Vec<ComparisonSpan>,
    changes: Vec<Change>,
    rows: usize,
}

impl CompactComparison {
    /// Compare all of `old` and `new` using the same algorithm as selected-change application.
    pub fn compute(old: &str, new: &str) -> Self {
        let mut result = Self::default();
        for (kind, old, new) in crate::diff::operations(old, new) {
            let length = old.len().max(new.len());
            let first = (kind != ChangeKind::Equal).then_some(result.changes.len());
            match kind {
                ChangeKind::Equal => {}
                ChangeKind::Modification => result.changes.push(Change {
                    id: result.changes.len(),
                    old_start: old.start,
                    old_end: old.end,
                    new_start: new.start,
                    new_end: new.end,
                    kind,
                }),
                ChangeKind::Addition | ChangeKind::Deletion => {
                    for offset in 0..length {
                        result.changes.push(Change {
                            id: result.changes.len(),
                            old_start: old.start + offset.min(old.len()),
                            old_end: old.start + (offset + 1).min(old.len()),
                            new_start: new.start + offset.min(new.len()),
                            new_end: new.start + (offset + 1).min(new.len()),
                            kind,
                        });
                    }
                }
            }
            result.spans.push(ComparisonSpan {
                rows: result.rows..result.rows + length,
                old,
                new,
                kind,
                change: first,
            });
            result.rows += length;
        }
        result
    }

    /// Heap storage retained by the compact index, including spare vector capacity.
    pub fn retained_bytes(&self) -> usize {
        self.spans.capacity() * std::mem::size_of::<ComparisonSpan>()
            + self.changes.capacity() * std::mem::size_of::<Change>()
    }

    /// Total aligned row count before folding, including view-only spacers.
    pub fn row_count(&self) -> usize {
        self.rows
    }
    /// Continuous physical ranges; callers may derive folds without expanding equal rows.
    pub fn spans(&self) -> &[ComparisonSpan] {
        &self.spans
    }
    /// Canonical selections with the same IDs used by `apply_selected`.
    pub fn changes(&self) -> &[Change] {
        &self.changes
    }

    /// Iterate the bounded `viewport` without allocating the rest of the display map.
    pub fn rows(&self, viewport: Range<usize>) -> impl Iterator<Item = DiffRow> + '_ {
        let start = viewport.start.min(self.rows);
        let end = viewport.end.min(self.rows).max(start);
        let mut span = self.spans.partition_point(|span| span.rows.end <= start);
        (start..end).map(move |row| {
            while self.spans[span].rows.end <= row {
                span += 1;
            }
            let span = &self.spans[span];
            let offset = row - span.rows.start;
            DiffRow {
                old: (offset < span.old.len()).then_some(span.old.start + offset),
                new: (offset < span.new.len()).then_some(span.new.start + offset),
                kind: span.kind,
                change: span.change.map(|id| {
                    id + if matches!(span.kind, ChangeKind::Addition | ChangeKind::Deletion) {
                        offset
                    } else {
                        0
                    }
                }),
            }
        })
    }
}
