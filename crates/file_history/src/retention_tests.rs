//! Retention is observable by reopening the store, including both sides of surviving operations.
use super::*;
use anyhow::Result;

#[test]
fn retention_never_splits_a_ten_file_operation_at_two_hundred_versions() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path().join("store");
    let scope = tmp.path().join("project");
    let store = HistoryStore::open(&root)?;
    let first = store.commit(ChangeSetInput {
        scope: scope.clone(),
        source: HistorySource::FileOperation,
        label: None,
        timestamp_ms: None,
        changes: (0..10)
            .map(|i| {
                ChangeInput::snapshot(
                    scope.join(i.to_string()),
                    format!("initial {i}").into_bytes(),
                )
            })
            .collect(),
    })?;
    for i in 0..200 {
        store.capture(
            &scope,
            &scope.join("0"),
            format!("v{i}").as_bytes(),
            HistorySource::Saved,
            None,
        )?;
    }
    store.capture(
        &scope,
        &scope.join("0"),
        b"draft",
        HistorySource::Protection,
        None,
    )?;
    store.prune()?;
    let store = HistoryStore::open(&root)?;
    let entries = store.list_scope(&scope, None)?;
    assert_eq!(
        entries
            .iter()
            .filter(|entry| entry.change_set == first[0].change_set)
            .count(),
        10
    );
    assert_eq!(
        entries
            .iter()
            .filter(|entry| entry.source == HistorySource::Saved)
            .count(),
        200
    );
    for (i, entry) in first.iter().enumerate() {
        assert_eq!(store.read(entry)?, format!("initial {i}").as_bytes());
    }
    let policy = RetentionPolicy {
        max_bytes: 1,
        ..Default::default()
    };
    let store = HistoryStore::with_policy(&root, policy)?;
    store.prune()?;
    assert!(store.list_scope(&scope, None)?.is_empty());
    Ok(())
}

#[test]
fn expiration_respects_snapshot_and_operation_boundaries_without_losing_a_base() -> Result<()> {
    const HOUR: u64 = 3_600_000;
    let tmp = tempfile::tempdir()?;
    let root = tmp.path().join("store");
    let scope = tmp.path().join("project");
    let path = scope.join("draft");
    let store = HistoryStore::open(&root)?;
    let policy = store.usage()?.policy;
    assert_eq!(
        (
            policy.max_snapshot_hours,
            policy.max_age_days,
            policy.max_entries_per_file,
            policy.max_bytes
        ),
        (24, 30, 200, 10 * 1024 * 1024 * 1024)
    );
    let capture = |source, time, change| {
        store.commit(ChangeSetInput {
            scope: scope.clone(),
            source,
            label: None,
            timestamp_ms: Some(time),
            changes: vec![change],
        })
    };
    let snapshot = capture(
        HistorySource::Protection,
        1,
        ChangeInput::snapshot(&path, b"protected"),
    )?
    .remove(0);
    let formal = capture(
        HistorySource::Checkpoint,
        2,
        ChangeInput::snapshot(&path, b"final")
            .with_original(Original::Bytes(b"protected".to_vec())),
    )?
    .remove(0);
    let total = store.usage()?.used_bytes;
    assert_eq!(store.prune_at(24 * HOUR)?.removed_entries, 0);
    let report = store.prune_at(24 * HOUR + 1)?;
    assert_eq!(
        (
            report.removed_entries,
            report.removed_objects,
            report.retained_bytes
        ),
        (1, 0, total)
    );
    let store = HistoryStore::open(root)?;
    assert!(store.read(&snapshot).is_err());
    assert_eq!(store.read_before(&formal)?.unwrap(), b"protected");
    assert_eq!(store.read(&formal)?, b"final");
    assert_eq!(store.prune_at(30 * 24 * HOUR + 1)?.removed_records, 0);
    assert_eq!(store.prune_at(30 * 24 * HOUR + 2)?.retained_bytes, 0);
    Ok(())
}

