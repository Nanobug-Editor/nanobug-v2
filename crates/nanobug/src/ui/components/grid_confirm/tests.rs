use super::{ConfirmLayout, ConfirmRow, GridConfirm};
use crate::ui::{components::grid_shortcut::GridShortcut, grid_geometry::Rect, text::TextSpacing};
use gpui::{FontId, NoopTextSystem};
use std::sync::Arc;

/// Fixed font metrics make clipping and gaps independent of the system font.
fn spacing() -> TextSpacing {
    TextSpacing::new(Arc::new(NoopTextSystem::new()), FontId(0), 16., 9.)
}

/// All visible columns answer the same way as the translated mnemonic.
#[test]
fn localized_buttons_share_visible_hit_targets() {
    let spacing = spacing();
    let area = Rect {
        x: 17,
        y: 9,
        w: 44,
        h: 6,
    };
    for captions in [["&Yes", "&No"], ["是(&Y)", "否(&N)"]] {
        let choices = GridConfirm::new(
            [true, false]
                .into_iter()
                .zip(captions.map(GridShortcut::localized_button)),
        );
        let layout = choices.layout(
            area,
            ConfirmRow::bottom(1).columns(4..40).centered(),
            &spacing,
        );
        let buttons = layout.buttons();
        assert_eq!(buttons.len(), 2);
        assert_eq!(buttons[1].columns.start - buttons[0].columns.end, 2);
        assert!((buttons[0].columns.start - 4).abs_diff(40 - buttons[1].columns.end) <= 1);
        for (button, (key, expected)) in buttons.iter().zip([("y", true), ("N", false)]) {
            assert_eq!(button.row, 4);
            assert_eq!(button.action, expected);
            assert_eq!(choices.key(key), Some(button.action));
            assert!(button.caption.matches(key));
            assert_eq!(buttons.iter().filter(|b| b.caption.matches(key)).count(), 1);
            for col in button.columns.clone() {
                let cell = (area.x + col, area.y + button.row);
                assert_eq!(layout.click(cell, 1), Some(expected));
                assert_eq!(layout.click(cell, 0), None);
                assert_eq!(layout.click(cell, 2), None);
                assert_eq!(layout.hit((cell.0, cell.1 + 1)), None);
                assert_eq!(layout.hit((cell.0, cell.1 - 1)), None);
            }
            assert_eq!(layout.hit((area.x + button.columns.end, area.y + 4)), None);
        }
        let clipped = choices.layout(area, ConfirmRow::at(0).columns(2..4), &spacing);
        assert_eq!(clipped.buttons().len(), 1);
        assert_eq!(clipped.buttons()[0].columns, 2..4);
        assert_eq!(clipped.hit((area.x + 3, area.y)), Some(true));
        assert_eq!(clipped.hit((area.x + 4, area.y)), None);
    }
}

/// Physical keys retain the clickable padding of the original prompt.
#[test]
fn enter_escape_and_inline_buttons_use_their_own_rows() {
    let spacing = spacing();
    let area = Rect {
        x: 7,
        y: 11,
        w: 30,
        h: 7,
    };
    let confirm = GridConfirm::enter_escape();
    let mut layout = ConfirmLayout::new(area);
    layout.add(&confirm, ConfirmRow::at(1).columns(10..28), &spacing);
    for (button, (key, col, expected)) in layout
        .buttons()
        .iter()
        .zip([("enter", 10, true), ("escape", 27, false)])
    {
        assert_eq!(button.action, expected);
        assert_eq!(confirm.key(key), layout.hit((area.x + col, area.y + 1)));
        assert!(button.caption.matches(key));
        assert_eq!(
            layout
                .buttons()
                .iter()
                .filter(|b| b.caption.matches(key))
                .count(),
            1
        );
        assert_eq!(layout.hit((area.x + col, area.y + 1)), Some(expected));
    }
    assert_eq!(layout.hit((area.x + 19, area.y + 1)), None);
    let footer = GridConfirm::new([(false, GridShortcut::assigned_label("&No", None))]);
    layout.add(&footer, ConfirmRow::bottom(0).columns(10..28), &spacing);
    assert_eq!(layout.buttons().len(), 3);
    assert_eq!(layout.hit((area.x + 10, area.y + 6)), Some(false));
    assert_eq!(layout.hit((area.x + 10, area.y + 1)), Some(true));
    assert_eq!(layout.hit((area.x + 10, area.y + 2)), None);
}

/// No target may survive outside a resized frame, even with oversized insets or gaps.
#[test]
fn collapsed_and_clipped_rows_never_hit_a_neighbor() {
    let spacing = spacing();
    let choices = GridConfirm::enter_escape();
    for w in 0..24 {
        for h in 0..5 {
            let area = Rect { x: 5, y: 3, w, h };
            for row in [
                ConfirmRow::bottom(h),
                ConfirmRow::at(h),
                ConfirmRow::bottom(usize::MAX),
            ] {
                let layout = choices.layout(area, row, &spacing);
                assert!(layout.buttons().is_empty());
                assert_eq!(layout.hit((area.x + 2, area.y)), None);
            }
            let layout = choices.layout(area, ConfirmRow::bottom(1), &spacing);
            assert_eq!(layout.buttons().is_empty(), h < 2 || w <= 4);
            for button in layout.buttons() {
                assert_eq!(button.row + 2, h);
                assert!(button.columns.start >= 2 && button.columns.end <= w - 2);
            }
            let row = ConfirmRow::bottom(0).columns(0..usize::MAX).gap(usize::MAX);
            let layout = choices.layout(area, row, &spacing);
            assert_eq!(layout.buttons().len(), usize::from(w > 0 && h > 0));
            for button in layout.buttons() {
                assert!(button.columns.end <= w);
                assert_eq!(button.row + 1, h);
            }
            for cell in [(4, 3), (5, 2), (5 + w, 3), (5, 3 + h)] {
                assert_eq!(layout.hit(cell), None);
            }
        }
    }
}
