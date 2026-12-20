//! A history backend can fail after a successful disk mutation.
use anyhow::{Result, bail};
use nanobug_filesystem::{FileTransfers, HistoryOperation, TransferHistory, TransferKind};
use std::{collections::HashSet, fs, path::PathBuf};

#[derive(Clone)]
struct FailingRecorder(&'static str);

impl TransferHistory for FailingRecorder {
    type Prepared = (&'static str, PathBuf, PathBuf);

    fn prepare_transfer(&self, operations: &[HistoryOperation], _: &str) -> Result<Self::Prepared> {
        let [HistoryOperation::Move { from, to }] = operations else {
            panic!("expected exactly one move");
        };
        assert!(from.exists());
        assert!(!to.exists());
        Ok((self.0, from.clone(), to.clone()))
    }

    fn finish_transfer((scope, from, to): Self::Prepared) -> Result<()> {
        assert!(!from.exists());
        assert!(to.exists());
        bail!("failed to record {scope}")
    }
}

#[test]
fn a_recording_failure_preserves_the_change_and_original_scope_across_replay() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let root = directory.path().canonicalize()?;
    let target = root.join("target");
    fs::create_dir(&target)?;
    let source = root.join("source.txt");
    let moved = target.join("source.txt");
    fs::write(&source, "text")?;
    let mut transfers = FileTransfers::default();
    transfers.set_history(Some(FailingRecorder("original")));
    transfers.capture(&HashSet::from([source.clone()]), TransferKind::Cut)?;
    let changes = transfers.paste(&root, &target, &[])?;
    assert_eq!(changes[0].to.as_ref(), Some(&moved));
    assert!(!transfers.can_paste());

    transfers.set_history(Some(FailingRecorder("other")));
    for (replay, path) in [(None, &moved), (Some(false), &source), (Some(true), &moved)] {
        if let Some(redo) = replay {
            let changes = transfers.replay(redo, &[])?;
            assert_eq!(changes[0].to.as_ref(), Some(path));
        }
        assert_eq!(fs::read_to_string(path)?, "text");
        assert_eq!(
            transfers.take_history_warning().as_deref(),
            Some("failed to record original")
        );
        assert!(transfers.take_history_warning().is_none());
    }
    Ok(())
}
