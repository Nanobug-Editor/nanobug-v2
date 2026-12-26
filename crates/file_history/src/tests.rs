//! Exercise the public persistent-history interface with real filesystem state.

use super::*;

/// Exercise both the event log and the compacted index used by the history window.
#[test]
#[ignore = "wall-clock regression check on a local disk"]
fn history_browser_latency() -> anyhow::Result<()> {
    for compact in [false, true] {
        measure_history_browser(compact)?;
    }
    Ok(())
}

fn measure_history_browser(compact: bool) -> anyhow::Result<()> {
    use std::time::{Duration, Instant};

    let fixture = tempfile::tempdir()?;
    let scope = fixture.path().join("project");
    let root = fixture.path().join("history");
    let store = HistoryStore::open(&root)?;
    store.commit(ChangeSetInput {
        scope: scope.clone(),
        source: HistorySource::Baseline,
        label: None,
        timestamp_ms: None,
        changes: (0..200)
            .map(|i| {
                ChangeInput::snapshot(scope.join(format!("src/file{i}.rs")), b"saved".to_vec())
            })
            .collect(),
    })?;
    if compact {
        let now = Instant::now();
        store.prune()?;
        eprintln!("compact={:?}", now.elapsed());
    }
    drop(store);
    let reopen_start = Instant::now();
    let store = HistoryStore::open(&root)?;
    let reopen = reopen_start.elapsed();
    let path = scope.join("src/file0.rs");
    let start = Instant::now();
    let entries = store.list_file(&scope, &path)?;
    let list = start.elapsed();
    let entry = &entries[0];
    let now = Instant::now();
    let (current_path, bytes) = store.read_with_path(entry)?;
    assert_eq!(current_path, path);
    assert_eq!(bytes, b"saved");
    let compare = now.elapsed();
    let now = Instant::now();
    assert_eq!(
        store.list_scope(&scope, Some(&scope.join("src")))?.len(),
        200
    );
    assert_eq!(store.list_scope(&scope, None)?.len(), 200);
    let scopes = now.elapsed();
    let now = Instant::now();
    assert!(
        store
            .list_file(&scope, &path)?
            .iter()
            .any(|e| e.id == entry.id)
    );
    let repeat_list = now.elapsed();
    let now = Instant::now();
    let preview = store.read_comparison(entry, true)?;
    assert_eq!(preview.body.as_deref(), Some(b"saved".as_slice()));
    let repeat_compare = now.elapsed();
    let now = Instant::now();
    let plan = store.prepare_restore(entry, b"current")?;
    assert_eq!(store.restore_bytes(&plan, b"current")?, b"saved");
    store.capture(
        &scope,
        &path,
        b"current",
        HistorySource::BeforeRestore,
        None,
    )?;
    let restore = now.elapsed();
    let elapsed = list + compare + scopes + restore;
    eprintln!(
        "compacted={compact} reopen={reopen:?} repeat-list={repeat_list:?} repeat-compare={repeat_compare:?}"
    );
    eprintln!(
        "compacted={compact} list={list:?} compare={compare:?} scopes={scopes:?} restore={restore:?} total={elapsed:?}"
    );
    assert!(
        elapsed < Duration::from_millis(250),
        "slow history browser: {elapsed:?}"
    );
    Ok(())
}

/// A revision survives reopening with its exact BOM, CRLF and UTF-8 bytes.
#[test]
fn captures_exact_bytes_and_reopens() -> anyhow::Result<()> {
    let fixture = tempfile::tempdir()?;
    let root = fixture.path().join("history");
    let scope = fixture.path().join("project");
    let path = scope.join("main.rs");
    let original = b"\xef\xbb\xbfhello\r\nworld\r\n";
    let store = HistoryStore::open(&root)?;
    let entry = store
        .capture(&scope, &path, original, HistorySource::Saved, None)?
        .expect("new revision");
    drop(store);
    let reopened = HistoryStore::open(&root)?;
    assert_eq!(reopened.list_file(&scope, &path)?, vec![entry.clone()]);
    assert_eq!(reopened.read(&entry)?, original);
    Ok(())
}

