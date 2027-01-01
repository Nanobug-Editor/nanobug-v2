//! Stable list selections are host-owned; ordinary cursor movement never sends the whole set.
use super::*;
use serde::{Deserialize, Serialize};

/// Contiguous selections checkpoint two stable endpoints instead of thousands of repeated IDs.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Checkpoint {
    anchor: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    ids: Vec<String>,
    range: Option<[String; 2]>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    fixed: bool,
}

/// A modifier-clicked set can retain just one member after a toggle or a row refresh.
#[derive(Default, PartialEq, Eq)]
enum SelectionMode {
    #[default]
    Caret,
    Visual,
    Fixed,
}

/// Stable IDs own the set; indices only accelerate changes at the edges of a live range.
#[derive(Default)]
pub(super) struct Selection {
    pub(super) ids: BTreeSet<String>,
    anchor: Option<String>,
    mode: SelectionMode,
    range: Option<(usize, usize)>,
    revision: Option<u64>,
}

fn enabled(rows: &nanobug_plugin_sdk::panel::Rows, state: &PaneState, id: &str) -> bool {
    state
        .row_indices
        .get(id)
        .and_then(|&i| rows.get(i))
        .is_some_and(|row| !row.disabled)
}

impl Selection {
    fn single(&mut self, id: &str) {
        self.mode = SelectionMode::Caret;
        self.ids.clear();
        self.ids.insert(id.into());
        self.anchor = Some(id.into());
        self.range = None;
    }
    fn extend(
        &mut self,
        id: &str,
        rows: &nanobug_plugin_sdk::panel::Rows,
        indices: &HashMap<String, usize>,
    ) {
        let Some(&end) = indices.get(id) else { return };
        let start = self
            .anchor
            .as_ref()
            .and_then(|id| indices.get(id))
            .copied()
            .unwrap_or(end);
        if self
            .anchor
            .as_ref()
            .is_none_or(|id| !indices.contains_key(id))
        {
            self.anchor = Some(id.into());
        }
        let range = (start.min(end), start.max(end));
        if let Some((first, last)) = self.range {
            for index in first..range.0.min(last.saturating_add(1)) {
                if let Some(row) = rows.get(index) {
                    self.ids.remove(&row.id);
                }
            }
            for index in range.1.saturating_add(1).max(first)..=last {
                if let Some(row) = rows.get(index) {
                    self.ids.remove(&row.id);
                }
            }
            for index in range.0..first.min(range.1.saturating_add(1)) {
                if let Some(row) = rows.get(index).filter(|row| !row.disabled) {
                    self.ids.insert(row.id.clone());
                }
            }
            for index in last.saturating_add(1).max(range.0)..=range.1 {
                if let Some(row) = rows.get(index).filter(|row| !row.disabled) {
                    self.ids.insert(row.id.clone());
                }
            }
        } else {
            self.ids = rows
                .iter()
                .skip(range.0)
                .take(range.1 - range.0 + 1)
                .filter(|row| !row.disabled)
                .map(|row| row.id.clone())
                .collect();
        }
        self.range = Some(range);
    }
}

impl NativePanel {
    pub(in crate::grid) fn has_selection_group(&self) -> bool {
        self.frame.selection_groups.contains_key(&self.focus)
    }

    pub(in crate::grid) fn marked(&self) -> bool {
        self.frame
            .selection_groups
            .get(&self.focus)
            .and_then(|group| self.selections.get(group))
            .is_some_and(|selection| {
                selection.mode == SelectionMode::Visual || selection.ids.len() > 1
            })
    }

    pub(in crate::grid) fn set_visual_selection(&mut self, visual: bool) {
        let Some(group) = self.frame.selection_groups.get(&self.focus) else {
            return;
        };
        let selected = self
            .panes
            .get(&self.focus)
            .and_then(|state| state.selected.as_ref());
        let selection = self.selections.entry(group.clone()).or_default();
        if let Some(id) = selected {
            selection.single(id);
        }
        selection.mode = if visual {
            SelectionMode::Visual
        } else {
            SelectionMode::Caret
        };
    }

    pub(in crate::grid) fn select_list(&mut self, step: ListStep<'_>, now: f64) -> Vec<Effect> {
        self.list_press = None;
        let focus = self.focus.clone();
        let before = self
            .panes
            .get(&focus)
            .and_then(|state| state.selected.clone());
        let effects = self.step_list(step, now);
        let after = self
            .panes
            .get(&focus)
            .and_then(|state| state.selected.clone());
        if after != before
            && let Some(after) = after
        {
            self.select_member(&focus, &after, false, None);
        }
        effects
    }

