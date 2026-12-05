//! Allocate details between adjacent table rows and retain only their local topology connections.

use super::{Content, Frame, Panel, Rect, graph, layout::list_slots, local_graph};
use nanobug_plugin_sdk::panel::MAX_EXPANDED_NEXT_ROWS;
use std::{collections::BTreeSet, ops::Range, sync::Arc};

/// Pure geometry shared by child panes and the separately clipped graph continuation.
pub(super) struct Allocation {
    /// Current row including its optional table header.
    pub top: Rect,
    /// Up to three following rows without a repeated header; absent at the end of history.
    pub next: Option<Rect>,
    /// Native detail composition to the right of the graph and its separation.
    pub details: Rect,
    /// Only real outgoing lanes are extended through the intervening height.
    pub bridge: Option<Bridge>,
    /// Shared occupied width of the current row and visible following rows.
    pub graph_lanes: usize,
    /// Geometry-only override shared by both boundaries; full cached history stays unchanged.
    pub projection: Option<Arc<local_graph::Projection>>,
}

/// Noninteractive strokes filling the space between the top and bottom graph rows.
pub(super) struct Bridge {
    /// Full middle allocation in grid coordinates; drawing uses only `columns`.
    pub area: Rect,
    /// Same relative graph clip used by the top and bottom list rows.
    columns: Range<usize>,
    /// Distinct outgoing boundary lanes paired with their stable palette colors.
    lanes: Vec<(usize, u8)>,
}

impl Bridge {
    /// Build node-free continuations clipped to the same lane slot on every detail row.
    pub(super) fn frame(&self) -> Frame {
        let mut frame = Frame::new(self.area.w, self.area.h);
        for row in 0..self.area.h {
            for &(lane, color) in &self.lanes {
                graph::continuation(&mut frame, row, self.columns.clone(), lane, color);
            }
        }
        frame
    }
}

/// Fit the validated boundary panes from `panel` into `area`, preserving rows before detail height.
pub(super) fn allocate(
    panel: &Panel,
    area: Rect,
    row: &str,
    next: Option<&str>,
    cache: &mut local_graph::Cache,
) -> Allocation {
    let content = panel
        .panes
        .iter()
        .find(|pane| pane.id == row)
        .map(|pane| &pane.content);
    let (top_height, columns) = if let Some(Content::List { rows, header, .. }) = content {
        let columns = rows
            .first()
            .map_or(header.as_slice(), |row| row.columns.as_slice());
        (1 + usize::from(!header.is_empty()), columns)
    } else {
        (1, &[][..])
    };
    let top = Rect {
        h: top_height.min(area.h),
        ..area
    };
    let remaining = area.h.saturating_sub(top.h);
    let next_rows = next
        .and_then(|id| panel.panes.iter().find(|pane| pane.id == id))
        .and_then(|pane| match &pane.content {
            Content::List { rows, .. } => Some(rows.slice(..)),
            _ => None,
        })
        .unwrap_or_default();
    let bottom_height = next_rows.len().min(MAX_EXPANDED_NEXT_ROWS).min(remaining);
    let top_rows = match content {
        Some(Content::List { rows, .. }) => rows.slice(..rows.len().min(1)),
        _ => Default::default(),
    };
    // Only actually visible commits participate; clipped tail rows cannot add long connections.
    let graphs: Option<Vec<_>> = top_rows
        .iter()
        .chain(next_rows.iter().take(bottom_height))
        .map(|row| row.graph.as_ref())
        .collect();
    let projection = graphs
        .filter(|graphs| !graphs.is_empty())
        .map(|graphs| cache.get(&graphs));
    let graph_lanes = projection.as_ref().map_or(0, |projection| projection.lanes);
    let slots = list_slots(columns, area.w, graph_lanes);
    let middle = Rect {
        y: top.y + top.h,
        h: remaining - bottom_height,
        ..area
    };
    let next = next.map(|_| Rect {
        y: middle.y + middle.h,
        h: bottom_height,
        ..area
    });
    // With no graph, details retain the full width used before topology was available.
    let inset = if slots.graph.is_empty() {
        0
    } else {
        slots.text_start.min(area.w)
    };
    let details = Rect {
        x: area.x + inset,
        w: area.w - inset,
        ..middle
    };
    let bridge = projection
        .as_ref()
        .and_then(|projection| projection.rows.first())
        .filter(|_| middle.h > 0 && !slots.graph.is_empty())
        .and_then(|row| {
            let lanes: BTreeSet<_> = row
                .graph
                .outgoing
                .iter()
                .map(|edge| (edge.to, edge.color))
                .collect();
            (!lanes.is_empty()).then(|| Bridge {
                area: middle,
                columns: slots.graph,
                lanes: lanes.into_iter().collect(),
            })
        });
    Allocation {
        top,
        next,
        details,
        bridge,
        graph_lanes,
        projection,
    }
}

