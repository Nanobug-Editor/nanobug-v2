//! Paging regressions run through the same retained list input as real native Git panels.

use super::*;
use std::{hint::black_box, time::Instant};

fn fixture(count: usize) -> (NativePanel, TextSpacing) {
    let rows: Vec<_> = (0..count)
        .map(|index| {
            json!({"id":format!("commit-{index}"),"text":format!("Commit {index}"),
            "columns":[{"text":format!("Commit {index}"),"weight":1}]})
        })
        .collect();
    let frame: Panel = serde_json::from_value(json!({
        "id":"paging","focus":"history","layout":{"type":"pane","id":"history"},
        "panes":[{"id":"history","title":"History","content":{
            "type":"list","rows":rows,"header":[{"text":"Subject","weight":1}],
            "on_select":"select","on_reach_end":"history-reach-end"
        }}]
    }))
    .unwrap();
    frame.validate().unwrap();
    let mut panel = NativePanel::new(&frame, 1, "");
    panel.layout(Rect {
        w: 100,
        h: 15,
        ..Default::default()
    });
    let spacing = TextSpacing::new(
        std::sync::Arc::new(gpui::NoopTextSystem::new()),
        gpui::FontId(0),
        16.,
        9.,
    );
    panel.advance(&spacing, ScrollInput::Advance, ScrollInput::Advance, 0.);
    (panel, spacing)
}

fn pagination(effects: &[Effect]) -> Vec<&Value> {
    effects
        .iter()
        .filter_map(|effect| match effect {
            Effect::Action {
                action, argument, ..
            } if action == "history-reach-end" => Some(argument),
            _ => None,
        })
        .collect()
}

#[test]
fn native_history_paging_keyboard_requests_once_before_loaded_end() {
    let (mut panel, spacing) = fixture(100);
    let down = Keystroke::parse("j").unwrap();
    let mut requested = 0;
    for index in 1..100 {
        let effects = panel.key(&down, &spacing, Path::new("."), index as f64 / 60.);
        for argument in pagination(&effects) {
            requested += 1;
            assert_eq!(argument["loaded"], 100);
            assert_eq!(argument["last_id"], "commit-99");
        }
    }
    assert_eq!(
        requested, 1,
        "moving through the loaded boundary must request another page exactly once"
    );
    for _ in 0..20 {
        assert!(pagination(&panel.key(&down, &spacing, Path::new("."), 1.7)).is_empty());
    }
}

#[test]
fn native_history_paging_wheel_preserves_focus_and_rearms_after_append() {
    let (mut panel, spacing) = fixture(100);
    let metrics = Metrics {
        cw: 9.,
        lh: 22.,
        font_size: 16.,
        origin: gpui::point(gpui::px(0.), gpui::px(0.)),
    };
    let point = metrics.at(5., 5.);
    panel.focus = "another-pane".into();
    let effects = panel.scroll_at(
        point,
        metrics,
        &spacing,
        ScrollInput::Wheel(100),
        ScrollInput::Advance,
        1.,
    );
    assert_eq!(pagination(&effects).len(), 1);
    assert_eq!(pagination(&effects)[0]["focus"], "another-pane");
    assert_eq!(pagination(&effects)[0]["pane"], "history");
    assert_eq!(panel.focus, "another-pane");
    for index in 1..20 {
        panel.advance(
            &spacing,
            ScrollInput::Advance,
            ScrollInput::Advance,
            1. + index as f64 / 60.,
        );
        let effects = panel.scroll_at(
            point,
            metrics,
            &spacing,
            ScrollInput::Wheel(4),
            ScrollInput::Advance,
            1. + index as f64 / 60.,
        );
        assert!(
            pagination(&effects).is_empty(),
            "the same tail cannot flood guest requests"
        );
    }
    let old_target = panel.panes["history"].scroll.y().target();
    let mut appended = panel.frame.clone();
    appended.revision += 1;
    let Content::List { rows, .. } = &mut appended.panes[0].content else {
        panic!()
    };
    rows.extend((100..200).map(|index| nanobug_plugin_sdk::panel::Row {
        id: format!("commit-{index}"),
        text: format!("Commit {index}"),
        ..Default::default()
    }));
    panel.sync(&appended, 1, "");
    panel.layout(Rect {
        w: 100,
        h: 15,
        ..Default::default()
    });
    assert_eq!(panel.panes["history"].scroll.y().target(), old_target);
    let effects = panel.scroll_at(
        point,
        metrics,
        &spacing,
        ScrollInput::Wheel(100),
        ScrollInput::Advance,
        5.,
    );
    assert_eq!(pagination(&effects).len(), 1);
    assert_eq!(pagination(&effects)[0]["loaded"], 200);
    assert_eq!(pagination(&effects)[0]["last_id"], "commit-199");
    assert!(
        panel.panes["history"].scroll.y().target() > old_target,
        "new records become scrollable immediately"
    );
}