    /// A live V range follows the caret. Modifier-clicked sets stay put when scrolling.
    pub(super) fn follow_list_caret(&mut self, index: usize) {
        let pane = &self.frame.panes[index].id;
        let Some(group) = self.frame.selection_groups.get(pane) else {
            return;
        };
        if pane != &self.focus && self.frame.selection_groups.get(&self.focus) == Some(group) {
            return;
        }
        if self
            .selections
            .get(group)
            .is_some_and(|selection| selection.mode != SelectionMode::Fixed)
            && let Some(id) = self.panes[pane].selected.clone()
        {
            self.select_member(&pane.clone(), &id, false, None);
        }
    }

    /// Modifier clicks update one shared group while double click retains its original activation.
    pub(in crate::grid) fn press_select(
        &mut self,
        position: Point<Pixels>,
        clicks: usize,
        modifiers: gpui::Modifiers,
        metrics: Metrics,
        spacing: &TextSpacing,
        now: f64,
    ) -> Vec<Effect> {
        let (x, y) = metrics.cell(position);
        let target = (!self.menu_open())
            .then(|| self.pane_at(x, y))
            .flatten()
            .and_then(|pane| {
                self.list_row_at(&pane, position, metrics)
                    .map(|id| (pane, id))
            });
        if let Some((pane, id)) = target {
            self.select_member(&pane, &id, modifiers.control, Some(modifiers.shift));
        }
        self.press(position, clicks, metrics, spacing, now)
    }

    /// Shift/V range edits touch only changed range edges after the first extension.
    pub(super) fn select_member(
        &mut self,
        pane: &str,
        id: &str,
        toggle: bool,
        shift: Option<bool>,
    ) {
        let Some(group) = self.frame.selection_groups.get(pane) else {
            return;
        };
        let Some(Content::List { rows, .. }) = self
            .frame
            .panes
            .iter()
            .find(|pane| &pane.id == group)
            .map(|pane| &pane.content)
        else {
            return;
        };
        let Some(baseline) = self.panes.get(group) else {
            return;
        };
        if !enabled(rows, baseline, id) {
            return;
        }
        let selection = self.selections.entry(group.clone()).or_insert_with(|| {
            let mut selection = Selection::default();
            if let Some(id) = baseline
                .selected
                .as_ref()
                .filter(|id| enabled(rows, baseline, id))
            {
                selection.single(id);
            }
            selection
        });
        let visual = selection.mode == SelectionMode::Visual;
        if shift.unwrap_or(visual) {
            if !visual {
                selection.mode = SelectionMode::Fixed;
            }
            selection.extend(id, rows, &baseline.row_indices);
        } else if toggle {
            selection.mode = SelectionMode::Fixed;
            selection.range = None;
            if !selection.ids.remove(id) {
                selection.ids.insert(id.into());
            }
            selection.anchor = Some(id.into());
        } else {
            selection.single(id);
        }
    }

    /// Right-clicking a set member retains the set; a different row becomes the single target.
    pub(super) fn context_select_member(&mut self, pane: &str, id: &str) {
        let keep = self
            .frame
            .selection_groups
            .get(pane)
            .and_then(|group| self.selections.get(group))
            .is_some_and(|selection| selection.ids.contains(id));
        if !keep {
            self.select_member(pane, id, false, Some(false));
        }
    }

    /// Only menu invocations serialize the set, in current baseline order rather than OID order.
    pub(super) fn attach_selection(&self, argument: &mut Value) {
        let Some(group) = self.frame.selection_groups.get(&self.focus) else {
            return;
        };
        let Some(baseline) = self.panes.get(group) else {
            return;
        };
        let Some(Content::List { rows, .. }) = self
            .frame
            .panes
            .iter()
            .find(|pane| &pane.id == group)
            .map(|pane| &pane.content)
        else {
            return;
        };
        let mut members: Vec<_> = self
            .selections
            .get(group)
            .into_iter()
            .flat_map(|selection| selection.ids.iter())
            .filter_map(|id| baseline.row_indices.get(id).map(|index| (*index, id)))
            .collect();
        if !self.selections.contains_key(group)
            && let Some(id) = self
                .panes
                .get(&self.focus)
                .and_then(|pane| pane.selected.as_ref())
            && let Some(index) = baseline.row_indices.get(id)
        {
            members.push((*index, id));
        }
        members.retain(|(index, _)| rows.get(*index).is_some_and(|row| !row.disabled));
        members.sort_unstable_by_key(|(index, _)| *index);
        argument["selected_ids"] = json!(members.into_iter().map(|(_, id)| id).collect::<Vec<_>>());
    }

