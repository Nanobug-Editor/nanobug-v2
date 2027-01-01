//! Native retained-state regression cases.
use super::input::difference_starts;
use super::*;
use nanobug_plugin_sdk::panel::{ChangeKind, LineMark};

mod wheel;

/// Checkbox-only updates must not rebuild deep-tree navigation on the UI thread.
#[test]
fn checkbox_updates_reuse_multilevel_tree_navigation() {
    use nanobug_plugin_sdk::panel::{CheckState, Content, ListRowState, ListSnapshot, Row};
    use nanobug_ui_model::panel::ListSnapshotCache;
    let mut rows = Vec::new();
    for group in 0..100 {
        for depth in 0..8 {
            rows.push(Row {
                id: format!("dir:{group}/{depth}"),
                depth,
                expanded: Some(true),
                checkbox: Some(CheckState::Unchecked),
                ..Default::default()
            });
        }
        for file in 0..20 {
            rows.push(Row {
                id: format!("file:{group}/{file}"),
                depth: 8,
                checkbox: Some(CheckState::Unchecked),
                ..Default::default()
            });
        }
    }
    let mut source: Panel = serde_json::from_value(json!({
        "id":"checks", "revision":1, "focus":"work-files", "layout":{"type":"pane","id":"work-files"},
        "panes":[{"id":"work-files","title":"Pending","content":{"type":"list","rows":[],"selected":"file:99/19"}}]
    })).unwrap();
    let Content::List { rows: target, .. } = &mut source.panes[0].content else {
        panic!()
    };
    *target = rows.into();
    source.list_snapshots.insert(
        "work-files".into(),
        ListSnapshot {
            revision: 1,
            ..Default::default()
        },
    );
    let mut cache = ListSnapshotCache::default();
    cache.resolve(&mut source).unwrap();
    let mut native = NativePanel::new(&source, 1, "");
    let indexed_id = native.panes["work-files"]
        .row_indices
        .get_key_value("file:99/19")
        .unwrap()
        .0
        .as_ptr();
    let Content::List { rows, .. } = &mut source.panes[0].content else {
        panic!()
    };
    rows.clear();
    source
        .list_snapshots
        .get_mut("work-files")
        .unwrap()
        .retain_rows = true;
    let mut resolve_time = std::time::Duration::ZERO;
    let mut sync_time = std::time::Duration::ZERO;
    for step in 0..12 {
        source.revision += 1;
        let marks = &mut source
            .list_snapshots
            .get_mut("work-files")
            .unwrap()
            .row_states;
        marks.clear();
        if step % 2 == 0 {
            marks.insert(
                2799,
                ListRowState {
                    checkbox: Some(CheckState::Checked),
                    ..Default::default()
                },
            );
            for index in 2772..2780 {
                marks.insert(
                    index,
                    ListRowState {
                        checkbox: Some(CheckState::Mixed),
                        ..Default::default()
                    },
                );
            }
        }
        let mut resolved = source.clone();
        let start = std::time::Instant::now();
        cache.resolve(&mut resolved).unwrap();
        resolve_time += start.elapsed();
        let start = std::time::Instant::now();
        native.sync(&resolved, 1, "");
        sync_time += start.elapsed();
        let Content::List { rows, .. } = &native.frame.panes[0].content else {
            panic!()
        };
        assert_eq!(
            rows[2799].checkbox,
            Some(if step % 2 == 0 {
                CheckState::Checked
            } else {
                CheckState::Unchecked
            })
        );
    }
    eprintln!(
        "checkbox updates: 2800 rows, 12 toggles; resolve={resolve_time:?}, native_sync={sync_time:?}"
    );
    assert_eq!(
        native.panes["work-files"]
            .row_indices
            .get_key_value("file:99/19")
            .unwrap()
            .0
            .as_ptr(),
        indexed_id,
        "unchanged row identity/depth must keep the native navigation index"
    );
}

/// Native caret fixtures use the same row and font measurements as their border geometry.
fn cursor_metrics() -> Metrics {
    Metrics {
        cw: 9.,
        lh: 22.,
        font_size: 16.,
        origin: gpui::point(gpui::px(0.), gpui::px(0.)),
    }
}

#[test]
fn title_shortcuts_follow_clicks_and_respect_text_and_hidden_panes() {
    let binding = json!({"key":"2","action":"section","argument":{"section":"branches"}});
    let hidden = json!({"key":"4","action":"section","argument":{"section":"draft"}});
    let mut frame: Panel = serde_json::from_value(json!({
        "id":"sections","focus":"list","focus_revision":1,
        "layout":{"type":"split","axis":"horizontal","children":[
            {"size":{"type":"flex","value":1},"node":{"type":"pane","id":"list"}},
            {"size":{"type":"flex","value":1},"node":{"type":"pane","id":"branches"}}
        ]},
        "panes":[
            {"id":"list","title":"R&D","content":{"type":"list","rows":[]},"bindings":[binding,hidden]},
            {"id":"branches","title":"本地分支(&2)","on_focus":"section",
                "content":{"type":"list","rows":[]},"bindings":[binding,hidden]},
            {"id":"draft","title":"Commit message(&4)","on_focus":"section","bindings":[binding,hidden],
                "content":{"type":"text","document":{"id":"draft","draft":true}}}
        ]
    })).unwrap();
    let metrics = cursor_metrics();
    let spacing = TextSpacing::new(
        std::sync::Arc::new(gpui::NoopTextSystem::new()),
        gpui::FontId(0),
        16.,
        9.,
    );
    let area = Rect {
        w: 78,
        h: 16,
        ..Default::default()
    };
    let mut panel = NativePanel::new(&frame, 1, "");
    panel.layout(area);
    assert!(title_shortcut(&frame.panes[0]).is_none());
    assert_eq!(title_shortcut(&frame.panes[1]).unwrap().0.legend(), "2");
    let key = |panel: &mut NativePanel, token: &'static str| {
        panel.key(
            &Keystroke::parse(token).unwrap(),
            &spacing,
            Path::new("."),
            0.,
        )
    };
    let via_key = key(&mut panel, "2");
    assert_eq!(panel.focus(), "branches");
    let mut clicked = NativePanel::new(&frame, 1, "");
    clicked.layout(area);
    let border = clicked.pane_area("branches").unwrap();
    let via_click = clicked.press(
        metrics.at((border.x + 3) as f32, 0.5),
        1,
        metrics,
        &spacing,
        0.,
    );
    assert_eq!(clicked.focus(), "branches");
    for effects in [via_key, via_click] {
        assert!(
            matches!(effects.as_slice(), [Effect::Action { pane, action, argument }]
            if pane == "branches" && action == "section" && argument["pane"] == "branches")
        );
    }
    assert!(
        matches!(key(&mut panel, "4").as_slice(), [Effect::Action { argument, .. }]
        if argument["section"] == "draft")
    );
    frame.layout = Layout::Pane { id: "draft".into() };
    frame.focus = Some("draft".into());
    frame.focus_revision += 1;
    frame.revision += 1;
    panel.sync(&frame, 1, "");
    panel.layout(area);
    assert_eq!(panel.focus(), "draft");
    key(&mut panel, "i");
    assert!(
        !key(&mut panel, "2")
            .iter()
            .any(|effect| matches!(effect, Effect::Action { .. }))
    );
    assert_eq!(panel.focus(), "draft");
    assert!(matches!(panel.text("2中文").as_slice(), [Effect::Draft(text)] if text == "2中文"));
}

