//! Immutable page sharing for native lists. Cloning or appending never copies earlier row payloads.
use super::Row;
use serde::{Deserialize, Deserializer, Serialize, Serializer, ser::SerializeSeq};
use std::{
    ops::{Bound, Index, IndexMut, RangeBounds},
    sync::{Arc, OnceLock},
};

#[derive(Debug)]
struct Page {
    data: Arc<Vec<Row>>,
    /// Cache the encoded resource charge once per allocation, shared across all scene versions.
    bytes: OnceLock<usize>,
}
#[derive(Clone, Debug)]
struct Chunk {
    end: usize,
    page: Arc<Page>,
}

/// Wire-compatible row array backed by immutable pages. Mutating a declaration uses copy-on-write;
/// accepted pagination uses `append_page`, leaving old visible frames and their rows untouched.
#[derive(Clone, Debug, Default)]
pub struct Rows(Arc<Vec<Chunk>>);

impl Rows {
    pub fn len(&self) -> usize {
        self.0.last().map_or(0, |chunk| chunk.end)
    }
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
    pub fn get(&self, index: usize) -> Option<&Row> {
        let chunk = self
            .0
            .get(self.0.partition_point(|chunk| chunk.end <= index))?;
        chunk
            .page
            .data
            .get(index - (chunk.end - chunk.page.data.len()))
    }
    pub fn first(&self) -> Option<&Row> {
        self.get(0)
    }
    pub fn last(&self) -> Option<&Row> {
        self.len().checked_sub(1).and_then(|i| self.get(i))
    }
    pub fn iter(&self) -> impl DoubleEndedIterator<Item = &Row> {
        self.0.iter().flat_map(|c| c.page.data.iter())
    }
    pub fn slice(&self, range: impl RangeBounds<usize>) -> RowSlice<'_> {
        let start = match range.start_bound() {
            Bound::Included(i) => *i,
            Bound::Excluded(i) => i + 1,
            Bound::Unbounded => 0,
        };
        let end = match range.end_bound() {
            Bound::Included(i) => i + 1,
            Bound::Excluded(i) => *i,
            Bound::Unbounded => self.len(),
        };
        assert!(start <= end && end <= self.len());
        RowSlice {
            rows: Some(self),
            start,
            end,
        }
    }
    pub fn ptr_eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
    /// Share a contiguous cold snapshot with a legacy adapter without flattening paged history.
    pub fn single_page(&self) -> Option<&Arc<Vec<Row>>> {
        if let [chunk] = self.0.as_slice() {
            Some(&chunk.page.data)
        } else {
            None
        }
    }
    pub fn to_vec(&self) -> Vec<Row> {
        self.iter().cloned().collect()
    }
    pub fn into_inner(self) -> Vec<Row> {
        match Arc::try_unwrap(self.0) {
            Ok(mut chunks) => {
                if chunks.len() == 1 {
                    let chunk = chunks.pop().unwrap();
                    return match Arc::try_unwrap(chunk.page) {
                        Ok(page) => Arc::unwrap_or_clone(page.data),
                        Err(page) => page.data.as_ref().clone(),
                    };
                }
                chunks
                    .iter()
                    .flat_map(|c| c.page.data.iter().cloned())
                    .collect()
            }
            Err(chunks) => Self(chunks).to_vec(),
        }
    }
    /// Only new page strings and the small page directory are allocated for an append.
    pub fn append_page(&mut self, rows: Vec<Row>) {
        if rows.is_empty() {
            return;
        }
        if self.is_empty() {
            *self = Self::default();
        }
        let end = self.len() + rows.len();
        Arc::make_mut(&mut self.0).push(Chunk {
            end,
            page: Arc::new(Page {
                data: Arc::new(rows),
                bytes: OnceLock::new(),
            }),
        });
    }
    pub fn clear(&mut self) {
        *self = Self::default();
    }
    pub fn extend(&mut self, rows: impl IntoIterator<Item = Row>) {
        self.append_page(rows.into_iter().collect());
    }
    pub fn push(&mut self, row: Row) {
        self.mutable().push(row);
        self.refresh_len();
    }
    pub fn truncate(&mut self, count: usize) {
        self.mutable().truncate(count);
        self.refresh_len();
    }
    pub fn drain(&mut self, range: impl RangeBounds<usize>) -> std::vec::IntoIter<Row> {
        let removed = self.mutable().drain(range).collect::<Vec<_>>();
        self.refresh_len();
        removed.into_iter()
    }
    pub fn retain_mut(&mut self, keep: impl FnMut(&mut Row) -> bool) {
        self.mutable().retain_mut(keep);
        self.refresh_len();
    }
    pub fn iter_mut(&mut self) -> std::slice::IterMut<'_, Row> {
        self.mutable().iter_mut()
    }
    pub fn get_mut(&mut self, index: usize) -> Option<&mut Row> {
        self.mutable().get_mut(index)
    }
    /// Arbitrary edits preserve transaction atomicity; append-only pages use the shared fast path.
    pub(crate) fn splice(&mut self, start: usize, end: usize, rows: &[Row]) {
        if start == self.len() && start == end {
            self.append_page(rows.to_vec());
        } else {
            self.mutable().splice(start..end, rows.iter().cloned());
            self.refresh_len();
        }
    }
    fn mutable(&mut self) -> &mut Vec<Row> {
        if self.0.len() != 1
            || Arc::strong_count(&self.0) != 1
            || Arc::strong_count(&self.0[0].page) != 1
        {
            *self = self.to_vec().into();
        }
        if self.0.is_empty() {
            *self = Arc::new(Vec::new()).into();
        }
        let chunk = &mut Arc::get_mut(&mut self.0).unwrap()[0];
        let page = Arc::get_mut(&mut chunk.page).unwrap();
        page.bytes.take();
        Arc::make_mut(&mut page.data)
    }
    fn refresh_len(&mut self) {
        let chunk = &mut Arc::get_mut(&mut self.0).unwrap()[0];
        chunk.end = chunk.page.data.len();
    }
    /// Shared payloads, Page wrappers and each version's page directory have distinct identities.
    /// Directory capacity remains charged even if its pages are shared by another painted frame.
    pub(crate) fn charges(&self) -> impl Iterator<Item = ((u8, usize), usize)> + '_ {
        let arc_header = 2 * std::mem::size_of::<usize>();
        self.0
            .iter()
            .flat_map(move |chunk| {
                [
                    (
                        (0, Arc::as_ptr(&chunk.page.data) as usize),
                        Self::page_bytes(chunk) + std::mem::size_of::<Vec<Row>>() + arc_header,
                    ),
                    (
                        (1, Arc::as_ptr(&chunk.page) as usize),
                        std::mem::size_of::<Page>() + arc_header,
                    ),
                ]
            })
            .chain(std::iter::once((
                (2, Arc::as_ptr(&self.0) as usize),
                self.0.capacity() * std::mem::size_of::<Chunk>()
                    + std::mem::size_of::<Vec<Chunk>>()
                    + arc_header,
            )))
    }
    fn page_bytes(chunk: &Chunk) -> usize {
        *chunk.page.bytes.get_or_init(|| {
            struct Counter(usize);
            impl std::io::Write for Counter {
                fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
                    self.0 = self.0.saturating_add(bytes.len());
                    Ok(bytes.len())
                }
                fn flush(&mut self) -> std::io::Result<()> {
                    Ok(())
                }
            }
            let mut counter = Counter(0);
            serde_json::to_writer(&mut counter, &chunk.page.data).expect("row encoding");
            counter.0
        })
    }
    /// Whole-array wire charge reuses each immutable page's counter; pagination does not encode
    /// the accumulated prefix again. Adjacent page brackets collapse into one separator.
    pub(crate) fn encoded_bytes(&self) -> usize {
        if self.0.is_empty() {
            2
        } else {
            self.0.iter().map(Self::page_bytes).sum::<usize>() - self.0.len() + 1
        }
    }
}
impl From<Vec<Row>> for Rows {
    fn from(rows: Vec<Row>) -> Self {
        Arc::new(rows).into()
    }
}
impl From<Arc<Vec<Row>>> for Rows {
    fn from(rows: Arc<Vec<Row>>) -> Self {
        Self(Arc::new(vec![Chunk {
            end: rows.len(),
            page: Arc::new(Page {
                data: rows,
                bytes: OnceLock::new(),
            }),
        }]))
    }
}
impl FromIterator<Row> for Rows {
    fn from_iter<I: IntoIterator<Item = Row>>(iter: I) -> Self {
        iter.into_iter().collect::<Vec<_>>().into()
    }
}
impl Index<usize> for Rows {
    type Output = Row;
    fn index(&self, index: usize) -> &Row {
        self.get(index).expect("row index")
    }
}
impl IndexMut<usize> for Rows {
    fn index_mut(&mut self, index: usize) -> &mut Row {
        &mut self.mutable()[index]
    }
}
impl PartialEq for Rows {
    fn eq(&self, other: &Self) -> bool {
        self.ptr_eq(other) || self.len() == other.len() && self.iter().eq(other.iter())
    }
}
impl Eq for Rows {}
impl std::hash::Hash for Rows {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.len().hash(state);
        for row in self.iter() {
            row.hash(state);
        }
    }
}
impl AsRef<Rows> for Rows {
    fn as_ref(&self) -> &Rows {
        self
    }
}
impl Serialize for Rows {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let mut seq = s.serialize_seq(Some(self.len()))?;
        for row in self.iter() {
            seq.serialize_element(row)?;
        }
        seq.end()
    }
}
impl<'de> Deserialize<'de> for Rows {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        Vec::<Row>::deserialize(d).map(Into::into)
    }
}
impl IntoIterator for Rows {
    type Item = Row;
    type IntoIter = std::vec::IntoIter<Row>;
    fn into_iter(self) -> Self::IntoIter {
        self.into_inner().into_iter()
    }
}
impl<'a> IntoIterator for &'a Rows {
    type Item = &'a Row;
    type IntoIter = RowIter<'a>;
    fn into_iter(self) -> Self::IntoIter {
        self.slice(..).into_iter()
    }
}
impl<'a> IntoIterator for &'a mut Rows {
    type Item = &'a mut Row;
    type IntoIter = std::slice::IterMut<'a, Row>;
    fn into_iter(self) -> Self::IntoIter {
        self.iter_mut()
    }
}

