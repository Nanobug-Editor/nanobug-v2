//! Double clicks retain their first row while native accordion geometry changes.
use super::*;

/// Build two real native trees with a compact remote list below the expanded local list.
fn sidebar(expanded: bool) -> Panel {
    let rows: Vec<_> = (0..30)
        .map(|index| {
            json!({
                "id":format!("ref-{index}"), "text":format!("branch-{index}")
            })
        })
        .collect();
    serde_json::from_value(json!({
        "id":"git", "revision":if expanded { 2 } else { 1 },
        "focus":if expanded { "remote" } else { "local" },
        "focus_revision":if expanded { 2 } else { 1 },
        "layout":{"type":"split","axis":"vertical","children":[
            {"size":if expanded { json!({"type":"fixed","value":6}) } else { json!({"type":"flex","value":1}) },
             "node":{"type":"pane","id":"local"}},
            {"size":if expanded { json!({"type":"flex","value":1}) } else { json!({"type":"fixed","value":6}) },
             "node":{"type":"pane","id":"remote"}}
        ]},
        "panes":[
            {"id":"local","title":"Local","content":{"type":"list","rows":[{"id":"main","text":"main"}]}},
            {"id":"remote","title":"Remote","on_focus":"section",
             "bindings":[{"key":"DoubleClick","action":"enter-reference"}],
             "content":{"type":"list","rows":rows,"selected":if expanded { Some("ref-0") } else { None },
                "on_select":"select","on_activate":"enter-reference"}}
        ]
    })).unwrap()
}

/// Apply the same native metrics and initial layout used for subsequent pointer hit tests.
fn fixture() -> (NativePanel, TextSpacing, Metrics, Rect) {
    let metrics = Metrics {
        cw: 9.,
        lh: 22.,
        font_size: 16.,
        origin: gpui::point(gpui::px(0.), gpui::px(0.)),
    };
    let spacing = TextSpacing::new(
        std::sync::Arc::new(gpui::NoopTextSystem::new()),
        gpui::FontId(0),
        16.,
        9.,
    );
    let area = Rect {
        x: 0,
        y: 0,
        w: 40,
        h: 24,
    };
    let frame = sidebar(false);
    frame.validate().unwrap();
    let mut native = NativePanel::new(&frame, 1, "");
    native.layout(area);
    native.advance(&spacing, ScrollInput::Advance, ScrollInput::Advance, 0.);
    (native, spacing, metrics, area)
}

/// Capture a real list row before its first-click section callback changes the sidebar layout.
fn first_click(native: &mut NativePanel, spacing: &TextSpacing, metrics: Metrics) -> Point<Pixels> {
    let body = native.body_area("remote").unwrap();
    let position = metrics.at(body.x as f32 + 2.5, body.y as f32 + 0.5);
    let effects = native.press(position, 1, metrics, spacing, 1.);
    assert!(effects.iter().any(|effect| matches!(effect,
        Effect::Action { action, argument, .. } if action=="select" && argument["id"]=="ref-0")));
    position
}

/// The second press must never select the different row now underneath the same screen pixel.
#[test]
fn native_double_click_preserves_first_row_after_sidebar_reflow() {
    let (mut native, spacing, metrics, area) = fixture();
    let position = first_click(&mut native, &spacing, metrics);
    native.sync(&sidebar(true), 1, "");
    native.layout(area);
    native.advance(&spacing, ScrollInput::Advance, ScrollInput::Advance, 1.05);
    let effects = native.press(position, 2, metrics, &spacing, 1.1);
    assert!(
        matches!(effects.as_slice(), [Effect::Action { pane, action, argument }]
        if pane=="remote" && action=="enter-reference" && argument["id"]=="ref-0")
    );
    assert_eq!(native.panes["remote"].selected.as_deref(), Some("ref-0"));
}