#[test]
fn capacity_previews_match_reopened_storage_and_keep_shared_labelled_objects() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path().join("store");
    let scope = tmp.path().join("project");
    let store = HistoryStore::open(&root)?;
    let label = store
        .capture(
            &scope,
            &scope.join("label"),
            b"shared",
            HistorySource::ManualLabel,
            Some("important"),
        )?
        .unwrap();
    let shared = store
        .capture(
            &scope,
            &scope.join("copy"),
            b"shared",
            HistorySource::Saved,
            None,
        )?
        .unwrap();
    let usage_label = store.usage()?.used_bytes;
    let operation = store.commit(ChangeSetInput {
        scope: scope.clone(),
        source: HistorySource::Saved,
        label: None,
        timestamp_ms: None,
        changes: vec![
            ChangeInput::snapshot(scope.join("one"), b"earlier")
                .with_original(Original::Bytes(b"shared".to_vec())),
            ChangeInput::snapshot(scope.join("two"), b"earlier"),
        ],
    })?;
    let before = store.usage()?.used_bytes;
    let temp = store
        .capture(
            &scope,
            &scope.join("draft"),
            b"latest",
            HistorySource::Protection,
            None,
        )?
        .unwrap();
    let full = store.usage()?;
    let first = store.preview_policy(RetentionPolicy {
        max_bytes: full.used_bytes - 1,
        ..full.policy.clone()
    })?;
    assert_eq!(
        (
            first.report().removed_records,
            first.report().removed_entries,
            first.released_bytes()
        ),
        (1, 1, full.used_bytes - before)
    );
    let reopened = HistoryStore::open(&root)?;
    assert_eq!(reopened.usage()?, full);
    assert_eq!(reopened.read(&temp)?, b"latest");
    assert!(!root.join("policy.json").exists());
    let actual = reopened.apply_policy(&first)?;
    assert_eq!(&actual, first.report());
    assert_eq!(store.usage()?.used_bytes, before);
    assert!(store.read(&temp).is_err());
    assert_eq!(store.read_before(&operation[0])?.unwrap(), b"shared");
    assert_eq!(store.read(&operation[1])?, b"earlier");
    let second = store.preview_policy(RetentionPolicy {
        max_bytes: before - 1,
        ..full.policy
    })?;
    assert_eq!(
        (
            second.report().removed_records,
            second.report().removed_entries,
            second.report().removed_objects
        ),
        (2, 3, 1)
    );
    assert_eq!(second.released_bytes(), before - usage_label);
    let actual = store.apply_policy(&second)?;
    assert_eq!(&actual, second.report());
    let reopened = HistoryStore::open(root)?;
    assert_eq!(reopened.usage()?.used_bytes, usage_label);
    assert_eq!(reopened.read(&label)?, b"shared");
    assert!(reopened.read(&shared).is_err());
    for entry in operation {
        assert!(reopened.read(&entry).is_err());
    }
    Ok(())
}

#[test]
fn policy_confirmation_rejects_stale_previews_and_raising_a_limit_never_prunes() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path().join("store");
    let scope = tmp.path().join("project");
    let store = HistoryStore::open(&root)?;
    let writer = HistoryStore::open(&root)?;
    let initial = store.usage()?.policy;
    assert!(
        store
            .preview_policy(RetentionPolicy {
                max_bytes: MAX_HISTORY_BYTES + 1,
                ..initial.clone()
            })
            .is_err()
    );
    assert!(
        store
            .preview_policy(RetentionPolicy {
                max_bytes: 0,
                ..initial.clone()
            })
            .is_err()
    );
    let low = RetentionPolicy {
        max_bytes: 1,
        ..initial.clone()
    };
    let empty = store.preview_policy(low.clone())?;
    assert!(empty.decreases_capacity());
    assert_eq!(empty.released_bytes(), 0);
    let a = writer
        .capture(
            &scope,
            &scope.join("a"),
            b"keep",
            HistorySource::Saved,
            None,
        )?
        .unwrap();
    assert!(store.apply_policy(&empty).is_err());
    let pending = store.preview_policy(low.clone())?;
    let b = writer
        .capture(
            &scope,
            &scope.join("b"),
            b"keep",
            HistorySource::Saved,
            None,
        )?
        .unwrap();
    assert!(store.apply_policy(&pending).is_err());
    assert_eq!(writer.usage()?.policy, initial);
    assert_eq!(writer.read(&a)?, writer.read(&b)?);
    store.apply_policy(&store.preview_policy(low)?)?;
    let expired = writer
        .commit(ChangeSetInput {
            scope: scope.clone(),
            source: HistorySource::Saved,
            label: None,
            timestamp_ms: Some(1),
            changes: vec![ChangeInput::snapshot(scope.join("c"), b"retained")],
        })?
        .remove(0);
    let higher = store.preview_policy(initial.clone())?;
    assert_eq!(higher.report().removed_records, 0);
    store.apply_policy(&higher)?;
    let reopened = HistoryStore::open(&root)?;
    assert_eq!(reopened.read(&expired)?, b"retained");
    assert_eq!(reopened.usage()?.policy, initial);
    Ok(())
}

