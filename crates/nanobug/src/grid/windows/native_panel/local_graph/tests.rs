use super::*;
use crate::grid::{render::Frame, windows::native_panel::graph};
use nanobug_plugin_sdk::panel::GraphEdge;

/// Construct distinct lane/color paths without depending on the plugin's full-history builder.
fn row(node: usize, incoming: &[(usize, usize, u8)], outgoing: &[(usize, usize, u8)]) -> GraphRow {
    let edges = |edges: &[(usize, usize, u8)]| {
        edges
            .iter()
            .map(|&(from, to, color)| GraphEdge { from, to, color })
            .collect()
    };
    GraphRow {
        cuts: vec![],
        reserved_lanes: 0,
        omitted: false,
        shallow: false,
        lanes: 64,
        node,
        color: (node % 8) as u8,
        incoming: edges(incoming),
        outgoing: edges(outgoing),
    }
}

fn project(rows: &[GraphRow]) -> Projection {
    Projection::new(&rows.iter().collect::<Vec<_>>())
}

#[test]
fn unrelated_pass_through_lanes_disappear_and_external_ends_become_stubs() {
    let passing: Vec<_> = (0..7).map(|lane| (lane, lane, (lane % 8) as u8)).collect();
    let original = vec![row(6, &passing, &passing); 4];
    let projected = project(&original);
    assert_eq!(projected.lanes, 1);
    for (index, local) in projected.rows.iter().enumerate() {
        assert_eq!(local.graph.node, 0);
        assert_eq!(local.graph.color, 6);
        assert_eq!(local.graph.incoming.len(), usize::from(index > 0));
        assert_eq!(local.graph.outgoing.len(), usize::from(index < 3));
        assert!(
            local
                .graph
                .incoming
                .iter()
                .chain(&local.graph.outgoing)
                .all(|edge| edge.from == 0 && edge.to == 0 && edge.color == 6)
        );
        assert_eq!(
            local.incoming_stubs,
            if index == 0 { vec![6] } else { vec![] }
        );
        assert_eq!(
            local.outgoing_stubs,
            if index == 3 { vec![6] } else { vec![] }
        );
    }
    assert_eq!(
        original[0].incoming.len(),
        7,
        "cached full geometry is untouched"
    );
}

#[test]
fn adjacent_unrelated_nodes_reusing_lane_and_color_never_gain_a_connection() {
    let roots = project(&[row(6, &[], &[]), row(6, &[], &[])]);
    assert_eq!(roots.lanes, 1);
    assert!(
        roots
            .rows
            .iter()
            .all(|row| row.graph.incoming.is_empty() && row.graph.outgoing.is_empty())
    );

    // Two same-colored tracks exchange lanes; the visible nodes have different outside parents.
    let projected = project(&[
        row(0, &[(1, 1, 0)], &[(0, 1, 0), (1, 0, 0)]),
        row(0, &[(0, 0, 0), (1, 1, 0)], &[(0, 0, 0), (1, 1, 0)]),
    ]);
    assert_eq!(projected.lanes, 1);
    assert!(
        projected
            .rows
            .iter()
            .all(|row| row.graph.incoming.is_empty() && row.graph.outgoing.is_empty())
    );
    assert_eq!(projected.rows[0].outgoing_stubs, [0]);
    assert_eq!(projected.rows[1].incoming_stubs, [0]);
    let mut frame = Frame::new(20, 2);
    graph::paint_local(&mut frame, 0, 1..2, &projected.rows[0]);
    graph::paint_local(&mut frame, 1, 1..2, &projected.rows[1]);
    let geometry = frame.graph_geometry();
    let top_end = geometry
        .iter()
        .find_map(|(_, to, _)| to.filter(|(_, y)| *y == 2))
        .unwrap();
    let lower_start = geometry
        .iter()
        .find_map(|(from, to, _)| (from.1 == 2 && to.is_some()).then_some(*from))
        .unwrap();
    assert_ne!(
        top_end, lower_start,
        "neighboring outside stubs must leave a visible gap"
    );
}

