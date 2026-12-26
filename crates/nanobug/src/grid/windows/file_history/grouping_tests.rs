//! Exercise the rendered list and comparison requests against actual persisted versions.
use super::*;
use nanobug::file_history::{ChangeInput, ChangeSetInput, HistorySource, HistoryStore};
use nanobug_plugin_sdk::panel::{Content, Rows};
use serde_json::json;

fn rows(window: &HistoryWindow) -> Rows {
    let panel = window.snapshot();
    panel.validate().unwrap();
    let Content::List { rows, .. } = &panel.panes[0].content else {
        panic!("expected history list")
    };
    rows.clone()
}

#[test]
fn old_operations_stay_independent_after_reopening() -> anyhow::Result<()> {
    let temp = tempfile::tempdir()?;
    let project = temp.path().join("project");
    std::fs::create_dir(&project)?;
    let store = HistoryStore::open(temp.path().join("history"))?;
    for (ms, path, content) in [
        (0, "a", "old"),
        (3000, "a", "first"),
        (5999, "b", "second"),
        (8998, "a", "latest"),
    ] {
        store.commit(ChangeSetInput {
            scope: project.clone(),
            source: HistorySource::ExternalChange,
            label: None,
            timestamp_ms: Some(ms),
            changes: vec![ChangeInput::snapshot(
                project.join(path),
                content.as_bytes(),
            )],
        })?;
    }
    drop(store);
    let store = HistoryStore::open(temp.path().join("history"))?;
    let entries = store.list_scope(&project, None)?;
    assert_eq!(entries.len(), 4);
    let mut window =
        HistoryWindow::new(project.clone(), project, entries.clone(), Scope::Project, 1);
    let visible = rows(&window);
    assert_eq!(visible.len(), 4);
    assert!(visible.iter().all(|row| row.expanded.is_none()));
    let Request::Compare { entry } = window.handle_action("compare", &json!({}))? else {
        panic!("project record must open its file");
    };
    assert_eq!(store.read(&entry)?, b"latest");
    window.show_comparison(Comparison::new(
        entry.clone(),
        store.read(&entry)?,
        Vec::new(),
        None,
        entry.path.clone(),
        false,
        None,
    ));
    window.handle_action("back", &json!({}))?;
    window.handle_action("select", &json!({"id": visible[2].id}))?;
    window.set_entries(entries);
    let Request::Compare { entry } = window.handle_action("compare", &json!({}))? else {
        panic!("old revision must remain accessible");
    };
    assert_eq!(store.read(&entry)?, b"first");
    Ok(())
}

#[test]
fn adjacent_drafts_keep_distinct_rows_and_open_directly() -> anyhow::Result<()> {
    use HistorySource::{Checkpoint, ManualLabel, Saved};
    let temp = tempfile::tempdir()?;
    let project = temp.path().join("project");
    std::fs::create_dir(&project)?;
    let store = HistoryStore::open(temp.path().join("history"))?;
    let mut versions = Vec::new();
    for (ms, source, file) in [
        (0, Checkpoint, "a"),
        (300_000, Checkpoint, "a"),
        (300_001, ManualLabel, "a"),
        (300_002, Checkpoint, "a"),
        (300_003, Saved, "a"),
        (300_004, Checkpoint, "b"),
        (300_005, Checkpoint, "a"),
        (600_004, Checkpoint, "a"),
    ] {
        let mut result = store.commit(ChangeSetInput {
            scope: project.clone(),
            source,
            label: (source == ManualLabel).then(|| "milestone".to_owned()),
            timestamp_ms: Some(ms),
            changes: vec![ChangeInput::snapshot(
                project.join(file),
                ms.to_string().into_bytes(),
            )],
        })?;
        versions.push(result.remove(0));
    }
    let all = HistoryWindow::new(
        project.clone(),
        project.clone(),
        store.list_scope(&project, None)?,
        Scope::Project,
        1,
    );
    let list = rows(&all);
    assert_eq!(list.len(), 8);
    assert!(list.iter().all(|r| r.expanded.is_none() && r.depth == 0));
    assert_eq!(list[2].id, versions[5].id);
    assert_eq!(list[3].id, versions[4].id);
    assert_eq!(list[5].id, versions[2].id);
    let file = project.join("a");
    let mut window = HistoryWindow::new(
        project.clone(),
        file.clone(),
        store.list_file(&project, &file)?,
        Scope::File,
        1,
    );
    assert_eq!(rows(&window).len(), 7);
    let Request::Compare { entry } =
        window.handle_action("compare", &json!({"id": versions[6].id}))?
    else {
        panic!("single-file revision must compare directly");
    };
    assert_eq!(store.read(&entry)?, b"300005");
    assert!(window.changes.is_none());
    Ok(())
}