#[test]
fn protection_snapshots_never_consume_the_formal_file_count() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path().join("store");
    let scope = tmp.path().join("project");
    let store = HistoryStore::with_policy(
        &root,
        RetentionPolicy {
            max_entries_per_file: 2,
            ..Default::default()
        },
    )?;
    let path = scope.join("file");
    for name in [b"a", b"b", b"c"] {
        store.capture(&scope, &path, name, HistorySource::Saved, None)?;
    }
    for i in 0..70 {
        store.capture(
            &scope,
            &path,
            format!("draft{i}").as_bytes(),
            HistorySource::Protection,
            None,
        )?;
    }
    store.prune()?;
    let store = HistoryStore::open(root)?;
    let entries = store.list_file(&scope, &path)?;
    assert_eq!(
        entries
            .iter()
            .filter(|entry| entry.is_intermediate())
            .count(),
        70
    );
    let formal: Vec<_> = entries.iter().filter(|e| !e.is_intermediate()).collect();
    assert_eq!(formal.len(), 2);
    assert_eq!(store.read(formal[0])?, b"c");
    assert_eq!(store.read_before(formal[1])?.unwrap(), b"a");
    Ok(())
}

#[cfg(windows)]
#[test]
fn policy_failure_never_schedules_unconfirmed_cleanup_or_hides_an_applied_change() -> Result<()> {
    use std::{fs, os::windows::fs::OpenOptionsExt};
    let tmp = tempfile::tempdir()?;
    let scope = tmp.path().join("project");
    for prior in [None, Some(b"{ \"max_age_days\": 31 }\n".as_slice())] {
        let root = tmp.path().join(if prior.is_some() {
            "configured"
        } else {
            "defaults"
        });
        let store = HistoryStore::open(&root)?;
        let config = root.join("policy.json");
        if let Some(bytes) = prior {
            fs::write(&config, bytes)?;
        }
        let entry = store
            .capture(
                &scope,
                &scope.join("keep"),
                b"safe",
                HistorySource::Saved,
                None,
            )?
            .unwrap();
        store.prune()?;
        let previous = store.usage()?;
        let next = RetentionPolicy {
            max_bytes: 1,
            ..previous.policy.clone()
        };
        let plan = store.preview_policy(next.clone())?;
        let hold = |path| fs::OpenOptions::new().read(true).share_mode(1).open(path);
        let blocked = hold(root.join("index.json"))?;
        assert!(store.apply_policy(&plan).is_err());
        drop(blocked);
        assert_eq!(fs::read(&config).ok().as_deref(), prior);
        let reopened = HistoryStore::open(&root)?;
        assert_eq!(reopened.usage()?, previous);
        reopened.prune()?;
        assert_eq!(reopened.read(&entry)?, b"safe");

        // Once metadata was published, a locked orphan only defers physical reclamation.
        let object = objects::path(&root, &entry.object)?;
        let blocked = hold(object.clone())?;
        let report = store.apply_policy(&plan)?;
        assert_eq!(report.removed_records, 1);
        assert_eq!(report.removed_objects, 0);
        assert!(report.deferred_cleanup.is_some());
        assert_eq!(reopened.usage()?.policy, next);
        assert!(reopened.list_scope(&scope, None)?.is_empty());
        assert!(object.exists());
        drop(blocked);
        assert_eq!(reopened.prune()?.removed_objects, 1);
        assert!(!object.exists());
    }
    Ok(())
}
