//! Native editing must keep the shared comparison projection bound to the live result text.

use super::*;

/// Layout and both source panes are usable before a complete large comparison is published.
#[test]
fn async_large_comparison_shows_layout_then_complete_folded_result() {
    use nanobug_plugin_sdk::comparison::two_way_async;
    let pane = |id: &str, text: String| {
        ComparisonPane::new(
            id,
            id,
            TextDocument {
                id: id.into(),
                text,
                read_only: true,
                ..Default::default()
            },
        )
    };
    let old = (0..60_000)
        .map(|n| format!("line {n}\n"))
        .collect::<String>();
    let new = old.replace("line 59999", "changed at end");
    let view = two_way_async(pane("new", new), pane("old", old), "async-large")
        .with_unchanged_folding("Alt+z", 3);
    let frame = Panel {
        id: "async-large".into(),
        focus: Some("new".into()),
        layout: view.layout,
        panes: view.panes,
        ..Default::default()
    };
    let mut native = NativePanel::new(&frame, 1, "");
    native.layout(Rect {
        w: 120,
        h: 40,
        ..Default::default()
    });
    assert!(native.comparisons.busy());
    assert_eq!(native.editor().unwrap().vim().doc.starts.len(), 60_001);
    native.finish_comparisons();
    assert_eq!(
        native.hunks["async-large"].changes.last().unwrap().new.end,
        60_000
    );
    assert!(!native.editor().unwrap().vim().doc.hidden_rows().is_empty());
}
use nanobug_plugin_sdk::{
    comparison::{ComparisonPane, three_way, two_way},
    panel::TextDocument,
};

/// Horizontal pane switches follow shared display rows, including insertion/deletion spacers.
#[test]
fn comparison_horizontal_focus_keeps_aligned_caret_and_uses_nearest_text() {
    let new = "0123456789 head\n0123456789 tail".to_owned();
    let old =
        "0123456789 head\n0123456789 removed-a\n0123456789 removed-b\n0123456789 tail".to_owned();
    let diff = nanobug_comparison::compare(&old, &new);
    let pane = |id: &str, text| {
        ComparisonPane::new(
            id,
            id,
            TextDocument {
                id: id.into(),
                text,
                read_only: true,
                ..Default::default()
            },
        )
    };
    let view = two_way(pane("new", new), pane("old", old), &diff.rows, "diff");
    let frame = Panel {
        id: "caret-transfer".into(),
        focus: Some("old".into()),
        layout: view.layout,
        panes: view.panes,
        ..Default::default()
    };
    let mut panel = NativePanel::new(&frame, 1, "");
    panel.layout(Rect {
        w: 100,
        h: 20,
        ..Default::default()
    });
    let spacing = TextSpacing::new(
        std::sync::Arc::new(gpui::NoopTextSystem::new()),
        gpui::FontId(0),
        16.,
        9.,
    );
    for (old_row, new_row) in [(3, 1), (1, 0), (2, 1)] {
        panel.focus = "old".into();
        let editor = panel.editor_mut().unwrap();
        editor.jump_to(editor.vim().doc.offset(old_row, 7));
        assert!(
            panel
                .key(
                    &Keystroke::parse("ctrl-h").unwrap(),
                    &spacing,
                    Path::new("."),
                    0.
                )
                .is_empty()
        );
        assert_eq!(panel.focus(), "new");
        let doc = &panel.editor().unwrap().vim().doc;
        assert_eq!(
            doc.location(doc.cursor),
            (new_row, 7),
            "source row {old_row}"
        );
        assert!(
            panel
                .key(
                    &Keystroke::parse("ctrl-l").unwrap(),
                    &spacing,
                    Path::new("."),
                    0.
                )
                .is_empty()
        );
        assert_eq!(panel.focus(), "old");
        let doc = &panel.editor().unwrap().vim().doc;
        assert_eq!(
            doc.location(doc.cursor),
            (if new_row == 0 { 0 } else { 3 }, 7)
        );
    }
}

