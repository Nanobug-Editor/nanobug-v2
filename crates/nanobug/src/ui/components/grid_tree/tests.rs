use super::*;
use crate::ui::components::grid_view::GridView;
use gpui::{Bounds, point, px, size};

/// Children of each root arrive interleaved, as backend settings pages can.
fn forest(open: bool) -> GridTree {
    forest_with_sticky(open, [])
}

fn forest_with_sticky(open: bool, ids: impl IntoIterator<Item = usize>) -> GridTree {
    GridTree::from_parents_with_sticky(
        [
            (None, open),
            (Some(0), true),
            (None, true),
            (Some(2), true),
            (Some(1), false),
            (Some(0), false),
            (Some(3), false),
        ],
        ids,
    )
}

#[test]
fn guides_connect_descendants_without_connecting_roots() {
    let tree = forest(true);
    let ids = |tree: &GridTree| {
        tree.visible_rows(0, tree.len())
            .map(|(_, row)| row.id())
            .collect::<Vec<_>>()
    };
    assert_eq!(ids(&tree), [0, 1, 4, 5, 2, 3, 6]);
    assert_eq!(ids(&forest(false)), [0, 2, 3, 6]);
    assert_eq!(tree.parent(2), Some(1));
    assert_eq!(
        tree.parent(6),
        Some(3),
        "parent is the owner's ID, not its visible position"
    );
    assert_eq!(tree.parent(0), None);
    assert_eq!(tree.parent(7), None);

    let guides = |tree: &GridTree, index, limit| {
        let (_, row) = tree.visible_rows(index, 1).next().unwrap();
        let mut lines = Vec::new();
        row.guides(row.content_column().min(limit), |col, continues, arm| {
            lines.push((col, continues, arm))
        });
        lines.sort_by_key(|line| line.0);
        (row.content_column(), lines)
    };
    assert_eq!(guides(&tree, 0, 20), (1, vec![]));
    assert_eq!(guides(&tree, 4, 20), (1, vec![]));
    assert_eq!(guides(&tree, 1, 20), (3, vec![(1, true, Some(3))]));
    assert_eq!(
        guides(&tree, 2, 20),
        (5, vec![(1, true, None), (3, false, Some(5))])
    );
    assert_eq!(guides(&tree, 2, 3), (5, vec![(1, true, None)]));
    assert_eq!(guides(&tree, 3, 20), (3, vec![(1, false, Some(3))]));
    assert_eq!(guides(&tree, 6, 20), (5, vec![(3, false, Some(5))]));
}

/// Content can reclaim indentation in a narrow pane without overlapping remaining guides.
#[test]
fn content_slots_reserve_the_callers_minimum_width() {
    let tree = forest(true);
    let (_, row) = tree.visible_rows(2, 1).next().unwrap();
    assert_eq!(row.content_columns(20, 6), 5..20);
    assert_eq!(row.content_columns(8, 6), 2..8);
    assert_eq!(row.content_columns(4, 6), 0..4);
    assert_eq!(row.content_columns(0, 6), 0..0);
    let mut lines = Vec::new();
    row.guides(row.content_columns(8, 6).start, |col, continues, arm| {
        lines.push((col, continues, arm));
    });
    assert_eq!(lines, [(1, true, None)]);
}

/// The partially visible last row shares its ID with keyboard navigation and pointer hits.
#[test]
fn fractional_hits_respect_viewport_edges_and_visible_ids() {
    let tree = forest(true);
    let bounds = Bounds::new(point(px(20.), px(40.)), size(px(80.), px(20.)));
    let hit = |x, y| {
        tree.hit(bounds, point(px(x), px(y)), 10., 1.5)
            .map(|hit| (hit.id, hit.aligned_first))
    };
    assert_eq!(
        tree.visible_rows(1, 2)
            .map(|(y, row)| (y, row.id()))
            .collect::<Vec<_>>(),
        [(0, 1), (1, 4), (2, 5)]
    );
    assert_eq!(hit(20., 40.), Some((1, 1)));
    assert_eq!(hit(20., 44.9), Some((1, 1)));
    assert_eq!(hit(20., 45.), Some((4, 2)));
    assert_eq!(hit(99., 59.9), Some((5, 2)));
    for (x, y) in [(19., 40.), (100., 40.), (20., 39.), (20., 60.)] {
        assert_eq!(hit(x, y), None);
    }
    assert_eq!(tree.offset(tree.position(4).unwrap(), 1), Some(5));
    assert_eq!(tree.offset(1, isize::MAX), Some(6));
    assert_eq!(tree.visible_rows(0, 0).count(), 0);
    assert!(tree.hit(bounds, point(px(20.), px(50.)), 10., 6.).is_none());
}

