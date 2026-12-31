//! Reattach live views during transfer undo. A redundant view is retained only when two
//! panes already had the same shared document, preserving each pane's cursor independently.
use super::{CommandResult, Geometry, History, Labels, PaneId, Project, Step, labels, stale};
use crate::grid::windows::{
    editor::{Buffer, EditorWindow},
    vim_menu::tabs::TabTarget,
};

pub(super) struct Pin {
    pub(super) scope: u64,
    pane: PaneId,
    expected: Labels,
    destination: Labels,
}
impl Pin {
    pub(super) fn replay(&mut self, project: &mut Project) -> CommandResult<()> {
        let editor = project.editor_by_id_mut(self.pane).ok_or_else(stale)?;
        if labels(editor) != self.expected {
            return Err(stale());
        }
        editor.restore_tab_order(&self.destination, editor.buffer().id);
        std::mem::swap(&mut self.destination, &mut self.expected);
        Ok(())
    }
}

pub(super) struct Transfer {
    geometry: Geometry,
    source: PaneId,
    to: PaneId,
    buffer: u64,
    duplicate: Option<Box<Buffer>>,
}
impl Transfer {
    pub(super) fn scope(&self) -> u64 {
        self.geometry.expected.scope
    }
    pub(super) fn replay(&mut self, project: &mut Project) -> CommandResult<()> {
        let geometry = &mut self.geometry;
        let has = |labels: &Labels| labels.iter().any(|(id, _, _)| *id == self.buffer);
        for pane in [self.source, self.to] {
            if project.editor_by_id(pane).map(labels).as_ref()
                != geometry.expected.labels.get(&pane)
            {
                return Err(stale());
            }
        }
        let returning = geometry
            .destination
            .labels
            .get(&self.source)
            .is_some_and(has);
        let (from, to) = if returning {
            (self.to, self.source)
        } else {
            (self.source, self.to)
        };
        if self.duplicate.is_none() && !geometry.expected.labels.get(&from).is_some_and(has) {
            return Err(stale());
        }
        let store = geometry
            .destination
            .labels
            .get(&to)
            .is_none_or(|labels| !has(labels));
        let restore_empty = !geometry.expected.labels.contains_key(&to);
        let desired = geometry.destination.selected.clone();
        let order = geometry.destination.labels.clone();
        project.replay_layout(geometry, Some(self.buffer))?;
        let view = if let Some(view) = self.duplicate.take() {
            *view
        } else {
            let editor = project
                .editor_by_id_mut(from)
                .or_else(|| geometry.parked.get_mut(&from))
                .expect("validated source");
            let index = editor.buffer_index(self.buffer).expect("validated view");
            editor.take_buffer(index)
        };
        if store {
            self.duplicate = Some(Box::new(view));
        } else {
            let editor = project.editor_by_id_mut(to).expect("validated destination");
            editor.retain_buffer_view(view);
            if restore_empty {
                // The last label left a fresh unnamed placeholder in the retired editor.
                let placeholder = editor
                    .buffers()
                    .iter()
                    .position(|b| b.id != self.buffer)
                    .expect("placeholder");
                editor.take_buffer(placeholder);
            }
        }
        for pane in [self.source, self.to] {
            if let Some(editor) = project.editor_by_id_mut(pane) {
                editor.refresh_shared_documents();
                editor.restore_tab_order(&order[&pane], desired[&pane]);
            }
        }
        geometry.expected = project.layout_before();
        Ok(())
    }
}

impl History {
    pub(in crate::grid::workspace) fn pin_tab(
        &mut self,
        scope: u64,
        pane: PaneId,
        editor: &mut EditorWindow,
        id: u64,
        pinned: bool,
    ) {
        self.boundary();
        let destination = labels(editor);
        editor.set_tab_pinned(id, pinned);
        let expected = labels(editor);
        if destination != expected {
            self.push(
                Step::Pin(Pin {
                    scope,
                    pane,
                    expected,
                    destination,
                }),
                Some(scope),
            );
        }
    }
    pub(in crate::grid::workspace) fn move_tab(
        &mut self,
        project: &mut Project,
        tab: TabTarget,
        to: PaneId,
        now: f64,
    ) -> bool {
        self.boundary();
        let destination = project.begin_layout_close();
        let mut duplicate = None;
        let moved = project.transfer_tab(tab, to, now, &mut duplicate);
        let parked = project.retiring.take().unwrap_or_default();
        if moved {
            let expected = project.layout_before();
            self.push(
                Step::Transfer(Box::new(Transfer {
                    geometry: Geometry {
                        destination,
                        expected,
                        parked,
                    },
                    source: tab.pane,
                    to,
                    buffer: tab.buffer,
                    duplicate,
                })),
                Some(tab.scope),
            );
        }
        moved
    }
    /// Drop retired editors (including their terminal sessions) when a project closes.
    pub(in crate::grid::workspace) fn forget_project(&mut self, scope: Option<u64>) {
        self.boundary();
        self.drag = None;
        for steps in [&mut self.back, &mut self.forward] {
            steps.retain(|step| matches!(step, Step::Activities { .. }) || !step.on_project(scope));
        }
    }
    pub(in crate::grid::workspace) fn forget_all_projects(&mut self) {
        self.boundary();
        self.drag = None;
        for steps in [&mut self.back, &mut self.forward] {
            steps.retain(|step| matches!(step, Step::Activities { .. }));
        }
    }
}