/// A pane switch reveals a far-right caret during the next ordinary animation frame.
#[test]
fn comparison_focus_reveals_long_line_caret_without_another_key() {
    let text = "x".repeat(32_768);
    let pane = |id: &str| {
        ComparisonPane::new(
            id,
            id,
            TextDocument {
                id: id.into(),
                text: text.clone(),
                read_only: true,
                ..Default::default()
            },
        )
    };
    let view =
        nanobug_plugin_sdk::comparison::two_way_async(pane("new"), pane("old"), "long-focus");
    let frame = Panel {
        id: "long-focus".into(),
        focus: Some("new".into()),
        layout: view.layout,
        panes: view.panes,
        ..Default::default()
    };
    let mut panel = NativePanel::new(&frame, 1, "");
    panel.layout(Rect {
        w: 100,
        h: 20,
        ..Default::default()
    });
    panel.finish_comparisons();
    let spacing = TextSpacing::new(
        std::sync::Arc::new(gpui::NoopTextSystem::new()),
        gpui::FontId(0),
        16.,
        9.,
    );
    panel.editor_mut().unwrap().jump_to(text.len() - 1);
    panel.key(
        &Keystroke::parse("ctrl-l").unwrap(),
        &spacing,
        Path::new("."),
        0.,
    );
    assert_eq!(panel.focus(), "old");
    panel.advance(&spacing, ScrollInput::Advance, ScrollInput::Advance, 0.1);
    let editor = panel.editor().unwrap();
    assert_eq!(editor.vim().doc.cursor, text.len() - 1);
    assert_eq!(
        editor.buffer().scroll.x().target(),
        panel.panes["new"]
            .editor
            .as_ref()
            .unwrap()
            .buffer()
            .scroll
            .x()
            .target()
    );
    assert!(
        editor.buffer().scroll.x().target() > 32_000,
        "focus transfer must reveal the horizontal caret without a subsequent movement key"
    );
}

/// Wheel events on either side use the longer visible source, even with focus outside the pair.
#[test]
fn comparison_horizontal_wheel_shares_motion_and_limits() {
    let spacing = TextSpacing::new(
        std::sync::Arc::new(gpui::NoopTextSystem::new()),
        gpui::FontId(0),
        16.,
        9.,
    );
    let metrics = Metrics {
        origin: gpui::point(gpui::px(0.), gpui::px(0.)),
        cw: 10.,
        lh: 20.,
        font_size: 16.,
    };
    for (new, old, focus) in [
        ("x".repeat(180), "short".into(), "new"),
        (String::new(), "y".repeat(180), "files"),
    ] {
        let diff = nanobug_comparison::compare(&old, &new);
        let pane = |id: &str, text| {
            ComparisonPane::new(
                id,
                id,
                TextDocument {
                    id: id.into(),
                    text,
                    read_only: true,
                    ..Default::default()
                },
            )
        };
        let view = two_way(pane("new", new), pane("old", old), &diff.rows, "pair");
        let mut panes = view.panes;
        panes.push(serde_json::from_value(json!({
            "id":"files", "title":"Files", "content":{"type":"list","rows":[{"id":"a","text":"a.rs"}]}
        })).unwrap());
        let layout = serde_json::from_value(json!({"type":"split","axis":"horizontal","children":[
            {"size":{"type":"fixed","value":16},"node":{"type":"pane","id":"files"}},
            {"size":{"type":"flex","value":1},"node":view.layout}
        ]}))
        .unwrap();
        let frame = Panel {
            id: "wheel".into(),
            focus: Some(focus.into()),
            layout,
            panes,
            ..Default::default()
        };
        let mut panel = NativePanel::new(&frame, 1, "");
        panel.layout(Rect {
            w: 101,
            h: 18,
            ..Default::default()
        });
        let area = panel.editor_area("new").unwrap();
        let maximum = 181
            - panel.panes["new"]
                .editor
                .as_ref()
                .unwrap()
                .text_area(area)
                .w;
        let point = |id: &str| metrics.at(panel.editor_area(id).unwrap().x as f32 + 6., 4.);
        let left = point("new");
        let right = point("old");
        assert_eq!(panel.wheel_columns_at(left, metrics, 6.), 0);
        assert_eq!(panel.wheel_columns_at(right, metrics, 6.), 1);
        for tick in 0..240 {
            let now = tick as f64 / 120.;
            let wheel = match tick {
                0..=9 => Some((right, 5)),
                10 => Some((left, -3)),
                11 => Some((left, 500)),
                120 => Some((right, -500)),
                _ => None,
            };
            if let Some((at, delta)) = wheel {
                panel.scroll_at(
                    at,
                    metrics,
                    &spacing,
                    ScrollInput::Advance,
                    ScrollInput::Wheel(delta),
                    now,
                );
            } else {
                panel.advance(&spacing, ScrollInput::Advance, ScrollInput::Advance, now);
            }
            assert_eq!(panel.focus(), focus);
            let x = |id: &str| panel.panes[id].editor.as_ref().unwrap().buffer().scroll.x();
            let (a, b) = (x("new"), x("old"));
            assert_eq!(
                (a.position(), a.target(), a.velocity()),
                (b.position(), b.target(), b.velocity())
            );
            match tick {
                9 => assert_eq!(a.target(), 50),
                10 => assert!(a.target() < 50),
                119 => assert_eq!(a.position(), maximum as f32),
                239 => assert_eq!(a.position(), 0.),
                _ => {}
            }
        }
    }
}