#[test]
fn a_real_parent_may_skip_both_intervening_visible_nodes() {
    let projected = project(&[
        row(6, &[], &[(6, 6, 2)]),
        row(0, &[(6, 6, 2)], &[(6, 6, 2), (0, 0, 2)]),
        row(
            1,
            &[(6, 6, 2), (0, 0, 2)],
            &[(6, 6, 2), (0, 0, 2), (1, 1, 2)],
        ),
        row(
            6,
            &[(6, 6, 2), (0, 0, 2), (1, 1, 2)],
            &[(6, 6, 2), (0, 0, 2), (1, 1, 2)],
        ),
    ]);
    assert_eq!(projected.lanes, 3);
    assert_eq!(
        projected
            .rows
            .iter()
            .map(|row| row.graph.node)
            .collect::<Vec<_>>(),
        [2, 0, 1, 2]
    );
    assert!(projected.rows[1..3].iter().all(|row| {
        row.graph
            .incoming
            .iter()
            .chain(&row.graph.outgoing)
            .all(|edge| edge.from == 2 && edge.to == 2)
    }));
    assert!(projected.rows[3].graph.outgoing.is_empty());
    assert_eq!(projected.rows[3].outgoing_stubs, [2]);
}

#[test]
fn merge_parents_keep_edge_colors_and_stop_at_each_actual_commit() {
    let projected = project(&[
        row(0, &[], &[(0, 0, 0), (0, 1, 1)]),
        row(0, &[(0, 0, 0), (1, 1, 1)], &[(0, 0, 0), (1, 1, 1)]),
        row(1, &[(0, 0, 0), (1, 1, 1)], &[(0, 0, 0), (1, 0, 0)]),
        row(0, &[(0, 0, 0)], &[]),
    ]);
    assert_eq!(projected.lanes, 2);
    assert_eq!(projected.rows[0].graph.outgoing.len(), 2);
    assert_eq!(
        projected.rows[2].graph.outgoing,
        [
            GraphEdge {
                from: 0,
                to: 0,
                color: 0
            },
            GraphEdge {
                from: 1,
                to: 0,
                color: 0
            }
        ]
    );
    assert!(
        projected
            .rows
            .iter()
            .all(|row| row.incoming_stubs.is_empty() && row.outgoing_stubs.is_empty())
    );
    let root = project(&[row(9, &[], &[])]);
    assert_eq!(root.lanes, 1);
    assert_eq!(root.rows[0].graph.node, 0);
    assert!(root.rows[0].outgoing_stubs.is_empty());
}

#[test]
fn projection_cache_reuses_geometry_and_visibility_changes_invalidate_it() {
    let source = [
        row(6, &[], &[(6, 6, 2)]),
        row(6, &[(6, 6, 2)], &[(6, 6, 2)]),
    ];
    let refs: Vec<_> = source.iter().collect();
    let mut cache = Cache::default();
    let first = cache.get(&refs);
    let second = cache.get(&refs);
    assert!(
        Arc::ptr_eq(&first, &second),
        "layout frames do not rebuild the projection"
    );
    let clipped = cache.get(&refs[..1]);
    assert!(!Arc::ptr_eq(&first, &clipped));
    assert!(clipped.rows[0].graph.outgoing.is_empty());
    assert_eq!(clipped.rows[0].outgoing_stubs, [2]);
}

#[test]
fn maximum_bounded_frontier_has_fixed_cost_and_cached_frames_only_compare_four_rows() {
    let edges: Vec<_> = (0..64)
        .flat_map(|lane| {
            [
                (lane, lane, (lane % 8) as u8),
                (lane, lane, ((lane + 1) % 8) as u8),
            ]
        })
        .collect();
    let source = vec![row(63, &edges, &edges); 4];
    let refs: Vec<_> = source.iter().collect();
    let start = std::time::Instant::now();
    for _ in 0..1000 {
        std::hint::black_box(Projection::new(std::hint::black_box(&refs)));
    }
    let build = start.elapsed();
    let mut cache = Cache::default();
    let original = cache.get(&refs);
    let start = std::time::Instant::now();
    for _ in 0..1000 {
        assert!(Arc::ptr_eq(
            &original,
            &cache.get(std::hint::black_box(&refs))
        ));
    }
    eprintln!(
        "expanded topology, 4 rows x 128 incoming + 128 outgoing: 1000 builds {build:?}; 1000 cache hits {:?}",
        start.elapsed()
    );
    assert_eq!(original.lanes, 1);
}
