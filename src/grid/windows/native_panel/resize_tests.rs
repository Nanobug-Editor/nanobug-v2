//! Exercise real native key routing, nested Git-like layouts and durable width restoration.

use super::super::{Effect, Mode, Panel, TextSpacing};
use super::*;
use gpui::Keystroke;
use serde_json::json;
use std::{path::Path, sync::Arc};

/// Include the sidebar, expanded history, stacked metadata, paired diff and draft footer.
fn fixture() -> (NativePanel, TextSpacing) {
    let frame: Panel = serde_json::from_value(json!({
        "id":"git", "focus":"local", "on_escape":"back",
        "layout":{"type":"split","axis":"horizontal","children":[
            {"size":{"type":"fixed","value":30},"node":{"type":"split","axis":"vertical","children":[
                {"size":{"type":"flex","value":1},"node":{"type":"pane","id":"local"}},
                {"size":{"type":"fixed","value":8},"node":{"type":"pane_with_footer","id":"draft","footer":"buttons","rows":1}}
            ]}},
            {"size":{"type":"flex","value":1},"node":{"type":"frame","title":"History","child":{
                "type":"expanded_row","row":"history","next":"next","child":{"type":"split","axis":"horizontal","children":[
                    {"size":{"type":"fixed","value":30},"node":{"type":"split","axis":"vertical","children":[
                        {"size":{"type":"flex","value":2},"node":{"type":"pane","id":"files"}},
                        {"size":{"type":"flex","value":1},"node":{"type":"pane","id":"message"}}
                    ]}},
                    {"size":{"type":"flex","value":1},"node":{"type":"split","axis":"horizontal","children":[
                        {"size":{"type":"flex","value":1},"node":{"type":"pane","id":"new"}},
                        {"size":{"type":"flex","value":1},"node":{"type":"pane","id":"old"}}
                    ]}}
                ]}
            }}}
        ]},
        "panes":[
            {"id":"local","title":"Local","content":{"type":"list","rows":[{"id":"main","text":"main"}],"selected":"main"}},
            {"id":"draft","title":"Commit","content":{"type":"text","document":{"id":"draft","draft":true}}},
            {"id":"buttons","title":"","content":{"type":"buttons","items":[{"label":"Commit","action":"commit"}]}},
            {"id":"history","title":"","content":{"type":"list","rows":[{"id":"head","text":"Head"}]}},
            {"id":"next","title":"","content":{"type":"list","rows":[{"id":"parent","text":"Parent"}]}},
            {"id":"files","title":"Files","content":{"type":"list","rows":[{"id":"a.rs","text":"a.rs"}],"selected":"a.rs"}},
            {"id":"message","title":"Message","content":{"type":"text","document":{"id":"message","text":"long commit explanation","read_only":true,"presentation":{"soft_wrap":true}}}},
            {"id":"new","title":"New","content":{"type":"text","document":{"id":"new","text":"new contents","read_only":true,"presentation":{"scroll_group":"diff"}}}},
            {"id":"old","title":"Old","content":{"type":"text","document":{"id":"old","text":"old contents","read_only":true,"presentation":{"scroll_group":"diff"}}}}
        ]
    })).unwrap();
    frame.validate().unwrap();
    let mut panel = NativePanel::new(&frame, 1, "");
    panel.layout(Rect {
        x: 3,
        y: 2,
        w: 180,
        h: 40,
    });
    let spacing = TextSpacing::new(
        Arc::new(gpui::NoopTextSystem::new()),
        gpui::FontId(0),
        16.,
        9.,
    );
    (panel, spacing)
}

/// Exercise the actual key entry point, requiring sizing to remain a local host action.
fn resize(panel: &mut NativePanel, spacing: &TextSpacing, focus: &str, key: &'static str) {
    panel.focus = focus.into();
    assert!(
        panel
            .key(&Keystroke::parse(key).unwrap(), spacing, Path::new("."), 0.)
            .is_empty()
    );
    assert_eq!(panel.focus, focus);
}

/// Width lookups use the same published rectangle as painting and pointer hit testing.
fn width(panel: &NativePanel, pane: &str) -> usize {
    panel.pane_area(pane).unwrap().w
}

#[test]
fn ctrl_arrows_resize_the_nearest_git_split_by_two_columns() {
    let (mut panel, spacing) = fixture();
    resize(&mut panel, &spacing, "local", "ctrl-right");
    assert_eq!(width(&panel, "local"), 32);
    assert_eq!(width(&panel, "draft"), 32);
    resize(&mut panel, &spacing, "history", "ctrl-left");
    assert_eq!(
        width(&panel, "local"),
        34,
        "shrinking the right pane grows its left sibling"
    );
    resize(&mut panel, &spacing, "files", "ctrl-right");
    assert_eq!(width(&panel, "files"), 32);
    assert_eq!(
        width(&panel, "message"),
        32,
        "vertical siblings share their column"
    );
    let (new, old) = (width(&panel, "new"), width(&panel, "old"));
    assert_eq!(new, old, "the default comparison remains equally wide");
    let revision = panel.presentation_revision();
    resize(&mut panel, &spacing, "new", "ctrl-right");
    assert_eq!(
        (width(&panel, "new"), width(&panel, "old")),
        (new + 2, old - 2)
    );
    assert_eq!(width(&panel, "files"), 32);
    assert_eq!(width(&panel, "local"), 34);
    assert_ne!(
        panel.presentation_revision(),
        revision,
        "stationary cursor still repaints"
    );
    resize(&mut panel, &spacing, "old", "ctrl-right");
    assert_eq!((width(&panel, "new"), width(&panel, "old")), (new, old));
    resize(&mut panel, &spacing, "buttons", "ctrl-left");
    assert_eq!(
        width(&panel, "local"),
        32,
        "footer adjusts its owning column"
    );
    assert_eq!(panel.panes["files"].selected.as_deref(), Some("a.rs"));
    assert_eq!(
        panel.panes["new"].editor.as_ref().unwrap().vim().doc.text,
        "new contents"
    );
}