#[cfg(test)]
mod tests {
    use super::super::NativePanel;
    use super::*;
    use serde_json::json;

    /// A merge boundary whose outgoing lanes remain distinct throughout its expanded detail.
    fn fixture() -> Panel {
        serde_json::from_value(json!({"id":"expanded","focus":"summary",
            "layout":{"type":"expanded_row","row":"summary","next":"next","child":{"type":"pane","id":"detail"}},
            "panes":[
                {"id":"summary","title":"","content":{"type":"list","header":[{"text":"Commit","weight":1}],"rows":[
                    {"id":"merge","columns":[{"text":"Merge","weight":1}],"graph":{"lanes":2,"node":0,"color":0,"incoming":[],
                    "outgoing":[{"from":0,"to":0,"color":0},{"from":0,"to":1,"color":1}]}}]}},
                {"id":"next","title":"","content":{"type":"list","rows":[
                    {"id":"parent","columns":[{"text":"Parent","weight":1}],"graph":{"lanes":2,"node":0,"color":0,
                    "incoming":[{"from":0,"to":0,"color":0},{"from":1,"to":1,"color":1}],
                    "outgoing":[{"from":0,"to":0,"color":0},{"from":1,"to":1,"color":1}]}},
                    {"id":"sibling","columns":[{"text":"Sibling","weight":1}],"graph":{"lanes":2,"node":1,"color":1,
                    "incoming":[{"from":0,"to":0,"color":0},{"from":1,"to":1,"color":1}],
                    "outgoing":[{"from":0,"to":0,"color":0},{"from":1,"to":0,"color":1}]}},
                    {"id":"root","columns":[{"text":"Root","weight":1}],"graph":{"lanes":2,"node":0,"color":0,
                    "incoming":[{"from":0,"to":0,"color":0},{"from":0,"to":0,"color":1}],"outgoing":[]}}]}},
                {"id":"detail","title":"File","content":{"type":"text","document":{"id":"file","read_only":true}}}
            ]})).unwrap()
    }

    /// Resizing keeps both table rows aligned and native details entirely to the right of the graph.
    #[test]
    fn expanded_detail_layout_reserves_header_footer_and_clips_tiny_windows() {
        let frame = fixture();
        frame.validate().unwrap();
        let mut panel = NativePanel::new(&frame, 1, "");
        for width in [0, 1, 17, 18, 19, 21, 22, 40, 120] {
            for height in [0, 1, 2, 3, 4, 5, 6, 30, 90] {
                let area = Rect {
                    x: 7,
                    y: 4,
                    w: width,
                    h: height,
                };
                panel.layout(area);
                let top = panel.pane_area("summary").unwrap();
                let next = panel.pane_area("next").unwrap();
                let detail = panel.pane_area("detail").unwrap();
                assert_eq!(top.h, height.min(2));
                assert_eq!(next.h, height.saturating_sub(2).min(3));
                assert_eq!(top.w, next.w);
                assert_eq!(detail.y, top.y + top.h);
                assert_eq!(detail.y + detail.h, next.y);
                assert_eq!(next.y + next.h, area.y + area.h);
                for bounds in [top, next, detail] {
                    assert!(bounds.x >= area.x && bounds.x + bounds.w <= area.x + area.w);
                    assert!(bounds.y >= area.y && bounds.y + bounds.h <= area.y + area.h);
                }
                if width >= 19 {
                    assert!(detail.x > top.x);
                } else {
                    assert_eq!(
                        detail.x, top.x,
                        "hidden graph must not reserve empty indent"
                    );
                    assert!(panel.graph_bridges.is_empty());
                }
                if next.h > 0 && width > 0 {
                    assert_eq!(panel.pane_at(next.x, next.y).as_deref(), Some("next"));
                }
            }
        }
    }

