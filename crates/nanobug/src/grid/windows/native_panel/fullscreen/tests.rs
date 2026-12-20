//! Fullscreen projection keeps comparison membership and controls without mutating source layout.

use super::*;
use nanobug_plugin_sdk::{
    comparison::{ComparisonFooter, ComparisonPane, three_way, two_way},
    panel::{LayoutItem, TextDocument},
};

/// Embed an actual two-/three-column comparison beside an unrelated text window.
fn frame(columns: usize) -> Panel {
    let pane = |id: &str| {
        ComparisonPane::new(
            id,
            id,
            TextDocument {
                id: id.into(),
                text: "first\nlast\n".into(),
                ..Default::default()
            },
        )
    };
    let view = if columns == 2 {
        two_way(
            pane("left"),
            pane("right"),
            &nanobug_comparison::compare("first\nlast\n", "first\nlast\n").rows,
            "comparison",
        )
    } else {
        let mut result = pane("result");
        result.footer = Some(ComparisonFooter {
            id: "actions".into(),
            rows: 1,
            items: Vec::new(),
            bindings: Vec::new(),
        });
        three_way(pane("left"), result, pane("right"), "comparison")
    };
    let mut panes = view.panes;
    panes.push(nanobug_plugin_sdk::panel::Pane {
        id: "other".into(),
        title: "Other".into(),
        content: Content::Text {
            document: TextDocument {
                id: "other".into(),
                text: "unchanged".into(),
                ..Default::default()
            }
            .into(),
        },
        on_focus: None,
        bindings: Vec::new(),
    });
    Panel {
        id: "fullscreen-test".into(),
        focus: Some("left".into()),
        panes,
        layout: Layout::Split {
            axis: Axis::Horizontal,
            children: vec![
                LayoutItem {
                    size: Size::Fixed(20),
                    node: Layout::Pane { id: "other".into() },
                },
                LayoutItem {
                    size: Size::Flex(1),
                    node: Layout::Frame {
                        title: "Container".into(),
                        child: Box::new(view.layout),
                    },
                },
            ],
        },
        ..Default::default()
    }
}

/// Every comparison source and interior footer expands together and restores its exact allocation.
#[test]
fn fullscreen_keeps_two_and_three_column_comparisons_together() {
    for count in [2, 3] {
        let frame = frame(count);
        let mut panel = NativePanel::new(&frame, 1, "");
        let area = Rect {
            x: 0,
            y: 1,
            w: 120,
            h: 40,
        };
        panel.layout(area);
        let original = panel.areas.clone();
        let target = panel.fullscreen_target().unwrap();
        assert_eq!(target.len(), count);
        panel.set_fullscreen_panes(Some(target.clone()));
        panel.layout(area);
        assert!(!panel.areas.contains_key("other"));
        assert_eq!(panel.areas["left"].x, 0);
        assert!(panel.areas["left"].w > original["left"].w);
        for id in &target {
            assert_eq!(panel.areas[id].h, area.h);
            panel.focus = id.clone();
            assert_eq!(panel.fullscreen_target().as_ref(), Some(&target));
        }
        if count == 3 {
            assert!(panel.areas.contains_key("actions"));
            panel.focus = "actions".into();
            assert_eq!(panel.fullscreen_target().as_ref(), Some(&target));
        }
        assert_eq!(panel.frame.layout, frame.layout);
        panel.set_fullscreen_panes(None);
        panel.layout(area);
        assert_eq!(panel.areas, original);
    }
}

/// An ordinary native text window is a single target and does not absorb nearby comparisons.
#[test]
fn fullscreen_single_text_window_excludes_unrelated_comparison() {
    let frame = frame(3);
    let mut panel = NativePanel::new(&frame, 1, "");
    panel.focus = "other".into();
    let target = panel.fullscreen_target().unwrap();
    assert_eq!(target, ["other"]);
    panel.set_fullscreen_panes(Some(target));
    let area = Rect {
        x: 0,
        y: 0,
        w: 100,
        h: 35,
    };
    panel.layout(area);
    assert_eq!(panel.areas, BTreeMap::from([("other".into(), area)]));
}