#[test]
fn native_history_paging_ignores_horizontal_upward_and_fixed_boundaries() {
    let (mut panel, spacing) = fixture(10);
    let metrics = Metrics {
        cw: 9.,
        lh: 22.,
        font_size: 16.,
        origin: gpui::point(gpui::px(0.), gpui::px(0.)),
    };
    let point = metrics.at(5., 5.);
    assert!(
        panel
            .scroll_at(
                point,
                metrics,
                &spacing,
                ScrollInput::Wheel(-4),
                ScrollInput::Advance,
                1.
            )
            .is_empty()
    );
    assert!(
        panel
            .scroll_at(
                point,
                metrics,
                &spacing,
                ScrollInput::Advance,
                ScrollInput::Wheel(4),
                2.
            )
            .is_empty()
    );
    panel.panes.get_mut("history").unwrap().fixed_rows = Some(3);
    assert!(
        panel
            .scroll_at(
                point,
                metrics,
                &spacing,
                ScrollInput::Wheel(4),
                ScrollInput::Advance,
                3.
            )
            .is_empty()
    );
}

#[test]
fn native_history_paging_failure_notice_allows_one_explicit_retry() {
    let (mut panel, spacing) = fixture(100);
    let end = Keystroke::parse("shift-g").unwrap();
    assert_eq!(
        pagination(&panel.key(&end, &spacing, Path::new("."), 1.)).len(),
        1
    );
    let mut failed = panel.frame.clone();
    failed.revision += 1;
    failed.notice = Some(nanobug_plugin_sdk::panel::Notice {
        id: 1,
        message: "Request failed; retry".into(),
    });
    panel.sync(&failed, 1, "");
    assert_eq!(
        pagination(&panel.key(&end, &spacing, Path::new("."), 2.)).len(),
        1
    );
    failed.revision += 1;
    panel.sync(&failed, 1, "");
    assert!(
        pagination(&panel.key(&end, &spacing, Path::new("."), 2.5)).is_empty(),
        "a repeated notice cannot create a retry loop"
    );
}

#[test]
fn native_history_cancelled_request_retries_only_on_later_downward_input() {
    let (mut panel, spacing) = fixture(100);
    let end = Keystroke::parse("shift-g").unwrap();
    assert_eq!(
        pagination(&panel.key(&end, &spacing, Path::new("."), 0.1)).len(),
        1
    );
    let mut unchanged = panel.frame.clone();
    unchanged.revision += 1;
    panel.sync(&unchanged, 1, "");
    assert!(pagination(&panel.key(&end, &spacing, Path::new("."), 0.6)).is_empty());
    // A cancelled guest operation can leave identical rows and no failure notice.
    panel.advance(&spacing, ScrollInput::Advance, ScrollInput::Advance, 1.2);
    assert!(
        panel.take_effects().is_empty(),
        "elapsed time never schedules a background retry"
    );
    assert_eq!(
        pagination(&panel.key(&end, &spacing, Path::new("."), 1.2)).len(),
        1
    );
    assert!(pagination(&panel.key(&end, &spacing, Path::new("."), 1.3)).is_empty());
    panel.advance(&spacing, ScrollInput::Advance, ScrollInput::Advance, 10.);
    assert!(
        panel.take_effects().is_empty(),
        "idle animation does not poll the guest"
    );
}

#[test]
fn native_history_selection_replies_reuse_rows_and_identity_index() {
    let (mut panel, spacing) = fixture(10_000);
    let mut frame = panel.frame.clone();
    frame.list_snapshots.insert(
        "history".into(),
        serde_json::from_value(json!({"revision":1,"retain_rows":false})).unwrap(),
    );
    frame.revision += 1;
    panel.sync(&frame, 1, "");
    let Content::List { rows, .. } = &panel.frame.panes[0].content else {
        panic!()
    };
    let allocation = rows.clone();
    let indexed_id = panel.panes["history"]
        .row_indices
        .get_key_value("commit-0")
        .unwrap()
        .0
        .as_ptr();
    let started = Instant::now();
    for index in 1..100 {
        frame.revision += 1;
        let Content::List { selected, .. } = &mut frame.panes[0].content else {
            panic!()
        };
        *selected = Some(format!("commit-{index}"));
        panel.sync(&frame, 1, "");
        panel.advance(
            &spacing,
            ScrollInput::Advance,
            ScrollInput::Advance,
            index as f64 / 60.,
        );
        let Content::List { rows, .. } = &panel.frame.panes[0].content else {
            panic!()
        };
        assert!(
            rows.ptr_eq(&allocation),
            "selection-only replies retain immutable list storage"
        );
        assert_eq!(
            panel.panes["history"]
                .row_indices
                .get_key_value("commit-0")
                .unwrap()
                .0
                .as_ptr(),
            indexed_id
        );
    }
    println!(
        "10k immutable native sync+advance mean={:?}",
        started.elapsed() / 99
    );
}

