//! Typed navigation shared by native pane input and host commands. Only the pane owns scroll and focus.
use super::*;

#[derive(Clone, Copy)]
pub(in crate::grid) enum ListStep<'a> {
    Row(&'a str),
    Relative(isize),
    Edge(bool),
    Page(bool),
    Branch(bool),
    Activate,
}

impl NativePanel {
    /// Stable row identity without building a callback payload or enumerating a selection.
    pub(in crate::grid) fn focused_list_row(&self) -> Option<&str> {
        self.panes.get(&self.focus)?.selected.as_deref()
    }

    pub(in crate::grid) fn has_list_row(&self, pane: &str, id: &str) -> bool {
        self.frame
            .panes
            .iter()
            .find(|p| p.id == pane)
            .is_some_and(|pane| {
                let Content::List { rows, .. } = &pane.content else {
                    return false;
                };
                self.panes.get(&pane.id).is_some_and(|s| {
                    s.row_indices
                        .get(id)
                        .and_then(|&index| s.visible_rows(rows).get(index))
                        .is_some_and(|row| row.id == id && !row.disabled)
                })
            })
    }

    pub(in crate::grid) fn selection_context(&self) -> Value {
        self.callback_argument(Value::Null, false)
    }

    pub(in crate::grid) fn step_list(&mut self, step: ListStep<'_>, now: f64) -> Vec<Effect> {
        let Some(pane) = self.frame.panes.iter().find(|p| p.id == self.focus) else {
            return vec![];
        };
        let Content::List {
            rows,
            on_select,
            on_activate,
            ..
        } = &pane.content
        else {
            return vec![];
        };
        let body = self.body_area(&self.focus).unwrap_or_default();
        let state = self.panes.get_mut(&pane.id).unwrap();
        let rows = state.visible_rows(rows);
        if rows.is_empty() {
            return vec![];
        }
        let selected = state.selected_index(rows).unwrap_or(0);
        let (index, down) = match step {
            ListStep::Activate => (selected, false),
            ListStep::Branch(right) => {
                let Some(tree) = &state.tree else {
                    return vec![];
                };
                let target = match (right, rows.get(selected).and_then(|row| row.expanded)) {
                    (true, Some(false)) | (false, Some(true)) => Some(selected),
                    (true, _) => None,
                    _ => tree.parent(selected),
                };
                let Some(target) = target.filter(|i| {
                    rows.get(*i)
                        .is_some_and(|r| r.expanded.is_some() && !r.disabled)
                }) else {
                    return vec![];
                };
                (target, false)
            }
            ListStep::Row(id) => {
                let Some(index) = rows.iter().position(|r| r.id == id && !r.disabled) else {
                    return vec![];
                };
                (index, false)
            }
            _ => {
                let delta = match step {
                    ListStep::Page(down) => (if down { 1 } else { -1 }) * body.h.max(1) as isize,
                    ListStep::Relative(delta) => delta,
                    ListStep::Edge(last) => {
                        if last {
                            rows.len() as isize
                        } else {
                            -(selected as isize)
                        }
                    }
                    _ => unreachable!(),
                };
                let index = if let Some(tree) = &state.tree {
                    let Some(index) = tree.offset(selected, delta) else {
                        return vec![];
                    };
                    index.min(rows.len() - 1)
                } else {
                    selected.saturating_add_signed(delta).min(rows.len() - 1)
                };
                (index, delta > 0)
            }
        };
        let activate = matches!(step, ListStep::Activate | ListStep::Branch(_));
        if activate && rows.get(index).is_none_or(|r| r.disabled) {
            return vec![];
        }
        if !matches!(step, ListStep::Activate) {
            state.selected = rows.get(index).map(|r| r.id.clone());
            GridList::follow(&mut state.scroll, rows.len(), body.h, index, now);
        }
        let id = pane.id.clone();
        let mut effects = on_select
            .iter()
            .filter(|_| !activate || index != selected)
            .chain(on_activate.iter().filter(|_| activate))
            .map(|action| Effect::Action {
                pane: id.clone(),
                action: action.clone(),
                argument: self.argument(action, Value::Null),
            })
            .collect::<Vec<_>>();
        if down && let Some(effect) = self.reach_end(&id, now) {
            effects.push(effect);
        }
        effects
    }

    pub(in crate::grid) fn step_menu(
        &mut self,
        step: ListStep<'_>,
        spacing: &TextSpacing,
        now: f64,
    ) {
        if self.context_open() {
            let viewport = self.context_viewport();
            let menu = self.context_menu.as_mut().unwrap();
            let delta = match step {
                ListStep::Relative(delta) => delta,
                ListStep::Edge(end) => {
                    if end {
                        isize::MAX
                    } else {
                        isize::MIN
                    }
                }
                ListStep::Page(end) => {
                    menu.area(viewport, spacing)
                        .map_or(1, |area| area.h.saturating_sub(2)) as isize
                        * if end { 1 } else { -1 }
                }
                _ => return,
            };
            menu.move_selection(delta);
            menu.advance(ScrollInput::Reveal, viewport, spacing, now);
            return;
        }
        let Some(menu) = &self.frame.menu else {
            return;
        };
        let last = menu.items.len().saturating_sub(1);
        self.menu_selected = match step {
            ListStep::Relative(delta) => self.menu_selected.saturating_add_signed(delta).min(last),
            ListStep::Edge(end) => {
                if end {
                    last
                } else {
                    0
                }
            }
            _ => return,
        };
        let area = self.menu_area();
        GridList::follow(
            &mut self.menu_scroll,
            menu.items.len(),
            area.h.saturating_sub(2),
            self.menu_selected,
            now,
        );
    }

    pub(in crate::grid) fn selected_menu_action(&self) -> Option<&str> {
        if self.context_open() {
            let item = self.context_menu.as_ref()?.selected()?;
            let nanobug_plugin_sdk::panel::MenuKind::Action { action, .. } = &item.kind else {
                return None;
            };
            return item.enabled.then_some(action);
        }
        self.frame
            .menu
            .as_ref()?
            .items
            .get(self.menu_selected)
            .filter(|item| !item.disabled)
            .map(|item| item.action.as_str())
    }

    pub(in crate::grid) fn move_difference(
        &mut self,
        next: bool,
        spacing: &TextSpacing,
        now: f64,
    ) -> bool {
        let Some(pane) = self.frame.panes.iter().find(|p| p.id == self.focus) else {
            return false;
        };
        let Content::Text { document } = &pane.content else {
            return false;
        };
        let Some(editor) = self.panes.get_mut(&pane.id).and_then(|p| p.editor.as_mut()) else {
            return false;
        };
        let row = editor.vim().doc.location(editor.vim().doc.cursor).0;
        let starts = super::input::difference_starts(&document.presentation.marks);
        let destination = if next {
            starts.into_iter().find(|line| *line > row)
        } else {
            starts.into_iter().rev().find(|line| *line < row)
        };
        if let Some(line) = destination
            && let Some(offset) = editor.vim().doc.starts.get(line).copied()
        {
            editor.jump_to(offset);
        }
        self.advance(spacing, ScrollInput::Reveal, ScrollInput::Reveal, now);
        true
    }

    pub(in crate::grid) fn resize_native(
        &mut self,
        delta: isize,
        spacing: &TextSpacing,
        now: f64,
    ) -> bool {
        let changed = self.resize_columns(delta);
        if changed {
            self.advance(spacing, ScrollInput::Advance, ScrollInput::Reveal, now);
        }
        changed
    }
}
