//! Guest-side immutable page chunks keep acknowledgement and navigation work independent of rows.
use super::Row;
use std::{collections::VecDeque, sync::Arc};

/// Destruction of many allocated row strings is work too. Only obsolete unique pages enter this
/// queue; a bounded maintenance callback reclaims them without charging a user's next key.
#[derive(Default)]
pub(super) struct RetiredRows(VecDeque<Arc<Vec<Row>>>);

impl RetiredRows {
    pub fn retire(&mut self, rows: RetainedRows) {
        if let Ok(chunks) = Arc::try_unwrap(rows.0) {
            for chunk in chunks {
                if Arc::strong_count(&chunk.rows) == 1 {
                    self.0.push_back(chunk.rows);
                }
            }
        }
    }
    pub fn pending(&self) -> bool {
        !self.0.is_empty()
    }
    pub fn collect(&mut self) {
        let mut budget = 128;
        while budget > 0 {
            let Some(page) = self.0.front_mut() else {
                break;
            };
            if Arc::strong_count(page) == 1 {
                let rows = Arc::make_mut(page);
                let count = rows.len().min(budget);
                rows.truncate(rows.len() - count);
                budget -= count;
                if !rows.is_empty() {
                    break;
                }
            }
            self.0.pop_front();
        }
    }
}

#[derive(Clone)]
struct Chunk {
    end: usize,
    rows: Arc<Vec<Row>>,
}

#[derive(Clone, Default)]
pub(super) struct RetainedRows(Arc<Vec<Chunk>>);

impl RetainedRows {
    pub fn from_rows(rows: Vec<Row>) -> Self {
        Self(Arc::new(vec![Chunk {
            end: rows.len(),
            rows: Arc::new(rows),
        }]))
    }
    pub fn len(&self) -> usize {
        self.0.last().map_or(0, |chunk| chunk.end)
    }
    pub fn get(&self, index: usize) -> Option<&Row> {
        let chunk = self
            .0
            .get(self.0.partition_point(|chunk| chunk.end <= index))?;
        chunk.rows.get(index - (chunk.end - chunk.rows.len()))
    }
    pub fn iter(&self) -> impl DoubleEndedIterator<Item = &Row> {
        self.0.iter().flat_map(|chunk| chunk.rows.iter())
    }
    /// Cold snapshots already own one contiguous page. Share it with the transaction so its
    /// small acknowledgement cannot destroy a second complete history under the UI fuel budget.
    pub fn snapshot(&self) -> Arc<Vec<Row>> {
        if let [chunk] = self.0.as_slice() {
            chunk.rows.clone()
        } else {
            Arc::new(self.iter().cloned().collect())
        }
    }
    pub fn matches(&self, rows: &[Row]) -> bool {
        self.len() == rows.len() && self.iter().eq(rows.iter())
    }
    pub fn append(&self, rows: Vec<Row>) -> Result<Self, String> {
        let end = self
            .len()
            .checked_add(rows.len())
            .filter(|end| *end <= 100_000)
            .ok_or("row limit exceeded")?;
        if rows.is_empty() {
            return Ok(self.clone());
        }
        let mut chunks = self.0.as_ref().clone();
        chunks.push(Chunk {
            end,
            rows: Arc::new(rows),
        });
        Ok(Self(Arc::new(chunks)))
    }
    /// Pure append chains compare only shared chunk identities, never the accumulated row prefix.
    pub fn tail_after(&self, old: &Self) -> Option<Vec<Row>> {
        if old.0.len() > self.0.len()
            || !old
                .0
                .iter()
                .zip(self.0.iter())
                .all(|(a, b)| Arc::ptr_eq(&a.rows, &b.rows))
        {
            return None;
        }
        Some(
            self.0[old.0.len()..]
                .iter()
                .flat_map(|chunk| chunk.rows.iter().cloned())
                .collect(),
        )
    }
}