/// Distinct versions of one filename remain isolated from live files and each other's colors.
#[test]
fn native_preview_syntax_tracks_each_live_text_revision_without_file_attachment() {
    use crate::ui::theme::{TEXT, syntax_color};
    use nanobug::plugins::session::DocumentSyntax;
    use nanobug_plugin_sdk::language::{ByteRange, Highlight, SyntaxKind};
    use std::sync::Arc;

    let mut frame: Panel = serde_json::from_value(json!({
        "id":"diff", "focus":"old", "layout":{"type":"split","axis":"horizontal","children":[
            {"size":{"type":"flex","value":1},"node":{"type":"pane","id":"old"}},
            {"size":{"type":"flex","value":1},"node":{"type":"pane","id":"new"}}
        ]},
        "panes":[
            {"id":"old","title":"Old","content":{"type":"text","document":{
                "id":"old-version","path":"src/sample.rs","text":"let left = 1;\nold line","read_only":true,
                "presentation":{"rows":[0,null,1],"marks":[{"start":0,"end":1,"kind":"modified"}]}
            }}},
            {"id":"new","title":"New","content":{"type":"text","document":{
                "id":"new-version","path":"src/sample.rs","text":"const right = 2;\nnew line",
                "presentation":{"rows":[0,null,1],"marks":[{"start":0,"end":1,"kind":"modified"}]}
            }}},
            {"id":"message","title":"Message","content":{"type":"text","document":{
                "id":"message","text":"not a source file"}
            }}
        ]
    })).unwrap();
    let mut panel = NativePanel::new(&frame, 1, "");
    assert_eq!(
        panel.syntax_stamps().len(),
        2,
        "metadata-only panes have no syntax request"
    );
    let old = panel.syntax_document("old").unwrap();
    let new = panel.syntax_document("new").unwrap();
    assert_eq!(old.path, new.path);
    assert_ne!(old.opening, new.opening);
    assert!(panel.syntax_document("message").is_none());
    let result = |source: &nanobug_plugin_sdk::DocumentSnapshot, end, kind| {
        Arc::new(DocumentSyntax {
            grammar: None,
            path: source.path.clone().unwrap(),
            version: (source.opening, source.revision),
            highlights: vec![Highlight {
                range: ByteRange { start: 0, end },
                kind,
                modifiers: Default::default(),
            }],
        })
    };
    let old_result = result(&old, 3, SyntaxKind::Keyword);
    let new_result = result(&new, 5, SyntaxKind::Type);
    assert!(
        !panel.apply_syntax("old", Some(new_result.clone())),
        "same path cannot bypass opening checks"
    );
    assert!(panel.apply_syntax("old", Some(old_result.clone())));
    assert!(panel.apply_syntax("new", Some(new_result.clone())));
    assert!(
        !panel.apply_syntax("new", Some(new_result.clone())),
        "the same allocation does not repaint"
    );
    let spacing = TextSpacing::new(
        Arc::new(gpui::NoopTextSystem::new()),
        gpui::FontId(0),
        16.,
        9.,
    );
    let paint = |panel: &NativePanel, pane: &str| {
        panel.panes[pane]
            .editor
            .as_ref()
            .unwrap()
            .content_frames(
                WindowFrame {
                    area: Rect {
                        w: 40,
                        h: 8,
                        ..Default::default()
                    },
                    selected: false,
                    modal_open: false,
                    controls_hovered: false,
                    spacing: &spacing,
                },
                |_| None,
            )
            .1
            .cell_paint_at(0, 0)
    };
    assert_eq!(
        paint(&panel, "old").foreground,
        syntax_color(SyntaxKind::Keyword)
    );
    assert_eq!(
        paint(&panel, "new").foreground,
        syntax_color(SyntaxKind::Type)
    );
    assert_eq!(
        paint(&panel, "new").background,
        0xffdf8048,
        "diff tint survives syntax colors"
    );
    for pane in ["old", "new"] {
        assert!(
            panel.panes[pane]
                .editor
                .as_ref()
                .unwrap()
                .vim()
                .doc
                .path
                .is_none()
        );
    }

    panel
        .panes
        .get_mut("new")
        .unwrap()
        .editor
        .as_mut()
        .unwrap()
        .edit(|vim, _| {
            vim.doc.replace(0..5, "let", true);
            nanobug::vim::Action::None
        });
    let edited = panel.syntax_document("new").unwrap();
    assert_eq!(
        edited.text, "let right = 2;\nnew line",
        "capture local edits before guest acknowledgement"
    );
    assert_ne!(edited.revision, new.revision);
    assert_eq!(
        paint(&panel, "new").foreground,
        TEXT,
        "old colors do not paint a new revision"
    );
    assert!(!panel.apply_syntax("new", Some(new_result)));
    let edited_result = result(&edited, 3, SyntaxKind::Keyword);
    assert!(panel.apply_syntax("new", Some(edited_result.clone())));
    assert_eq!(
        paint(&panel, "new").foreground,
        syntax_color(SyntaxKind::Keyword)
    );

    if let Content::Text { document } = &mut frame.panes[1].content {
        document.path = Some("src/sample.lua".into());
    }
    frame.revision += 1;
    panel.sync(&frame, 1, "");
    assert_eq!(
        paint(&panel, "new").foreground,
        TEXT,
        "changing syntax metadata clears old colors"
    );
    assert!(
        !panel.apply_syntax("new", Some(edited_result)),
        "old paths cannot color a renamed preview"
    );
    assert!(panel.apply_syntax("old", None));
    assert_eq!(paint(&panel, "old").foreground, TEXT);
    frame.panes.remove(1);
    frame.revision += 1;
    frame.layout = Layout::Pane { id: "old".into() };
    panel.sync(&frame, 1, "");
    assert_eq!(
        panel.syntax_stamps().len(),
        1,
        "retained state from removed panes is not requested"
    );
    assert!(panel.syntax_document("new").is_none());
}