/// Borrowed row interval, including intervals crossing page boundaries, without flattening.
#[derive(Clone, Copy, Debug, Default)]
pub struct RowSlice<'a> {
    rows: Option<&'a Rows>,
    start: usize,
    end: usize,
}
impl<'a> RowSlice<'a> {
    pub fn len(self) -> usize {
        self.end - self.start
    }
    pub fn is_empty(self) -> bool {
        self.len() == 0
    }
    pub fn get(self, index: usize) -> Option<&'a Row> {
        (index < self.len())
            .then(|| self.rows.unwrap().get(self.start + index))
            .flatten()
    }
    pub fn first(self) -> Option<&'a Row> {
        self.get(0)
    }
    pub fn last(self) -> Option<&'a Row> {
        self.len().checked_sub(1).and_then(|i| self.get(i))
    }
    pub fn iter(self) -> RowIter<'a> {
        RowIter(self)
    }
    pub fn to_vec(self) -> Vec<Row> {
        self.iter().cloned().collect()
    }
}
impl Index<usize> for RowSlice<'_> {
    type Output = Row;
    fn index(&self, i: usize) -> &Row {
        self.get(i).expect("row slice index")
    }
}
impl<'a> IntoIterator for RowSlice<'a> {
    type Item = &'a Row;
    type IntoIter = RowIter<'a>;
    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}
#[derive(Clone)]
pub struct RowIter<'a>(RowSlice<'a>);
impl<'a> Iterator for RowIter<'a> {
    type Item = &'a Row;
    fn next(&mut self) -> Option<Self::Item> {
        let row = self.0.first()?;
        self.0.start += 1;
        Some(row)
    }
    fn nth(&mut self, n: usize) -> Option<Self::Item> {
        self.0.start += n.min(self.0.len());
        self.next()
    }
    fn size_hint(&self) -> (usize, Option<usize>) {
        (self.0.len(), Some(self.0.len()))
    }
}
impl DoubleEndedIterator for RowIter<'_> {
    fn next_back(&mut self) -> Option<Self::Item> {
        let row = self.0.last()?;
        self.0.end -= 1;
        Some(row)
    }
    fn nth_back(&mut self, n: usize) -> Option<Self::Item> {
        self.0.end -= n.min(self.0.len());
        self.next_back()
    }
}
impl ExactSizeIterator for RowIter<'_> {}

impl<'a> From<&'a Rows> for RowSlice<'a> {
    fn from(rows: &'a Rows) -> Self {
        rows.slice(..)
    }
}
