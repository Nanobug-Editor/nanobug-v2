//! Filesystem operations preserve recoverable bytes and one grouped identity-aware history.

use crate::{ChangeKind, HistoryStore, OperationHistory};
use nanobug_filesystem::{FileTransfers, HistoryOperation, TransferKind};
use std::{collections::HashSet, fs, sync::Arc};

/// Cut and its undo record visible moves in one group without exposing the private holding area.
#[test]
fn transfer_history_groups_moves_and_keeps_identity_on_undo() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let target = root.join("destination");
    fs::create_dir(&target).unwrap();
    let store = Arc::new(HistoryStore::open(root.join("history")).unwrap());
    let a = root.join("a.txt");
    let b = root.join("b.txt");
    fs::write(&a, b"a\r\n").unwrap();
    fs::write(&b, b"b").unwrap();
    let mut transfers = FileTransfers::default();
    transfers.set_history(Some(OperationHistory::new(store.clone(), root.clone())));
    transfers
        .capture(&HashSet::from([a.clone(), b.clone()]), TransferKind::Cut)
        .unwrap();
    transfers.paste(&root, &target, &[]).unwrap();
    let moved_a = store.list_file(&root, &target.join("a.txt")).unwrap();
    let moved_b = store.list_file(&root, &target.join("b.txt")).unwrap();
    assert_eq!(moved_a[0].kind, ChangeKind::Moved);
    assert_eq!(moved_a[0].change_set, moved_b[0].change_set);
    assert_eq!(moved_a[0].file_id, moved_a[1].file_id);
    assert_eq!(store.read(&moved_a[1]).unwrap(), b"a\r\n");
    transfers.replay(false, &[]).unwrap();
    let undone = store.list_file(&root, &a).unwrap();
    assert_eq!(undone[0].file_id, moved_a[0].file_id);
    assert_eq!(undone[0].path, nanobug_filesystem::normalized_path(&a));
    assert_eq!(undone[0].kind, ChangeKind::Moved);
}

/// Copy undo/redo records only the visible destination, never a private staged filename.
#[test]
fn copy_history_records_creation_deletion_and_recreation_without_stash_paths() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let target = root.join("destination");
    fs::create_dir(&target).unwrap();
    let store = Arc::new(HistoryStore::open(root.join("history")).unwrap());
    let source = root.join("source.txt");
    fs::write(&source, b"original").unwrap();
    let mut transfers = FileTransfers::default();
    transfers.set_history(Some(OperationHistory::new(store.clone(), root.clone())));
    transfers
        .capture(&HashSet::from([source.clone()]), TransferKind::Copy)
        .unwrap();
    transfers.paste(&root, &target, &[]).unwrap();
    transfers.replay(false, &[]).unwrap();
    transfers.replay(true, &[]).unwrap();
    let events = store.list_scope(&root, None).unwrap();
    assert_eq!(
        events.iter().map(|entry| entry.kind).collect::<Vec<_>>(),
        vec![
            ChangeKind::Snapshot,
            ChangeKind::Deleted,
            ChangeKind::Snapshot
        ]
    );
    assert!(
        events
            .iter()
            .all(|entry| entry.path
                == nanobug_filesystem::normalized_path(&target.join("source.txt")))
    );
    assert_eq!(fs::read(source).unwrap(), b"original");
}

/// An unavailable backup directory prevents a destructive move before the first path changes.
#[test]
fn destructive_transfer_requires_a_durable_pre_operation_backup() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let target = root.join("destination");
    fs::create_dir(&target).unwrap();
    let history_root = root.join("history");
    let store = Arc::new(HistoryStore::open(&history_root).unwrap());
    fs::remove_dir_all(history_root.join("objects")).unwrap();
    fs::write(history_root.join("objects"), b"not a directory").unwrap();
    let source = root.join("source.txt");
    fs::write(&source, b"protected").unwrap();
    let mut transfers = FileTransfers::default();
    transfers.set_history(Some(OperationHistory::new(store, root.clone())));
    transfers
        .capture(&HashSet::from([source.clone()]), TransferKind::Cut)
        .unwrap();
    assert!(transfers.paste(&root, &target, &[]).is_err());
    assert_eq!(fs::read(source).unwrap(), b"protected");
    assert!(!target.join("source.txt").exists());
}

/// Eligible text remains recoverable while unsupported contents never appear as recoverable versions.
#[test]
fn operation_history_excludes_binary_large_git_and_private_files() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let source = root.join("source");
    let target = root.join("target");
    fs::create_dir(&source).unwrap();
    fs::create_dir(source.join(".git")).unwrap();
    fs::write(source.join("text.rs"), b"let text = 1;\n").unwrap();
    fs::write(source.join("binary.bin"), b"\0binary").unwrap();
    fs::write(source.join(".git").join("config"), b"internal").unwrap();
    fs::File::create(source.join("huge.txt"))
        .unwrap()
        .set_len(nanobug_filesystem::MAX_TEXT_FILE_BYTES as u64 + 1)
        .unwrap();
    let store = Arc::new(HistoryStore::open(root.join("history")).unwrap());
    let recorder = OperationHistory::new(store.clone(), root.clone());
    let pending = recorder
        .prepare(
            &[HistoryOperation::Move {
                from: source.clone(),
                to: target.clone(),
            }],
            "Move",
        )
        .unwrap();
    fs::rename(source, &target).unwrap();
    assert!(
        pending.finish_all().is_err(),
        "unsupported files are reported after the actual move"
    );
    let entries = store.list_scope(&root, None).unwrap();
    assert_eq!(entries.len(), 2);
    assert!(
        entries
            .iter()
            .all(|entry| entry.path.file_name().unwrap() == "text.rs")
    );
    assert!(target.join("binary.bin").exists() && target.join("huge.txt").exists());
}

