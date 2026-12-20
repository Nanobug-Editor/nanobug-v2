use super::{GridView, ScrollMode};
use nanobug::animation::scroll::ScrollInput;

/// Property spellings match the public none/auto/scroll contract exactly.
#[test]
fn axis_properties_use_lowercase_values() {
    for (text, mode) in [
        ("none", ScrollMode::None),
        ("auto", ScrollMode::Auto),
        ("scroll", ScrollMode::Scroll),
    ] {
        assert_eq!(
            serde_json::from_value::<ScrollMode>(serde_json::json!(text)).unwrap(),
            mode
        );
        assert_eq!(serde_json::to_value(mode).unwrap(), text);
    }
}

/// One shared view retains the fourth/eighth-cell navigation rules on both independent axes.
#[test]
fn editor_list_and_tree_defaults_use_the_same_edge_thresholds() {
    let mut view = GridView::default().scroll_x(ScrollMode::Auto);
    view.y_mut().snap(10, 0.);
    view.x_mut().snap(10, 0.);
    for row in [25, 26] {
        view.y_mut()
            .track_rows(ScrollInput::Reveal, Some(row), 20, 100, 0.);
        assert_eq!(view.y().target(), 10);
    }
    view.y_mut()
        .track_rows(ScrollInput::Reveal, Some(27), 20, 100, 0.);
    assert_eq!(view.y().target(), 11);
    for col in [31, 32] {
        view.x_mut()
            .track_columns(ScrollInput::Reveal, Some(col..col + 1), 30, Some(100), 0.);
        assert_eq!(view.x().target(), 10);
    }
    view.x_mut()
        .track_columns(ScrollInput::Reveal, Some(33..34), 30, Some(100), 0.);
    assert_eq!(view.x().target(), 11);
}

/// Wheel-led views can preserve focus offscreen, and navigation takes ownership back.
#[test]
fn wheel_ownership_is_independent_between_views_and_axes() {
    let mut view = GridView::default().scroll_x(ScrollMode::Auto);
    let mut peer = GridView::default();
    peer.y_mut()
        .track_rows(ScrollInput::Reveal, Some(0), 10, 100, 0.);
    view.y_mut()
        .track_rows(ScrollInput::Wheel(30), None, 10, 100, 0.);
    view.x_mut()
        .track_columns(ScrollInput::Wheel(30), None, 10, Some(100), 0.);
    view.y_mut()
        .track_rows(ScrollInput::Advance, None, 10, 100, 0.5);
    view.x_mut()
        .track_columns(ScrollInput::Advance, None, 10, Some(100), 0.5);
    assert_eq!((view.x().position(), view.y().position()), (30., 30.));
    assert_eq!(peer.y().position(), 0.);
    view.x_mut()
        .track_columns(ScrollInput::Reveal, Some(2..3), 10, Some(100), 0.6);
    assert!(view.x().target() <= 2);
    assert_eq!(view.y().target(), 30);
}

/// Burst frequency must not change the final fourth-row caret margin.
#[test]
fn wheel_bursts_keep_fourth_row_after_settling() {
    for interval in [12, 1] {
        let mut view = GridView::default();
        let mut caret = Some(8);
        for tick in 0..(interval * 30 + 120) {
            let input = if tick < interval * 30 && tick % interval == 0 {
                ScrollInput::Wheel(3)
            } else {
                ScrollInput::Advance
            };
            caret = view
                .y_mut()
                .track_rows(input, caret, 40, 500, tick as f64 / 120.)
                .0;
        }
        assert_eq!(view.y().target(), 90);
        assert_eq!(
            caret.unwrap() - view.y().first_cell(),
            3,
            "interval {interval}"
        );
    }
}

