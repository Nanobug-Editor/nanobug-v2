//! Sparse immutable row state; a patch copies only the touched 256-row chunks.
use crate::{
    Property,
    panel::{ListRowState, Row},
};
use serde::{Deserialize, Deserializer, Serialize, Serializer, ser::SerializeMap};
use std::{collections::BTreeMap, sync::Arc};

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct RowStates(Arc<BTreeMap<usize, Arc<BTreeMap<usize, ListRowState>>>>);

impl RowStates {
    pub fn get(&self, index: usize) -> Option<&ListRowState> {
        self.0.get(&(index / 256))?.get(&index)
    }
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
    pub fn iter(&self) -> impl Iterator<Item = (&usize, &ListRowState)> {
        self.0.values().flat_map(|chunk| chunk.iter())
    }
    /// Untouched chunks are shared by identity; only changed chunks participate in wire diffing.
    pub fn changes_from(&self, previous: &Self) -> BTreeMap<usize, Property<ListRowState>> {
        if Arc::ptr_eq(&self.0, &previous.0) {
            return BTreeMap::new();
        }
        let mut changes = BTreeMap::new();
        for (chunk_id, chunk) in self.0.iter() {
            let old = previous.0.get(chunk_id);
            if old.is_some_and(|old| Arc::ptr_eq(old, chunk)) {
                continue;
            }
            for (&index, state) in chunk.iter() {
                if old.and_then(|old| old.get(&index)) != Some(state) {
                    changes.insert(index, Property::Set(state.clone()));
                }
            }
            if let Some(old) = old {
                for &index in old.keys() {
                    if !chunk.contains_key(&index) {
                        changes.insert(index, Property::Reset);
                    }
                }
            }
        }
        for (chunk_id, chunk) in previous.0.iter().filter(|(id, _)| !self.0.contains_key(id)) {
            let _ = chunk_id;
            for &index in chunk.keys() {
                changes.insert(index, Property::Reset);
            }
        }
        changes
    }
    /// Apply every change to a candidate. Invalid row/type/decoration never alters this snapshot.
    pub fn patched(
        &self,
        rows: &[Row],
        changes: &BTreeMap<usize, Property<ListRowState>>,
    ) -> Result<Self, &'static str> {
        self.patched_with(|index| rows.get(index), changes)
    }
    pub(crate) fn patched_with<'a>(
        &self,
        row_at: impl Fn(usize) -> Option<&'a Row>,
        changes: &BTreeMap<usize, Property<ListRowState>>,
    ) -> Result<Self, &'static str> {
        if changes.len() > 100_000 {
            return Err("row state patch budget exceeded");
        }
        let mut next = self.clone();
        for (&index, change) in changes {
            let row = row_at(index).ok_or("row state is outside its structure baseline")?;
            if let Property::Set(state) = change {
                validate_state(row, state)?;
                let chunk = Arc::make_mut(&mut next.0).entry(index / 256).or_default();
                Arc::make_mut(chunk).insert(index, state.clone());
            } else if let Some(chunk) = Arc::make_mut(&mut next.0).get_mut(&(index / 256)) {
                Arc::make_mut(chunk).remove(&index);
                if chunk.is_empty() {
                    Arc::make_mut(&mut next.0).remove(&(index / 256));
                }
            }
        }
        Ok(next)
    }
    pub fn validate(&self, rows: &[Row]) -> Result<(), &'static str> {
        self.validate_with(|index| rows.get(index))
    }
    pub(crate) fn validate_with<'a>(
        &self,
        row_at: impl Fn(usize) -> Option<&'a Row>,
    ) -> Result<(), &'static str> {
        for (&index, state) in self.iter() {
            validate_state(row_at(index).ok_or("row state is outside baseline")?, state)?;
        }
        Ok(())
    }
    pub fn from_map(states: BTreeMap<usize, ListRowState>) -> Self {
        let mut chunks = BTreeMap::<usize, Arc<BTreeMap<usize, ListRowState>>>::new();
        for (index, state) in states {
            Arc::make_mut(chunks.entry(index / 256).or_default()).insert(index, state);
        }
        Self(Arc::new(chunks))
    }
}

fn validate_state(row: &Row, state: &ListRowState) -> Result<(), &'static str> {
    if state.checkbox.is_some() && row.checkbox.is_none() {
        return Err("checkbox patch needs an existing checkbox");
    }
    if let Some(text) = &state.decoration {
        if row.file.is_none() || text.len() > 256 || text.chars().any(char::is_control) {
            return Err("invalid row decoration");
        }
    }
    Ok(())
}

impl Serialize for RowStates {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(None)?;
        for (index, state) in self.iter() {
            map.serialize_entry(&index.to_string(), state)?;
        }
        map.end()
    }
}
impl<'de> Deserialize<'de> for RowStates {
    fn deserialize<D: Deserializer<'de>>(decoder: D) -> Result<Self, D::Error> {
        let values = BTreeMap::<String, ListRowState>::deserialize(decoder)?;
        if values.len() > 100_000 {
            return Err(serde::de::Error::custom("row state budget exceeded"));
        }
        let states = values
            .into_iter()
            .map(|(key, state)| {
                let index: usize = key.parse().map_err(serde::de::Error::custom)?;
                if index >= 100_000 || index.to_string() != key {
                    return Err(serde::de::Error::custom("invalid row index"));
                }
                Ok((index, state))
            })
            .collect::<Result<_, D::Error>>()?;
        Ok(Self::from_map(states))
    }
}

/// Host-only projection accompanies immutable rows; never accepted as a guest wire field.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct RowOverlay {
    pub states: RowStates,
    /// Empty means identity projection; otherwise visible row maps to a baseline index.
    pub projection: Arc<Vec<usize>>,
}
impl RowOverlay {
    pub fn row<'a>(&self, index: usize, row: &'a Row) -> std::borrow::Cow<'a, Row> {
        let index = if self.projection.is_empty() {
            index
        } else {
            self.projection[index]
        };
        let Some(state) = self.states.get(index) else {
            return std::borrow::Cow::Borrowed(row);
        };
        let mut row = row.clone();
        row.current = state.current;
        if let Some(checkbox) = state.checkbox {
            row.checkbox = Some(checkbox);
        }
        if let (Some(file), Some(decoration)) = (&mut row.file, &state.decoration) {
            file.decoration.clone_from(decoration);
        }
        std::borrow::Cow::Owned(row)
    }
}
