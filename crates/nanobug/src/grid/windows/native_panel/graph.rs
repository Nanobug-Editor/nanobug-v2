//! Translate bounded SDK topology rows into the same retained frame as list text.

use crate::{
    grid::render::Frame,
    ui::theme::{ACCENT, GOLD, MUTED, syntax_color},
};
use nanobug_plugin_sdk::{
    language::SyntaxKind,
    panel::{GraphRow, Row},
};
use std::ops::Range;

/// Count occupied lanes in visible `rows`, including both ends of incoming and outgoing edges.
pub(super) fn occupied_lanes<'a>(rows: impl IntoIterator<Item = &'a Row>) -> usize {
    rows.into_iter()
        .filter_map(|row| row.graph.as_ref())
        .map(|graph| {
            graph
                .incoming
                .iter()
                .chain(&graph.outgoing)
                .chain(&graph.cuts)
                .fold(
                    graph.reserved_lanes.saturating_sub(1).max(graph.node),
                    |rightmost, edge| rightmost.max(edge.from).max(edge.to),
                )
                + 1
        })
        .max()
        .unwrap_or(0)
}

/// Resolve the guest's stable eight-color branch index through the current editor palette.
fn color(index: u8) -> u32 {
    [
        ACCENT,
        syntax_color(SyntaxKind::Type),
        GOLD,
        syntax_color(SyntaxKind::Keyword),
        syntax_color(SyntaxKind::Function),
        syntax_color(SyntaxKind::String),
        syntax_color(SyntaxKind::Constant),
        syntax_color(SyntaxKind::Attribute),
    ][usize::from(index.min(7))]
}

/// Return `lane`'s half-cell center from the graph's starting column, preserving two-cell spacing.
fn lane_x(start: usize, lane: usize) -> usize {
    start * 2 + 1 + lane * 4
}

/// Continue an existing boundary lane vertically through one detail row without adding a node.
pub(super) fn continuation(
    frame: &mut Frame,
    row: usize,
    columns: Range<usize>,
    lane: usize,
    index: u8,
) {
    let x = lane_x(columns.start, lane);
    frame.graph_line(row, columns, (x, row * 2), (x, row * 2 + 2), color(index));
}

/// Paint `graph` on visible `row` within `columns`; lane positions stay fixed even when clipped.
pub(super) fn paint(frame: &mut Frame, row: usize, columns: Range<usize>, graph: &GraphRow) {
    if columns.is_empty() {
        return;
    }
    let start = columns.start;
    let x = |lane: usize| lane_x(start, lane);
    let y = row * 2;
    for edge in &graph.incoming {
        frame.graph_line(
            row,
            columns.clone(),
            (x(edge.from), y),
            (x(edge.to), y + 1),
            color(edge.color),
        );
    }
    for edge in &graph.outgoing {
        frame.graph_line(
            row,
            columns.clone(),
            (x(edge.from), y + 1),
            (x(edge.to), y + 2),
            color(edge.color),
        );
    }
    if graph.omitted {
        // Two short neutral stubs mark hidden ancestry without connecting unrelated visible rows.
        frame.graph_line(
            row,
            columns.clone(),
            (x(graph.node), y + 1),
            (x(graph.node) + 1, y + 1),
            MUTED,
        );
        frame.graph_line(
            row,
            columns.clone(),
            (x(graph.node), y + 2),
            (x(graph.node) + 1, y + 2),
            MUTED,
        );
    }
    if graph.shallow {
        frame.graph_line(
            row,
            columns.clone(),
            (x(graph.node).saturating_sub(1), y + 2),
            (x(graph.node) + 1, y + 2),
            MUTED,
        );
    }
    for cut in &graph.cuts {
        let column = x(cut.from);
        for offset in [0, 1] {
            frame.graph_line(
                row,
                columns.clone(),
                (column.saturating_sub(1), y + offset),
                (column + 1, y + offset + 1),
                color(cut.color),
            );
        }
    }
    frame.graph_node(row, columns, (x(graph.node), y + 1), color(graph.color));
}

/// Short diagonal boundary marks cannot join an unrelated adjacent row reusing the same lane.
pub(super) fn paint_local(
    frame: &mut Frame,
    row: usize,
    columns: Range<usize>,
    local: &super::local_graph::LocalRow,
) {
    if columns.is_empty() {
        return;
    }
    let x = lane_x(columns.start, local.graph.node);
    let y = row * 2;
    // Multiple external branches share one neutral marker; none is presented as the sole parent.
    let stub_color = |colors: &[u8]| match colors {
        [index] => color(*index),
        _ => MUTED,
    };
    if !local.incoming_stubs.is_empty() {
        frame.graph_line(
            row,
            columns.clone(),
            (x - 1, y),
            (x, y + 1),
            stub_color(&local.incoming_stubs),
        );
    }
    if !local.outgoing_stubs.is_empty() {
        frame.graph_line(
            row,
            columns.clone(),
            (x, y + 1),
            (x + 1, y + 2),
            stub_color(&local.outgoing_stubs),
        );
    }
    paint(frame, row, columns, &local.graph);
}

#[cfg(test)]
mod tests {
    use super::super::layout::list_slots;
    use super::*;
    use nanobug_plugin_sdk::panel::{GraphEdge, ListColumn};

    /// Unused declared lanes consume no space, while visible edge ends retain their coordinates.
    #[test]
    fn visible_topology_keeps_shared_column_gap_without_offscreen_lane_reservation() {
        let row = Row {
            graph: Some(GraphRow {
                cuts: vec![],
                reserved_lanes: 0,
                omitted: false,
                shallow: false,
                lanes: 8,
                node: 0,
                color: 0,
                incoming: vec![GraphEdge {
                    from: 2,
                    to: 1,
                    color: 1,
                }],
                outgoing: vec![GraphEdge {
                    from: 1,
                    to: 0,
                    color: 1,
                }],
            }),
            ..Default::default()
        };
        let mut later = row.clone();
        later.graph.as_mut().unwrap().node = 7;
        let rows = [row, later];
        let columns = ["Commit", "Tags", "Author", "Date"].map(|text| ListColumn {
            text: text.into(),
            weight: 1,
        });
        let lanes = occupied_lanes(rows[..1].iter());
        assert_eq!(lanes, 3);
        let slots = list_slots(&columns, 100, lanes);
        let mut frame = Frame::new(100, 1);
        paint(&mut frame, 0, slots.graph, rows[0].graph.as_ref().unwrap());
        let rightmost = frame
            .graph_geometry()
            .iter()
            .map(|(from, to, _)| from.0.max(to.map_or(0, |to| to.0)))
            .max()
            .unwrap();
        let gap = slots.columns[1].start - slots.columns[0].end;
        assert_eq!(gap, 1);
        assert_eq!(
            slots.columns[0].start * 2 - rightmost,
            1 + 2 * gap,
            "the graph's half-cell end margin precedes the same gap as other columns"
        );
        assert_eq!(
            occupied_lanes(&rows),
            8,
            "the wider row must fit when it enters the viewport"
        );
        assert_eq!(occupied_lanes(rows[..0].iter()), 0);
        let mut outgoing = rows[0].clone();
        outgoing.graph.as_mut().unwrap().outgoing[0].to = 4;
        assert_eq!(
            occupied_lanes([&outgoing]),
            5,
            "outgoing fork endpoints also reserve space"
        );
    }
}