/// Sticky ancestors stack only within their own subtree and release when a sibling reaches them.
#[test]
fn sticky_nodes_follow_nested_and_sibling_subtrees() {
    let tree = GridTree::from_preorder_with_sticky(
        [
            (0, 0),
            (1, 1),
            (2, 2),
            (3, 3),
            (4, 3),
            (5, 1),
            (6, 2),
            (7, 2),
            (8, 0),
        ],
        [0, 1, 2, 5],
    );
    let pinned = |scroll| {
        tree.viewport(scroll, 6)
            .pinned_rows()
            .map(|(_, row)| row.id())
            .collect::<Vec<_>>()
    };
    assert_eq!(pinned(0.), [0, 1, 2]);
    assert_eq!(pinned(1.5), [0, 1, 2]);
    assert_eq!(pinned(3.), [0, 1]);
    assert_eq!(pinned(4.), [0, 5]);
    assert_eq!(pinned(6.), [0, 5]);
    assert_eq!(pinned(7.), [0]);
    assert!(pinned(8.).is_empty());

    let view = tree.viewport(1.5, 6);
    assert_eq!(
        view.hit(0.5).map(|hit| (hit.id, hit.pinned)),
        Some((0, true))
    );
    assert_eq!(
        view.hit(1.5).map(|hit| (hit.id, hit.pinned)),
        Some((1, true))
    );
    assert_eq!(
        view.hit(3.1).map(|hit| (hit.id, hit.pinned)),
        Some((4, false))
    );
    assert_eq!(view.row_y(0), Some(0.));
    assert_eq!(view.row_y(4), Some(2.5));
    assert_eq!(view.row_y(3), None);
    assert!(
        view.scrolling_rows()
            .all(|(_, row)| !view.is_pinned(row.id()))
    );
}

/// Optional sticky configuration works at skipped depths, after collapse and in short viewports.
#[test]
fn sticky_configuration_is_optional_and_survives_visible_tree_rebuilds() {
    let tree = forest_with_sticky(true, [1]);
    assert_eq!(tree.viewport(0., 4).pinned_count(), 0);
    assert_eq!(tree.viewport(1., 4).pinned_rows().next().unwrap().1.id(), 1);
    assert_eq!(tree.viewport(3., 4).pinned_count(), 0);
    assert_eq!(
        forest_with_sticky(false, [1])
            .viewport(1., 4)
            .pinned_count(),
        0
    );
    let tree = forest_with_sticky(true, [0, 1, 4]);
    assert_eq!(tree.viewport(0., 2).pinned_count(), 1);
    assert_eq!(tree.viewport(0., 1).pinned_count(), 0);
    assert_eq!(tree.viewport(0., 0).pinned_count(), 0);
    assert!(
        GridTree::from_preorder_with_sticky([], [0])
            .viewport(0., 4)
            .hit(0.)
            .is_none()
    );
}

/// Fast and slow wheels share the same distance and inset below the Explorer root.
#[test]
fn wheel_bursts_keep_fourth_row_below_sticky_root() {
    use nanobug::animation::scroll::ScrollInput;
    let tree =
        GridTree::from_preorder_with_sticky((0..500).map(|id| (id, usize::from(id > 0))), [0]);
    for (start, step, expected_y) in [(0, 3, 4.), (100, 3, 4.), (100, -3, 36.)] {
        for interval in [12, 1] {
            let mut scroll = GridView::default();
            scroll.y_mut().snap(start, 0.);
            let mut selected = Some(start + 8);
            for tick in 0..(interval * 30 + 120) {
                let input = if tick < interval * 30 && tick % interval == 0 {
                    ScrollInput::Wheel(step)
                } else {
                    ScrollInput::Advance
                };
                selected = tree
                    .track_scroll(&mut scroll, input, selected, 40, tick as f64 / 120.)
                    .0;
            }
            let viewport = tree.viewport(scroll.y().position(), 40);
            assert_eq!(
                viewport.row_y(selected.unwrap()),
                Some(expected_y),
                "interval {interval}: caret must stay on the fourth scrolling row below the pinned root"
            );
            assert_eq!(
                scroll.y().target(),
                start.saturating_add_signed(step * 30),
                "wheel distance must survive interval {interval}"
            );
        }
    }
}

