//! Small host-owned navigation checkpoints; guest data and executable actions are never stored here.

use super::*;
use serde::{Deserialize, Serialize};

/// Native UI positions keyed by stable panel/pane identities rather than process generations.
#[derive(Clone, PartialEq, Eq, Deserialize, Serialize)]
pub(in crate::grid) struct NativePanelSnapshot {
    panel: String,
    focus: String,
    published_focus: Option<String>,
    panes: BTreeMap<String, PaneSnapshot>,
    /// Optional for old sessions; source identities and text stay in the usual document checkpoint.
    #[serde(default)]
    folded_groups: BTreeSet<String>,
    /// Only explicit Alt+z expansion overrides the folded default; absent in older checkpoints.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    expanded_groups: BTreeSet<String>,
    /// Local split widths survive guest refreshes, panel reopening and editor restarts.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    column_widths: Vec<resize::WidthSnapshot>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    selections: BTreeMap<String, super::selection::Checkpoint>,
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Keep stable document identities while varying persisted navigation separately from contents.
    fn panel() -> Panel {
        serde_json::from_value(json!({
            "id":"git", "focus":"files", "focus_revision":2,
            "layout":{"type":"split","axis":"horizontal","children":[
                {"size":{"type":"flex","value":1},"node":{"type":"pane","id":"files"}},
                {"size":{"type":"flex","value":1},"node":{"type":"pane","id":"diff"}}
            ]},
            "panes":[
                {"id":"files","title":"Files","content":{"type":"list","selected":"a","rows":[{"id":"a","text":"a"},{"id":"b","text":"b"}],"on_select":"select","on_activate":"open"}},
                {"id":"diff","title":"Diff","content":{"type":"text","document":{"id":"version-1","revision":4,"text":"secret contents\n第二行\nlast line","read_only":true}}}
            ]
        })).unwrap()
    }

    #[test]
    fn cold_navigation_restores_positions_without_text_or_modes_and_only_once() {
        let frame = panel();
        let mut original = NativePanel::new(&frame, 3, "");
        original.focus = "diff".into();
        let files = original.panes.get_mut("files").unwrap();
        files.selected = Some("b".into());
        files.scroll.y_mut().snap(1, 0.);
        let editor = original
            .panes
            .get_mut("diff")
            .unwrap()
            .editor
            .as_mut()
            .unwrap();
        editor.restore_native_view((1, 2), 1, 2, 0);
        let saved = serde_json::to_string(&original.navigation_snapshot()).unwrap();
        assert!(!saved.contains("secret contents"));
        let mut restored = NativePanel::new(&frame, 8, "");
        restored.restore_navigation(serde_json::from_str(&saved).unwrap());
        assert_eq!(restored.focus, "diff");
        assert_eq!(restored.panes["files"].selected.as_deref(), Some("b"));
        assert_eq!(restored.panes["files"].scroll.y().target(), 1);
        let editor = restored.panes["diff"].editor.as_ref().unwrap();
        assert_eq!(editor.vim().doc.location(editor.vim().doc.cursor), (1, 2));
        assert_eq!(editor.vim().mode, Mode::Normal);
        assert_eq!(editor.buffer().scroll.y().target(), 1);
        assert_eq!(editor.buffer().scroll.x().target(), 2);
        let mut next = frame.clone();
        next.revision += 1;
        next.focus_revision += 1;
        restored.sync(&next, 8, "");
        assert_eq!(
            restored.focus, "files",
            "new guest focus remains authoritative"
        );
    }