/// Title actions use the same measured slots for pointer input and visual placement.
#[test]
fn frame_toolbar_reclaims_row_and_keeps_click_targets_in_header() {
    let spacing = TextSpacing::new(
        std::sync::Arc::new(gpui::NoopTextSystem::new()),
        gpui::FontId(0),
        16.,
        9.,
    );
    let metrics = cursor_metrics();
    let mut frame: Panel = serde_json::from_value(json!({
        "id":"search","focus":"results","frame_toolbars":{"tools":1},
        "layout":{"type":"frame","title":"Results","child":{"type":"split","axis":"vertical","children":[
            {"size":{"type":"fixed","value":1},"node":{"type":"inline","id":"tools"}},
            {"size":{"type":"flex","value":1},"node":{"type":"inline","id":"results"}}
        ]}},
        "panes":[
            {"id":"tools","title":"","content":{"type":"buttons","items":[
                {"label":"&Range","action":"range"},{"label":"&Filter·3","action":"filter"}]}},
            {"id":"results","title":"","content":{"type":"list","rows":[]}}
        ]
    })).unwrap();
    let area = Rect {
        x: 5,
        y: 3,
        w: 80,
        h: 12,
    };
    frame.validate().unwrap();
    let mut invalid = frame.clone();
    invalid.frame_toolbars.insert("tools".into(), Some(2));
    assert!(invalid.validate().is_err());
    let mut panel = NativePanel::new(&frame, 1, "");
    panel.layout(area);
    let bar = panel.content_area("tools").unwrap();
    assert_eq!(bar.y, area.y);
    assert_eq!(panel.content_area("results").unwrap().h, 10);
    let click = |col, row| metrics.at(col as f32 + 0.5, row as f32 + 0.5);
    let x = bar.x + bar.w - 2;
    let effects = panel.press(click(x, bar.y), 1, metrics, &spacing, 0.);
    assert!(
        effects
            .iter()
            .any(|e| matches!(e, Effect::Action { action,.. } if action == "filter"))
    );
    let effects = panel.press(click(x - 10, bar.y), 1, metrics, &spacing, 0.);
    assert!(
        effects
            .iter()
            .any(|e| matches!(e, Effect::Action { action,.. } if action == "range"))
    );
    assert_eq!(panel.focus(), "results");
    assert!(
        panel
            .press(click(bar.x, bar.y), 1, metrics, &spacing, 0.)
            .is_empty()
    );
    assert_eq!(panel.focus(), "results");
    for key in ["ctrl-l", "ctrl-h", "ctrl-j", "ctrl-k"] {
        panel.key(
            &Keystroke::parse(key).unwrap(),
            &spacing,
            Path::new("."),
            0.,
        );
        assert_eq!(
            panel.focus(),
            "results",
            "{key} must skip the title toolbar"
        );
    }
    panel.layout(Rect { w: 24, ..area });
    assert_eq!(panel.content_area("tools").unwrap().y, area.y + 1);
    frame.frame_toolbars.clear();
    let mut plain = NativePanel::new(&frame, 1, "");
    plain.layout(area);
    assert_eq!(plain.content_area("results").unwrap().h, 9);
}

/// Standalone actions retain content margins while inline footers keep their full allocation.
#[test]
fn native_standalone_buttons_keep_inset_click_targets() {
    let spacing = TextSpacing::new(
        std::sync::Arc::new(gpui::NoopTextSystem::new()),
        gpui::FontId(0),
        16.,
        9.,
    );
    let metrics = cursor_metrics();
    for kind in ["pane", "inline"] {
        for height in [1, 2, 4] {
            let frame: Panel = serde_json::from_value(json!({
                "id":"form", "focus":"actions", "layout":{"type":kind,"id":"actions"},
                "panes":[{"id":"actions","title":"","content":{"type":"buttons","items":[
                    {"label":"Apply(&A)","action":"apply"}
                ]}}]
            }))
            .unwrap();
            let mut panel = NativePanel::new(&frame, 1, "");
            let area = Rect {
                x: 5,
                y: 3,
                w: 30,
                h: height,
            };
            panel.layout(area);
            let content = panel.content_area("actions").unwrap();
            if height <= 2 {
                assert_eq!(content, area, "legacy compact buttons remain visible");
            }
            let effects = panel.press(
                metrics.at(
                    (content.x + content.w - 2) as f32 + 0.5,
                    (content.y + content.h - 1) as f32 + 0.5,
                ),
                1,
                metrics,
                &spacing,
                0.,
            );
            assert!(
                effects
                    .iter()
                    .any(|effect| matches!(effect, Effect::Action {action,..} if action=="apply")),
                "{kind}: visible buttons and click targets share the content rectangle"
            );
            if kind == "pane" && height > 2 {
                let effects = panel.press(
                    metrics.at(
                        (area.x + area.w - 2) as f32 + 0.5,
                        (area.y + area.h - 1) as f32 + 0.5,
                    ),
                    1,
                    metrics,
                    &spacing,
                    0.,
                );
                assert!(
                    !effects
                        .iter()
                        .any(|effect| matches!(effect, Effect::Action { .. })),
                    "bottom margin is not an action"
                );
            }
        }
    }
}