/// Closed unchanged regions count once; measured columns survive tabs, Unicode and short targets.
#[test]
fn comparison_horizontal_focus_handles_folded_unicode_short_and_empty_text() {
    let spacing = TextSpacing::new(
        std::sync::Arc::new(gpui::NoopTextSystem::new()),
        gpui::FontId(0),
        16.,
        9.,
    );
    for (source, target, source_byte, target_byte) in [
        ("\tαβZ end", "    αβZ end", "\tαβ".len(), "    αβ".len()),
        (
            "\t中a\u{301}Z end",
            "    中a\u{301}Z end",
            "\t中a\u{301}".len(),
            "    中a\u{301}".len(),
        ),
        ("0123456789 source", "x", 8, 0),
        ("0123456789 source", "", 8, 0),
    ] {
        let mut old: Vec<_> = (0..200).map(|line| format!("unchanged {line}")).collect();
        old[102] = source.into();
        let mut new = old.clone();
        new[102] = target.into();
        let new = new.join("\n");
        let old = old.join("\n");
        let diff = nanobug_comparison::compare(&old, &new);
        let pane = |id: &str, text| {
            ComparisonPane::new(
                id,
                id,
                TextDocument {
                    id: id.into(),
                    text,
                    read_only: true,
                    ..Default::default()
                },
            )
        };
        let view = two_way(pane("new", new), pane("old", old), &diff.rows, "diff")
            .with_unchanged_folding("Alt+z", 3);
        let frame = Panel {
            id: "folded-caret".into(),
            focus: Some("old".into()),
            layout: view.layout,
            panes: view.panes,
            ..Default::default()
        };
        let mut panel = NativePanel::new(&frame, 1, "");
        panel.layout(Rect {
            w: 120,
            h: 22,
            ..Default::default()
        });
        let editor = panel.editor_mut().unwrap();
        assert!(!editor.vim().doc.hidden_rows().is_empty());
        editor.jump_to(editor.vim().doc.starts[102] + source_byte);
        panel.key(
            &Keystroke::parse("ctrl-h").unwrap(),
            &spacing,
            Path::new("."),
            0.,
        );
        let editor = panel.editor().unwrap();
        assert_eq!(
            editor.vim().doc.cursor,
            editor.vim().doc.starts[102] + target_byte,
            "{target:?}"
        );
        assert!(
            !editor.vim().doc.hidden_rows().is_empty(),
            "switch must not unfold text"
        );
        panel.advance(&spacing, ScrollInput::Advance, ScrollInput::Advance, 0.1);
        assert_eq!(
            panel.panes["new"]
                .editor
                .as_ref()
                .unwrap()
                .buffer()
                .scroll
                .y()
                .target(),
            panel.panes["old"]
                .editor
                .as_ref()
                .unwrap()
                .buffer()
                .scroll
                .y()
                .target()
        );
    }
}