/// Ordinary first observations need no extra fields in either v1 representation.
#[test]
fn baseline_omits_optional_history_metadata_in_journal_and_index() -> anyhow::Result<()> {
    let fixture = tempfile::tempdir()?;
    let scope = fixture.path().join("project");
    let path = scope.join("main.rs");
    let root = fixture.path().join("history");
    let store = HistoryStore::open(&root)?;
    let entry = store
        .capture(&scope, &path, b"text", HistorySource::Baseline, None)?
        .expect("first observation");
    let event = root
        .join("events")
        .join(format!("{}.json", entry.change_set));
    let journal: serde_json::Value = serde_json::from_slice(&std::fs::read(event)?)?;
    store.prune()?;
    let index: serde_json::Value =
        serde_json::from_slice(&std::fs::read(root.join("index.json"))?)?;
    for row in [&journal["entries"][0], &index["state"]["entries"][0]] {
        assert_eq!(row["id"], entry.id);
        for field in ["external_start_ms", "before", "superseded"] {
            assert!(row.get(field).is_none(), "unnecessary field {field}");
        }
    }
    let reopened = HistoryStore::open(&root)?;
    assert_eq!(reopened.list_file(&scope, &path)?, vec![entry]);
    Ok(())
}

/// Frequent checkpoints coalesce unchanged text while explicit labels remain visible.
#[test]
fn unchanged_checkpoints_do_not_hide_explicit_milestones() -> anyhow::Result<()> {
    let fixture = tempfile::tempdir()?;
    let scope = fixture.path().join("project");
    let path = scope.join("main.rs");
    let store = HistoryStore::open(fixture.path().join("history"))?;
    store.capture(&scope, &path, b"same", HistorySource::Saved, None)?;
    assert!(
        store
            .capture(&scope, &path, b"same", HistorySource::Checkpoint, None)?
            .is_none()
    );
    assert!(
        store
            .capture(
                &scope,
                &path,
                b"same",
                HistorySource::ManualLabel,
                Some("before refactor")
            )?
            .is_some()
    );
    assert_eq!(store.list_file(&scope, &path)?.len(), 2);
    Ok(())
}

/// A grouped edit stays together and its moved/deleted file keeps the original lineage.
#[test]
fn grouped_changes_keep_identity_through_move_and_delete() -> anyhow::Result<()> {
    let fixture = tempfile::tempdir()?;
    let scope = fixture.path().join("project");
    let a = scope.join("a.rs");
    let b = scope.join("b.rs");
    let moved = scope.join("src/a.rs");
    let store = HistoryStore::open(fixture.path().join("history"))?;
    let entries = store.commit(ChangeSetInput {
        scope: scope.clone(),
        source: HistorySource::Saved,
        label: Some("rename symbol".into()),
        timestamp_ms: None,
        changes: vec![
            ChangeInput::snapshot(&a, b"one".to_vec()),
            ChangeInput::snapshot(&b, b"two".to_vec()),
        ],
    })?;
    assert_eq!(entries.len(), 2);
    assert_eq!(entries[0].change_set, entries[1].change_set);
    assert_ne!(entries[0].file_id, entries[1].file_id);
    let rename = store.record_move(
        &scope,
        &a,
        &moved,
        b"one",
        HistorySource::FileOperation,
        None,
    )?;
    let deletion =
        store.record_delete(&scope, &moved, b"one", HistorySource::FileOperation, None)?;
    assert_eq!(rename.file_id, entries[0].file_id);
    assert_eq!(deletion.file_id, entries[0].file_id);
    assert_eq!(store.current_path(&entries[0])?, moved);
    assert_eq!(store.list_file(&scope, &moved)?.len(), 3);
    assert_eq!(store.list_file(&scope, &a)?.len(), 3);
    assert_eq!(store.list_scope(&scope, None)?.len(), 4);
    assert_eq!(store.read(&deletion)?, b"one");
    let invalid = store.commit(ChangeSetInput {
        scope: scope.clone(),
        source: HistorySource::Saved,
        label: None,
        timestamp_ms: None,
        changes: vec![
            ChangeInput::snapshot(&b, b"changed".to_vec()),
            ChangeInput::snapshot("relative.rs", b"bad".to_vec()),
        ],
    });
    assert!(invalid.is_err());
    assert_eq!(store.list_scope(&scope, None)?.len(), 4);
    Ok(())
}