/// A disabled axis rejects every source of motion, including linked viewports and restores.
#[test]
fn disabled_axis_never_moves_or_carries_the_caret() {
    let mut view = GridView::default().scroll_y(ScrollMode::None);
    for input in [
        ScrollInput::Wheel(20),
        ScrollInput::Reveal,
        ScrollInput::Position(20),
        ScrollInput::PositionWithTail(20),
    ] {
        assert_eq!(
            view.y_mut().track_rows(input, Some(50), 12, 100, 0.).0,
            Some(50)
        );
        assert_eq!(view.y().target(), 0);
        assert!(!view.y().accepts_scroll());
    }
    view.x_mut().snap(20, 0.);
    view.y_mut().follow(10.5, 100, true, 0.);
    view.y_mut().request(10, 100, 0.);
    view.y_mut().advance(1.);
    assert_eq!(view.x().position(), 0.);
    assert_eq!(view.y().position(), 0.);
    assert!(!view.is_active());
}

/// Scroll always accepts input but does not create blank scrolling space.
#[test]
fn auto_and_scroll_differ_in_capability_not_content_bounds() {
    for mode in [ScrollMode::Auto, ScrollMode::Scroll] {
        let mut view = GridView::default().scroll_x(mode).scroll_y(mode);
        view.y_mut()
            .track_rows(ScrollInput::Wheel(10), None, 20, 5, 0.);
        view.x_mut()
            .track_columns(ScrollInput::Wheel(10), None, 20, Some(5), 0.);
        assert_eq!(view.y().accepts_scroll(), mode == ScrollMode::Scroll);
        assert_eq!(view.x().accepts_scroll(), mode == ScrollMode::Scroll);
        assert_eq!((view.x().target(), view.y().target()), (0, 0));
        view.y_mut()
            .track_rows(ScrollInput::Wheel(100), None, 10, 30, 1.);
        view.x_mut()
            .track_columns(ScrollInput::Wheel(100), None, 10, Some(30), 1.);
        assert_eq!((view.x().target(), view.y().target()), (20, 20));
        assert!(view.y().accepts_scroll() && view.x().accepts_scroll());
    }
}

/// Resizing, removing content and disabling an axis stop obsolete animations independently.
#[test]
fn resize_empty_and_disable_reset_only_the_affected_axis() {
    let mut view = GridView::default().scroll_x(ScrollMode::Auto);
    view.y_mut()
        .track_rows(ScrollInput::Wheel(10), None, 10, 100, 0.);
    view.x_mut()
        .track_columns(ScrollInput::Wheel(12), None, 20, Some(100), 0.);
    view.set_scroll_y(ScrollMode::None, 0.02);
    assert_eq!(view.y().target(), 0);
    assert_eq!(view.x().target(), 12);
    view.x_mut()
        .track_columns(ScrollInput::Advance, None, 120, Some(100), 0.04);
    assert_eq!(view.x().position(), 0.);
    view.x_mut().snap(40, 0.04);
    view.x_mut()
        .track_columns(ScrollInput::Reveal, Some(5..6), 120, Some(100), 0.04);
    assert_eq!(
        view.x().target(),
        0,
        "resize during caret-follow also removes obsolete overflow"
    );
    view.set_scroll_y(ScrollMode::Auto, 0.04);
    view.y_mut()
        .track_rows(ScrollInput::Reveal, Some(50), 0, 100, 0.05);
    assert!(view.rows(100, 0).range().is_empty());
    view.y_mut()
        .track_rows(ScrollInput::Advance, None, 10, 0, 0.06);
    assert!(!view.is_active());
}

/// Fractional content coordinates are shared by the list renderer and pointer routing.
#[test]
fn row_clipping_and_hit_testing_share_one_sample() {
    let mut view = GridView::default();
    view.y_mut().follow(4.5, 20, true, 0.);
    let rows = view.rows(24, 3);
    assert_eq!(rows.range(), 4..8);
    assert_eq!(rows.hit(0.49), Some(4));
    assert_eq!(rows.hit(0.5), Some(5));
    assert_eq!(rows.hit(2.99), Some(7));
    assert_eq!(rows.hit(3.), None);
    assert_eq!(rows.hit(-0.1), None);
}