/// Exercise real SDK columns, inward gutters and native layout with long matching source lines.
fn two_way_frame(new_lines: usize, old_lines: usize) -> Panel {
    let source = |lines: usize| {
        (0..lines)
            .map(|_| "0123456789".repeat(16))
            .collect::<Vec<_>>()
            .join("\n")
    };
    let new = source(new_lines);
    let old = source(old_lines);
    let diff = nanobug_comparison::compare(&old, &new);
    let pane = |id: &str, text| {
        ComparisonPane::new(
            id,
            id,
            TextDocument {
                id: id.into(),
                text,
                ..Default::default()
            },
        )
    };
    let view = two_way(pane("new", new), pane("old", old), &diff.rows, "diff")
        .with_unchanged_folding("Alt+z", 3);
    Panel {
        id: "equal-width".into(),
        focus: Some("new".into()),
        layout: view.layout,
        panes: view.panes,
        ..Default::default()
    }
}

/// Odd viewport widths must not give one comparison source an extra visible character.
#[test]
fn comparison_columns_show_equal_character_counts_at_every_width() {
    let mut panel = NativePanel::new(&two_way_frame(100, 100), 1, "");
    for width in 0..210 {
        panel.layout(Rect {
            x: 3,
            y: 2,
            w: width,
            h: 20,
        });
        let text = |id: &str| {
            panel.panes[id]
                .editor
                .as_ref()
                .unwrap()
                .text_area(panel.editor_area(id).unwrap())
        };
        assert_eq!(
            panel.editor_area("new").unwrap().w,
            panel.editor_area("old").unwrap().w
        );
        assert_eq!(text("new").w, text("old").w, "viewport width {width}");
    }
}

/// Binding a live Markdown file must not split the comparison pane during or after alignment.
#[test]
fn bound_markdown_comparison_uses_the_full_pane() {
    use nanobug_plugin_sdk::comparison::two_way_async;

    let mut doc = Document::new("# Current\n\nA long line of Markdown text");
    doc.path = Some("README.md".into());
    let current = TextDocument {
        id: "current".into(),
        binding: Some(7),
        ..Default::default()
    };
    let previous = TextDocument {
        id: "previous".into(),
        text: "# Previous\n\nA long line of Markdown text".into(),
        ..Default::default()
    };
    let view = two_way_async(
        ComparisonPane::new("new", "Current", current),
        ComparisonPane::new("old", "Previous", previous),
        "pair",
    );
    let frame = Panel {
        id: "markdown".into(),
        focus: Some("new".into()),
        layout: view.layout,
        panes: view.panes,
        ..Default::default()
    };
    frame.validate().unwrap();
    let mut panel = NativePanel::new(&frame, 1, "");
    panel.layout(Rect {
        w: 186,
        h: 24,
        ..Default::default()
    });
    panel.bind_document("new", 7, Some(doc.shared_view()));
    let area = panel.editor_area("new").unwrap();
    let width = |panel: &NativePanel, id: &str| {
        let editor = panel.panes[id].editor.as_ref().unwrap();
        editor.text_area(panel.editor_area(id).unwrap()).w
    };
    let pending = width(&panel, "new");
    assert_eq!(panel.editor().unwrap().view_policy().0, ViewContext::Diff);
    panel.finish_comparisons();
    let editor = panel.editor().unwrap();
    assert!(editor.has_comparison_view());
    assert!(!editor.vim().is_read_only());
    assert_eq!(width(&panel, "new"), width(&panel, "old"));
    assert_eq!(pending, width(&panel, "new"));
    assert!(editor.markdown_preview_area(area).is_none());
    assert!(EditorWindow::new(doc).markdown_preview_area(area).is_some());
}

/// The host classifies the actual layout independently of language, mutability or pane names.
#[test]
fn three_way_and_embedded_views_can_share_an_editable_source_without_layout_leaks() {
    let mut frame = merge_frame();
    let mut panel = NativePanel::new(&frame, 1, "");
    for id in ["current", "result", "incoming"] {
        let editor = panel.panes[id].editor.as_ref().unwrap();
        assert_eq!(editor.view_policy().0, ViewContext::Merge);
        assert!(
            !editor
                .view_policy()
                .allows(nanobug::view::ViewCapability::Split)
        );
    }
    frame.panes.retain(|pane| pane.id == "result");
    frame.layout = Layout::Pane {
        id: "result".into(),
    };
    if let Content::Text { document } = &mut frame.panes[0].content {
        document.presentation = Default::default();
        document.presentation.soft_wrap = true;
    }
    frame.revision += 1;
    frame.validate().unwrap();
    panel.sync(&frame, 1, "");
    let editor = panel.editor().unwrap();
    assert_eq!(editor.view_policy().0, ViewContext::Embedded);
    assert!(
        editor
            .view_policy()
            .allows(nanobug::view::ViewCapability::SoftWrap)
    );
    assert!(!editor.has_comparison_view());
    assert!(!editor.vim().is_read_only());
    assert_eq!(editor.vim().doc.text, "head\ntail\n");
}

