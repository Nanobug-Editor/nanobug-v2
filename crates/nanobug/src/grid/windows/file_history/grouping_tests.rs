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
fn external_bursts_show_unique_files_and_keep_every_revision() -> anyhow::Result<()> {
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
    let entries = store.list_scope(&project, None)?;
    assert_eq!(entries.len(), 4);
    let mut window =
        HistoryWindow::new(project.clone(), project, entries.clone(), Scope::Project, 1);
    let folded = rows(&window);
    assert_eq!(folded.len(), 2);
    assert_eq!(folded[0].expanded, Some(false));
    assert_eq!(
        folded[0].columns[2].text,
        nanobug::i18n::format("file_history.file_count", &[("count", &2)])
    );
    let Request::Compare { entry } = window.handle_action("compare", &json!({}))? else {
        panic!("summary must open the latest version of a");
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
    window.handle_action("toggle_group", &json!({"id": folded[0].id}))?;
    let expanded = rows(&window);
    assert_eq!(expanded.len(), 5);
    assert_eq!(expanded[3].id, entries[2].id);
    window.handle_action("select", &json!({"id": expanded[3].id}))?;
    window.set_entries(entries);
    let Request::Compare { entry } = window.handle_action("compare", &json!({}))? else {
        panic!("old revision must remain accessible");
    };
    assert_eq!(store.read(&entry)?, b"first");
    Ok(())
}

#[test]
fn draft_folds_respect_saves_labels_file_identity_and_five_minute_gap() -> anyhow::Result<()> {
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
    assert_eq!(list.len(), 7);
    assert_eq!(list[1].id, versions[5].id);
    assert_eq!(list[2].id, versions[4].id);
    assert_eq!(list[4].id, versions[2].id);
    let file = project.join("a");
    let mut window = HistoryWindow::new(
        project.clone(),
        file.clone(),
        store.list_file(&project, &file)?,
        Scope::File,
        1,
    );
    assert_eq!(rows(&window).len(), 6);
    window.handle_action("toggle_group", &json!({}))?;
    assert_eq!(rows(&window).len(), 8);
    let Request::Compare { entry } =
        window.handle_action("compare", &json!({"id": versions[6].id}))?
    else {
        panic!("single-file child must compare directly");
    };
    assert_eq!(store.read(&entry)?, b"300005");
    assert!(window.changes.is_none());
    Ok(())
}