/// A footer keeps its border, hit targets and wrapped buttons separate from the scrolling editor.
#[test]
fn native_text_footer_owns_internal_actions_and_excludes_editor_viewport() {
    let frame: Panel = serde_json::from_value(json!({
        "id":"compose", "focus":"text",
        "layout":{"type":"pane_with_footer", "id":"text", "footer":"actions", "rows":2},
        "panes":[
            {"id":"text", "title":"Commit", "content":{"type":"text", "document":{
                "id":"message", "text":(0..30).map(|i| format!("Line {i}")).collect::<Vec<_>>().join("\n")
            }}},
            {"id":"actions", "title":"", "content":{"type":"buttons", "items":[
                {"label":"Save(&S)", "action":"save"}, {"label":"Push(&P)", "action":"push"}
            ]}}
        ]
    })).unwrap();
    frame.validate().unwrap();
    let spacing = TextSpacing::new(
        std::sync::Arc::new(gpui::NoopTextSystem::new()),
        gpui::FontId(0),
        16.,
        9.,
    );
    let metrics = cursor_metrics();
    let mut panel = NativePanel::new(&frame, 1, "");
    let window = Rect {
        x: 5,
        y: 3,
        w: 30,
        h: 12,
    };
    panel.layout(window);
    assert_eq!(panel.pane_area("text"), Some(window));
    assert_eq!(
        panel.pane_area("actions"),
        Some(Rect {
            x: 6,
            y: 12,
            w: 28,
            h: 2
        })
    );
    assert_eq!(
        panel.body_area("text"),
        Some(Rect {
            x: 6,
            y: 4,
            w: 28,
            h: 8
        })
    );
    assert_eq!(panel.bordered_areas(), vec![window]);
    panel.key(
        &Keystroke::parse("shift-g").unwrap(),
        &spacing,
        Path::new("."),
        0.,
    );
    panel.advance(&spacing, ScrollInput::Advance, ScrollInput::Advance, 5.);
    let caret = panel.caret(&spacing, metrics).unwrap();
    assert!(
        caret.4 && caret.1 < 12.,
        "last document row stays above the fixed actions"
    );
    let retained_cursor = panel.editor().unwrap().vim().doc.cursor;
    panel.press(
        metrics.at(window.x as f32 + 2.5, window.y as f32 + 0.5),
        1,
        metrics,
        &spacing,
        5.,
    );
    assert_eq!(
        panel.editor().unwrap().vim().doc.cursor,
        retained_cursor,
        "clicking an expanded draft title changes focus, not its text cursor"
    );
    let Content::Buttons { items } = &frame.panes[1].content else {
        unreachable!()
    };
    for width in [30, 13] {
        panel.layout(Rect { w: width, ..window });
        let footer = panel.pane_area("actions").unwrap();
        let keys = panel.assigned_keys.clone();
        let slots = buttons(items, &keys).trailing(0..footer.w, 0..footer.h, 1, &spacing);
        assert_eq!(slots[1].columns.end, footer.w);
        assert_eq!(slots[1].row, 1);
        assert_eq!(slots[0].row, usize::from(width == 30));
        for slot in slots {
            let effects = panel.press(
                metrics.at(
                    (footer.x + slot.columns.start) as f32 + 0.5,
                    (footer.y + slot.row) as f32 + 0.5,
                ),
                1,
                metrics,
                &spacing,
                6.,
            );
            assert!(effects.iter().any(|effect| matches!(effect,
                Effect::Action { pane, action, .. } if pane == "actions" && action == &items[slot.action].action)));
            assert_eq!(
                panel.focus(),
                "actions",
                "footer clicks must not fall through to its parent editor"
            );
        }
    }
    panel.focus = "text".into();
    for height in 0..=2 {
        panel.layout(Rect {
            h: height,
            ..window
        });
        assert_eq!(panel.pane_area("actions").unwrap().h, 0);
        assert_eq!(panel.body_area("text").unwrap().h, 0);
    }
}

/// Tables, text trees and file trees share a left-edge caret and smooth cursor reveal.
#[test]
fn native_cursor_wheel_keeps_list_selection_visible() {
    for (file_tree, table) in [(false, true), (false, false), (true, false)] {
        let rows: Vec<_> = (0..40)
            .map(|index| {
                let mut row = json!({"id":format!("row-{index}"), "text":format!("Row {index}")});
                if file_tree {
                    row["file"] = json!({"path":format!("file-{index}.rs")});
                }
                row
            })
            .collect();
        let header = if table {
            json!([{"text":"Subject", "weight":1}])
        } else {
            json!([])
        };
        let frame: Panel = serde_json::from_value(json!({
            "id":"cursor-list", "focus":"list", "layout":{"type":"pane","id":"list"},
            "panes":[{"id":"list", "title":"Changes", "content":{"type":"list", "rows":rows, "header":header}}]
        })).unwrap();
        frame.validate().unwrap();
        let spacing = TextSpacing::new(
            std::sync::Arc::new(gpui::NoopTextSystem::new()),
            gpui::FontId(0),
            16.,
            9.,
        );
        let mut panel = NativePanel::new(&frame, 1, "");
        panel.layout(Rect {
            x: 5,
            y: 3,
            w: 40,
            h: 10,
        });
        panel.advance(&spacing, ScrollInput::Advance, ScrollInput::Advance, 0.);
        let first_y = if table { 5. } else { 4. };
        assert_eq!(
            panel.caret(&spacing, cursor_metrics()),
            Some((6., first_y, 1., false, true))
        );
        panel.key(
            &Keystroke::parse("j").unwrap(),
            &spacing,
            Path::new("."),
            0.1,
        );
        assert_eq!(
            panel.caret(&spacing, cursor_metrics()),
            Some((6., first_y + 1., 1., false, true))
        );
        panel.advance(&spacing, ScrollInput::Wheel(20), ScrollInput::Advance, 1.);
        panel.advance(&spacing, ScrollInput::Advance, ScrollInput::Advance, 5.);
        assert!(
            panel.caret(&spacing, cursor_metrics()).unwrap().4,
            "wheel scrolling must carry the selected row instead of hiding its cursor"
        );
        panel.key(
            &Keystroke::parse("j").unwrap(),
            &spacing,
            Path::new("."),
            5.1,
        );
        panel.advance(&spacing, ScrollInput::Advance, ScrollInput::Advance, 10.);
        assert!(
            panel.caret(&spacing, cursor_metrics()).unwrap().4,
            "keyboard navigation reveals its cursor again"
        );
    }
}