#[test]
fn one_operation_has_one_file_row_even_if_the_file_changed_twice() -> anyhow::Result<()> {
    let tmp = tempfile::tempdir()?;
    let project = tmp.path().to_owned();
    let path = project.join("moved.txt");
    let root = tmp.path().join("history");
    let store = HistoryStore::open(&root)?;
    store.commit(ChangeSetInput {
        scope: project.clone(),
        source: HistorySource::FileOperation,
        label: None,
        timestamp_ms: None,
        changes: vec![
            ChangeInput::moved(project.join("old.txt"), &path, b"initial"),
            ChangeInput::snapshot(&path, b"result"),
            ChangeInput::snapshot(project.join("other.txt"), b"other"),
        ],
    })?;
    drop(store);
    let store = HistoryStore::open(root)?;
    let entries = store.list_file(&project, &path)?;
    let mut window = HistoryWindow::new(project, path, entries, Scope::File, 1);
    assert_eq!(rows(&window).len(), 1);
    let Request::Compare { entry } = window.handle_action("compare", &json!({}))? else {
        panic!("expected a file comparison")
    };
    assert_eq!(store.read(&entry)?, b"result");
    Ok(())
}

#[test]
fn interleaved_notifications_show_the_net_operation_and_flat_intermediate_writes()
-> anyhow::Result<()> {
    use nanobug::file_history::HistoryObserver;
    let temp = tempfile::tempdir()?;
    let project = temp.path().to_owned();
    let store = HistoryStore::open(project.join("history"))?;
    let a = project.join("a.txt");
    let b = project.join("b.txt");
    for path in [&a, &b] {
        std::fs::write(path, "start")?;
        store.capture(&project, path, b"start", HistorySource::Baseline, None)?;
    }
    std::fs::write(&a, "first")?;
    std::fs::write(&b, "second")?;
    HistoryObserver.observe(&store, std::slice::from_ref(&project))?;
    store.capture(&project, &b, b"draft", HistorySource::Checkpoint, None)?;
    std::fs::write(&a, "third")?;
    HistoryObserver.observe(&store, std::slice::from_ref(&project))?;
    let mut history = HistoryWindow::new(
        project.clone(),
        project.clone(),
        store.list_scope(&project, None)?,
        Scope::Project,
        1,
    );
    assert_eq!(
        rows(&history).len(),
        4,
        "two baselines, one draft and one external operation"
    );
    let Request::Compare { entry } = history.handle_action("compare", &json!({}))? else {
        panic!()
    };
    assert_eq!(store.read_before(&entry)?.unwrap(), b"start");
    assert_eq!(store.read(&entry)?, b"third");
    history.handle_action("toggle_snapshots", &json!({}))?;
    assert_eq!(rows(&history).len(), 6);
    Ok(())
}

#[test]
fn summary_counts_logical_files_not_writes_and_omits_empty_categories() -> anyhow::Result<()> {
    let tmp = tempfile::tempdir()?;
    let project = tmp.path().to_owned();
    let store = HistoryStore::open(project.join("history"))?;
    let mut changes = Vec::new();
    for n in 0..9 {
        let p = project.join(format!("edit{n}.rs"));
        store.capture(&project, &p, b"original", HistorySource::Baseline, None)?;
        if n == 0 {
            changes.push(ChangeInput::moved(
                &p,
                project.join("renamed.rs"),
                b"original",
            ));
            changes.push(ChangeInput::snapshot(
                project.join("renamed.rs"),
                b"after rename",
            ));
        } else {
            changes.push(ChangeInput::snapshot(&p, b"changed"));
        }
    }
    for file in ["new1", "new2"] {
        changes.push(ChangeInput::snapshot(project.join(file), b"added"));
    }
    changes.push(ChangeInput::deleted(project.join("gone"), b"gone"));
    store.commit(ChangeSetInput {
        scope: project.clone(),
        source: HistorySource::FileOperation,
        label: Some("batch".into()),
        timestamp_ms: None,
        changes,
    })?;
    let view = HistoryWindow::new(
        project.clone(),
        project.clone(),
        store.list_scope(&project, None)?,
        Scope::Project,
        1,
    );
    let output = rows(&view);
    assert!(
        output[0].columns[2].text.ends_with("  +2 ~9 -1"),
        "{}",
        output[0].columns[2].text
    );
    assert_eq!(output[0].columns[3].text, "batch");
    let path = project.join("renamed.rs");
    let file = HistoryWindow::new(
        project.clone(),
        path.clone(),
        store.list_file(&project, &path)?,
        Scope::File,
        1,
    );
    assert_eq!(rows(&file)[0].columns.len(), 3);
    store.commit(ChangeSetInput {
        scope: project.clone(),
        source: HistorySource::FileOperation,
        label: None,
        timestamp_ms: None,
        changes: vec![
            ChangeInput::snapshot(project.join("x"), b"x"),
            ChangeInput::snapshot(project.join("y"), b"y"),
        ],
    })?;
    let view = HistoryWindow::new(
        project.clone(),
        project.clone(),
        store.list_scope(&project, None)?,
        Scope::Project,
        1,
    );
    let text = &rows(&view)[0].columns[2].text;
    assert!(
        text.ends_with("  +2") && !text.contains("~0") && !text.contains("-0"),
        "{text}"
    );
    Ok(())
}