    /// New row data prunes missing identities once; ordinary focus and paint updates do no scan.
    pub(super) fn reconcile_selections(&mut self) {
        self.selections.retain(|group, _| {
            self.frame
                .selection_groups
                .values()
                .any(|baseline| baseline == group)
        });
        for (group, selection) in &mut self.selections {
            let Some(state) = self.panes.get(group) else {
                continue;
            };
            if selection.revision.is_some() && selection.revision == state.row_revision {
                continue;
            }
            selection.revision = state.row_revision;
            selection.range = None;
            let Some(Content::List { rows, .. }) = self
                .frame
                .panes
                .iter()
                .find(|pane| &pane.id == group)
                .map(|pane| &pane.content)
            else {
                continue;
            };
            selection.ids.retain(|id| enabled(rows, state, id));
            if selection
                .anchor
                .as_ref()
                .is_some_and(|id| !enabled(rows, state, id))
            {
                selection.anchor = state.selected.clone().filter(|id| enabled(rows, state, id));
                if selection.mode == SelectionMode::Visual {
                    selection.mode = SelectionMode::Fixed;
                }
            }
        }
    }

    pub(super) fn selection_snapshots(&self) -> BTreeMap<String, Checkpoint> {
        self.selections
            .iter()
            .map(|(group, selection)| {
                let range = selection.range.and_then(|(first, last)| {
                    let pane = self.frame.panes.iter().find(|pane| &pane.id == group)?;
                    let Content::List { rows, .. } = &pane.content else {
                        return None;
                    };
                    Some([rows.get(first)?.id.clone(), rows.get(last)?.id.clone()])
                });
                let ids = if range.is_some() {
                    vec![]
                } else {
                    selection.ids.iter().cloned().collect()
                };
                let saved = Checkpoint {
                    anchor: selection.anchor.clone(),
                    ids,
                    range,
                    fixed: selection.mode == SelectionMode::Fixed,
                };
                (group.clone(), saved)
            })
            .collect()
    }

    pub(super) fn restore_selections(&mut self, saved: BTreeMap<String, Checkpoint>) {
        for (group, saved) in saved {
            let Some(Content::List { rows, .. }) = self
                .frame
                .panes
                .iter()
                .find(|pane| pane.id == group)
                .map(|pane| &pane.content)
            else {
                continue;
            };
            let Some(state) = self.panes.get(&group) else {
                continue;
            };
            let mut selection = Selection::default();
            // Also retain ranges and sets from old checkpoints, which have no mode bit.
            if saved.fixed
                || saved.range.is_some()
                || saved.ids.len() != 1
                || saved.ids.first() != saved.anchor.as_ref()
            {
                selection.mode = SelectionMode::Fixed;
            }
            if let Some([first, last]) = saved.range {
                if state.row_indices.contains_key(&first) && state.row_indices.contains_key(&last) {
                    selection.anchor = Some(first);
                    selection.extend(&last, rows, &state.row_indices);
                }
            } else {
                selection.ids = saved
                    .ids
                    .into_iter()
                    .filter(|id| enabled(rows, state, id))
                    .collect();
            }
            selection.anchor = saved.anchor.filter(|id| enabled(rows, state, id));
            selection.revision = state.row_revision;
            self.selections.insert(group, selection);
        }
    }