#[test]
fn native_resource_append_preserves_prefix_index_and_large_text_storage() {
    use nanobug_ui_model::{
        OwnerContext, SceneStore, UiReceipt,
        panel::{NativeResourceAdapter, PanelPublisher},
    };
    let (fixture, _) = fixture(1000);
    let mut source = fixture.frame.clone();
    source.list_snapshots.insert(
        "history".into(),
        serde_json::from_value(json!({"revision":1,"retain_rows":false})).unwrap(),
    );
    source.panes.push(serde_json::from_value(json!({"id":"body","title":"Body","content":{"type":"text","document":{
        "id":"large","revision":1,"read_only":true,"text":"中文 long line 🦀\n".repeat(50_000)
    }}})).unwrap());
    let owner = OwnerContext::new(93, 1);
    let mut store = SceneStore::default();
    let handle = store.open(owner, 1).unwrap();
    let mut publisher = PanelPublisher::new(handle);
    let mut adapter = NativeResourceAdapter::default();
    let transaction = publisher.update(source.clone(), vec![]).unwrap().unwrap();
    let receipt = store.apply(owner, &transaction);
    assert!(matches!(receipt, UiReceipt::Accepted { .. }));
    publisher.acknowledge(&receipt).unwrap();
    let frame = adapter
        .prepare(store.surface(owner, handle).unwrap())
        .unwrap();
    let mut native = NativePanel::new(&frame, 1, "");
    let first_index = native.panes["history"]
        .row_indices
        .get_key_value("commit-0")
        .unwrap()
        .0
        .as_ptr();
    let Content::Text { document } = &native.frame.panes[1].content else {
        panic!()
    };
    let body = document.text.as_ptr();
    source.list_snapshots.get_mut("history").unwrap().revision = 2;
    source
        .list_snapshots
        .get_mut("history")
        .unwrap()
        .append_from = Some(1);
    let Content::List { rows, .. } = &mut source.panes[0].content else {
        panic!()
    };
    *rows = vec![nanobug_plugin_sdk::panel::Row {
        id: "commit-1000".into(),
        text: "Next".into(),
        ..Default::default()
    }]
    .into();
    let transaction = publisher.update(source, vec![]).unwrap().unwrap();
    assert!(matches!(
        store.apply(owner, &transaction),
        UiReceipt::Accepted { .. }
    ));
    let frame = adapter
        .prepare(store.surface(owner, handle).unwrap())
        .unwrap();
    assert_eq!(frame.row_appends["history"].1, 1000);
    native.sync(&frame, 1, "");
    assert_eq!(native.panes["history"].row_indices.len(), 1001);
    assert_eq!(
        native.panes["history"]
            .row_indices
            .get_key_value("commit-0")
            .unwrap()
            .0
            .as_ptr(),
        first_index
    );
    let Content::Text { document } = &native.frame.panes[1].content else {
        panic!()
    };
    assert_eq!(document.text.as_ptr(), body);
}

/// Large retained histories keep navigation proportional to the viewport, not the loaded prefix.
#[test]
fn one_hundred_thousand_rows_keep_navigation_storage_and_smooth_scroll() {
    let (mut panel, spacing) = fixture(100_000);
    let Content::List { rows, .. } = &panel.frame.panes[0].content else {
        panic!()
    };
    let allocation = rows.clone();
    panel.key(
        &Keystroke::parse("shift-g").unwrap(),
        &spacing,
        Path::new("."),
        1.,
    );
    let mut samples = Vec::new();
    for step in 0..240 {
        let key = Keystroke::parse(if step % 120 < 60 { "k" } else { "j" }).unwrap();
        let started = Instant::now();
        panel.key(&key, &spacing, Path::new("."), 2. + step as f64 / 60.);
        panel.advance(
            &spacing,
            ScrollInput::Advance,
            ScrollInput::Advance,
            2. + step as f64 / 60.,
        );
        samples.push(started.elapsed().as_secs_f64() * 1000.);
        let Content::List { rows, .. } = &panel.frame.panes[0].content else {
            panic!()
        };
        assert!(rows.ptr_eq(&allocation));
        assert_eq!(rows.len(), 100_000);
    }
    samples.sort_by(f64::total_cmp);
    eprintln!(
        "100k native navigation+advance p95={:.3}ms p99={:.3}ms (no pixel readback)",
        samples[227], samples[237]
    );
}

/// Reproducible timing evidence, kept opt-in so machine speed does not gate correctness.
#[test]
#[ignore]
fn native_history_navigation_scaling_measurement() {
    for count in [1_000, 50_000] {
        let (mut panel, spacing) = fixture(count);
        let end = Keystroke::parse("shift-g").unwrap();
        panel.key(&end, &spacing, Path::new("."), 1.);
        let keys = [
            Keystroke::parse("k").unwrap(),
            Keystroke::parse("j").unwrap(),
        ];
        let started = Instant::now();
        for index in 0..100 {
            black_box(panel.key(
                &keys[index % 2],
                &spacing,
                Path::new("."),
                2. + index as f64 / 60.,
            ));
            panel.advance(
                &spacing,
                ScrollInput::Advance,
                ScrollInput::Advance,
                2. + index as f64 / 60.,
            );
        }
        println!(
            "history rows={count}, key+advance mean={:?}",
            started.elapsed() / 100
        );
    }
}