    /// The gap contains continuous outgoing lanes and no extra commit nodes or diagonal merges.
    #[test]
    fn expanded_graph_extends_actual_boundary_lanes_and_omits_root_strokes() {
        let mut panel = fixture();
        let area = Rect {
            x: 0,
            y: 0,
            w: 100,
            h: 23,
        };
        let allocation = allocate(
            &panel,
            area,
            "summary",
            Some("next"),
            &mut local_graph::Cache::default(),
        );
        let bridge = allocation.bridge.unwrap();
        assert_eq!(bridge.lanes, vec![(0, 0), (1, 1)]);
        let frame = bridge.frame();
        let geometry = frame.graph_geometry();
        assert_eq!(geometry.len(), bridge.area.h * 2);
        // Check the real painted endpoints, so changing only row or bridge geometry fails.
        let mut top = Frame::new(area.w, 1);
        let mut bottom = Frame::new(area.w, 1);
        for (index, target) in [(0, &mut top), (1, &mut bottom)] {
            let Content::List { rows, .. } = &panel.panes[index].content else {
                panic!()
            };
            graph::paint(
                target,
                0,
                bridge.columns.clone(),
                rows[0].graph.as_ref().unwrap(),
            );
        }
        let outgoing: BTreeSet<_> = top
            .graph_geometry()
            .iter()
            .filter_map(|(_, to, _)| to.filter(|(_, y)| *y == 2).map(|(x, _)| x))
            .collect();
        let incoming: BTreeSet<_> = bottom
            .graph_geometry()
            .iter()
            .filter_map(|(from, to, _)| (from.1 == 0 && to.is_some()).then_some(from.0))
            .collect();
        assert_eq!(outgoing, incoming);
        assert_eq!(*outgoing.first().unwrap() - bridge.columns.start * 2, 1);
        assert_eq!(bridge.columns.end * 2 - outgoing.last().unwrap(), 1);
        for (index, &(from, to, clip)) in geometry.iter().enumerate() {
            let (x, y) = from;
            assert_eq!(to, Some((x, y + 2)));
            assert_eq!(clip.y, index / 2);
            assert_eq!(clip.x, bridge.columns.start);
            assert_eq!(clip.w, bridge.columns.len());
            assert!(outgoing.contains(&x));
        }
        for count in 1..=3 {
            let mut tail = panel.clone();
            let Content::List { rows, .. } = &mut tail.panes[1].content else {
                panic!()
            };
            rows.truncate(count);
            assert_eq!(
                allocate(
                    &tail,
                    area,
                    "summary",
                    Some("next"),
                    &mut local_graph::Cache::default()
                )
                .next
                .unwrap()
                .h,
                count
            );
        }
        let Content::List { rows, .. } = &mut panel.panes[0].content else {
            panic!()
        };
        rows[0].graph.as_mut().unwrap().outgoing.clear();
        let root = allocate(
            &panel,
            area,
            "summary",
            None,
            &mut local_graph::Cache::default(),
        );
        assert!(root.next.is_none());
        assert!(root.bridge.is_none());
        assert_eq!(root.details.y + root.details.h, area.h);
    }