/// Different source line counts cannot steal text cells on only one side of a comparison.
#[test]
fn comparison_columns_reserve_equal_gutters_across_line_number_digit_boundaries() {
    for (new_lines, old_lines) in [(100, 99), (999, 1000), (1000, 99)] {
        let mut panel = NativePanel::new(&two_way_frame(new_lines, old_lines), 1, "");
        panel.layout(Rect {
            x: 3,
            y: 2,
            w: 101,
            h: 20,
        });
        let text = |id: &str| {
            panel.panes[id]
                .editor
                .as_ref()
                .unwrap()
                .text_area(panel.editor_area(id).unwrap())
        };
        assert_eq!(
            text("new").w,
            text("old").w,
            "source lines {new_lines}/{old_lines}"
        );
    }
}

/// Folding and horizontal offsets preserve identical rendered columns and source hit positions.
#[test]
fn comparison_width_remains_equal_after_folding_and_horizontal_scroll() {
    let spacing = TextSpacing::new(
        std::sync::Arc::new(gpui::NoopTextSystem::new()),
        gpui::FontId(0),
        16.,
        9.,
    );
    let metrics = Metrics {
        origin: gpui::point(gpui::px(0.), gpui::px(0.)),
        cw: 9.,
        lh: 20.,
        font_size: 16.,
    };
    let mut panel = NativePanel::new(&two_way_frame(1000, 999), 1, "");
    for folded in [false, true, false] {
        panel.layout(Rect {
            x: 3,
            y: 2,
            w: 101,
            h: 20,
        });
        if !panel.editor().unwrap().vim().doc.hidden_rows().is_empty() != folded {
            panel.key(
                &Keystroke::parse("alt-z").unwrap(),
                &spacing,
                Path::new("."),
                0.,
            );
        }
        for width in [100, 101, 102] {
            panel.layout(Rect {
                x: 3,
                y: 2,
                w: width,
                h: 20,
            });
            for left in [0, 8] {
                let mut rendered = Vec::new();
                for id in ["new", "old"] {
                    let area = panel.editor_area(id).unwrap();
                    let editor = panel.panes.get_mut(id).unwrap().editor.as_mut().unwrap();
                    editor.restore_native_view((0, 0), 0, left, 1000);
                    let text = editor.text_area(area);
                    for column in [0, text.w - 1] {
                        let point = metrics.at((text.x + column) as f32, text.y as f32 + 0.5);
                        let offset = editor.offset(point, area, metrics, &spacing);
                        assert_eq!(editor.vim().doc.location(offset), (0, left + column));
                    }
                    let (_, content) = editor.content_frames(
                        crate::grid::windows::WindowFrame {
                            area,
                            selected: false,
                            modal_open: false,
                            controls_hovered: false,
                            spacing: &spacing,
                        },
                        |_| None,
                    );
                    rendered.push(content.row_text(0));
                }
                assert_eq!(
                    rendered[0], rendered[1],
                    "width {width}, folded {folded}, horizontal {left}"
                );
            }
        }
    }
}

/// Build the same three-source/result declaration used by Git and other comparison callers.
fn merge_frame() -> Panel {
    let pane = |id: &str, editable: bool| {
        ComparisonPane::new(
            id,
            id,
            TextDocument {
                id: id.into(),
                text: "head\ntail\n".into(),
                read_only: !editable,
                on_change: editable.then(|| "changed".into()),
                ..Default::default()
            },
        )
    };
    let view = three_way(
        pane("current", false),
        pane("result", true),
        pane("incoming", false),
        "merge",
    );
    Panel {
        id: "comparison-tests".into(),
        revision: 1,
        focus: Some("result".into()),
        layout: view.layout,
        panes: view.panes,
        ..Default::default()
    }
}