/// Hovered diff wheels preserve keyboard ownership and carry the focused peer's cursor.
#[test]
fn native_diff_wheel_over_either_side_keeps_focused_cursor_and_pair_aligned() {
    let spacing = TextSpacing::new(
        std::sync::Arc::new(gpui::NoopTextSystem::new()),
        gpui::FontId(0),
        16.,
        9.,
    );
    let text = (0..200).map(|i| format!("line {i}\n")).collect::<String>();
    let rows: Vec<_> = (0..200).collect();
    let panes = ["left", "right"].map(|id| {
        json!({"id":id,"title":id,"content":{"type":"text","document":{
            "id":id,"text":text,"read_only":true,"presentation":{"rows":rows,"scroll_group":"diff"}
        }}})
    });
    let frame: Panel = serde_json::from_value(json!({
        "id":"diff-wheel", "focus":"left", "layout":{"type":"split","axis":"horizontal","children":[
            {"size":{"type":"flex","value":1},"node":{"type":"pane","id":"left"}},
            {"size":{"type":"flex","value":1},"node":{"type":"pane","id":"right"}}
        ]}, "panes":panes
    }))
    .unwrap();
    for hovered in ["left", "right"] {
        let mut panel = NativePanel::new(&frame, 1, "");
        panel.layout(Rect {
            x: 0,
            y: 0,
            w: 120,
            h: 22,
        });
        let area = panel.pane_area(hovered).unwrap();
        for tick in 0..180 {
            let now = tick as f64 / 120.;
            if tick < 20 {
                panel.scroll_at(
                    cursor_metrics().at((area.x + 5) as f32, 5.),
                    cursor_metrics(),
                    &spacing,
                    ScrollInput::Wheel(3),
                    ScrollInput::Advance,
                    now,
                );
            } else {
                panel.advance(&spacing, ScrollInput::Advance, ScrollInput::Advance, now);
            }
        }
        assert_eq!(panel.focus(), "left");
        for id in ["left", "right"] {
            assert_eq!(
                panel.panes[id]
                    .editor
                    .as_ref()
                    .unwrap()
                    .buffer()
                    .scroll
                    .y()
                    .position(),
                60.
            );
        }
        let caret = panel.caret(&spacing, cursor_metrics()).unwrap();
        assert!(
            caret.4,
            "wheel over {hovered}: focused cursor must remain visible: {caret:?}"
        );
        assert_eq!(caret.1, 4., "wheel over {hovered}: retain fourth-row inset");
    }
}

/// Build the same native list contract used by reference trees, file groups and history tables.
fn navigation_frame(id: &str, rows: Value, header: Value) -> Panel {
    serde_json::from_value(json!({
        "id":"navigation", "focus":id, "layout":{"type":"pane","id":id},
        "panes":[{"id":id, "title":id, "content":{
            "type":"list", "rows":rows, "header":header,
            "on_select":"select", "on_activate":"activate"
        }}]
    }))
    .unwrap()
}

/// Flat references and fully collapsed file groups remain trees; old lists retain compatibility.
#[test]
fn native_tree_route_handles_empty_and_collapsed_lists_without_changing_tables() {
    for (id, rows, header, tree) in [
        (
            "tags",
            json!([{"id":"refs/tags/v1.0", "text":"v1.0"}]),
            json!([]),
            true,
        ),
        ("empty-tags", json!([]), json!([]), true),
        (
            "work-files",
            json!([
                {"id":"group:unstaged", "text":"未暂存 (2)", "expanded":false},
                {"id":"group:staged", "text":"已暂存 (1)", "expanded":false}
            ]),
            json!([]),
            true,
        ),
        (
            "history",
            json!([{"id":"commit", "text":"subject"}]),
            json!([{"text":"提交描述", "weight":1}]),
            false,
        ),
        (
            "columns",
            json!([{"id":"commit", "columns":[{"text":"subject", "weight":1}]}]),
            json!([]),
            false,
        ),
        (
            "legacy",
            json!([{"id":"indented", "text":"旧列表", "depth":4}]),
            json!([]),
            false,
        ),
    ] {
        let frame = navigation_frame(id, rows, header);
        frame.validate().unwrap();
        let panel = NativePanel::new(&frame, 1, "");
        assert_eq!(panel.panes[id].tree.is_some(), tree, "{id}");
    }
}

