//! Host-owned comparison folds: immutable alignment stays in the frame; input changes only views.

use super::*;
use nanobug_plugin_sdk::panel::UnchangedFolding;
use std::ops::Range;

#[cfg(test)]
mod tests;

/// One immutable comparison generation and its local fold choices, shared by every source pane.
pub(super) struct FoldGroup {
    columns: Vec<(String, String, u64)>,
    options: UnchangedFolding,
    ranges: Vec<Range<usize>>,
    closed: Vec<bool>,
}

impl NativePanel {
    /// Let the workspace detect a local row-projection change without inspecting fold state.
    pub(in crate::grid) fn comparison_view_revision(&self) -> u64 {
        self.comparison_view_revision
    }

    /// Rebuild candidates only for changed source identities; retained guest updates reuse the cache.
    pub(super) fn refresh_comparison_folding(&mut self) {
        let mut candidates = BTreeMap::<String, Vec<(String, String, u64)>>::new();
        for pane in &self.frame.panes {
            if let Content::Text { document } = &pane.content
                && let Some(group) = &document.presentation.scroll_group
            {
                candidates.entry(group.clone()).or_default().push((
                    pane.id.clone(),
                    document.id.clone(),
                    self.panes
                        .get(&pane.id)
                        .and_then(|state| state.editor.as_ref())
                        .map_or(document.revision, |editor| editor.vim().doc.revision),
                ));
            }
        }
        let mut previous = std::mem::take(&mut self.fold_groups);
        for (name, columns) in candidates {
            let old = previous.remove(&name);
            if self.comparisons.has_group(&name) {
                if let Some(old) = old {
                    self.fold_groups.insert(name, old);
                }
                continue;
            }
            if old.as_ref().is_some_and(|old|old.columns==columns && columns.iter().all(|(id,_,_)|
                self.frame.panes.iter().any(|pane|pane.id==*id && matches!(&pane.content,Content::Text{document} if document.presentation.unchanged_folding.as_ref()==Some(&old.options))))) {
                self.fold_groups.insert(name,old.unwrap());continue;
            }
            let Some(options) = self.fold_options(&columns) else {
                continue;
            };
            if old
                .as_ref()
                .is_some_and(|old| old.columns == columns && old.options == options)
            {
                self.fold_groups.insert(name, old.unwrap());
                continue;
            }
            let ranges = self.unchanged_ranges(&columns, options.context);
            let folded = !self.expanded_groups.contains(&name);
            if folded {
                self.folded_groups.insert(name.clone());
            }
            let closed = vec![folded; ranges.len()];
            self.fold_groups.insert(
                name.clone(),
                FoldGroup {
                    columns,
                    options,
                    ranges,
                    closed,
                },
            );
            self.apply_comparison_folding(&name, false);
        }
    }

    /// Require matching declarations on all immutable, equally aligned columns in a group.
    fn fold_options(&self, columns: &[(String, String, u64)]) -> Option<UnchangedFolding> {
        if columns.len() < 2 {
            return None;
        }
        let mut options = None;
        let mut rows = None;
        for (id, _, _) in columns {
            let pane = self.frame.panes.iter().find(|pane| &pane.id == id)?;
            let Content::Text { document } = &pane.content else {
                return None;
            };
            let declaration = document.presentation.unchanged_folding.as_ref()?;
            let mut previous = None;
            let ordered = document.presentation.rows.iter().flatten().all(|line| {
                let ordered = previous.is_none_or(|previous| *line == previous + 1);
                previous = Some(*line);
                ordered
            });
            if (!document.read_only && document.binding.is_none())
                || document.presentation.row_count() == 0
                || !ordered
                || options
                    .as_ref()
                    .is_some_and(|options| options != declaration)
                || rows.is_some_and(|rows| rows != document.presentation.row_count())
            {
                return None;
            }
            options = Some(declaration.clone());
            rows = Some(document.presentation.row_count());
        }
        options
    }

