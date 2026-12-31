//! Selection seen by native menu callbacks after scrolling a grouped list.
use super::*;

fn list() -> Panel {
    serde_json::from_value(json!({
        "id":"wheel", "focus":"list", "layout":{"type":"pane","id":"list"},
        "selection_groups":{"list":"list"}, "metadata_actions":["inspect"],
        "panes":[{"id":"list","title":"Entries","bindings":[
            {"key":"m","action":"inspect"},{"key":"ContextMenu","action":"inspect"}
        ],"content":{"type":"list","selected":"0",
            "rows":(0..40).map(|i| json!({"id":i.to_string(),"text":format!("Entry {i}")})).collect::<Vec<_>>()
        }}]
    })).unwrap()
}

fn layout(frame: &Panel) -> (NativePanel, TextSpacing) {
    frame.validate().unwrap();
    let spacing = TextSpacing::new(
        std::sync::Arc::new(gpui::NoopTextSystem::new()),
        gpui::FontId(0),
        16.,
        9.,
    );
    let mut panel = NativePanel::new(frame, 1, "");
    panel.layout(Rect {
        x: 0,
        y: 0,
        w: 80,
        h: 12,
    });
    panel.advance(&spacing, ScrollInput::Advance, ScrollInput::Advance, 0.);
    (panel, spacing)
}

fn scroll(panel: &mut NativePanel, spacing: &TextSpacing, rows: isize, now: f64) {
    let metrics = cursor_metrics();
    let effects = panel.scroll_at(
        metrics.at(4.5, 3.5),
        metrics,
        spacing,
        ScrollInput::Wheel(rows),
        ScrollInput::Advance,
        now,
    );
    assert!(effects.is_empty());
}

fn menu(effects: Vec<Effect>) -> Value {
    let [
        Effect::Action {
            pane,
            action,
            argument,
        },
    ] = effects.as_slice()
    else {
        panic!("expected one menu action")
    };
    assert_eq!(pane, "list");
    assert_eq!(action, "inspect");
    json!([
        argument["id"],
        argument["selected"],
        argument["selected_ids"]
    ])
}

fn keyboard_menu(panel: &mut NativePanel) -> Value {
    let control = panel
        .controls()
        .into_iter()
        .find(|c| c.keys == ["m"])
        .unwrap();
    menu(panel.activate_control(&control).unwrap())
}

#[test]
fn wheel_single_selection_targets_the_visible_row_by_keyboard_and_pointer() {
    let (mut panel, spacing) = layout(&list());
    panel.select_list(ListStep::Relative(1), 0.1);
    assert_eq!(keyboard_menu(&mut panel), json!(["1", "1", ["1"]]));
    scroll(&mut panel, &spacing, 20, 1.);
    panel.advance(&spacing, ScrollInput::Advance, ScrollInput::Advance, 5.);
    let metrics = cursor_metrics();
    let (x, y, _, _, visible) = panel.caret(&spacing, metrics).unwrap();
    assert!(visible && !panel.scrolling());
    let expected = json!(["23", "23", ["23"]]);
    assert_eq!(keyboard_menu(&mut panel), expected);
    assert_eq!(
        menu(panel.context_request(metrics.at(x + 2.5, y + 0.5), metrics)),
        expected
    );
}

#[test]
fn wheel_visual_selection_extends_and_reverses_without_disabled_rows() {
    let mut frame = serde_json::to_value(list()).unwrap();
    frame["panes"][0]["content"]["rows"][4]["disabled"] = json!(true);
    let (mut panel, spacing) = layout(&serde_json::from_value(frame).unwrap());
    for key in ["j", "V"] {
        panel.key(
            &Keystroke::parse(key).unwrap(),
            &spacing,
            Path::new("."),
            0.1,
        );
    }
    scroll(&mut panel, &spacing, 10, 1.);
    scroll(&mut panel, &spacing, 10, 1.02);
    panel.advance(&spacing, ScrollInput::Advance, ScrollInput::Advance, 5.);
    let ids: Vec<_> = (1..=23)
        .filter(|i| *i != 4)
        .map(|i| i.to_string())
        .collect();
    assert_eq!(keyboard_menu(&mut panel), json!(["23", "23", ids]));
    scroll(&mut panel, &spacing, -500, 6.);
    panel.advance(&spacing, ScrollInput::Advance, ScrollInput::Advance, 10.);
    scroll(&mut panel, &spacing, -1, 11.);
    assert_eq!(
        keyboard_menu(&mut panel),
        json!(["6", "6", ["1", "2", "3", "5", "6"]])
    );
    assert!(!panel.scrolling());
}