#[test]
fn preferred_widths_survive_updates_page_changes_and_cold_restore() {
    let (mut panel, spacing) = fixture();
    resize(&mut panel, &spacing, "local", "ctrl-right");
    resize(&mut panel, &spacing, "files", "ctrl-left");
    resize(&mut panel, &spacing, "new", "ctrl-right");
    let areas = panel.areas.clone();
    let snapshot = serde_json::to_value(panel.navigation_snapshot()).unwrap();
    let mut frame = panel.frame.clone();
    frame.revision += 1;
    panel.sync(&frame, 1, "");
    panel.layout(Rect {
        x: 3,
        y: 2,
        w: 180,
        h: 40,
    });
    assert_eq!(panel.areas, areas);
    let mut restored = NativePanel::new(&frame, 9, "");
    restored.restore_navigation(serde_json::from_value(snapshot.clone()).unwrap());
    restored.layout(Rect {
        x: 3,
        y: 2,
        w: 180,
        h: 40,
    });
    assert_eq!(restored.areas, areas);
    // Collapsing history replaces the whole right side, but the stable sidebar keeps its width.
    let Layout::Split { children, .. } = &mut frame.layout else {
        unreachable!()
    };
    children[1].node = Layout::Pane {
        id: "history".into(),
    };
    frame.revision += 1;
    restored.sync(&frame, 9, "");
    restored.layout(Rect {
        x: 3,
        y: 2,
        w: 200,
        h: 40,
    });
    assert_eq!(width(&restored, "local"), 32);
    assert_eq!(width(&restored, "history"), 167);
    let mut legacy = snapshot;
    legacy.as_object_mut().unwrap().remove("column_widths");
    let mut original = NativePanel::new(&frame, 10, "");
    original.restore_navigation(serde_json::from_value(legacy).unwrap());
    original.layout(Rect {
        w: 180,
        h: 40,
        ..Default::default()
    });
    assert_eq!(width(&original, "local"), 30);
}

#[test]
fn resize_clamps_nested_windows_and_keeps_tiny_allocations_inside_the_panel() {
    let (mut panel, spacing) = fixture();
    for _ in 0..200 {
        resize(&mut panel, &spacing, "new", "ctrl-left");
    }
    assert!(width(&panel, "new") >= MIN_COLUMNS);
    assert!(width(&panel, "old") >= MIN_COLUMNS);
    for _ in 0..200 {
        resize(&mut panel, &spacing, "local", "ctrl-right");
    }
    assert!(width(&panel, "files") >= MIN_COLUMNS);
    assert!(width(&panel, "new") >= MIN_COLUMNS);
    let saved = panel.columns.snapshot();
    for width in [0, 1, 2, 8, 23, 55, 120, 180] {
        let area = Rect {
            x: 3,
            y: 2,
            w: width,
            h: 40,
        };
        panel.layout(area);
        for bounds in panel.areas.values() {
            assert!(bounds.x >= area.x && bounds.x + bounds.w <= area.x + area.w);
        }
        let before = panel.presentation_revision();
        if width < 12 {
            resize(&mut panel, &spacing, "local", "ctrl-right");
            assert_eq!(panel.presentation_revision(), before);
        }
    }
    assert!(
        panel.columns.snapshot() == saved,
        "viewport clipping never overwrites preferences"
    );
}

#[test]
fn insert_visual_and_menu_keys_do_not_resize_or_emit_plugin_actions() {
    let (mut panel, spacing) = fixture();
    panel.focus = "draft".into();
    let initial = panel.areas.clone();
    panel.key(
        &Keystroke::parse("i").unwrap(),
        &spacing,
        Path::new("."),
        0.,
    );
    assert_eq!(panel.editor().unwrap().vim().mode, Mode::Insert);
    assert!(
        !panel
            .key(
                &Keystroke::parse("ctrl-right").unwrap(),
                &spacing,
                Path::new("."),
                0.
            )
            .iter()
            .any(|effect| matches!(effect, Effect::Action { .. }))
    );
    assert_eq!(panel.areas, initial);
    panel.key(
        &Keystroke::parse("escape").unwrap(),
        &spacing,
        Path::new("."),
        0.,
    );
    panel.focus = "new".into();
    panel.key(
        &Keystroke::parse("v").unwrap(),
        &spacing,
        Path::new("."),
        0.,
    );
    resize(&mut panel, &spacing, "new", "ctrl-left");
    assert_eq!(panel.areas, initial);
    panel.frame.menu = Some(
        serde_json::from_value(
            json!({"title":"Menu","items":[{"label":"Close","action":"close"}]}),
        )
        .unwrap(),
    );
    resize(&mut panel, &spacing, "files", "ctrl-right");
    assert_eq!(panel.areas, initial);
}