/// Repainting a branch tree preserves selection; only explicit activation reaches the guest.
#[test]
fn native_reference_tree_navigation_survives_collapse_and_refresh() {
    let spacing = TextSpacing::new(
        std::sync::Arc::new(gpui::NoopTextSystem::new()),
        gpui::FontId(0),
        16.,
        9.,
    );
    for (id, prefix, root, middle, leaf) in [
        ("local", "refs/heads", "feat", "xiaoming", "v1.0.8"),
        ("remote", "refs/remotes", "origin", "feat", "topic"),
    ] {
        let root_id = format!("dir:{id}:{root}");
        let middle_id = format!("{root_id}/{middle}");
        let leaf_id = format!("{prefix}/{root}/{middle}/{leaf}");
        let mut frame = navigation_frame(
            id,
            json!([
                {"id":root_id, "text":root, "expanded":true},
                {"id":middle_id, "text":middle, "expanded":true, "depth":1},
                {"id":leaf_id, "text":leaf, "depth":2, "current":id == "local"}
            ]),
            json!([]),
        );
        if let Content::List { selected, .. } = &mut frame.panes[0].content {
            *selected = Some(leaf_id.clone());
        }
        frame.validate().unwrap();
        let mut panel = NativePanel::new(&frame, 1, "");
        panel.layout(Rect {
            x: 5,
            y: 3,
            w: 40,
            h: 10,
        });
        panel.advance(&spacing, ScrollInput::Advance, ScrollInput::Advance, 0.);
        assert!(panel.panes[id].tree.is_some());
        assert_eq!(panel.panes[id].selected.as_deref(), Some(leaf_id.as_str()));
        let body = panel.body_area(id).unwrap();
        assert_eq!(
            panel.caret(&spacing, cursor_metrics()).unwrap().0,
            body.x as f32
        );
        let check = |effects: Vec<Effect>, expected_action: &str, expected_id: &str| {
            assert!(
                matches!(effects.as_slice(), [Effect::Action { pane, action, argument }]
                if pane == id && action == expected_action && argument["selected"] == expected_id)
            );
        };
        for (key, action, selected) in [
            ("k", "select", &middle_id),
            ("j", "select", &leaf_id),
            ("enter", "activate", &leaf_id),
            ("l", "activate", &leaf_id),
        ] {
            check(
                panel.key(
                    &Keystroke::parse(key).unwrap(),
                    &spacing,
                    Path::new("."),
                    1.,
                ),
                action,
                selected,
            );
            assert_eq!(panel.focus(), id);
        }
        check(
            panel.press(
                cursor_metrics().at(body.x as f32 + 0.5, body.y as f32 + 0.5),
                1,
                cursor_metrics(),
                &spacing,
                2.,
            ),
            "select",
            &root_id,
        );
        check(
            panel.key(
                &Keystroke::parse("enter").unwrap(),
                &spacing,
                Path::new("."),
                2.,
            ),
            "activate",
            &root_id,
        );
        let expanded = frame.panes[0].content.clone();
        if let Content::List { rows, selected, .. } = &mut frame.panes[0].content {
            rows.truncate(1);
            rows[0].expanded = Some(false);
            *selected = Some(root_id.clone());
        }
        frame.revision += 1;
        panel.sync(&frame, 1, "");
        assert_eq!(panel.panes[id].tree.as_ref().unwrap().len(), 1);
        assert_eq!(panel.panes[id].selected.as_deref(), Some(root_id.as_str()));
        frame.panes[0].content = expanded;
        if let Content::List { selected, .. } = &mut frame.panes[0].content {
            *selected = Some(root_id.clone());
        }
        frame.revision += 1;
        panel.sync(&frame, 1, "");
        check(
            panel.key(
                &Keystroke::parse("j").unwrap(),
                &spacing,
                Path::new("."),
                3.,
            ),
            "select",
            &middle_id,
        );
    }
}

/// Opening a menu transfers the caret from text to its scrolled selected row and Esc restores it.
#[test]
fn native_cursor_menu_owns_navigation_and_restores_the_editor() {
    let spacing = TextSpacing::new(
        std::sync::Arc::new(gpui::NoopTextSystem::new()),
        gpui::FontId(0),
        16.,
        9.,
    );
    let mut frame = frame();
    let mut panel = NativePanel::new(&frame, 1, "");
    panel.layout(Rect {
        x: 5,
        y: 3,
        w: 40,
        h: 10,
    });
    panel.advance(&spacing, ScrollInput::Advance, ScrollInput::Advance, 0.);
    let editor_caret = panel.caret(&spacing, cursor_metrics());
    assert!(editor_caret.unwrap().4);
    frame.revision += 1;
    frame.menu = Some(serde_json::from_value(json!({"title":"Operations", "items":(0..20).map(|index| json!({"label":format!("Action {index}"), "action":"pick"})).collect::<Vec<_>>()})).unwrap());
    panel.sync(&frame, 1, "");
    assert_eq!(
        panel.caret(&spacing, cursor_metrics()),
        Some((6., 4., 1., false, true))
    );
    panel.key(
        &Keystroke::parse("j").unwrap(),
        &spacing,
        Path::new("."),
        0.1,
    );
    assert_eq!(
        panel.caret(&spacing, cursor_metrics()),
        Some((6., 5., 1., false, true))
    );
    panel.advance(&spacing, ScrollInput::Wheel(10), ScrollInput::Advance, 1.);
    panel.advance(&spacing, ScrollInput::Advance, ScrollInput::Advance, 5.);
    assert!(panel.caret(&spacing, cursor_metrics()).unwrap().4);
    assert!(
        panel
            .context_menu
            .as_ref()
            .unwrap()
            .row_position(panel.context_viewport(), &spacing)
            .unwrap()
            .1
            > 1,
        "menu wheel navigation carries its selected row into the viewport"
    );
    panel.key(
        &Keystroke::parse("escape").unwrap(),
        &spacing,
        Path::new("."),
        5.1,
    );
    assert_eq!(panel.caret(&spacing, cursor_metrics()), editor_caret);
}

/// A unique enabled access key wins over a navigation alias. Disabled actions
/// stay inert and unassigned navigation keys still move through the menu.
#[test]
fn native_menu_shortcuts_and_pointer_choose_the_same_enabled_item() {
    let spacing = TextSpacing::new(
        std::sync::Arc::new(gpui::NoopTextSystem::new()),
        gpui::FontId(0),
        16.,
        9.,
    );
    for caption in ["创建检查点(&K)", "Create chec&kpoint"] {
        let mut frame = frame();
        frame.menu = Some(
            serde_json::from_value(json!({
                "title":"History", "items":[
                    {"label":"&First", "action":"first"},
                    {"label":"禁用(&D)", "action":"disabled", "disabled":true},
                    {"label":caption, "action":"checkpoint"}
                ]
            }))
            .unwrap(),
        );
        for click in [false, true] {
            let mut panel = NativePanel::new(&frame, 1, "");
            panel.layout(Rect {
                x: 5,
                y: 3,
                w: 40,
                h: 10,
            });
            let key = |p: &mut NativePanel, input| {
                p.key(
                    &Keystroke::parse(input).unwrap(),
                    &spacing,
                    Path::new("."),
                    0.,
                )
            };
            assert!(key(&mut panel, "d").is_empty());
            assert!(panel.context_open());
            let result = if click {
                let metrics = cursor_metrics();
                let menu = panel.context_menu.as_ref().unwrap();
                let area = menu.area(panel.context_viewport(), &spacing).unwrap();
                panel.press(
                    metrics.at(area.x as f32 + 2.5, area.y as f32 + 3.5),
                    1,
                    metrics,
                    &spacing,
                    0.,
                )
            } else {
                key(&mut panel, "k")
            };
            assert!(
                matches!(result.as_slice(), [Effect::Action { action, .. }] if action == "checkpoint")
            );
        }
    }
}