fn split(baseline: &str) -> Panel {
    let mut frame = list();
    let mut sibling = frame.panes[0].clone();
    sibling.id = "related".into();
    frame.panes.push(sibling);
    frame
        .selection_groups
        .insert("related".into(), baseline.into());
    frame.layout = serde_json::from_value(json!({
        "type":"split","axis":"horizontal","children":[
            {"size":{"type":"flex","value":1},"node":{"type":"pane","id":"list"}},
            {"size":{"type":"flex","value":1},"node":{"type":"pane","id":"related"}}
        ]
    }))
    .unwrap();
    frame
}

#[test]
fn wheel_over_a_sibling_list_preserves_the_focused_selection_group() {
    let (mut panel, spacing) = layout(&split("list"));
    panel.select_list(ListStep::Relative(1), 0.1);
    let metrics = cursor_metrics();
    let position = metrics.at(55.5, 3.5);
    panel.scroll_at(
        position,
        metrics,
        &spacing,
        ScrollInput::Wheel(20),
        ScrollInput::Advance,
        1.,
    );
    assert!(panel.scrolling());
    panel.advance(&spacing, ScrollInput::Advance, ScrollInput::Advance, 5.);
    assert_eq!(panel.focus(), "list");
    assert_eq!(keyboard_menu(&mut panel), json!(["1", "1", ["1"]]));
    panel.step_focus("right", &spacing);
    assert_eq!(panel.selection_context()["id"], "23");
}

#[test]
fn wheel_updates_an_independent_list_without_moving_focus() {
    let (mut panel, spacing) = layout(&split("related"));
    panel.select_list(ListStep::Relative(1), 0.1);
    panel.step_focus("right", &spacing);
    panel.select_list(ListStep::Relative(2), 0.2);
    scroll(&mut panel, &spacing, 20, 1.);
    panel.advance(&spacing, ScrollInput::Advance, ScrollInput::Advance, 5.);
    assert_eq!(panel.focus(), "related");
    assert_eq!(panel.selection_context()["id"], "2");
    panel.step_focus("left", &spacing);
    assert_eq!(keyboard_menu(&mut panel), json!(["23", "23", ["23"]]));
}

#[test]
fn built_in_scroll_selection_is_delivered_once_per_changed_row() {
    let mut frame = list();
    frame.selection_groups.clear();
    let Content::List { on_select, .. } = &mut frame.panes[0].content else {
        unreachable!()
    };
    *on_select = Some("browse".into());
    let (mut panel, spacing) = layout(&frame);
    scroll(&mut panel, &spacing, 20, 1.);
    panel.advance(&spacing, ScrollInput::Advance, ScrollInput::Advance, 5.);
    let effects = panel.take_scroll_selections();
    let [
        Effect::Action {
            pane,
            action,
            argument,
        },
    ] = effects.as_slice()
    else {
        panic!("expected only the final row")
    };
    assert_eq!(pane, "list");
    assert_eq!(action, "browse");
    assert_eq!(argument, &json!({"id":"23", "wheel":true}));
    panel.advance(&spacing, ScrollInput::Advance, ScrollInput::Advance, 6.);
    assert!(panel.take_scroll_selections().is_empty());
}

#[test]
fn wheel_keeps_modifier_clicks_even_when_a_refresh_leaves_one_member() {
    for shift in [false, true] {
        let frame = list();
        let (mut panel, spacing) = layout(&frame);
        panel.select_list(ListStep::Relative(1), 0.1);
        let metrics = cursor_metrics();
        panel.press_select(
            metrics.at(4.5, 4.5),
            1,
            gpui::Modifiers {
                control: !shift,
                shift,
                ..Default::default()
            },
            metrics,
            &spacing,
            0.2,
        );
        let ids = if shift {
            json!(["1", "2", "3"])
        } else {
            json!(["1", "3"])
        };
        assert_eq!(keyboard_menu(&mut panel), json!(["3", "3", ids]));
        let mut update = serde_json::to_value(&frame).unwrap();
        update["revision"] = json!(2);
        update["panes"][0]["content"]["rows"][1]["disabled"] = json!(true);
        update["panes"][0]["content"]["rows"][2]["disabled"] = json!(true);
        let updated: Panel = serde_json::from_value(update).unwrap();
        panel.sync(&updated, 1, "");
        assert_eq!(keyboard_menu(&mut panel), json!(["3", "3", ["3"]]));
        let (mut restored, _) = layout(&updated);
        restored.restore_navigation(panel.navigation_snapshot());
        for current in [&mut panel, &mut restored] {
            scroll(current, &spacing, 20, 1.);
            current.advance(&spacing, ScrollInput::Advance, ScrollInput::Advance, 5.);
            assert_eq!(keyboard_menu(current), json!(["23", "23", ["3"]]));
        }
    }
}
