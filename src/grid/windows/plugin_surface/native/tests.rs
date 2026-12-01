//! Native retained-state regression cases.
use super::input::difference_starts;
use super::*;
use nanobug_plugin_sdk::panel::{ChangeKind, LineMark};

/// The published shape keeps a header/summary above a nested detail window.
fn nested_history_frame() -> Panel {
    serde_json::from_value(json!({
        "id":"nested-history", "focus":"history", "layout":{
            "type":"frame", "title":"History", "child":{"type":"split", "axis":"vertical", "children":[
                {"size":{"type":"fixed","value":2}, "node":{"type":"inline","id":"history"}},
                {"size":{"type":"flex","value":1}, "node":{"type":"frame","title":"Details","child":{"type":"split","axis":"horizontal","children":[
                    {"size":{"type":"flex","value":1},"node":{"type":"pane","id":"new"}},
                    {"size":{"type":"flex","value":1},"node":{"type":"pane","id":"old"}}
                ]}}}
            ]}
        },
        "panes":[
            {"id":"history","title":"","content":{"type":"list","header":[{"text":"Subject","weight":1}],"rows":[{"id":"commit","text":"Selected"}],"on_select":"select","on_activate":"open"}},
            {"id":"new","title":"New","content":{"type":"label","text":"new"}},
            {"id":"old","title":"Old","content":{"type":"label","text":"old"}}
        ]
    })).unwrap()
}

#[test]
fn nested_windows_keep_summary_and_equal_diff_panes_inside_both_borders() {
    let frame = nested_history_frame();
    frame.validate().unwrap();
    let mut panel = NativePanel::new(&frame, 1, "");
    panel.layout(Rect {
        x: 5,
        y: 3,
        w: 100,
        h: 40,
    });
    let summary = panel.pane_area("history").unwrap();
    let new = panel.pane_area("new").unwrap();
    let old = panel.pane_area("old").unwrap();
    assert_eq!((summary.x, summary.y, summary.w, summary.h), (7, 5, 96, 2));
    assert_eq!((new.x, new.y, new.w, new.h), (9, 9, 46, 30));
    assert_eq!((old.x, old.y, old.w, old.h), (55, 9, 46, 30));
    assert_eq!(
        panel.body_area("history").map(|area| (area.y, area.h)),
        Some((6, 1))
    );
    for width in 0..9 {
        for height in 0..9 {
            panel.layout(Rect {
                x: 5,
                y: 3,
                w: width,
                h: height,
            });
            assert!(panel.areas.values().all(|area| area.x >= 5
                && area.y >= 3
                && area.x + area.w <= 5 + width
                && area.y + area.h <= 3 + height));
        }
    }
}

#[test]
fn native_list_columns_keep_author_and_time_slots_under_long_references() {
    use nanobug_plugin_sdk::panel::ListColumn;
    let mut columns =
        [("subject", 5), ("refs", 3), ("author", 2), ("time", 3)].map(|(text, weight)| {
            ListColumn {
                text: text.into(),
                weight,
            }
        });
    for width in [8, 11, 19, 32, 80, 160] {
        let original = super::layout::column_slots(&columns, width);
        columns[1].text = "refs/remotes/origin/very-long-reference/".repeat(100);
        let long = super::layout::column_slots(&columns, width);
        assert_eq!(original, long, "reference length must not move author/time");
        assert_eq!(long.len(), 4);
        assert!(long.iter().all(|slot| !slot.is_empty()));
        assert!(long.windows(2).all(|pair| pair[0].end <= pair[1].start));
        assert_eq!(long.last().unwrap().end, width);
        if width >= 11 {
            assert!(long.iter().all(|slot| slot.len() >= 2));
        }
    }
    for width in 0..8 {
        let slots = super::layout::column_slots(&columns, width);
        assert!(
            slots
                .iter()
                .all(|slot| slot.start <= slot.end && slot.end <= width)
        );
    }
}

#[test]
fn difference_navigation_groups_adjacent_lines_across_colours() {
    let marks = [
        (5, 6, ChangeKind::Added),
        (2, 3, ChangeKind::Deleted),
        (3, 4, ChangeKind::Modified),
        (8, 10, ChangeKind::Added),
        (9, 11, ChangeKind::Modified),
    ]
    .map(|(start, end, kind)| LineMark { start, end, kind });
    assert_eq!(difference_starts(&marks), vec![2, 5, 8]);
}

fn frame() -> Panel {
    Panel {
        id: "native-tests".into(),
        layout: Layout::Pane { id: "text".into() },
        panes: vec![nanobug_plugin_sdk::panel::Pane {
            id: "text".into(),
            title: String::new(),
            content: Content::Text {
                document: nanobug_plugin_sdk::panel::TextDocument {
                    id: "doc".into(),
                    ..Default::default()
                },
            },
            bindings: vec![],
            on_focus: None,
        }],
        focus: Some("text".into()),
        ..Default::default()
    }
}

#[test]
fn saving_freezes_input_immediately_and_unlocks_the_same_document() {
    let mut frame = frame();
    frame
        .action_locks
        .insert("save".into(), vec!["text".into()]);
    let mut panel = NativePanel::new(&frame, 1, "");
    panel.editor_mut().unwrap().edit(|vim, _| {
        vim.mode = Mode::Insert;
        nanobug::vim::Action::None
    });
    assert!(panel.accepts_text());
    panel.lock_action("save");
    assert!(!panel.accepts_text());
    panel.text("late");
    assert_eq!(panel.editor().unwrap().vim().doc.text, "");
    frame.revision += 1;
    frame.locked_panes.push("text".into());
    panel.sync(&frame, 1, "");
    assert!(!panel.accepts_text());
    frame.revision += 1;
    frame.locked_panes.clear();
    panel.sync(&frame, 1, "");
    panel.text("kept");
    assert_eq!(panel.editor().unwrap().vim().doc.text, "kept");
    assert_eq!(panel.editor().unwrap().vim().doc.revision, 1);
}

#[test]
fn hidden_pane_and_closed_menu_springs_do_not_schedule_frames() {
    let mut panel = NativePanel::new(&frame(), 1, "");
    panel.layout(Rect {
        x: 0,
        y: 0,
        w: 80,
        h: 24,
    });
    panel.menu_scroll.request(20, 100, 1.);
    let mut hidden = PaneState::default();
    hidden.scroll.request(20, 100, 1.);
    panel.panes.insert("hidden".into(), hidden);
    assert!(!panel.scrolling());
    panel
        .panes
        .get_mut("text")
        .unwrap()
        .scroll
        .request(20, 100, 1.);
    assert!(panel.scrolling());
    panel.areas.get_mut("text").unwrap().h = 1;
    assert!(!panel.scrolling());
}
