//! A v1 checkpoint and its unmerged journal share a root with live new edits.
use super::{browser::rows, *};
use nanobug::{
    document::Document,
    file_history::{Before, ChangeInput, ChangeSetInput, HistoryObserver},
    filesystem::changes::{ChangeBatch, FileObservation},
};
use std::{
    fs,
    path::Path,
    time::{SystemTime, UNIX_EPOCH},
};

/// Remove precisely the three fields absent from the pre-upgrade v1 metadata.
/// The object files are produced by the real compression and deduplication path.
fn legacy_metadata(path: &Path, checkpoint: bool) -> Result<()> {
    let mut data: serde_json::Value = serde_json::from_slice(&fs::read(path)?)?;
    ensure!(data["version"] == 1);
    let payload = if checkpoint {
        &mut data["state"]
    } else {
        &mut data
    };
    let entries = payload["entries"]
        .as_array_mut()
        .context("legacy entries")?;
    ensure!(!entries.is_empty());
    for entry in entries {
        let object = entry.as_object_mut().context("metadata")?;
        for field in ["before", "external_start_ms", "superseded"] {
            object.remove(field);
        }
    }
    fs::write(path, serde_json::to_vec(&data)?)?;
    Ok(())
}

#[test]
#[ignore = "requires Windows DirectWrite and DirectX"]
fn native_file_history_upgrade_keeps_old_versions_after_edit_prune_and_restore() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let project = temp.path().join("project");
    fs::create_dir_all(project.join("src"))?;
    let a = project.join("src/a.txt");
    let b = project.join("b.txt");
    let root = temp.path().join("history");
    let now = SystemTime::now().duration_since(UNIX_EPOCH)?.as_millis() as u64;
    let old = now - 8_000_000;
    let original = b"\xef\xbb\xbflegacy\r\n";
    fs::write(&a, original)?;
    fs::write(&b, b"b base\n")?;
    let store = HistoryStore::open(&root)?;
    let batch = store.commit(ChangeSetInput {
        scope: project.clone(),
        source: HistorySource::ExternalChange,
        label: Some("legacy batch".into()),
        timestamp_ms: Some(old),
        changes: vec![
            ChangeInput::snapshot(&a, b"old a"),
            ChangeInput::snapshot(&b, b"b base\n"),
        ],
    })?;
    store.prune()?;
    let legacy = store
        .commit(ChangeSetInput {
            scope: project.clone(),
            source: HistorySource::ExternalChange,
            label: Some("legacy event".into()),
            timestamp_ms: Some(old + 1),
            changes: vec![ChangeInput::snapshot(&a, original)],
        })?
        .remove(0);
    drop(store);
    legacy_metadata(&root.join("index.json"), true)?;
    legacy_metadata(
        &root
            .join("events")
            .join(format!("{}.json", legacy.change_set)),
        false,
    )?;
    let store = Arc::new(HistoryStore::open(&root)?);
    let versions = store.list_scope(&project, None)?;
    ensure!(
        versions.len() == 3 && versions[0].id == legacy.id && versions[0].before == Before::Unknown
    );
    ensure!(
        versions[1].change_set == batch[0].change_set
            && versions[2].change_set == batch[1].change_set
    );
    ensure!(versions[0].change_set != versions[1].change_set);
    ensure!(store.read(&versions[0])? == original);
    let mut doc = Document::open(&a)?;
    doc.attach_history(Arc::clone(&store), project.clone());
    for (offset, source, text) in [
        (30_000, HistorySource::Protection, "in progress\n"),
        (45_000, HistorySource::Checkpoint, "idle\n"),
    ] {
        doc.replace(0..doc.text.len(), text, true);
        store.commit(ChangeSetInput {
            scope: project.clone(),
            source,
            label: None,
            timestamp_ms: Some(old + offset),
            changes: vec![ChangeInput::snapshot(&a, doc.file_bytes())],
        })?;
    }
    doc.replace(0..doc.text.len(), "saved\n", true);
    doc.save(None)?;
    doc.save(None)?;
    ensure!(doc.take_history_error().is_none());
    let saved = fs::read(&a)?;
    ensure!(saved == b"\xef\xbb\xbfsaved\r\n");
    let versions = store.list_file(&project, &a)?;
    ensure!(
        versions
            .iter()
            .filter(|e| e.source == HistorySource::Saved)
            .count()
            == 1
    );
    ensure!(store.read_before(&versions[0])?.as_deref() == Some(original.as_slice()));
    drop(doc);
    drop(store);
    let start = SystemTime::now().duration_since(UNIX_EPOCH)?.as_millis() as u64;
    for (ms, path, text) in [
        (0, &a, "first a\n"),
        (12, &b, "last b\n"),
        (20, &a, "last a\n"),
    ] {
        let store = HistoryStore::open(&root)?;
        fs::write(path, text)?;
        let mut batch = ChangeBatch::default();
        batch
            .files
            .push(FileObservation::read(path.to_owned(), 1024));
        HistoryObserver.apply_observations_at(
            &store,
            std::slice::from_ref(&project),
            &batch,
            start + ms,
        )?;
    }
    let store = Arc::new(HistoryStore::open(&root)?);
    let entries = store.list_scope(&project, None)?;
    ensure!(entries[0].change_set == entries[1].change_set && entries[2].superseded);
    ensure!(store.read(&entries[2])? == b"first a\n");
    ensure!(store.read_before(&entries[0])?.as_deref() == Some(saved.as_slice()));
    let options = Options::take(&mut vec!["--no-plugins".into()], temp.path())?;
    native_test::run_async(
        project.clone(),
        options,
        |_| {},
        async move |handle, app| {
            let _temp = temp;
            prepare_layout(handle, app).await?;
            handle.update(app, |ws, w, cx| -> Result<()> {
                ws.file_history.store = Some(Arc::clone(&store));
                let manager = ws
                    .projects
                    .active_mut()
                    .manager
                    .as_mut()
                    .context("manager")?;
                let scope = manager.tree().root.clone();
                ensure!(manager.select_path(&scope));
                press(ws, "alt-h", w, cx)?;
                ensure!(
                    rows(ws, "history")? == 5,
                    "old and new operations must stay independent"
                );
                for key in ["m", "a"] {
                    press(ws, key, w, cx)?;
                }
                ensure!(
                    rows(ws, "history")? == entries.len(),
                    "all raw snapshots remain accessible"
                );
                for key in ["m", "a", "escape"] {
                    press(ws, key, w, cx)?;
                }
                let mut policy = store.usage()?.policy;
                policy.max_snapshot_hours = 1;
                policy.max_bytes /= 2;
                let preview = store.preview_policy(policy.clone())?;
                ensure!(preview.report().removed_records == 1);
                let report = store.apply_policy(&preview)?;
                ensure!(report.removed_records == 1);
                let reopened = Arc::new(HistoryStore::open(&root)?);
                ensure!(reopened.usage()?.policy == policy);
                let versions = reopened.list_file(&project, &a)?;
                let checkpoint = versions
                    .iter()
                    .find(|e| e.source == HistorySource::Checkpoint)
                    .context("formal version")?;
                ensure!(reopened.read_before(checkpoint)?.as_deref() == Some(original.as_slice()));
                ensure!(
                    versions
                        .iter()
                        .all(|e| e.source != HistorySource::Protection)
                );
                ws.file_history.store = Some(Arc::clone(&reopened));
                for key in ["alt-h", "/"] {
                    press(ws, key, w, cx)?;
                }
                ws.replace_text_in_range(None, "legacy event", w, cx);
                for key in ["enter", "enter"] {
                    press(ws, key, w, cx)?;
                }
                let detail = ws
                    .file_history
                    .window
                    .as_ref()
                    .and_then(|h| h.comparison())
                    .context("legacy comparison")?;
                ensure!(detail.entry.id == legacy.id && detail.entry.file_id == legacy.file_id);
                ensure!(
                    detail.entry.timestamp_ms == old + 1 && detail.entry.before == Before::Unknown
                );
                ensure!(detail.current == b"last a\n" && detail.bytes.as_slice() == original);
                for key in ["r", "w"] {
                    press(ws, key, w, cx)?;
                }
                ensure!(
                    ws.file_history.window.is_none(),
                    "restoration did not complete"
                );
                ensure!(fs::read(&a)? == original && fs::read(&b)? == b"last b\n");
                let final_store = HistoryStore::open(&root)?;
                let versions = final_store.list_file(&project, &a)?;
                let backup = versions
                    .iter()
                    .find(|e| e.source == HistorySource::BeforeRestore)
                    .context("backup")?;
                ensure!(final_store.read(backup)? == b"last a\n");
                ensure!(
                    versions
                        .iter()
                        .any(|e| e.id == legacy.id && e.label.as_deref() == Some("legacy event"))
                );
                Ok(())
            })?
        },
    )
}
