//! Project shortcuts and strip overflow regressions.

use super::*;

/// History reserves Alt+H while Ctrl+Alt+H still reorders projects.
#[test]
fn project_shortcuts_select_and_reorder_independently() {
    assert_eq!(
        ProjectShortcut::resolve(&Keystroke::parse("alt-k").unwrap()),
        Some(ProjectShortcut::Select(-1))
    );
    for (keys, expected) in [
        (["alt-h", "alt-t"], None),
        (["alt-l", "alt-j"], Some(ProjectShortcut::Select(1))),
        (
            ["ctrl-alt-h", "ctrl-alt-k"],
            Some(ProjectShortcut::Move(-1)),
        ),
        (["ctrl-alt-l", "ctrl-alt-j"], Some(ProjectShortcut::Move(1))),
        (["alt-shift-h", "ctrl-l"], None),
        (["alt-home", "alt-end"], None),
    ] {
        for key in keys {
            assert_eq!(
                ProjectShortcut::resolve(&Keystroke::parse(key).unwrap()),
                expected
            );
        }
    }
    assert_eq!(
        ProjectShortcut::resolve(&Keystroke::parse("ctrl-alt-home").unwrap()),
        Some(ProjectShortcut::First)
    );
    assert_eq!(
        ProjectShortcut::resolve(&Keystroke::parse("ctrl-alt-end").unwrap()),
        Some(ProjectShortcut::Last)
    );
}

/// Reserve room for both indicators and keep the active name visible even when it must clip.
#[test]
fn tab_range_accounts_for_hidden_counts_on_both_sides() {
    let widths = [9 * UNITS_PER_COLUMN; 18];
    assert_eq!(project_tabs(&widths, 61, 0, 0).visible, 0..5);
    assert_eq!(project_tabs(&widths, 62, 0, 5).visible, 2..6);
    assert_eq!(project_tabs(&widths, 61, 1, 17).visible, 13..18);
    assert_eq!(
        project_tabs(&[9, 100, 9].map(|width| width * UNITS_PER_COLUMN), 60, 0, 1).visible,
        1..2
    );
    assert_eq!(project_tabs(&widths, 400, 14, 17).visible, 0..18);
}

/// Page hits include the padded selection blocks and leave the pipe between them free.
#[test]
fn pages_use_the_right_side_of_the_caption() {
    let spacing = TextSpacing::new(
        std::sync::Arc::new(gpui::NoopTextSystem::new()),
        gpui::FontId(0),
        16.,
        9.,
    );
    let cols = 40;
    let mut frame = Frame::new(cols, 1);
    let mut covered = Frame::new(cols, 1);
    let layout = pages::draw(&mut frame, &mut covered, cols, 1, 0, &spacing);
    assert_eq!(layout.project_cols, cols);
    assert!(layout.targets.is_empty());
    assert!(layout.selection.is_none());

    let page_slots = |count, active| {
        let layout = pages::draw(
            &mut Frame::new(cols, 1),
            &mut Frame::new(cols, 1),
            cols,
            count,
            active,
            &spacing,
        );
        let ranges = layout.targets;
        assert!(
            ranges
                .iter()
                .any(|(index, hit)| *index == active && Some(hit) == layout.selection.as_ref())
        );
        (layout.project_cols, ranges)
    };
    let (project_cols, ranges) = page_slots(3, 1);
    assert_eq!(project_cols, 29);
    assert_eq!(ranges.len(), 3);
    for ((index, actual), (expected_index, expected)) in ranges.iter().zip([
        (0, 31.0..(100. / 3.)),
        (1, (103. / 3.)..(110. / 3.)),
        (2, (113. / 3.)..40.0),
    ]) {
        assert_eq!(*index, expected_index);
        assert!((actual.start as f64 / UNITS_PER_COLUMN as f64 - expected.start).abs() < 0.002);
        assert!((actual.end as f64 / UNITS_PER_COLUMN as f64 - expected.end).abs() < 0.002);
    }

    let (_, overflow) = page_slots(90, 45);
    assert!(overflow[0].1.start >= cols / 2 * UNITS_PER_COLUMN);
    assert!(overflow[0].0 < 45 && overflow.last().unwrap().0 > 45);
    assert!(overflow.iter().any(|(index, _)| *index == 45));
    assert_eq!(overflow.last().unwrap().1.end, cols * UNITS_PER_COLUMN);
    assert!(
        overflow
            .windows(2)
            .all(|pair| pair[0].1.end <= pair[1].1.start)
    );
}