    /// Intersect unmarked real rows in `columns`, keeping `context` rows at both ends of every run.
    fn unchanged_ranges(
        &self,
        columns: &[(String, String, u64)],
        context: usize,
    ) -> Vec<Range<usize>> {
        if let Some((id, _, _)) = columns.first()
            && let Some(Content::Text { document }) = self
                .frame
                .panes
                .iter()
                .find(|pane| pane.id == *id)
                .map(|pane| &pane.content)
            && !document.presentation.row_spans.is_empty()
        {
            let mut row = 0;
            let mut ranges = Vec::new();
            for span in &document.presentation.row_spans {
                if span.kind.is_none()
                    && span.start.is_some()
                    && span.len > context.saturating_mul(2) + 1
                {
                    ranges.push(row + context..row + span.len - context);
                }
                row += span.len;
            }
            return ranges;
        }
        let mut equal = Vec::new();
        for (id, _, _) in columns {
            let pane = self.frame.panes.iter().find(|pane| &pane.id == id).unwrap();
            let Content::Text { document } = &pane.content else {
                unreachable!()
            };
            let lines = self.panes[id]
                .editor
                .as_ref()
                .unwrap()
                .vim()
                .doc
                .starts
                .len();
            let mut changed = vec![false; lines];
            for mark in &document.presentation.marks {
                changed[mark.start.min(lines)..mark.end.min(lines)].fill(true);
            }
            if equal.is_empty() {
                equal.resize(document.presentation.rows.len(), true);
            }
            for (equal, line) in equal.iter_mut().zip(&document.presentation.rows) {
                *equal &= line.is_some_and(|line| changed.get(line) == Some(&false));
            }
        }
        let mut ranges = Vec::new();
        let mut start = 0;
        while start < equal.len() {
            if !equal[start] {
                start += 1;
                continue;
            }
            let end = start + equal[start..].iter().take_while(|equal| **equal).count();
            if end - start > context.saturating_mul(2) + 1 {
                ranges.push(start + context..end - context);
            }
            start = end;
        }
        ranges
    }

    /// Translate shared display ranges to each document and apply them without changing text/revisions.
    fn apply_comparison_folding(&mut self, name: &str, skip_focus: bool) {
        let Some(group) = self.fold_groups.get(name) else {
            return;
        };
        self.comparison_view_revision = self.comparison_view_revision.wrapping_add(1);
        // Remap the focused source first. A spacer may have different nearest real rows in
        // its peers; sharing this display anchor keeps their next animation origins aligned.
        let mut top = None;
        for (id, _, _) in group
            .columns
            .iter()
            .filter(|(id, _, _)| id == &self.focus)
            .chain(group.columns.iter().filter(|(id, _, _)| id != &self.focus))
        {
            if skip_focus && id == &self.focus {
                top = self
                    .panes
                    .get(id)
                    .and_then(|pane| pane.editor.as_ref())
                    .map(|editor| editor.buffer().scroll.y().target());
                continue;
            }
            let pane = self.frame.panes.iter().find(|pane| &pane.id == id).unwrap();
            let Content::Text { document } = &pane.content else {
                unreachable!()
            };
            let rows = &document.presentation;
            let folds: Vec<_> = group
                .ranges
                .iter()
                .zip(&group.closed)
                .filter_map(|(range, closed)| {
                    Some((
                        rows.row_at(range.start)?..rows.row_at(range.end - 1)? + 1,
                        *closed,
                    ))
                })
                .collect();
            if let Some(editor) = self.panes.get_mut(id).and_then(|pane| pane.editor.as_mut()) {
                editor.set_comparison_folds(&folds, top);
                top.get_or_insert(editor.buffer().scroll.y().target());
            }
        }
    }

    /// Only the focused side of a comparison can advertise a folding command.
    pub(in crate::grid) fn fold_shortcut(&self) -> Option<&str> {
        if self.menu_open() || self.locked_panes.contains(&self.focus) {
            return None;
        }
        let pane = self.frame.panes.iter().find(|pane| pane.id == self.focus)?;
        let Content::Text { document } = &pane.content else {
            return None;
        };
        if !document.read_only && document.binding.is_none() {
            return None;
        }
        document.presentation.scroll_group.as_ref()?;
        Some(&document.presentation.unchanged_folding.as_ref()?.key)
    }

