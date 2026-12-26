//! Restore only complete snapshot changes mapped through the shared comparison algorithm.

use super::Comparison;
use std::ops::Range;

impl Comparison {
    /// Map snapshot `lines` to complete current-file changes, rejecting partial replacement blocks.
    pub(in crate::grid) fn selected_bytes(&self, lines: Range<usize>) -> anyhow::Result<Vec<u8>> {
        let invalid = nanobug::i18n::text("file_history.selection_invalid");
        let current = super::view::text(&self.current);
        let (from, target) = if self.live {
            (self.current.as_slice(), self.bytes.as_slice())
        } else {
            let before = self
                .before
                .as_deref()
                .ok_or_else(|| anyhow::anyhow!(invalid))?;
            let after = if self.entry.kind == nanobug::file_history::ChangeKind::Deleted {
                &[][..]
            } else {
                self.bytes.as_slice()
            };
            if self.restore_before {
                (after, before)
            } else {
                (before, after)
            }
        };
        let source = super::view::text(from);
        let snapshot = super::view::text(target);
        let comparison = nanobug::comparison::compare(&source, &snapshot);
        let source_lines = source.split_inclusive('\n').collect::<Vec<_>>();
        let live_lines = current.split_inclusive('\n').collect::<Vec<_>>();
        let snapshot_lines: Vec<_> = snapshot.split_inclusive('\n').collect();
        let physical_lines = snapshot_lines.len() + usize::from(snapshot.ends_with('\n'));
        anyhow::ensure!(lines.end <= physical_lines, invalid);
        let lines = lines.start..lines.end.min(snapshot_lines.len());
        anyhow::ensure!(
            lines.start < lines.end && lines.end <= snapshot_lines.len(),
            invalid
        );
        let mut selected = Vec::new();
        for change in &comparison.changes {
            if change.new_start == change.new_end {
                // A source-only block has no selectable snapshot row. Both adjacent anchors
                // must be inside the selection, with file boundaries serving as outer anchors.
                let anchor = change.new_start;
                if (lines.start < anchor || anchor == 0)
                    && (anchor < lines.end || anchor == snapshot_lines.len())
                {
                    selected.push(change);
                }
            } else if change.new_start < lines.end && lines.start < change.new_end {
                anyhow::ensure!(
                    lines.start <= change.new_start && change.new_end <= lines.end,
                    invalid
                );
                selected.push(change);
            }
        }
        anyhow::ensure!(!selected.is_empty(), invalid);
        let bom = self.current.starts_with(&[0xef, 0xbb, 0xbf]);
        let raw = std::str::from_utf8(if bom {
            &self.current[3..]
        } else {
            &self.current
        })?;
        let current_lines: Vec<_> = raw.split_inclusive('\n').collect();
        let crlf = raw.contains("\r\n");
        let mut result = if bom {
            "\u{feff}".to_owned()
        } else {
            String::new()
        };
        let mut cursor = 0;
        for change in selected {
            let original = change.old_start..change.old_end;
            let mapped = if source == current {
                original
            } else {
                locate(&source_lines, &live_lines, original)
                    .ok_or_else(|| anyhow::anyhow!(invalid))?
            };
            anyhow::ensure!(
                cursor <= mapped.start && mapped.end <= current_lines.len(),
                invalid
            );
            result.push_str(&current_lines[cursor..mapped.start].concat());
            let replacement = snapshot_lines[change.new_start..change.new_end].concat();
            result.push_str(&if crlf {
                replacement.replace('\n', "\r\n")
            } else {
                replacement
            });
            cursor = mapped.end;
        }
        result.push_str(&current_lines[cursor..].concat());
        Ok(result.into_bytes())
    }
}

/// Only a single matching source block with the same adjacent anchors is safe to edit.
/// At a file boundary the available anchor can move with unrelated leading/trailing changes.
fn locate(source: &[&str], current: &[&str], range: Range<usize>) -> Option<Range<usize>> {
    let left = range.start.saturating_sub(1);
    let right = (range.end + 1).min(source.len());
    let context = source.get(left..right)?;
    if context.is_empty() {
        return None;
    }
    let mut matches = current
        .windows(context.len())
        .enumerate()
        .filter_map(|(i, candidate)| (candidate == context).then_some(i + range.start - left));
    let start = matches.next()?;
    matches
        .next()
        .is_none()
        .then_some(start..start + range.len())
}

#[cfg(test)]
mod tests {
    use super::*;
    use nanobug::file_history::{HistorySource, HistoryStore};

    /// Arrange immutable history through the storage API, independently from native input state.
    fn preview(current: &[u8], snapshot: &[u8]) -> anyhow::Result<Comparison> {
        let temporary = tempfile::tempdir()?;
        let project = temporary.path().join("project");
        let path = project.join("file.txt");
        let store = HistoryStore::open(temporary.path().join("history"))?;
        let entry = store
            .capture(&project, &path, snapshot, HistorySource::Baseline, None)?
            .unwrap();
        Ok(Comparison::new(
            entry,
            snapshot.to_vec(),
            current.into(),
            Some(current.into()),
            path,
            false,
            None,
        ))
    }

    /// Selecting a late replacement must retain an earlier added current line and its line endings.
    #[test]
    fn snapshot_selection_maps_replacements_after_inserted_current_lines() -> anyhow::Result<()> {
        let detail = preview(
            b"\xef\xbb\xbfhead\r\ninsert\r\nkeep\r\nbad\r\n",
            b"head\nkeep\nold\n",
        )?;
        assert_eq!(
            detail.selected_bytes(2..3)?,
            b"\xef\xbb\xbfhead\r\ninsert\r\nkeep\r\nold\r\n"
        );
        assert_eq!(detail.selected_bytes(2..4)?, detail.selected_bytes(2..3)?);
        Ok(())
    }

    /// Deleted snapshot lines are inserted at their mapped current anchor, preserving later edits.
    #[test]
    fn snapshot_selection_restores_deleted_lines_and_rejects_partial_blocks() -> anyhow::Result<()>
    {
        let detail = preview(
            b"head\nkeep\nnew-tail\n",
            b"head\nmissing\nkeep\nold-tail\n",
        )?;
        assert_eq!(
            detail.selected_bytes(1..2)?,
            b"head\nmissing\nkeep\nnew-tail\n"
        );
        let replacement = preview(b"head\nnew-a\nnew-b\ntail\n", b"head\nold-a\nold-b\ntail\n")?;
        assert!(replacement.selected_bytes(1..2).is_err());
        assert!(detail.selected_bytes(0..1).is_err());
        let inserted = preview(b"head\nextra\nkeep\nnew-tail\n", b"head\nkeep\nold-tail\n")?;
        assert_eq!(inserted.selected_bytes(0..2)?, b"head\nkeep\nnew-tail\n");
        Ok(())
    }
}