    /// One clipped row hit implementation is shared by modified clicks and context menus.
    pub(super) fn list_row_at(
        &self,
        id: &str,
        position: Point<Pixels>,
        metrics: Metrics,
    ) -> Option<String> {
        let (x, y) = metrics.cell(position);
        let body = self.body_area(id).filter(|body| body.contains(x, y))?;
        let pane = self.frame.panes.iter().find(|pane| pane.id == id)?;
        let Content::List { rows, .. } = &pane.content else {
            return None;
        };
        let state = self.panes.get(id)?;
        let rows = state.visible_rows(rows);
        let index = if let Some(tree) = &state.tree {
            tree.hit(
                body.pixels(metrics),
                position,
                metrics.lh,
                state.scroll.y().position(),
            )
            .map(|hit| hit.id)
        } else {
            GridList::scrolled(rows.len(), body.h, state.scroll.y().position())
                .hit(f32::from(position.y - body.pixels(metrics).origin.y) / metrics.lh)
        }?;
        rows.get(index)
            .filter(|row| !row.disabled)
            .map(|row| row.id.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn fixture(count: usize) -> Panel {
        serde_json::from_value(json!({"id":"selection","focus":"history",
            "layout":{"type":"pane","id":"history"},"selection_groups":{"history":"history"},
            "panes":[{"id":"history","title":"History","content":{"type":"list","selected":"0",
            "rows":(0..count).map(|i|json!({"id":i.to_string(),"text":format!("commit {i}")})).collect::<Vec<_>>()}}]})).unwrap()
    }

    #[test]
    fn visual_edges_and_restored_selections_never_include_disabled_rows() {
        let mut frame = serde_json::to_value(fixture(6)).unwrap();
        frame["panes"][0]["content"]["rows"][2]["disabled"] = json!(true);
        let panel = |frame: &Value| serde_json::from_value::<Panel>(frame.clone()).unwrap();
        let mut native = NativePanel::new(&panel(&frame), 1, "");
        native.layout(Rect {
            x: 0,
            y: 0,
            w: 40,
            h: 12,
        });
        let spacing = TextSpacing::new(
            std::sync::Arc::new(gpui::NoopTextSystem::new()),
            gpui::FontId(0),
            16.,
            9.,
        );
        let ids = |native: &NativePanel| {
            let mut args = json!({});
            native.attach_selection(&mut args);
            args["selected_ids"].take()
        };
        for token in ["V", "j", "j", "j"] {
            native.key(
                &Keystroke::parse(token).unwrap(),
                &spacing,
                Path::new("."),
                0.,
            );
        }
        assert_eq!(ids(&native), json!(["0", "1", "3"]));
        native.select_member("history", "4", true, Some(false));
        let saved = native.selection_snapshots();
        frame["panes"][0]["content"]["rows"][3]["disabled"] = json!(true);
        frame["revision"] = json!(2);
        native.sync(&panel(&frame), 1, "");
        assert_eq!(ids(&native), json!(["0", "1", "4"]));
        native.restore_selections(saved);
        assert_eq!(ids(&native), json!(["0", "1", "4"]));
    }

    #[test]
    fn modified_selection_retains_members_and_prunes_stale_anchor() {
        let frame = fixture(8);
        let mut panel = NativePanel::new(&frame, 1, "");
        panel.select_member("history", "2", true, Some(false));
        assert_eq!(
            panel.selections["history"].ids,
            BTreeSet::from(["0".into(), "2".into()])
        );
        panel.context_select_member("history", "0");
        assert_eq!(panel.selections["history"].ids.len(), 2);
        panel.select_member("history", "5", false, Some(true));
        assert_eq!(
            panel.selections["history"].ids,
            BTreeSet::from(["2".into(), "3".into(), "4".into(), "5".into()])
        );
        panel.select_member("history", "1", false, Some(true));
        assert_eq!(
            panel.selections["history"].ids,
            BTreeSet::from(["1".into(), "2".into()])
        );
        let saved = panel.navigation_snapshot();
        let mut restored = NativePanel::new(&frame, 1, "");
        restored.restore_navigation(saved);
        assert_eq!(
            restored.selections["history"].ids,
            panel.selections["history"].ids
        );
        panel.context_select_member("history", "7");
        assert_eq!(
            panel.selections["history"].ids,
            BTreeSet::from(["7".into()])
        );
        let state = panel.panes.get_mut("history").unwrap();
        state.row_indices.remove("7");
        state.row_revision = Some(2);
        panel.reconcile_selections();
        assert!(panel.selections["history"].ids.is_empty());
        assert!(!panel.marked());
    }

    #[test]
    fn pointer_modifiers_use_same_selection_as_keyboard_menu() {
        let mut frame = fixture(8);
        frame.metadata_actions.push("menu".into());
        frame.panes[0]
            .bindings
            .push(serde_json::from_value(json!({"key":"ContextMenu","action":"menu"})).unwrap());
        let mut panel = NativePanel::new(&frame, 1, "");
        panel.layout(Rect {
            x: 0,
            y: 0,
            w: 40,
            h: 14,
        });
        let spacing = TextSpacing::new(
            std::sync::Arc::new(gpui::NoopTextSystem::new()),
            gpui::FontId(0),
            16.,
            9.,
        );
        let metrics = Metrics {
            cw: 9.,
            lh: 22.,
            font_size: 16.,
            origin: gpui::point(gpui::px(0.), gpui::px(0.)),
        };
        panel.advance(&spacing, ScrollInput::Advance, ScrollInput::Advance, 0.);
        let body = panel.body_area("history").unwrap();
        let point = |index: f32| metrics.at(body.x as f32 + 3.5, body.y as f32 + index + 0.5);
        panel.press_select(
            point(0.),
            1,
            gpui::Modifiers::default(),
            metrics,
            &spacing,
            0.,
        );
        panel.press_select(
            point(2.),
            1,
            gpui::Modifiers {
                control: true,
                ..Default::default()
            },
            metrics,
            &spacing,
            0.,
        );
        assert_eq!(
            panel.selections["history"].ids,
            BTreeSet::from(["0".into(), "2".into()])
        );
        let effect = panel.context_request(point(0.), metrics).remove(0);
        let Effect::Action { argument, .. } = effect else {
            panic!()
        };
        assert_eq!(argument["selected_ids"], json!(["0", "2"]));
        panel.press_select(
            point(4.),
            1,
            gpui::Modifiers {
                shift: true,
                ..Default::default()
            },
            metrics,
            &spacing,
            0.,
        );
        assert_eq!(
            panel.selections["history"].ids,
            BTreeSet::from(["2".into(), "3".into(), "4".into()])
        );
        let effect = panel.context_request(point(7.), metrics).remove(0);
        let Effect::Action { argument, .. } = effect else {
            panic!()
        };
        assert_eq!(argument["selected_ids"], json!(["7"]));
    }

    #[test]
    fn large_visual_range_updates_edges_and_checkpoints_compactly() {
        let frame = fixture(100_000);
        let mut panel = NativePanel::new(&frame, 1, "");
        panel.select_member("history", "99000", false, Some(true));
        let started = std::time::Instant::now();
        for i in 0..2000 {
            panel.select_member(
                "history",
                if i % 2 == 0 { "98999" } else { "99000" },
                false,
                Some(true),
            );
        }
        let elapsed = started.elapsed();
        assert_eq!(panel.selections["history"].ids.len(), 99001);
        let encoded = serde_json::to_vec(&panel.navigation_snapshot()).unwrap();
        assert!(
            encoded.len() < 4096,
            "range checkpoint must not serialize 100k IDs each frame"
        );
        assert!(
            elapsed < std::time::Duration::from_secs(1),
            "range edges took {elapsed:?}"
        );
        eprintln!("100k history / 2000 range-edge moves: {elapsed:?}");
    }
    #[test]
    fn visual_selection_reverses_and_escape_clears_before_leaving() {
        let frame:Panel=serde_json::from_value(json!({"id":"selection","focus":"history",
            "layout":{"type":"pane","id":"history"},"selection_groups":{"history":"history"},
            "metadata_actions":["menu"],"on_escape":"back",
            "panes":[{"id":"history","title":"History","bindings":[
                {"key":"m","action":"menu"},{"key":"ContextMenu","action":"menu"}],
                "content":{"type":"list","selected":"a","rows":[{"id":"a","text":"A"},{"id":"b","text":"B"},{"id":"c","text":"C"}]}}]})).unwrap();
        let spacing = TextSpacing::new(
            std::sync::Arc::new(gpui::NoopTextSystem::new()),
            gpui::FontId(0),
            16.,
            9.,
        );
        let mut panel = NativePanel::new(&frame, 1, "");
        panel.layout(Rect {
            x: 0,
            y: 0,
            w: 40,
            h: 12,
        });
        for token in ["V", "j", "j", "k"] {
            panel.key(
                &Keystroke::parse(token).unwrap(),
                &spacing,
                Path::new("."),
                0.,
            );
        }
        let effects = panel.key(
            &Keystroke::parse("m").unwrap(),
            &spacing,
            Path::new("."),
            0.,
        );
        let Effect::Action { argument, .. } = &effects[0] else {
            panic!()
        };
        assert_eq!(argument["selected_ids"], json!(["a", "b"]));
        assert!(
            panel
                .key(
                    &Keystroke::parse("escape").unwrap(),
                    &spacing,
                    Path::new("."),
                    0.
                )
                .is_empty()
        );
        let effects = panel.key(
            &Keystroke::parse("escape").unwrap(),
            &spacing,
            Path::new("."),
            0.,
        );
        assert!(matches!(&effects[0],Effect::Action{action,..} if action=="back"));
    }
}