/// Cleanup bounds revisions without losing rename lineage or reusing old operation IDs.
#[test]
fn retention_compacts_reopens_and_keeps_renamed_identity() -> anyhow::Result<()> {
    let fixture = tempfile::tempdir()?;
    let root = fixture.path().join("history");
    let scope = fixture.path().join("project");
    let path = scope.join("a.rs");
    let moved = scope.join("b.rs");
    let policy = RetentionPolicy {
        max_age_days: 0,
        max_snapshot_hours: 24,
        max_entries_per_file: 2,
        max_bytes: 0,
    };
    let store = HistoryStore::with_policy(&root, policy.clone())?;
    let old = store
        .capture(&scope, &path, b"first", HistorySource::Saved, None)?
        .unwrap();
    let saved = store
        .capture(&scope, &path, b"second", HistorySource::Saved, None)?
        .unwrap();
    let rename = store.record_move(
        &scope,
        &path,
        &moved,
        b"second",
        HistorySource::FileOperation,
        None,
    )?;
    let report = store.prune()?;
    assert_eq!(report.removed_entries, 1);
    // The old row can expire, but the next save still needs its original bytes.
    assert_eq!(report.removed_objects, 0);
    assert!(store.read(&old).is_err());
    assert!(store.read_with_path(&old).is_err());
    assert_eq!(
        store.read_with_path(&rename)?,
        (moved.clone(), b"second".to_vec())
    );
    drop(store);
    let store = HistoryStore::with_policy(&root, policy)?;
    assert_eq!(store.list_file(&scope, &path)?.len(), 2);
    assert_eq!(
        store.read_before(&saved)?.as_deref(),
        Some(b"first".as_slice())
    );
    assert_eq!(
        store.read_before(&rename)?.as_deref(),
        Some(b"second".as_slice())
    );
    let last = store
        .capture(&scope, &moved, b"third", HistorySource::Saved, None)?
        .unwrap();
    assert_eq!(last.file_id, old.file_id);
    assert!(last.id > rename.id);
    assert_eq!(store.read(&last)?, b"third");
    Ok(())
}

/// Restoration refuses a changed target and keeps an explicit rollback checkpoint.
#[test]
fn restore_plan_checks_current_bytes_and_preserves_backup() -> anyhow::Result<()> {
    let fixture = tempfile::tempdir()?;
    let scope = fixture.path().join("project");
    let path = scope.join("a.rs");
    let store = HistoryStore::open(fixture.path().join("history"))?;
    let old = store
        .capture(&scope, &path, b"old\r\n", HistorySource::Saved, None)?
        .unwrap();
    let plan = store.prepare_restore(&old, b"new unsaved")?;
    assert!(store.restore_bytes(&plan, b"changed again").is_err());
    let backup = store
        .capture(
            &scope,
            &path,
            b"new unsaved",
            HistorySource::BeforeRestore,
            None,
        )?
        .unwrap();
    assert_eq!(store.restore_bytes(&plan, b"new unsaved")?, b"old\r\n");
    assert_eq!(store.read(&backup)?, b"new unsaved");
    Ok(())
}

