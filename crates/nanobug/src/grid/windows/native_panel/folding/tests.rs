//! Real native comparison input, projections and cold navigation, without guest/Git callbacks.

use super::*;
use nanobug_plugin_sdk::{
    comparison::{ComparisonPane, two_way},
    panel::TextDocument,
};

/// Build an explicitly expanded comparison with edits, insertion spacers and Unicode for toggle tests.
fn fixture(lines: usize) -> (Panel, NativePanel, TextSpacing) {
    let old: Vec<_> = (0..lines).map(|line| format!("line {line} 中文")).collect();
    let mut new = old.clone();
    new[lines / 3] = "changed 中文".into();
    new.insert(lines / 2, "inserted".into());
    new.remove(lines * 3 / 4);
    let old = old.join("\n");
    let new = new.join("\n");
    let diff = nanobug_comparison::compare(&old, &new);
    let pane = |id: &str, text: String| {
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
    let frame = Panel {
        id: "fold-test".into(),
        focus: Some("new".into()),
        layout: view.layout,
        panes: view.panes,
        ..Default::default()
    };
    frame.validate().unwrap();
    let spacing = TextSpacing::new(
        std::sync::Arc::new(gpui::NoopTextSystem::new()),
        gpui::FontId(0),
        16.,
        9.,
    );
    let mut panel = NativePanel::new(&frame, 1, "");
    panel.layout(Rect {
        w: 120,
        h: 24,
        ..Default::default()
    });
    key(&mut panel, &spacing, "alt-z");
    (frame, panel, spacing)
}

/// Native keys must never request Git or change source text when folding a read-only comparison.
fn key(panel: &mut NativePanel, spacing: &TextSpacing, token: &'static str) {
    assert!(
        panel
            .key(
                &Keystroke::parse(token).unwrap(),
                spacing,
                Path::new("."),
                0.
            )
            .is_empty()
    );
}

/// Wheel bursts and direction changes keep a folded comparison stable without another key press.
#[test]
fn folded_diff_rapid_wheel_preserves_projection_and_scroll_direction() {
    let (_, mut panel, spacing) = fixture(50_000);
    panel.layout(Rect {
        w: 120,
        h: 12,
        ..Default::default()
    });
    key(&mut panel, &spacing, "alt-z");
    let metrics = Metrics {
        origin: gpui::point(gpui::px(0.), gpui::px(0.)),
        cw: 9.,
        lh: 20.,
        font_size: 16.,
    };
    let compact = panel.editor().unwrap().visual_rows(50, &spacing).len();
    assert!(compact < 100, "fixture must contain long closed regions");
    let started = std::time::Instant::now();
    for (burst, (id, delta)) in [("new", 3), ("old", -3), ("old", 3), ("new", -3)]
        .into_iter()
        .enumerate()
    {
        let area = panel.pane_area(id).unwrap();
        let pointer = metrics.at((area.x + 5) as f32, (area.y + 5) as f32);
        let mut previous = panel.editor().unwrap().buffer().scroll.y().position();
        for tick in 0..20 {
            let now = (burst * 20 + tick + 1) as f64 / 120.;
            assert!(
                panel
                    .scroll_at(
                        pointer,
                        metrics,
                        &spacing,
                        ScrollInput::Wheel(delta),
                        ScrollInput::Advance,
                        now
                    )
                    .is_empty()
            );
            panel.advance(&spacing, ScrollInput::Advance, ScrollInput::Advance, now);
            for side in ["new", "old"] {
                let editor = panel.panes[side].editor.as_ref().unwrap();
                assert_eq!(
                    editor.visual_rows(50, &spacing).len(),
                    compact,
                    "wheel must not unfold source lines: burst {burst}, tick {tick}, side {side}"
                );
            }
            let current = panel.editor().unwrap().buffer().scroll.y().position();
            let peer = panel.panes["old"]
                .editor
                .as_ref()
                .unwrap()
                .buffer()
                .scroll
                .y()
                .position();
            assert!(
                (current - peer).abs() <= 0.001,
                "aligned rows drifted: burst {burst}, tick {tick}, new={current}, old={peer}"
            );
            assert!(
                (current - previous) * delta as f32 >= -0.001,
                "wheel reversed within a burst: burst {burst}, tick {tick}, {previous} -> {current}"
            );
            previous = current;
        }
    }
    for tick in 80..140 {
        panel.advance(
            &spacing,
            ScrollInput::Advance,
            ScrollInput::Advance,
            (tick + 1) as f64 / 120.,
        );
    }
    assert!(
        !panel.scrolling(),
        "wheel burst must settle without another input"
    );
    assert_eq!(panel.editor().unwrap().buffer().scroll.y().position(), 0.);
    eprintln!("140 folded 50k-line wheel frames: {:?}", started.elapsed());
}

/// First visits fold by default; an explicit expanded choice survives loading and a cold restore.
#[test]
fn comparison_defaults_to_folded_and_remembers_explicit_expansion() {
    let (frame, _, spacing) = fixture(180);
    let mut panel = NativePanel::new(&frame, 1, "");
    for id in ["new", "old"] {
        assert!(
            !panel.panes[id]
                .editor
                .as_ref()
                .unwrap()
                .vim()
                .doc
                .hidden_rows()
                .is_empty(),
            "first comparison must fold unchanged paragraphs in {id}"
        );
    }
    let mut legacy = serde_json::to_value(panel.navigation_snapshot()).unwrap();
    legacy.as_object_mut().unwrap().remove("folded_groups");
    legacy.as_object_mut().unwrap().remove("expanded_groups");
    panel.restore_navigation(serde_json::from_value(legacy).unwrap());
    assert!(
        !panel.editor().unwrap().vim().doc.hidden_rows().is_empty(),
        "older navigation checkpoints must also use the folded default"
    );
    key(&mut panel, &spacing, "alt-z");
    assert!(panel.editor().unwrap().vim().doc.hidden_rows().is_empty());
    let mut loading = frame.clone();
    loading.revision = 1;
    for pane in &mut loading.panes {
        if let Content::Text { document } = &mut pane.content {
            document.id.push_str("-loading");
            document.text.clear();
            document.presentation.rows.clear();
            document.presentation.marks.clear();
        }
    }
    panel.sync(&loading, 1, "");
    let saved = serde_json::to_vec(&panel.navigation_snapshot()).unwrap();
    let mut restored = NativePanel::new(&loading, 2, "");
    restored.restore_navigation(serde_json::from_slice(&saved).unwrap());
    let mut next = frame.clone();
    next.revision = 2;
    for pane in &mut next.panes {
        if let Content::Text { document } = &mut pane.content {
            document.id.push_str("-next");
        }
    }
    restored.sync(&next, 2, "");
    assert!(
        restored
            .editor()
            .unwrap()
            .vim()
            .doc
            .hidden_rows()
            .is_empty(),
        "manual expansion must override the default after a cold restore"
    );
    key(&mut restored, &spacing, "alt-z");
    assert!(
        !restored
            .editor()
            .unwrap()
            .vim()
            .doc
            .hidden_rows()
            .is_empty()
    );
}

/// Folding is a view command and must leave Normal-mode Escape available to the parent panel.
#[test]
fn fold_toggle_keeps_escape_return_available_after_normal_prefixes() {
    for prefix in [None, Some("3"), Some("g"), Some("z"), Some("[")] {
        for focus in ["new", "old"] {
            let (_, mut panel, spacing) = fixture(180);
            panel.frame.on_escape = Some("back".into());
            panel.focus = focus.into();
            if let Some(prefix) = prefix {
                key(&mut panel, &spacing, prefix);
            }
            key(&mut panel, &spacing, "alt-z");
            let effects = panel.key(
                &Keystroke::parse("escape").unwrap(),
                &spacing,
                Path::new("."),
                0.,
            );
            assert!(
                matches!(effects.as_slice(), [Effect::Action { action, .. }] if action == "back"),
                "{focus}/{prefix:?}: missing return action"
            );
        }
    }
}

/// A file switch publishes an empty comparison before its contents; the user's folding choice survives.
#[test]
fn fold_preference_survives_loading_and_short_files() {
    let (frame, mut panel, spacing) = fixture(180);
    key(&mut panel, &spacing, "alt-z");
    let mut loading = frame.clone();
    loading.revision = 1;
    for pane in &mut loading.panes {
        if let Content::Text { document } = &mut pane.content {
            document.id.push_str("-loading");
            document.text.clear();
            document.presentation.rows.clear();
            document.presentation.marks.clear();
        }
    }
    panel.sync(&loading, 1, "");
    // Persist while the source is absent, as can happen when the user closes during a file switch.
    let saved = panel.navigation_snapshot();
    let mut restored = NativePanel::new(&loading, 2, "");
    restored.restore_navigation(saved);
    let (mut short, _, _) = fixture(6);
    short.revision = 2;
    panel.sync(&short, 1, "");
    restored.sync(&short, 2, "");
    let (mut next, _, _) = fixture(240);
    next.revision = 3;
    for pane in &mut next.panes {
        if let Content::Text { document } = &mut pane.content {
            document.id.push_str("-next");
        }
    }
    panel.sync(&next, 1, "");
    assert!(
        panel.editor().unwrap().visual_rows(50, &spacing).len() < 100,
        "next file must inherit the collapsed view"
    );
    restored.sync(&next, 2, "");
    assert!(
        restored.editor().unwrap().visual_rows(50, &spacing).len() < 100,
        "cold restore must retain the folding preference even without a loaded source"
    );
    key(&mut panel, &spacing, "alt-z");
    assert!(panel.editor().unwrap().vim().doc.hidden_rows().is_empty());
    next.revision += 1;
    for pane in &mut next.panes {
        if let Content::Text { document } = &mut pane.content {
            document.id.push_str("-again");
        }
    }
    panel.sync(&next, 1, "");
    assert!(
        panel.editor().unwrap().vim().doc.hidden_rows().is_empty(),
        "expanded preference must survive file switches too"
    );
}

/// Enter/search reveals are local exceptions, not a change to the preference for subsequent files.
#[test]
fn revealing_every_region_does_not_disable_folding_for_next_file() {
    let (mut frame, mut panel, spacing) = fixture(180);
    key(&mut panel, &spacing, "alt-z");
    let headers: Vec<_> = panel.fold_groups["diff"]
        .ranges
        .iter()
        .map(|range| range.start)
        .collect();
    let Content::Text { document } = &frame.panes[0].content else {
        unreachable!()
    };
    let headers: Vec<_> = headers
        .into_iter()
        .map(|row| document.presentation.rows[row].unwrap())
        .collect();
    for header in headers {
        panel.editor_mut().unwrap().edit(|vim, _| {
            vim.move_to_row(header);
            nanobug::vim::Action::None
        });
        key(&mut panel, &spacing, "enter");
    }
    assert!(panel.editor().unwrap().vim().doc.hidden_rows().is_empty());
    frame.revision += 1;
    for pane in &mut frame.panes {
        if let Content::Text { document } = &mut pane.content {
            document.id.push_str("-next");
        }
    }
    panel.sync(&frame, 1, "");
    assert!(!panel.editor().unwrap().vim().doc.hidden_rows().is_empty());
}

/// Navigation from a folded large source must fit the runtime UI budget without copying its text.
#[test]
fn folded_large_file_escape_has_bounded_callback_context() {
    let (_, mut panel, spacing) = fixture(100_000);
    panel.frame.on_escape = Some("back".into());
    key(&mut panel, &spacing, "alt-z");
    let effects = panel.key(
        &Keystroke::parse("escape").unwrap(),
        &spacing,
        Path::new("."),
        0.,
    );
    let [
        Effect::Action {
            action, argument, ..
        },
    ] = effects.as_slice()
    else {
        panic!("missing return action");
    };
    assert_eq!(action, "back");
    assert_eq!(argument["focus"], "new");
    assert_eq!(argument["document_id"], "new");
    assert!(
        serde_json::to_vec(argument).unwrap().len() < 4096,
        "Escape must not serialize the source file into a UI event"
    );
}

/// A closed region is one motion target; Enter opens both projections during the same input.
#[test]
fn enter_unfolds_the_current_region_in_both_panes_without_a_followup_motion() {
    let (_, mut panel, spacing) = fixture(180);
    let full = panel.editor().unwrap().visual_rows(50, &spacing).len();
    key(&mut panel, &spacing, "alt-z");
    let compact = panel.editor().unwrap().visual_rows(50, &spacing).len();
    assert!(compact < full);
    for token in ["3", "j"] {
        key(&mut panel, &spacing, token);
    }
    let editor = panel.editor().unwrap();
    let header = editor.vim().doc.location(editor.vim().doc.cursor).0;
    assert_eq!(header, 3);
    let count = editor.vim().doc.folded_end_row(header).unwrap() - header;
    key(&mut panel, &spacing, "enter");
    assert!(!panel.fold_groups["diff"].closed[0]);
    for id in ["new", "old"] {
        let editor = panel.panes[id].editor.as_ref().unwrap();
        assert_eq!(editor.visual_rows(50, &spacing).len(), compact + count);
        assert!(!editor.vim().doc.folded_at(header));
        assert_eq!(editor.vim().doc.revision, 0);
    }
    assert_eq!(
        panel
            .editor()
            .unwrap()
            .vim()
            .doc
            .location(panel.editor().unwrap().vim().doc.cursor)
            .0,
        header
    );
}

#[test]
fn toggling_keeps_changes_context_source_coordinates_and_synchronized_scroll() {
    let (frame, mut panel, spacing) = fixture(180);
    let full = panel.editor().unwrap().visual_rows(50, &spacing).len();
    let pointers: Vec<_> = ["new", "old"]
        .into_iter()
        .map(|id| {
            panel.panes[id]
                .editor
                .as_ref()
                .unwrap()
                .vim()
                .doc
                .text
                .as_ptr()
        })
        .collect();
    key(&mut panel, &spacing, "alt-z");
    let compact = panel.editor().unwrap().visual_rows(50, &spacing).len();
    assert!(compact < full / 2);
    assert!(
        panel.fold_groups["diff"]
            .closed
            .iter()
            .all(|closed| *closed)
    );
    for (index, id) in ["new", "old"].into_iter().enumerate() {
        let editor = panel.panes[id].editor.as_ref().unwrap();
        assert_eq!(editor.vim().doc.text.as_ptr(), pointers[index]);
        assert_eq!(editor.visual_rows(50, &spacing).len(), compact);
        assert_eq!(editor.vim().doc.revision, 0);
        let Content::Text { document } = &frame.panes[index].content else {
            unreachable!()
        };
        for mark in &document.presentation.marks {
            for line in mark.start..mark.end {
                assert!(
                    !editor
                        .vim()
                        .doc
                        .hidden_rows()
                        .iter()
                        .any(|range| range.contains(&line))
                );
            }
        }
    }
    for _ in 0..5 {
        key(&mut panel, &spacing, "j");
    }
    assert!(
        panel
            .editor()
            .unwrap()
            .vim()
            .doc
            .location(panel.editor().unwrap().vim().doc.cursor)
            .0
            > 5
    );
    key(&mut panel, &spacing, "pagedown");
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
    panel.focus = "old".into();
    key(&mut panel, &spacing, "alt-z");
    for id in ["new", "old"] {
        let editor = panel.panes[id].editor.as_ref().unwrap();
        assert!(editor.vim().doc.hidden_rows().is_empty());
        assert_eq!(editor.visual_rows(50, &spacing).len(), full);
    }
}

#[test]
fn search_reveals_the_same_region_in_both_columns_and_retained_frames_keep_folds() {
    let (frame, mut panel, spacing) = fixture(180);
    key(&mut panel, &spacing, "alt-z");
    let compact = panel.editor().unwrap().visual_rows(50, &spacing).len();
    let mut retained = frame.clone();
    for pane in &mut retained.panes {
        if let Content::Text { document } = &mut pane.content {
            document.retain_content = true;
            document.text.clear();
            document.presentation = Default::default();
        }
    }
    panel.sync(&retained, 1, "");
    assert_eq!(
        panel.editor().unwrap().visual_rows(50, &spacing).len(),
        compact
    );
    key(&mut panel, &spacing, "/");
    panel.text("line 20 中文");
    key(&mut panel, &spacing, "enter");
    assert_eq!(
        panel
            .editor()
            .unwrap()
            .vim()
            .doc
            .location(panel.editor().unwrap().vim().doc.cursor)
            .0,
        20
    );
    assert!(panel.editor().unwrap().visual_rows(50, &spacing).len() > compact);
    assert_eq!(
        panel.panes["new"]
            .editor
            .as_ref()
            .unwrap()
            .visual_rows(50, &spacing)
            .len(),
        panel.panes["old"]
            .editor
            .as_ref()
            .unwrap()
            .visual_rows(50, &spacing)
            .len()
    );
}

#[test]
fn cold_snapshot_restores_folding_without_copying_source_or_executing_actions() {
    let (frame, mut panel, spacing) = fixture(180);
    key(&mut panel, &spacing, "alt-z");
    key(&mut panel, &spacing, "pagedown");
    let saved = serde_json::to_string(&panel.navigation_snapshot()).unwrap();
    assert!(!saved.contains("中文"));
    let mut restored = NativePanel::new(&frame, 2, "");
    restored.layout(Rect {
        w: 120,
        h: 24,
        ..Default::default()
    });
    restored.restore_navigation(serde_json::from_str(&saved).unwrap());
    assert_eq!(
        restored.editor().unwrap().visual_rows(50, &spacing).len(),
        panel.editor().unwrap().visual_rows(50, &spacing).len()
    );
    assert_eq!(
        restored.editor().unwrap().buffer().scroll.y().target(),
        panel.editor().unwrap().buffer().scroll.y().target()
    );
    key(&mut restored, &spacing, "alt-z");
    assert!(
        restored
            .editor()
            .unwrap()
            .vim()
            .doc
            .hidden_rows()
            .is_empty()
    );
}

#[test]
fn unfolding_from_a_spacer_uses_one_animation_origin_for_both_columns() {
    let (_, mut panel, spacing) = fixture(180);
    key(&mut panel, &spacing, "alt-z");
    let editor = panel.panes["new"].editor.as_ref().unwrap();
    let top = editor.visual_rows(50, &spacing).first_row(90);
    for id in ["new", "old"] {
        panel
            .panes
            .get_mut(id)
            .unwrap()
            .editor
            .as_mut()
            .unwrap()
            .restore_native_view((90, 0), top, 0, 0);
    }
    panel.focus = "old".into();
    key(&mut panel, &spacing, "alt-z");
    let left = panel.panes["new"]
        .editor
        .as_ref()
        .unwrap()
        .buffer()
        .scroll
        .y();
    let right = panel.panes["old"]
        .editor
        .as_ref()
        .unwrap()
        .buffer()
        .scroll
        .y();
    assert_eq!(left.target(), right.target());
    assert_eq!(
        left.position(),
        right.position(),
        "spacer anchors must not briefly misalign columns"
    );
    key(&mut panel, &spacing, "alt-z");
    for id in ["new", "old"] {
        panel
            .panes
            .get_mut(id)
            .unwrap()
            .editor
            .as_mut()
            .unwrap()
            .restore_native_view((130, 0), 0, 0, 0);
    }
    key(&mut panel, &spacing, "alt-z");
    let left = panel.panes["new"]
        .editor
        .as_ref()
        .unwrap()
        .buffer()
        .scroll
        .y();
    let right = panel.panes["old"]
        .editor
        .as_ref()
        .unwrap()
        .buffer()
        .scroll
        .y();
    assert_eq!(
        left.position(),
        right.position(),
        "revealing the source caret must not separate animation positions"
    );
}

#[test]
fn large_source_navigation_reuses_candidates_and_source_buffers() {
    let (_, mut panel, spacing) = fixture(100_000);
    let ranges = panel.fold_groups["diff"].ranges.as_ptr();
    let source = panel.editor().unwrap().vim().doc.text.as_ptr();
    let start = std::time::Instant::now();
    key(&mut panel, &spacing, "alt-z");
    let toggle = start.elapsed();
    let start = std::time::Instant::now();
    for _ in 0..100 {
        key(&mut panel, &spacing, "j");
        key(&mut panel, &spacing, "k");
    }
    eprintln!(
        "100k comparison: toggle={toggle:?}, 200 movement keys={:?}",
        start.elapsed()
    );
    assert_eq!(panel.fold_groups["diff"].ranges.as_ptr(), ranges);
    assert_eq!(panel.editor().unwrap().vim().doc.text.as_ptr(), source);
    assert!(panel.editor().unwrap().visual_rows(50, &spacing).len() < 50);
}

#[test]
fn short_or_fully_changed_sources_stay_visible_and_identical_sources_can_fold() {
    let same = (0..40)
        .map(|line| format!("same {line}"))
        .collect::<Vec<_>>()
        .join("\n");
    for (old, new, folded) in [
        ("", "new", false),
        ("old", "", false),
        ("a\nb", "a\nb", false),
        (same.as_str(), same.as_str(), true),
    ] {
        let diff = nanobug_comparison::compare(old, new);
        let pane = |id: &str, source: &str| {
            ComparisonPane::new(
                id,
                id,
                TextDocument {
                    id: id.into(),
                    text: source.into(),
                    ..Default::default()
                },
            )
        };
        let view = two_way(pane("new", new), pane("old", old), &diff.rows, "diff")
            .with_unchanged_folding("Alt+z", 3);
        let frame = Panel {
            id: "edges".into(),
            focus: Some("new".into()),
            layout: view.layout,
            panes: view.panes,
            ..Default::default()
        };
        frame.validate().unwrap();
        let (_, _, spacing) = fixture(20);
        let mut panel = NativePanel::new(&frame, 1, "");
        panel.layout(Rect {
            w: 120,
            h: 24,
            ..Default::default()
        });
        key(&mut panel, &spacing, "alt-z");
        key(&mut panel, &spacing, "alt-shift-z");
        assert!(panel.editor().unwrap().vim().doc.hidden_rows().is_empty());
        key(&mut panel, &spacing, "alt-z");
        for id in ["new", "old"] {
            let editor = panel.panes[id].editor.as_ref().unwrap();
            assert_eq!(!editor.vim().doc.hidden_rows().is_empty(), folded);
            if folded {
                assert_eq!(editor.visual_rows(50, &spacing).len(), 7);
            }
        }
    }
}

/// Whole-file additions/deletions leave one side entirely composed of alignment spacers.
#[test]
fn absent_comparison_side_remains_responsive_to_enter_and_navigation() {
    let text = (0..2_000)
        .map(|line| format!("deleted line {line}\n"))
        .collect::<String>();
    let (_, _, spacing) = fixture(20);
    for (old, new) in [(text.as_str(), ""), ("", text.as_str())] {
        let diff = nanobug_comparison::compare(old, new);
        let pane = |id: &str, source: &str| {
            ComparisonPane::new(
                id,
                id,
                TextDocument {
                    id: id.into(),
                    text: source.into(),
                    ..Default::default()
                },
            )
        };
        let view = two_way(pane("new", new), pane("old", old), &diff.rows, "diff")
            .with_unchanged_folding("Alt+z", 3);
        let frame = Panel {
            id: "absent-side".into(),
            focus: Some("new".into()),
            layout: view.layout,
            panes: view.panes,
            ..Default::default()
        };
        frame.validate().unwrap();
        let mut panel = NativePanel::new(&frame, 1, "");
        panel.layout(Rect {
            w: 120,
            h: 24,
            ..Default::default()
        });
        for id in ["new", "old"] {
            panel.focus = id.into();
            for token in ["enter", "j", "k", "pagedown", "pageup", "alt-z", "alt-z"] {
                key(&mut panel, &spacing, token);
                panel.advance(&spacing, ScrollInput::Reveal, ScrollInput::Reveal, 0.);
            }
            let editor = panel.editor().unwrap();
            assert_eq!(editor.vim().doc.text, if id == "new" { new } else { old });
            assert_eq!(editor.visual_rows(50, &spacing).len(), diff.rows.len());
        }
    }
}