/// Cross-project cuts preserve the original lineage and create a separate destination identity.
#[test]
fn browser_move_keeps_source_scope_and_snapshots_the_longest_destination_scope() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let source_root = root.join("source-project");
    let target_root = root.join("target-project");
    let nested_root = target_root.join("nested-project");
    let unrelated_root = root.join("active-project");
    for path in [&source_root, &nested_root, &unrelated_root] {
        fs::create_dir_all(path).unwrap();
    }
    let store = Arc::new(HistoryStore::open(root.join("history")).unwrap());
    let source = source_root.join("source.txt");
    fs::write(&source, b"cross-project\r\n").unwrap();
    let mut transfers = FileTransfers::default();
    transfers.set_history(Some(
        OperationHistory::new(store.clone(), unrelated_root.clone()).with_roots(vec![
            source_root.clone(),
            target_root.clone(),
            nested_root.clone(),
        ]),
    ));
    transfers
        .capture(&HashSet::from([source.clone()]), TransferKind::Cut)
        .unwrap();
    transfers.paste_browser(&nested_root, &[]).unwrap();
    assert!(transfers.take_history_warning().is_none());
    let original = store.list_scope(&source_root, None).unwrap();
    let destination = store.list_scope(&nested_root, None).unwrap();
    assert_eq!(original.len(), 2);
    assert_eq!(original[0].kind, ChangeKind::Moved);
    assert_eq!(original[0].file_id, original[1].file_id);
    assert_eq!(destination.len(), 1);
    assert_eq!(destination[0].kind, ChangeKind::Snapshot);
    assert_ne!(destination[0].file_id, original[0].file_id);
    assert_eq!(store.read(&destination[0]).unwrap(), b"cross-project\r\n");
    assert!(store.list_scope(&target_root, None).unwrap().is_empty());
    assert!(store.list_scope(&unrelated_root, None).unwrap().is_empty());
}

/// An unregistered external source receives its own containing-directory scope, not the active project.
#[test]
fn browser_move_uses_independent_scope_for_an_external_source() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let external = root.join("external");
    let project = root.join("project");
    fs::create_dir(&external).unwrap();
    fs::create_dir(&project).unwrap();
    let source = external.join("source.txt");
    let target = project.join("source.txt");
    fs::write(&source, b"external").unwrap();
    let store = Arc::new(HistoryStore::open(root.join("history")).unwrap());
    let pending = OperationHistory::new(store.clone(), project.clone())
        .prepare(
            &[HistoryOperation::Move {
                from: source.clone(),
                to: target.clone(),
            }],
            "Move",
        )
        .unwrap();
    fs::rename(&source, &target).unwrap();
    pending.finish_all().unwrap();
    assert_eq!(store.list_scope(&external, None).unwrap().len(), 2);
    let target_events = store.list_scope(&project, None).unwrap();
    assert_eq!(target_events.len(), 1);
    assert_eq!(target_events[0].kind, ChangeKind::Snapshot);
}

/// The aggregate limit rejects a destructive batch even though each individual text file fits.
#[test]
fn destructive_transfer_stops_before_exceeding_the_aggregate_history_budget() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let source = root.join("source");
    let target = root.join("target");
    fs::create_dir(&source).unwrap();
    fs::create_dir(&target).unwrap();
    let content = vec![b'a'; 13 * 1024 * 1024];
    for index in 0..5 {
        fs::write(source.join(format!("{index}.txt")), &content).unwrap();
    }
    let store = Arc::new(HistoryStore::open(root.join("history")).unwrap());
    let mut transfers = FileTransfers::default();
    transfers.set_history(Some(OperationHistory::new(store, root.clone())));
    transfers
        .capture(&HashSet::from([source.clone()]), TransferKind::Cut)
        .unwrap();
    let error = transfers
        .paste(&root, &target, &[])
        .err()
        .expect("over-budget move must fail");
    assert!(error.to_string().contains("64 MiB"));
    assert_eq!(fs::read_dir(&source).unwrap().count(), 5);
    assert!(!target.join("source").exists());
}

/// Concurrent maintenance may evict the pre-operation event without destroying the pending bytes.
#[test]
fn operation_history_survives_pruning_between_prepare_and_delete() {
    use crate::{HistorySource, RetentionPolicy};
    for periodic_cleanup in [false, true] {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let source = root.join("source.txt");
        let bytes = b"\xef\xbb\xbfexact original\r\n";
        fs::write(&source, bytes).unwrap();
        let store = Arc::new(
            HistoryStore::with_policy(
                root.join("history"),
                RetentionPolicy {
                    max_bytes: 1,
                    ..RetentionPolicy::default()
                },
            )
            .unwrap(),
        );
        let pending = OperationHistory::new(store.clone(), root.clone())
            .prepare(&[HistoryOperation::Delete(source.clone())], "Delete")
            .unwrap();
        if periodic_cleanup {
            // Baseline is #1; force the final deletion to trigger periodic cleanup at #64.
            for index in 0..62 {
                store
                    .capture(
                        &root,
                        &root.join("other.txt"),
                        format!("other {index}").as_bytes(),
                        HistorySource::Saved,
                        None,
                    )
                    .unwrap();
            }
        }
        store.prune().unwrap();
        assert!(store.list_file(&root, &source).unwrap().is_empty());
        fs::remove_file(&source).unwrap();
        pending.finish_all().unwrap();
        let entries = store.list_file(&root, &source).unwrap();
        assert_eq!(
            entries.len(),
            1,
            "publishing an operation must not immediately prune itself"
        );
        assert_eq!(entries[0].kind, ChangeKind::Deleted);
        assert_eq!(store.read(&entries[0]).unwrap(), bytes);
    }
}
