//! Native retained-state regression cases.
use super::input::difference_starts;
use super::*;
use nanobug_plugin_sdk::panel::{ChangeKind, LineMark};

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