    /// Expanded boundaries exclude external forks and reuse cached geometry until visibility changes.
    #[test]
    fn expanded_topology_trims_unused_lanes_but_keeps_visible_footer_forks() {
        let mut frame = fixture();
        for pane in &mut frame.panes {
            if let Content::List { rows, .. } = &mut pane.content {
                for row in rows {
                    row.graph.as_mut().unwrap().lanes = 8;
                }
            }
        }
        let area = Rect {
            x: 7,
            y: 4,
            w: 100,
            h: 24,
        };
        let mut panel = NativePanel::new(&frame, 1, "");
        panel.layout(area);
        let original = serde_json::to_value(&panel.frame).unwrap();
        let projected = panel.panes["summary"]
            .local_graph
            .as_ref()
            .unwrap()
            .projection
            .clone();
        panel.layout(area);
        assert!(Arc::ptr_eq(
            &projected,
            &panel.panes["summary"]
                .local_graph
                .as_ref()
                .unwrap()
                .projection
        ));
        assert_eq!(serde_json::to_value(&panel.frame).unwrap(), original);
        assert_eq!(panel.panes["summary"].fixed_graph_lanes, Some(2));
        assert_eq!(panel.panes["next"].fixed_graph_lanes, Some(2));
        assert_eq!(panel.pane_area("detail").unwrap().x, area.x + 5);

        let Content::List { rows, .. } = &mut frame.panes[1].content else {
            panic!()
        };
        rows[2]
            .graph
            .as_mut()
            .unwrap()
            .outgoing
            .push(nanobug_plugin_sdk::panel::GraphEdge {
                from: 0,
                to: 3,
                color: 2,
            });
        let mut panel = NativePanel::new(&frame, 1, "");
        panel.layout(area);
        assert_eq!(panel.panes["summary"].fixed_graph_lanes, Some(2));
        assert_eq!(panel.panes["next"].fixed_graph_lanes, Some(2));
        assert_eq!(panel.pane_area("detail").unwrap().x, area.x + 5);
        assert_eq!(panel.graph_bridges[0].columns.end, 4);
        assert_eq!(
            panel.panes["next"]
                .local_graph
                .as_ref()
                .unwrap()
                .get(2)
                .unwrap()
                .outgoing_stubs,
            [2]
        );

        panel.layout(Rect { h: 4, ..area });
        assert_eq!(panel.panes["next"].fixed_rows, Some(2));
        assert_eq!(
            panel.panes["summary"].fixed_graph_lanes,
            Some(2),
            "clipped footer rows cannot reserve empty lanes"
        );
        assert_eq!(panel.panes["next"].fixed_graph_lanes, Some(2));

        panel.layout(Rect { h: 3, ..area });
        assert_eq!(panel.panes["next"].fixed_rows, Some(1));
        assert_eq!(panel.panes["summary"].fixed_graph_lanes, Some(1));
        assert_eq!(panel.panes["next"].fixed_graph_lanes, Some(1));
        let current = panel.panes["summary"]
            .local_graph
            .as_ref()
            .unwrap()
            .get(0)
            .unwrap();
        assert_eq!(current.graph.outgoing.len(), 1);
        assert_eq!(current.outgoing_stubs, [1]);
    }