/// A top sidebar keeps its origin while expanding and following a newly clicked cached row.
#[test]
fn native_double_click_preserves_scrolled_row_across_two_selection_replies() {
    let (mut native, spacing, metrics, area) = fixture();
    let mut compact = sidebar(false);
    let Layout::Split { children, .. } = &mut compact.layout else {
        panic!()
    };
    children.reverse();
    compact.revision = 3;
    let Content::List { selected, .. } = &mut compact.panes[1].content else {
        panic!()
    };
    *selected = Some("ref-3".into());
    native.sync(&compact, 1, "");
    native.layout(area);
    native
        .panes
        .get_mut("remote")
        .unwrap()
        .scroll
        .y_mut()
        .snap(5, 1.);
    let body = native.body_area("remote").unwrap();
    let position = metrics.at(body.x as f32 + 2.5, body.y as f32 + 0.5);
    let effects = native.press(position, 1, metrics, &spacing, 1.);
    assert!(effects.iter().any(
        |effect| matches!(effect, Effect::Action { action, argument, .. }
        if action=="select" && argument["id"]=="ref-5")
    ));
    let mut expanded = sidebar(true);
    let Layout::Split { children, .. } = &mut expanded.layout else {
        panic!()
    };
    children.reverse();
    expanded.revision = 4;
    let Content::List { selected, .. } = &mut expanded.panes[1].content else {
        panic!()
    };
    *selected = Some("ref-3".into());
    native.sync(&expanded, 1, ""); // on_focus reply still carries the old published selection.
    native.layout(area);
    assert_eq!(native.panes["remote"].selected.as_deref(), Some("ref-5"));
    let Content::List { selected, .. } = &mut expanded.panes[1].content else {
        panic!()
    };
    *selected = Some("ref-5".into());
    expanded.revision = 5;
    native.sync(&expanded, 1, ""); // on_select then acknowledges the clicked row.
    native.layout(area);
    native.advance(&spacing, ScrollInput::Advance, ScrollInput::Advance, 1.05);
    native.advance(&spacing, ScrollInput::Advance, ScrollInput::Advance, 1.4);
    assert_eq!(body.y, native.body_area("remote").unwrap().y);
    assert_ne!(body.h, native.body_area("remote").unwrap().h);
    let effects = native.press(position, 2, metrics, &spacing, 1.45);
    assert!(
        matches!(effects.as_slice(), [Effect::Action { action, argument, .. }]
        if action=="enter-reference" && argument["id"]=="ref-5")
    );
}

/// Cursor following alone can move row hit targets without changing any pane rectangle.
#[test]
fn native_double_click_preserves_first_row_after_scroll_only() {
    let (mut native, spacing, metrics, _) = fixture();
    let position = first_click(&mut native, &spacing, metrics);
    native
        .panes
        .get_mut("remote")
        .unwrap()
        .scroll
        .y_mut()
        .snap(3, 1.05);
    let effects = native.press(position, 2, metrics, &spacing, 1.1);
    assert!(
        matches!(effects.as_slice(), [Effect::Action { action, argument, .. }]
        if action=="enter-reference" && argument["id"]=="ref-0")
    );
}

/// Invalidated captures consume the second press rather than selecting or activating its new hit.
#[test]
fn native_double_click_does_not_activate_invalidated_reflow_targets() {
    for invalidation in [
        "removed",
        "disabled",
        "binding",
        "focus",
        "selection",
        "hidden",
    ] {
        let (mut native, spacing, metrics, area) = fixture();
        let position = first_click(&mut native, &spacing, metrics);
        let mut expanded = sidebar(true);
        let Content::List { rows, selected, .. } = &mut expanded.panes[1].content else {
            panic!()
        };
        match invalidation {
            "removed" => {
                rows.drain(..1);
            }
            "disabled" => rows[0].disabled = true,
            "selection" => *selected = Some("ref-1".into()),
            "binding" => expanded.panes[1].bindings[0].action = "different-action".into(),
            "focus" => expanded.focus = Some("local".into()),
            _ => {}
        }
        native.sync(&expanded, 1, "");
        native.layout(area);
        if invalidation == "hidden" {
            native.panes.get_mut("remote").unwrap().fixed_rows = Some(0);
        }
        let selected = native.panes["remote"].selected.clone();
        assert!(
            native.press(position, 2, metrics, &spacing, 1.1).is_empty(),
            "{invalidation}"
        );
        assert_eq!(native.panes["remote"].selected, selected, "{invalidation}");
    }
}

/// Unmoved double clicks and directory IDs keep the existing explicit action contract.
#[test]
fn native_double_click_keeps_ordinary_selection_and_directory_actions() {
    for id in ["ref-0", "dir:remote:origin"] {
        let (mut native, spacing, metrics, area) = fixture();
        let mut frame = sidebar(false);
        frame.revision = 3;
        let Content::List { rows, .. } = &mut frame.panes[1].content else {
            panic!()
        };
        rows[0].id = id.into();
        if id.starts_with("dir:") {
            rows[0].expanded = Some(false);
        }
        native.sync(&frame, 1, "");
        native.layout(area);
        let body = native.body_area("remote").unwrap();
        let position = metrics.at(body.x as f32 + 2.5, body.y as f32 + 0.5);
        let effects = native.press(position, 1, metrics, &spacing, 1.);
        assert!(!effects.iter().any(
            |effect| matches!(effect, Effect::Action { action, .. } if action=="enter-reference")
        ));
        let effects = native.press(position, 2, metrics, &spacing, 1.1);
        assert!(
            matches!(effects.as_slice(), [Effect::Action { action, argument, .. }]
            if action=="enter-reference" && argument["id"]==id)
        );
        assert!(native.press(position, 3, metrics, &spacing, 1.2).iter()
            .all(|effect| !matches!(effect, Effect::Action { action, .. } if action=="enter-reference")));
    }
}