/// A collapsed editor keeps a navigable title caret without exposing its hidden text caret.
#[test]
fn native_cursor_collapsed_title_does_not_point_into_hidden_text() {
    let spacing = TextSpacing::new(
        std::sync::Arc::new(gpui::NoopTextSystem::new()),
        gpui::FontId(0),
        16.,
        9.,
    );
    let mut frame = frame();
    frame.panes[0].title = "Commit".into();
    let mut panel = NativePanel::new(&frame, 1, "");
    panel.layout(Rect {
        x: 5,
        y: 3,
        w: 40,
        h: 2,
    });
    let area = panel.pane_area("text").unwrap();
    let title_x = (area.x + area.border_title_columns(None).start) as f32;
    assert_eq!(
        panel.caret(&spacing, cursor_metrics()),
        Some((title_x, area.y as f32, 1., false, true))
    );
    panel.layout(Rect {
        x: 5,
        y: 3,
        w: 0,
        h: 0,
    });
    assert!(
        panel
            .caret(&spacing, cursor_metrics())
            .is_none_or(|caret| !caret.4)
    );

    // A middle collapsed title follows its shifted top border while keeping its hidden body empty.
    let mut upper = frame.panes[0].clone();
    upper.id = "upper".into();
    let mut lower = frame.panes[0].clone();
    lower.id = "lower".into();
    frame.panes.extend([upper, lower]);
    frame.layout = serde_json::from_value(json!({"type":"split", "axis":"vertical", "children":
        (["upper", "text", "lower"].map(|id| json!({"size":{"type":"fixed", "value":2}, "node":{"type":"pane", "id":id}})))
    })).unwrap();
    let mut panel = NativePanel::new(&frame, 1, "");
    panel.layout(Rect {
        x: 5,
        y: 3,
        w: 40,
        h: 6,
    });
    let caret = panel.caret(&spacing, cursor_metrics()).unwrap();
    assert!((caret.1 * 22. - (5. * 22. - 2.8)).abs() < 0.001);
    assert_eq!(panel.body_area("text").unwrap().h, 0);
}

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
fn focus_border_stays_with_the_nearest_window_and_keeps_parent_selection() {
    let frame = nested_history_frame();
    let mut panel = NativePanel::new(&frame, 1, "");
    panel.layout(Rect {
        x: 0,
        y: 0,
        w: 100,
        h: 40,
    });
    let selection = panel.panes["history"].selected.clone();
    assert_eq!(panel.focused_frame(), Some(0));
    panel.focus = "new".into();
    assert_eq!(panel.focused_frame(), None, "the child owns its border");
    assert_eq!(panel.panes["history"].selected, selection);
    panel.inline.insert("new".into());
    assert_eq!(
        panel.focused_frame(),
        Some(1),
        "only the nearest frame is active"
    );
    panel.focus = "history".into();
    assert_eq!(panel.focused_frame(), Some(0));
    assert_eq!(panel.panes["history"].selected, selection);
    panel.layout(Rect {
        x: 0,
        y: 0,
        w: 0,
        h: 0,
    });
    assert_eq!(panel.focused_frame(), None);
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
    assert_eq!((summary.x, summary.y, summary.w, summary.h), (6, 4, 98, 2));
    assert_eq!((new.x, new.y, new.w, new.h), (7, 7, 47, 34));
    assert_eq!((old.x, old.y, old.w, old.h), (55, 7, 48, 34));
    assert_eq!(
        panel.body_area("history").map(|area| (area.y, area.h)),
        Some((5, 1))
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
    for width in [9, 12, 19, 32, 80, 160] {
        let original = super::layout::column_slots(&columns, width);
        columns[1].text = "refs/remotes/origin/very-long-reference/".repeat(100);
        let long = super::layout::column_slots(&columns, width);
        assert_eq!(original, long, "reference length must not move author/time");
        assert_eq!(long.len(), 4);
        assert!(long.iter().all(|slot| !slot.is_empty()));
        assert_eq!(
            long[0].start, 1,
            "the leading cell belongs to the row cursor"
        );
        assert!(long.windows(2).all(|pair| pair[0].end <= pair[1].start));
        assert_eq!(long.last().unwrap().end, width);
        if width >= 12 {
            assert!(long.iter().all(|slot| slot.len() >= 2));
        }
        if width >= 15 {
            assert!(long.windows(2).all(|pair| pair[1].start - pair[0].end == 2));
        }
    }
    for width in 0..9 {
        let slots = super::layout::column_slots(&columns, width);
        assert!(
            slots
                .iter()
                .all(|slot| slot.start <= slot.end && slot.end <= width)
        );
    }
}

/// Topology consumes a fixed leading slot while headers, rows and summaries share text geometry.
#[test]
fn topology_slots_preserve_text_alignment_and_narrow_viewports() {
    use nanobug_plugin_sdk::panel::ListColumn;
    let columns =
        [("subject", 5), ("refs", 3), ("author", 2), ("time", 3)].map(|(text, weight)| {
            ListColumn {
                text: text.into(),
                weight,
            }
        });
    for width in 0..180 {
        for lanes in [0, 1, 2, 8, 64] {
            let slots = super::layout::list_slots(&columns, width, lanes);
            if width <= 18 {
                assert!(
                    slots.graph.is_empty(),
                    "the graph must leave space for sixteen text cells, the shared gap and the cursor"
                );
            }
            assert!(slots.graph.start <= slots.graph.end && slots.graph.end <= width);
            assert!(
                slots
                    .columns
                    .iter()
                    .all(|slot| slot.start <= slot.end && slot.end <= width)
            );
            assert!(
                slots
                    .columns
                    .windows(2)
                    .all(|pair| pair[0].end <= pair[1].start)
            );
            assert!(slots.columns[0].start >= slots.graph.end);
            if slots.graph.is_empty() {
                assert_eq!(slots.columns, super::layout::column_slots(&columns, width));
            } else {
                let gap = slots.columns[1].start - slots.columns[0].end;
                assert_eq!(gap, 1);
                assert_eq!(slots.columns[0].start - slots.graph.end, gap);
                assert!(
                    slots
                        .columns
                        .windows(2)
                        .all(|pair| pair[1].start - pair[0].end == gap)
                );
                assert_eq!(slots.text_start, slots.graph.end + gap);
                assert!(width - slots.text_start >= 16);
            }
            if lanes == 1 && width >= 19 {
                assert_eq!(slots.graph.len(), 1);
            }
        }
    }
    for count in [0, 1, 16] {
        let columns = vec![
            ListColumn {
                text: "column".into(),
                weight: 1
            };
            count
        ];
        for width in 0..180 {
            for lanes in [0, 1, 64] {
                let slots = super::layout::list_slots(&columns, width, lanes);
                assert!(slots.graph.end <= width && slots.text_start <= width);
                assert!(
                    slots
                        .columns
                        .iter()
                        .all(|slot| slot.start <= slot.end && slot.end <= width)
                );
                if !slots.graph.is_empty() {
                    let gap = slots.text_start - slots.graph.end;
                    assert!(width - slots.text_start >= 16);
                    assert!(
                        slots
                            .columns
                            .windows(2)
                            .all(|pair| pair[1].start - pair[0].end == gap)
                    );
                }
            }
        }
    }
}

/// Direct native consumers reject unresolved rows rather than displaying an empty selectable table.
#[test]
fn unresolved_list_snapshots_preserve_the_previous_native_view() {
    use nanobug_plugin_sdk::panel::ListSnapshot;
    let mut original = frame();
    original.panes[0].content = Content::List {
        rows: vec![nanobug_plugin_sdk::panel::Row {
            id: "one".into(),
            text: "first".into(),
            ..Default::default()
        }]
        .into(),
        header: vec![],
        selected: Some("one".into()),
        on_select: None,
        on_activate: None,
        on_reach_end: None,
    };
    let mut native = NativePanel::new(&original, 1, "");
    let mut unresolved = original.clone();
    unresolved.revision += 1;
    unresolved.list_snapshots.insert(
        "text".into(),
        ListSnapshot {
            revision: 1,
            retain_rows: true,
            ..Default::default()
        },
    );
    let Content::List { rows, .. } = &mut unresolved.panes[0].content else {
        panic!()
    };
    rows.clear();
    native.sync(&unresolved, 1, "");
    assert_eq!(native.frame.revision, original.revision);
    let Content::List { rows, .. } = &native.frame.panes[0].content else {
        panic!()
    };
    assert_eq!(rows[0].text, "first");
    assert!(native.take_notice().unwrap().contains("列表内容引用"));
    let mut empty = NativePanel::new(&unresolved, 2, "");
    assert!(empty.frame.closed && empty.frame.panes.is_empty());
    assert!(empty.take_notice().unwrap().contains("列表内容引用"));
    let snapshot = unresolved.list_snapshots.get_mut("text").unwrap();
    snapshot.retain_rows = false;
    snapshot.append_from = Some(1);
    snapshot.revision = 2;
    native.sync(&unresolved, 1, "");
    assert_eq!(native.frame.revision, original.revision);
    assert!(native.take_notice().unwrap().contains("列表内容引用"));
    let mut projection = original.clone();
    projection.revision += 2;
    projection.list_snapshots.insert(
        "text".into(),
        ListSnapshot {
            revision: 1,
            collapsed: vec!["folder".into()],
            ..Default::default()
        },
    );
    native.sync(&projection, 1, "");
    assert_eq!(native.frame.revision, original.revision);
    assert!(native.take_notice().unwrap().contains("列表内容引用"));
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
                }
                .into(),
            },
            bindings: vec![],
            on_focus: None,
        }],
        focus: Some("text".into()),
        ..Default::default()
    }
}

