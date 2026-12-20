//! Restore only complete snapshot changes mapped through the shared comparison algorithm.

use super::Comparison;
use std::ops::Range;

impl Comparison {
    /// Map snapshot `lines` to complete current-file changes, rejecting partial replacement blocks.
    pub(in crate::grid) fn selected_bytes(&self, lines: Range<usize>) -> anyhow::Result<Vec<u8>> {
        let invalid = nanobug::i18n::text("file_history.selection_invalid");
        let current = super::view::text(&self.current);
        let snapshot = super::view::text(&self.bytes);
        let comparison = nanobug::comparison::compare(&current, &snapshot);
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
            result.push_str(&current_lines[cursor..change.old_start].concat());
            let replacement = snapshot_lines[change.new_start..change.new_end].concat();
            result.push_str(&if crlf {
                replacement.replace('\n', "\r\n")
            } else {
                replacement
            });
            cursor = change.old_end;
        }
        result.push_str(&current_lines[cursor..].concat());
        Ok(result.into_bytes())
    }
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