#[test]
fn combined_index_filter_reads_rename_aliases_and_local_dates_without_opening_objects()
-> anyhow::Result<()> {
    use time::{Date, Month, Time, UtcOffset};
    let tmp = tempfile::tempdir()?;
    let project = tmp.path().join("project");
    let root = tmp.path().join("store");
    let store = HistoryStore::open(&root)?;
    let midnight = Date::from_calendar_date(2026, Month::December, 5)?
        .with_time(Time::MIDNIGHT)
        .assume_offset(UtcOffset::current_local_offset().unwrap_or(UtcOffset::UTC))
        .unix_timestamp() as u64
        * 1000;
    for (offset, name) in [
        (-1, "yesterday"),
        (0, "start"),
        (86_399_999, "end"),
        (86_400_000, "tomorrow"),
    ] {
        store.commit(ChangeSetInput {
            scope: project.clone(),
            source: HistorySource::FileOperation,
            label: Some("重构入口".into()),
            timestamp_ms: Some(midnight.checked_add_signed(offset).unwrap()),
            changes: vec![
                ChangeInput::moved(
                    project.join(format!("old/{name}.rs")),
                    project.join(format!("src/{name}.rs")),
                    b"code",
                ),
                ChangeInput::snapshot(project.join(format!("old/{name}.txt")), b"two"),
            ],
        })?;
    }
    let entries = store.list_scope(&project, None)?;
    std::fs::rename(root.join("objects"), root.join("offline"))?;
    let mut view = HistoryWindow::new(project.clone(), project, entries, Scope::Project, 1);
    view.handle_action("filter", &json!({}))?;
    view.handle_action("filter_text", &json!({"text":"old/"}))?;
    view.handle_action("filter_since", &json!({"text":"2026-12-05"}))?;
    view.handle_action("filter_until", &json!({"text":"2026-12-05"}))?;
    view.handle_action("filter_notes", &json!({}))?;
    view.handle_action("filter_source", &json!({}))?;
    view.handle_action("filter_apply", &json!({}))?;
    assert!(
        rows(&view).is_empty(),
        "source constraint must exclude ordinary file operations"
    );
    view.handle_action("filter", &json!({}))?;
    for _ in 0..3 {
        view.handle_action("filter_source", &json!({}))?;
    }
    for _ in 0..2 {
        view.handle_action("filter_kind", &json!({}))?;
    }
    view.handle_action("filter_apply", &json!({}))?;
    assert_eq!(rows(&view).len(), 2);
    view.handle_action("filter", &json!({}))?;
    view.handle_action("filter_text", &json!({"text":"重构"}))?;
    view.handle_action("filter_apply", &json!({}))?;
    assert_eq!(rows(&view).len(), 2);
    view.handle_action("filter", &json!({}))?;
    view.handle_action("filter_text", &json!({"text":"OLD/start.rs"}))?;
    view.handle_action("filter_apply", &json!({}))?;
    assert_eq!(rows(&view).len(), 1);
    view.handle_action("filter", &json!({}))?;
    view.handle_action("filter_since", &json!({"text":"2026-02-29"}))?;
    assert!(view.handle_action("filter_apply", &json!({})).is_err());
    view.handle_action("filter_clear", &json!({}))?;
    assert_eq!(rows(&view).len(), 4);
    Ok(())
}

#[test]
fn operation_colors_follow_new_then_old_even_with_the_old_pane_on_the_left() -> anyhow::Result<()> {
    use nanobug_plugin_sdk::panel::{Axis, Layout};
    let tmp = tempfile::tempdir()?;
    let project = tmp.path().join("project");
    let file = project.join("added");
    let store = HistoryStore::open(tmp.path().join("history"))?;
    let entry = store
        .capture(
            &project,
            &file,
            b"added",
            HistorySource::FileOperation,
            None,
        )?
        .unwrap();
    let mut view = HistoryWindow::new(project, file.clone(), vec![entry.clone()], Scope::File, 1);
    view.show_comparison(
        Comparison::new(entry, b"added".to_vec(), vec![], None, file, false, None)
            .with_before(Some(Vec::new())),
    );
    let frame = view.snapshot();
    let sources: Vec<_> = frame
        .panes
        .iter()
        .filter(|p| matches!(p.content, Content::Text { .. }))
        .map(|p| p.id.as_str())
        .collect();
    assert_eq!(
        sources,
        ["snapshot", "current"],
        "host alignment consumes the new side first"
    );
    fn order(layout: &Layout) -> bool {
        match layout {
            Layout::Frame { child, .. } | Layout::ExpandedRow { child, .. } => order(child),
            Layout::Split {
                axis: Axis::Horizontal,
                children,
            } => {
                matches!(&children[0].node, Layout::Pane{id} if id=="current")
                    && matches!(&children[1].node, Layout::Pane{id} if id=="snapshot")
            }
            Layout::Split { children, .. } => children.iter().any(|c| order(&c.node)),
            _ => false,
        }
    }
    assert!(order(&frame.layout));
    view.handle_action("toggle_compare", &json!({}))?;
    let frame = view.snapshot();
    assert!(order(&frame.layout));
    assert_eq!(
        frame
            .panes
            .iter()
            .find(|p| matches!(p.content, Content::Text { .. }))
            .unwrap()
            .id,
        "current"
    );
    Ok(())
}