#[test]
fn warnings_are_consumed_once_without_changing_focus_layout_or_footer() {
    use nanobug_plugin_sdk::panel::Notice;
    let mut frame = frame();
    frame.hints = "Return: Esc".into();
    frame.notice = Some(Notice {
        id: 1,
        message: "First warning".into(),
    });
    let mut panel = NativePanel::new(&frame, 1, "");
    let focus = panel.focus.clone();
    assert_eq!(panel.take_notice().as_deref(), Some("First warning"));
    assert!(panel.take_notice().is_none());
    frame.revision += 1;
    panel.sync(&frame, 1, "");
    assert!(
        panel.take_notice().is_none(),
        "ordinary republication must not restart the toast"
    );
    assert_eq!(panel.focus, focus);
    assert_eq!(panel.hints(), "Return: Esc");
    assert_eq!(panel.panes.len(), 1);
    frame.notice.as_mut().unwrap().id = 2;
    frame.revision += 1;
    panel.sync(&frame, 1, "");
    assert_eq!(
        panel.take_notice().as_deref(),
        Some("First warning"),
        "new IDs may repeat the same text"
    );
    panel.set_error("Host warning".into());
    assert_eq!(panel.hints(), "Return: Esc");
    assert_eq!(panel.take_notice().as_deref(), Some("Host warning"));
    assert!(panel.take_notice().is_none());
    panel.sync(&frame, 2, "");
    assert_eq!(
        panel.take_notice().as_deref(),
        Some("First warning"),
        "fresh instances own fresh warning IDs"
    );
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
    panel.menu_scroll.y_mut().request(20, 100, 1.);
    let mut hidden = PaneState::default();
    hidden.scroll.y_mut().request(20, 100, 1.);
    panel.panes.insert("hidden".into(), hidden);
    assert!(!panel.scrolling());
    panel
        .panes
        .get_mut("text")
        .unwrap()
        .scroll
        .y_mut()
        .request(20, 100, 1.);
    assert!(panel.scrolling());
    panel.areas.get_mut("text").unwrap().h = 1;
    assert!(!panel.scrolling());
}
