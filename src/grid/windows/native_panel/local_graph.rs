//! Project a bounded expanded history window without changing the retained complete graph.

use nanobug_plugin_sdk::panel::{GraphRow, MAX_EXPANDED_NEXT_ROWS};
use std::{collections::BTreeSet, sync::Arc};

/// Palette-aware frontier keys distinguish reused lane positions and repeated branch colors.
type Frontier = [[u8; 8]; 64];

/// One projected node and only the edges joining it to other visible commits.
pub(super) struct LocalRow {
    pub graph: GraphRow,
    /// External connections terminate beside the node rather than crossing the detail area.
    pub incoming_stubs: Vec<u8>,
    pub outgoing_stubs: Vec<u8>,
}

/// Shared compact geometry for the current commit and at most three visible following commits.
pub(super) struct Projection {
    pub rows: Vec<LocalRow>,
    pub lanes: usize,
}

/// A pane's rows address one shared projection without copying graph edges on animation frames.
#[derive(Clone)]
pub(super) struct Rows {
    pub projection: Arc<Projection>,
    pub first: usize,
}

impl Rows {
    pub(super) fn get(&self, index: usize) -> Option<&LocalRow> {
        self.projection.rows.get(self.first + index)
    }
}

/// Compare at most four immutable graph rows; unchanged layout and focus reuse the projection.
#[derive(Default)]
pub(super) struct Cache {
    source: Vec<GraphRow>,
    projected: Option<Arc<Projection>>,
}

impl Cache {
    pub(super) fn get(&mut self, rows: &[&GraphRow]) -> Arc<Projection> {
        if self.source.iter().eq(rows.iter().copied())
            && let Some(projected) = &self.projected
        {
            return projected.clone();
        }
        let projected = Arc::new(Projection::new(rows));
        self.source = rows.iter().map(|row| (*row).clone()).collect();
        self.projected = Some(projected.clone());
        projected
    }
}

impl Projection {
    /// Intersect forward node origins with backward node targets in this small directed graph.
    /// Reaching a commit ends an edge: its parents begin new paths, never an invented shortcut.
    fn new(rows: &[&GraphRow]) -> Self {
        assert!(rows.len() <= MAX_EXPANDED_NEXT_ROWS + 1);
        let outside = 1u8 << rows.len();
        let visible = outside - 1;
        let mut incoming_targets = vec![Vec::new(); rows.len()];
        let mut outgoing_targets = vec![Vec::new(); rows.len()];
        let mut boundary = [[outside; 8]; 64];
        for (index, row) in rows.iter().enumerate().rev() {
            let mut middle: Frontier = [[0; 8]; 64];
            outgoing_targets[index] = row
                .outgoing
                .iter()
                .map(|edge| {
                    let targets = boundary[edge.to][usize::from(edge.color)];
                    middle[edge.from][usize::from(edge.color)] |= targets;
                    targets
                })
                .collect();
            boundary = [[0; 8]; 64];
            incoming_targets[index] = row
                .incoming
                .iter()
                .map(|edge| {
                    let targets = if edge.to == row.node {
                        1 << index
                    } else {
                        middle[edge.to][usize::from(edge.color)]
                    };
                    boundary[edge.from][usize::from(edge.color)] |= targets;
                    targets
                })
                .collect();
        }

        boundary = [[outside; 8]; 64];
        let mut projected = Vec::with_capacity(rows.len());
        for (index, row) in rows.iter().enumerate() {
            let mut middle: Frontier = [[0; 8]; 64];
            let mut incoming = Vec::new();
            let mut incoming_stubs = BTreeSet::new();
            for (edge, targets) in row.incoming.iter().zip(&incoming_targets[index]) {
                let sources = boundary[edge.from][usize::from(edge.color)];
                if edge.to == row.node && sources & outside != 0 {
                    incoming_stubs.insert(edge.color);
                }
                if sources & visible != 0 && targets & visible != 0 {
                    incoming.push(*edge);
                }
                middle[edge.to][usize::from(edge.color)] |= sources;
            }
            boundary = [[0; 8]; 64];
            let mut outgoing = Vec::new();
            let mut outgoing_stubs = BTreeSet::new();
            for (edge, targets) in row.outgoing.iter().zip(&outgoing_targets[index]) {
                let sources = if edge.from == row.node {
                    1 << index
                } else {
                    middle[edge.from][usize::from(edge.color)]
                };
                if edge.from == row.node && targets & outside != 0 {
                    outgoing_stubs.insert(edge.color);
                }
                if sources & visible != 0 && targets & visible != 0 {
                    outgoing.push(*edge);
                }
                boundary[edge.to][usize::from(edge.color)] |= sources;
            }
            projected.push(LocalRow {
                graph: GraphRow {
                    incoming,
                    outgoing,
                    ..(*row).clone()
                },
                incoming_stubs: incoming_stubs.into_iter().collect(),
                outgoing_stubs: outgoing_stubs.into_iter().collect(),
            });
        }

        // Ordered compaction preserves crossings but removes every unrelated empty lane.
        let occupied: BTreeSet<_> = projected
            .iter()
            .flat_map(|row| {
                std::iter::once(row.graph.node).chain(
                    row.graph
                        .incoming
                        .iter()
                        .chain(&row.graph.outgoing)
                        .flat_map(|edge| [edge.from, edge.to]),
                )
            })
            .collect();
        let mut mapping = [0; 64];
        for (compact, original) in occupied.iter().enumerate() {
            mapping[*original] = compact;
        }
        let lanes = occupied.len();
        for row in &mut projected {
            row.graph.node = mapping[row.graph.node];
            row.graph.lanes = lanes;
            for edge in row.graph.incoming.iter_mut().chain(&mut row.graph.outgoing) {
                edge.from = mapping[edge.from];
                edge.to = mapping[edge.to];
            }
        }
        Self {
            rows: projected,
            lanes,
        }
    }
}

#[cfg(test)]
mod tests;