/// Saving a checkpoint's unchanged text records the transition from draft to disk version.
#[test]
fn saved_checkpoint_retains_its_save_boundary() -> anyhow::Result<()> {
    let fixture = tempfile::tempdir()?;
    let scope = fixture.path().join("project");
    let path = scope.join("a.rs");
    let store = HistoryStore::open(fixture.path().join("history"))?;
    store.capture(&scope, &path, b"draft", HistorySource::Checkpoint, None)?;
    assert!(
        store
            .capture(&scope, &path, b"draft", HistorySource::Saved, None)?
            .is_some()
    );
    assert_eq!(
        store.list_file(&scope, &path)?[0].source,
        HistorySource::Saved
    );
    Ok(())
}

/// Installation policy is honored and a malformed policy is never silently ignored.
#[test]
fn policy_file_controls_retention_and_rejects_invalid_configuration() -> anyhow::Result<()> {
    let fixture = tempfile::tempdir()?;
    let root = fixture.path().join("history");
    std::fs::create_dir(&root)?;
    std::fs::write(
        root.join("policy.json"),
        br#"{"max_age_days":0,"max_entries_per_file":1,"max_bytes":0}"#,
    )?;
    let store = HistoryStore::open(&root)?;
    let scope = fixture.path().join("project");
    let path = scope.join("a.rs");
    store.capture(&scope, &path, b"one", HistorySource::Saved, None)?;
    store.capture(&scope, &path, b"two", HistorySource::Saved, None)?;
    store.prune()?;
    assert_eq!(store.list_file(&scope, &path)?.len(), 1);
    std::fs::write(root.join("policy.json"), b"{broken")?;
    assert!(HistoryStore::open(&root).is_err());
    Ok(())
}

/// Age and compressed-capacity limits can expire everything without recycling operation numbers.
#[test]
fn age_and_capacity_limits_keep_publication_numbers_monotonic() -> anyhow::Result<()> {
    let fixture = tempfile::tempdir()?;
    let root = fixture.path().join("history");
    let scope = fixture.path().join("project");
    let path = scope.join("a.rs");
    let store = HistoryStore::with_policy(
        &root,
        RetentionPolicy {
            max_age_days: 1,
            max_snapshot_hours: 24,
            max_entries_per_file: 0,
            max_bytes: 0,
        },
    )?;
    store.commit(ChangeSetInput {
        scope: scope.clone(),
        source: HistorySource::Saved,
        label: None,
        timestamp_ms: Some(1),
        changes: vec![ChangeInput::snapshot(&path, b"expired".to_vec())],
    })?;
    let current = store
        .capture(&scope, &path, b"current", HistorySource::Saved, None)?
        .unwrap();
    assert_eq!(store.prune()?.removed_entries, 1);
    assert_eq!(store.list_file(&scope, &path)?, vec![current.clone()]);
    let constrained = HistoryStore::with_policy(
        &root,
        RetentionPolicy {
            max_age_days: 0,
            max_snapshot_hours: 24,
            max_entries_per_file: 0,
            max_bytes: 1,
        },
    )?;
    let report = constrained.prune()?;
    assert_eq!(report.removed_entries, 1);
    assert_eq!(report.retained_bytes, 0);
    assert!(constrained.list_file(&scope, &path)?.is_empty());
    let next = constrained
        .capture(&scope, &path, b"new", HistorySource::Saved, None)?
        .unwrap();
    assert!(next.id > current.id);
    Ok(())
}