/// A pinned selection stays visible during scrolling; ordinary selections stay below it.
#[test]
fn sticky_scroll_preserves_selection_and_reveals_content() {
    use nanobug::animation::scroll::ScrollInput;
    let tree =
        GridTree::from_preorder_with_sticky((0..30).map(|id| (id, usize::from(id > 0))), [0]);
    let mut scroll = GridView::default();
    assert_eq!(
        tree.track_scroll(&mut scroll, ScrollInput::Wheel(6), Some(0), 8, 0.)
            .0,
        Some(0)
    );
    tree.track_scroll(&mut scroll, ScrollInput::Advance, Some(0), 8, 1.);
    assert_eq!(scroll.y().first_cell(), 6);
    assert_eq!(tree.viewport(scroll.y().position(), 8).row_y(0), Some(0.));
    tree.track_scroll(&mut scroll, ScrollInput::Reveal, Some(6), 8, 2.);
    tree.track_scroll(&mut scroll, ScrollInput::Advance, Some(6), 8, 3.);
    assert!(tree.viewport(scroll.y().position(), 8).row_y(6).unwrap() >= 1.);
    tree.track_scroll(&mut scroll, ScrollInput::Wheel(999), Some(0), 8, 4.);
    tree.track_scroll(&mut scroll, ScrollInput::Advance, Some(0), 8, 5.);
    assert_eq!(scroll.y().target(), 22);
    assert_eq!(tree.viewport(scroll.y().position(), 8).row_y(29), Some(7.));
}

/// Keyboard navigation across deep branches never leaves the selected row behind the fixed strip.
#[test]
fn deep_sticky_navigation_keeps_each_selected_row_visible() {
    use nanobug::animation::scroll::ScrollInput;
    let depths = [
        0, 1, 2, 3, 4, 5, 6, 7, 8, 8, 8, 8, 8, 1, 2, 2, 2, 2, 2, 1, 2, 2, 2, 2,
    ];
    let tree = GridTree::from_preorder_with_sticky(depths.into_iter().enumerate(), 0..8);
    for height in [1, 2, 4, 10] {
        let mut scroll = GridView::default();
        let mut now = 0.;
        for selected in (0..depths.len())
            .chain((0..depths.len()).rev())
            .chain([11, 20, 9, 1])
        {
            tree.track_scroll(
                &mut scroll,
                ScrollInput::Reveal,
                Some(selected),
                height,
                now,
            );
            now += 1.;
            tree.track_scroll(
                &mut scroll,
                ScrollInput::Advance,
                Some(selected),
                height,
                now,
            );
            now += 1.;
            let view = tree.viewport(scroll.y().position(), height);
            let y = view.row_y(selected).unwrap_or(-1.);
            assert!(
                y >= 0.
                    && y + 1. <= height as f32
                    && (view.is_pinned(selected) || y >= view.pinned_count() as f32),
                "height={height} selected={selected} scroll={} pinned={} y={y}",
                scroll.y().position(),
                view.pinned_count()
            );
        }
        for start in 0..depths.len().saturating_sub(height) {
            for selected in 0..depths.len() {
                let mut scroll = GridView::default();
                scroll.y_mut().snap(start, 0.);
                tree.track_scroll(&mut scroll, ScrollInput::Reveal, Some(selected), height, 1.);
                tree.track_scroll(
                    &mut scroll,
                    ScrollInput::Advance,
                    Some(selected),
                    height,
                    2.,
                );
                let view = tree.viewport(scroll.y().position(), height);
                let y = view.row_y(selected).unwrap_or(-1.);
                assert!(
                    y >= 0.
                        && y + 1. <= height as f32
                        && (view.is_pinned(selected) || y >= view.pinned_count() as f32),
                    "jump: height={height} start={start} selected={selected} scroll={} pinned={} y={y}",
                    scroll.y().position(),
                    view.pinned_count()
                );
            }
        }
    }
}