    /// Empty/loading comparisons still own the preference for their next loaded contents.
    pub(in crate::grid) fn toggle_comparison_fold(
        &mut self,
        spacing: &TextSpacing,
        now: f64,
    ) -> bool {
        if self.fold_shortcut().is_none() {
            return false;
        }
        let Some(name) = self.frame.panes.iter().find_map(|pane| {
            if pane.id != self.focus {
                return None;
            }
            let Content::Text { document } = &pane.content else {
                return None;
            };
            document.presentation.scroll_group.clone()
        }) else {
            return false;
        };
        if let Some(editor) = self.editor_mut() {
            editor.edit(|vim, _| {
                vim.cancel_pending();
                nanobug::vim::Action::None
            });
        }
        let close = self.expanded_groups.remove(&name);
        if close {
            self.folded_groups.insert(name.clone());
        } else {
            self.folded_groups.remove(&name);
            self.expanded_groups.insert(name.clone());
        }
        if let Some(group) = self.fold_groups.get_mut(&name) {
            group.closed.fill(close);
        }
        self.apply_comparison_folding(&name, false);
        self.advance(spacing, ScrollInput::Reveal, ScrollInput::Advance, now);
        // Revealing a caret outside the expanded viewport can rebase only the focused spring.
        // Complete this structural remap at one final top before the next frame is published.
        if let Some(top) = self
            .editor()
            .map(|editor| editor.buffer().scroll.y().target())
        {
            for (id, _, _) in self
                .fold_groups
                .get(&name)
                .into_iter()
                .flat_map(|group| &group.columns)
            {
                if let Some(editor) = self.panes.get_mut(id).and_then(|pane| pane.editor.as_mut()) {
                    editor.rebase_comparison_top(top, now);
                }
            }
        }
        true
    }

    /// Propagate Vim fold/search reveals from the input owner to its aligned peers before rendering.
    pub(super) fn synchronize_comparison_folds(&mut self) {
        if let Some(editor) = self.editor_mut() {
            editor.refresh_native_folds();
        }
        let Some((name, group)) = self
            .fold_groups
            .iter_mut()
            .find(|(_, group)| group.columns.iter().any(|(id, _, _)| id == &self.focus))
        else {
            return;
        };
        let pane = self
            .frame
            .panes
            .iter()
            .find(|pane| pane.id == self.focus)
            .unwrap();
        let Content::Text { document } = &pane.content else {
            return;
        };
        let Some(editor) = self
            .panes
            .get(&self.focus)
            .and_then(|pane| pane.editor.as_ref())
        else {
            return;
        };
        let mut changed = false;
        for (range, closed) in group.ranges.iter().zip(&mut group.closed) {
            let next = editor
                .vim()
                .doc
                .folded_at(document.presentation.row_at(range.start).unwrap());
            changed |= next != *closed;
            *closed = next;
        }
        let name = name.clone();
        if changed {
            self.apply_comparison_folding(&name, true);
        }
    }

    /// Persist the user's group preference even when no foldable source is currently published.
    pub(super) fn folded_comparison_groups(&self) -> BTreeSet<String> {
        self.folded_groups.clone()
    }

    /// Restore saved group choices before navigation; old snapshots without an explicit expansion fold.
    pub(super) fn restore_comparison_folding(
        &mut self,
        names: &BTreeSet<String>,
        expanded: &BTreeSet<String>,
    ) {
        self.folded_groups.clone_from(names);
        self.expanded_groups.clone_from(expanded);
        self.folded_groups.retain(|name| !expanded.contains(name));
        for name in self.fold_groups.keys().cloned().collect::<Vec<_>>() {
            let closed = !expanded.contains(&name);
            if closed {
                self.folded_groups.insert(name.clone());
            }
            self.fold_groups.get_mut(&name).unwrap().closed.fill(closed);
            self.apply_comparison_folding(&name, false);
        }
    }
}