    #[test]
    fn changed_identity_and_selection_do_not_receive_stale_positions() {
        let frame = panel();
        let mut original = NativePanel::new(&frame, 1, "");
        original.focus = "diff".into();
        original
            .panes
            .get_mut("diff")
            .unwrap()
            .editor
            .as_mut()
            .unwrap()
            .restore_native_view((2, 5), 2, 3, 0);
        original.panes.get_mut("files").unwrap().selected = Some("b".into());
        let snapshot = original.navigation_snapshot();
        let mut changed = frame;
        changed.focus = Some("diff".into());
        if let Content::Text { document } = &mut changed.panes[1].content {
            document.revision += 1;
        }
        if let Content::List { selected, .. } = &mut changed.panes[0].content {
            *selected = Some("b".into());
        }
        let mut restored = NativePanel::new(&changed, 2, "");
        restored.restore_navigation(snapshot);
        assert_eq!(restored.focus, "diff");
        assert_eq!(
            restored.panes["diff"]
                .editor
                .as_ref()
                .unwrap()
                .vim()
                .doc
                .cursor,
            0
        );
        assert_eq!(restored.panes["files"].selected.as_deref(), Some("b"));
        assert_eq!(restored.panes["files"].scroll.y().target(), 0);
    }
}

/// Position metadata only; text remains in the guest checkpoint or the host draft store.
#[derive(Clone, PartialEq, Eq, Deserialize, Serialize)]
struct PaneSnapshot {
    selected: Option<String>,
    published_selection: Option<String>,
    top: usize,
    left: usize,
    document: Option<(String, u64)>,
    caret: Option<(usize, usize)>,
}

impl NativePanel {
    /// Capture both visible and retained panes without serializing document contents or Vim modes.
    pub(in crate::grid) fn navigation_snapshot(&self) -> NativePanelSnapshot {
        NativePanelSnapshot {
            panel: self.frame.id.clone(),
            focus: self.focus.clone(),
            published_focus: self.frame.focus.clone(),
            folded_groups: self.folded_comparison_groups(),
            expanded_groups: self.expanded_groups.clone(),
            column_widths: self.columns.snapshot(),
            selections: self.selection_snapshots(),
            panes: self
                .panes
                .iter()
                .take(64)
                .map(|(id, pane)| {
                    let scroll = pane
                        .editor
                        .as_ref()
                        .map_or(&pane.scroll, |editor| &editor.buffer().scroll);
                    (
                        id.clone(),
                        PaneSnapshot {
                            selected: pane.selected.clone(),
                            published_selection: pane.published_selection.clone(),
                            top: scroll.y().target(),
                            left: scroll.x().target(),
                            document: pane.document.clone(),
                            caret: pane
                                .editor
                                .as_ref()
                                .map(|editor| editor.vim().doc.location(editor.vim().doc.cursor)),
                        },
                    )
                })
                .collect(),
        }
    }

    /// Apply a cold-start checkpoint once, respecting changed guest identities and explicit focus.
    pub(in crate::grid) fn restore_navigation(&mut self, snapshot: NativePanelSnapshot) {
        if self.frame.id != snapshot.panel {
            return;
        }
        self.restore_comparison_folding(&snapshot.folded_groups, &snapshot.expanded_groups);
        self.columns.restore(snapshot.column_widths);
        self.restore_selections(snapshot.selections);
        if self.frame.focus == snapshot.published_focus
            && self
                .frame
                .panes
                .iter()
                .any(|pane| pane.id == snapshot.focus)
        {
            self.focus = snapshot.focus;
        }
        for pane in &self.frame.panes {
            let (Some(saved), Some(state)) =
                (snapshot.panes.get(&pane.id), self.panes.get_mut(&pane.id))
            else {
                continue;
            };
            match &pane.content {
                Content::List { rows, selected, .. } if *selected == saved.published_selection => {
                    if let Some(id) = &saved.selected
                        && rows.iter().any(|row| &row.id == id)
                    {
                        state.selected = Some(id.clone());
                    }
                    state
                        .scroll
                        .y_mut()
                        .snap(saved.top.min(rows.len().saturating_sub(1)), 0.);
                    state.reveal_pending = false;
                }
                Content::Text { document } if state.document == saved.document => {
                    if let (Some(editor), Some(caret)) = (&mut state.editor, saved.caret) {
                        editor.restore_native_view(
                            caret,
                            saved.top,
                            saved.left,
                            document.presentation.rows.len(),
                        );
                        state.reveal_pending = false;
                    }
                }
                _ => {}
            }
        }
    }
}