/// A confirmed newline becomes visible before any asynchronous guest acknowledgement arrives.
#[test]
fn native_merge_edit_immediately_realigns_all_three_documents() {
    let mut panel = NativePanel::new(&merge_frame(), 1, "");
    panel.editor_mut().unwrap().edit(|vim, _| {
        vim.mode = Mode::Insert;
        nanobug::vim::Action::None
    });
    let effects = panel.text("new\n");
    assert!(
        effects
            .iter()
            .any(|effect| matches!(effect, Effect::Action { action, .. } if action == "changed"))
    );
    assert_eq!(panel.editor().unwrap().vim().doc.text, "new\nhead\ntail\n");
    let rows = |id: &str| match &panel
        .frame()
        .panes
        .iter()
        .find(|pane| pane.id == id)
        .unwrap()
        .content
    {
        Content::Text { document } => document.presentation.rows.clone(),
        _ => unreachable!(),
    };
    assert_eq!(rows("result"), vec![Some(0), Some(1), Some(2), Some(3)]);
    assert_eq!(rows("current"), vec![None, Some(0), Some(1), Some(2)]);
    assert_eq!(rows("incoming"), vec![None, Some(0), Some(1), Some(2)]);
}

/// A late transformation cannot attach old row maps to newer manual text or consume its revision.
#[test]
fn native_merge_stale_reply_keeps_live_text_and_its_projection() {
    let mut frame = merge_frame();
    let mut panel = NativePanel::new(&frame, 1, "");
    panel.editor_mut().unwrap().edit(|vim, _| {
        vim.mode = Mode::Insert;
        nanobug::vim::Action::None
    });
    panel.text("new\n");
    let revision = panel.editor().unwrap().vim().doc.revision;
    frame.revision += 1;
    if let Content::Text { document } = &mut frame
        .panes
        .iter_mut()
        .find(|pane| pane.id == "result")
        .unwrap()
        .content
    {
        document.revision += 1;
        document.expected_revision = Some(0);
    }
    panel.sync(&frame, 1, "");
    assert_eq!(panel.editor().unwrap().vim().doc.text, "new\nhead\ntail\n");
    assert_eq!(panel.editor().unwrap().vim().doc.revision, revision);
    let Content::Text { document } = &panel
        .frame()
        .panes
        .iter()
        .find(|pane| pane.id == "result")
        .unwrap()
        .content
    else {
        unreachable!()
    };
    assert_eq!(
        document.presentation.rows,
        vec![Some(0), Some(1), Some(2), Some(3)]
    );
    assert_eq!(
        panel.panes["result"].document.as_ref().unwrap().1,
        0,
        "rejected guest revisions must remain eligible for a later valid acknowledgement"
    );
}

/// Local projection updates must not impersonate the guest acknowledgement used before save actions.
#[test]
fn native_merge_projection_keeps_published_text_until_guest_acknowledges() {
    let mut frame = merge_frame();
    let mut panel = NativePanel::new(&frame, 1, "");
    panel.editor_mut().unwrap().edit(|vim, _| {
        vim.mode = Mode::Insert;
        nanobug::vim::Action::None
    });
    panel.text("new\n");
    let published = |panel: &NativePanel| match &panel
        .frame()
        .panes
        .iter()
        .find(|pane| pane.id == "result")
        .unwrap()
        .content
    {
        Content::Text { document } => document.text.clone(),
        _ => unreachable!(),
    };
    assert_eq!(
        published(&panel),
        "head\ntail\n",
        "local edits are not guest acknowledgements"
    );
    frame.revision += 1;
    panel.sync(&frame, 1, "");
    assert_eq!(
        published(&panel),
        "head\ntail\n",
        "a stale sync cannot acknowledge local edits either"
    );
    assert_eq!(panel.editor().unwrap().vim().doc.text, "new\nhead\ntail\n");
    frame.revision += 1;
    if let Content::Text { document } = &mut frame
        .panes
        .iter_mut()
        .find(|pane| pane.id == "result")
        .unwrap()
        .content
    {
        document.text = "new\nhead\ntail\n".into();
    }
    panel.sync(&frame, 1, "");
    assert_eq!(published(&panel), "new\nhead\ntail\n");
}