    /// A clipped footer keeps its first topology row fixed across navigation, wheels and resizing.
    #[test]
    fn expanded_clipped_footer_keeps_first_row_for_navigation_and_hit_testing() {
        use super::super::{Metrics, ScrollInput};
        let frame = fixture();
        let spacing = crate::ui::text::TextSpacing::new(
            std::sync::Arc::new(gpui::NoopTextSystem::new()),
            gpui::FontId(0),
            16.,
            9.,
        );
        let metrics = Metrics {
            cw: 9.,
            lh: 22.,
            font_size: 16.,
            origin: gpui::point(gpui::px(0.), gpui::px(0.)),
        };
        let mut panel = NativePanel::new(&frame, 1, "");
        panel.focus = "next".into();
        let area = Rect {
            x: 7,
            y: 4,
            w: 100,
            h: 8,
        };
        panel.layout(area);
        let down = gpui::Keystroke::parse("j").unwrap();
        for _ in 0..2 {
            panel.key(&down, &spacing, std::path::Path::new("."), 1.);
        }
        assert_eq!(panel.panes["next"].selected.as_deref(), Some("root"));

        for visible in [1, 2, 3, 0, 1] {
            panel.layout(Rect {
                h: 2 + visible,
                ..area
            });
            if visible == 1 {
                assert_eq!(
                    panel.panes["next"].selected.as_deref(),
                    Some("parent"),
                    "shrinking must clamp selection to visible rows"
                );
            }
            for _ in 0..4 {
                panel.key(&down, &spacing, std::path::Path::new("."), 2.);
            }
            panel.advance(&spacing, ScrollInput::Wheel(5), ScrollInput::Advance, 3.);
            let state = &panel.panes["next"];
            assert_eq!(
                state.scroll.y().position(),
                0.,
                "a topology boundary cannot skip its first row"
            );
            assert_eq!(state.scroll.y().target(), 0);
            assert_eq!(
                state.selected.as_deref(),
                [None, Some("parent"), Some("sibling"), Some("root")][visible]
            );
            if visible > 0 {
                let body = panel.body_area("next").unwrap();
                let caret = panel.caret(&spacing, metrics).unwrap();
                assert_eq!(caret.1, (body.y + visible - 1) as f32);
                assert!(caret.4);
                panel.press(
                    metrics.at(body.x as f32 + 0.5, body.y as f32 + 0.5),
                    1,
                    metrics,
                    &spacing,
                    4.,
                );
                assert_eq!(panel.panes["next"].selected.as_deref(), Some("parent"));
            } else {
                assert!(panel.caret(&spacing, metrics).is_none());
                assert!(matches!(
                    panel
                        .key(
                            &gpui::Keystroke::parse("escape").unwrap(),
                            &spacing,
                            std::path::Path::new("."),
                            4.
                        )
                        .as_slice(),
                    [super::super::Effect::Close]
                ));
            }
        }

        let mut ordinary = frame;
        ordinary.layout = nanobug_plugin_sdk::panel::Layout::Inline { id: "next".into() };
        ordinary.revision += 1;
        panel.sync(&ordinary, 1, "");
        panel.focus = "next".into();
        panel.layout(Rect { h: 1, ..area });
        assert!(panel.panes["next"].local_graph.is_none());
        assert!(panel.local_graph_cache.is_empty());
        panel.key(&down, &spacing, std::path::Path::new("."), 5.);
        panel.advance(&spacing, ScrollInput::Advance, ScrollInput::Advance, 6.);
        assert_eq!(panel.panes["next"].selected.as_deref(), Some("sibling"));
        assert_eq!(
            panel.panes["next"].scroll.y().target(),
            1,
            "ordinary lists retain their scrolling"
        );
    }

    /// The hidden history baseline remains retained without becoming a Tab target during detail.
    #[test]
    fn expanded_navigation_skips_hidden_history_baseline() {
        let mut frame = fixture();
        let mut hidden = frame.panes[0].clone();
        hidden.id = "history".into();
        frame.panes.push(hidden);
        let mut panel = NativePanel::new(&frame, 1, "");
        panel.layout(Rect {
            x: 0,
            y: 0,
            w: 100,
            h: 30,
        });
        let spacing = crate::ui::text::TextSpacing::new(
            std::sync::Arc::new(gpui::NoopTextSystem::new()),
            gpui::FontId(0),
            16.,
            9.,
        );
        let mut visited = BTreeSet::new();
        for _ in 0..9 {
            panel.key(
                &gpui::Keystroke::parse("tab").unwrap(),
                &spacing,
                std::path::Path::new("."),
                0.,
            );
            visited.insert(panel.focus().to_owned());
        }
        assert_eq!(
            visited,
            BTreeSet::from(["summary".into(), "next".into(), "detail".into()])
        );
        assert!(panel.panes.contains_key("history"));
        assert!(panel.pane_area("history").is_none());
    }
}