/// Separate processes can publish to the same path without lost records or duplicate identities.
#[test]
fn concurrent_process_writers_do_not_lose_revisions() -> anyhow::Result<()> {
    let fixture = tempfile::tempdir()?;
    let root = fixture.path().join("history");
    let scope = fixture.path().join("project");
    let path = scope.join("shared.rs");
    let mut children = Vec::new();
    for worker in 0..2 {
        let mut command = std::process::Command::new(std::env::current_exe()?);
        command
            .args([
                "--exact",
                "tests::history_process_writer",
                "--ignored",
                "--nocapture",
            ])
            .env("NANOBUG_HISTORY_TEST_ROOT", &root)
            .env("NANOBUG_HISTORY_TEST_WORKER", worker.to_string())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            command.creation_flags(0x08000000);
        }
        children.push(command.spawn()?);
    }
    for child in children {
        let result = child.wait_with_output()?;
        anyhow::ensure!(
            result.status.success(),
            "History writer failed: {}",
            String::from_utf8_lossy(&result.stderr)
        );
    }
    let store = HistoryStore::open(&root)?;
    let entries = store.list_file(&scope, &path)?;
    assert_eq!(entries.len(), 16);
    assert_eq!(
        entries
            .iter()
            .map(|entry| &entry.id)
            .collect::<std::collections::HashSet<_>>()
            .len(),
        16
    );
    assert_eq!(
        entries
            .iter()
            .map(|entry| &entry.file_id)
            .collect::<std::collections::HashSet<_>>()
            .len(),
        1
    );
    for entry in entries {
        assert!(store.read(&entry)?.starts_with(b"worker-"));
    }
    Ok(())
}

/// Child-process entry point used only by the public concurrency scenario above.
#[test]
#[ignore = "spawned by the concurrent process test"]
fn history_process_writer() -> anyhow::Result<()> {
    let Some(root) = std::env::var_os("NANOBUG_HISTORY_TEST_ROOT") else {
        return Ok(());
    };
    let root = std::path::PathBuf::from(root);
    let scope = root.parent().unwrap().join("project");
    let store = HistoryStore::open(&root)?;
    let worker = std::env::var("NANOBUG_HISTORY_TEST_WORKER")?;
    for revision in 0..8 {
        store.capture(
            &scope,
            &scope.join("shared.rs"),
            format!("worker-{worker}-{revision}").as_bytes(),
            HistorySource::Saved,
            None,
        )?;
    }
    Ok(())
}

/// A shared content object survives pruning one reference, and history never records its own files.
#[test]
fn deduplicated_content_survives_partial_pruning_and_storage_is_excluded() -> anyhow::Result<()> {
    let fixture = tempfile::tempdir()?;
    let root = fixture.path().join("history");
    let scope = fixture.path().join("project");
    let store = HistoryStore::with_policy(
        &root,
        RetentionPolicy {
            max_age_days: 0,
            max_snapshot_hours: 24,
            max_entries_per_file: 1,
            max_bytes: 0,
        },
    )?;
    let a = store
        .capture(
            &scope,
            &scope.join("a.rs"),
            b"shared",
            HistorySource::Saved,
            None,
        )?
        .unwrap();
    let b = store
        .capture(
            &scope,
            &scope.join("b.rs"),
            b"shared",
            HistorySource::Saved,
            None,
        )?
        .unwrap();
    assert_eq!(a.object, b.object);
    store.capture(
        &scope,
        &scope.join("a.rs"),
        b"changed",
        HistorySource::Saved,
        None,
    )?;
    assert_eq!(store.prune()?.removed_objects, 0);
    assert_eq!(store.read(&b)?, b"shared");
    assert!(
        store
            .capture(
                &scope,
                &root.join("policy.json"),
                b"private",
                HistorySource::Saved,
                None
            )
            .is_err()
    );
    Ok(())
}

#[test]
fn explicit_preimages_are_not_deduplicated_against_an_older_result() -> anyhow::Result<()> {
    let temp = tempfile::tempdir()?;
    let project = temp.path();
    let path = project.join("doc");
    let store = HistoryStore::open(project.join("store"))?;
    store.capture(project, &path, b"end", HistorySource::Saved, None)?;
    // The file was changed by another tool between two saves, before its notification arrived.
    let second = store.commit(ChangeSetInput {
        scope: project.to_owned(),
        source: HistorySource::Saved,
        label: None,
        timestamp_ms: None,
        changes: vec![
            ChangeInput::snapshot(&path, b"end")
                .with_original(Original::Bytes(b"external".to_vec())),
        ],
    })?;
    assert_eq!(second.len(), 1);
    assert_eq!(store.read_before(&second[0])?.unwrap(), b"external");
    Ok(())
}
