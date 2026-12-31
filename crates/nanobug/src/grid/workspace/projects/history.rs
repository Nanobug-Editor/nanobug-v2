//! Layout changes never copy document contents. Removed panes are parked only for
//! this step. Replaying topology uses the live editors, including hidden buffers.
use super::{EditorPage, EditorWindow, Focus, HashMap, PaneId, Project, Workspace, WorkspaceTabs};
use crate::grid::workspace::command_bus::HostRegistry;
use nanobug::commands::{CommandResult, Definition, Execution, Failure, Risk, TargetKind};
use std::{
    collections::HashSet,
    sync::Arc,
    time::{Duration, Instant},
};

mod tabs;
type Labels = Vec<(u64, u64, bool)>;
pub(in crate::grid::workspace) struct Layout {
    scope: u64,
    pages: Vec<EditorPage>,
    active: usize,
    previous: Option<usize>,
    labels: HashMap<PaneId, Labels>,
    selected: HashMap<PaneId, u64>,
}

impl Project {
    pub(in crate::grid::workspace) fn restore_divider_preview(
        &mut self,
        mut before: Layout,
    ) -> bool {
        if self.plugin_scope != before.scope || self.active_page != before.active {
            return false;
        }
        let old = before.pages.swap_remove(before.active);
        let page = &mut self.pages[self.active_page];
        if !Arc::ptr_eq(&page.identity, &old.identity) || page.splits.ids() != old.splits.ids() {
            return false;
        }
        page.splits = old.splits;
        page.terminal_rows = old.terminal_rows;
        self.sidebar = old.layout.sidebar;
        self.manager_height = old.layout.manager_height;
        true
    }
    pub(in crate::grid::workspace) fn begin_layout_close(&mut self) -> Layout {
        self.retiring = Some(HashMap::new());
        self.layout_before()
    }

    /// Focus can reveal a hidden pane or end zoom. Only these states need
    /// a snapshot, and record_layout skips unchanged layouts.
    pub(in crate::grid::workspace) fn layout_before_focus(&self) -> Option<Layout> {
        (self.hidden_pane.is_some() || self.editor_zoomed()).then(|| self.layout_before())
    }

    pub(in crate::grid::workspace) fn layout_before(&self) -> Layout {
        let mut pages = self.pages.clone();
        pages[self.active_page].layout = self.page_layout();
        Layout {
            scope: self.plugin_scope,
            pages,
            active: self.active_page,
            previous: self.previous_page,
            labels: self.editors().map(|(pane, e)| (pane, labels(e))).collect(),
            selected: self
                .editors()
                .map(|(pane, e)| (pane, e.buffer().id))
                .collect(),
        }
    }

    pub(super) fn retire_editor(&mut self, id: PaneId) {
        if let Some(editor) = self.inactive_editors.remove(&id)
            && let Some(retiring) = &mut self.retiring
        {
            retiring.insert(id, editor);
        }
    }

    /// Validate every participant first. A changed editor or an extra hidden label may
    /// never disappear because a recorded split once contained something else.
    fn replay_layout(&mut self, step: &mut Geometry, moving: Option<u64>) -> CommandResult<()> {
        let current = self.layout_before();
        let dest = &step.destination;
        if !current.same_shape(&step.expected) {
            return Err(stale());
        }
        let wanted = dest.labels.keys().copied().collect::<HashSet<_>>();
        let removing = current
            .labels
            .keys()
            .filter(|id| !wanted.contains(id))
            .copied()
            .collect::<Vec<_>>();
        let keep = self
            .editors()
            .filter(|(id, _)| wanted.contains(id))
            .flat_map(|(_, e)| e.buffers().iter().map(|b| b.vim.doc.buffer_number()))
            .collect::<HashSet<_>>();
        for id in &removing {
            let editor = self.editor_by_id(*id).ok_or_else(stale)?;
            if current.labels.get(id) != step.expected.labels.get(id)
                || editor.buffers().iter().any(|b| {
                    Some(b.id) != moving
                        && b.vim.doc.modified()
                        && !keep.contains(&b.vim.doc.buffer_number())
                })
            {
                return Err(Failure::unavailable("layout_dirty"));
            }
        }
        for id in wanted.iter().filter(|id| !current.labels.contains_key(id)) {
            let parked = step.parked.get(id).ok_or_else(stale)?;
            for buffer in parked.buffers() {
                let doc = &buffer.vim.doc;
                if keep.contains(&doc.buffer_number()) {
                    continue;
                }
                if doc.modified()
                    || self.editors().flat_map(|(_, e)| e.buffers()).any(|live| {
                        let other = &live.vim.doc;
                        other.buffer_number() == doc.buffer_number()
                            || doc.path.is_some() && other.path == doc.path
                    })
                    || self.detached_documents().any(|other| {
                        other.buffer_number() == doc.buffer_number()
                            || doc.path.is_some() && other.path == doc.path
                    })
                    || doc.path.is_some()
                        && doc.disk_baseline().is_some()
                        && !doc.recovery_draft().matches_disk().unwrap_or(false)
                {
                    return Err(stale());
                }
            }
        }
        let old = self.active_editor_id();
        let mut pages = dest.pages.clone();
        for page in &mut pages {
            if let Some(existing) = self
                .pages
                .iter()
                .find(|p| Arc::ptr_eq(&page.identity, &p.identity))
            {
                page.directory = existing.directory.clone();
            }
        }
        self.inactive_editors.extend(step.parked.drain());
        self.pages = pages;
        self.active_page = dest.active;
        self.previous_page = dest.previous;
        if self.active_editor_id() != old {
            self.install_editor(old);
        }
        for id in removing {
            step.parked
                .insert(id, self.inactive_editors.remove(&id).expect("checked pane"));
            self.arguments.forget_pane(id);
            self.result_lists.forget(id);
        }
        self.restore_page_layout();
        self.refresh_shared_documents();
        step.expected = self.layout_before();
        step.destination = current;
        Ok(())
    }
}

fn labels(editor: &EditorWindow) -> Labels {
    editor
        .buffers()
        .iter()
        .map(|b| (b.id, b.vim.doc.opening, b.pinned()))
        .collect()
}

fn stale() -> Failure {
    Failure::unavailable("stale_layout")
}

impl Layout {
    fn same_shape(&self, other: &Self) -> bool {
        self.scope == other.scope
            && self.pages.len() == other.pages.len()
            && self.pages.iter().zip(&other.pages).all(|(a, b)| {
                let mut x = a.layout;
                x.focus = b.layout.focus;
                x.previous_focus = b.layout.previous_focus;
                Arc::ptr_eq(&a.identity, &b.identity)
                    && a.splits.same_geometry(&b.splits)
                    && x == b.layout
                    && a.editor_zoomed == b.editor_zoomed
                    && a.preview == b.preview
                    && a.terminal_panel == b.terminal_panel
            })
    }
}

struct Geometry {
    destination: Layout,
    expected: Layout,
    parked: HashMap<PaneId, EditorWindow>,
}
enum Step {
    Pin(tabs::Pin),
    Transfer(Box<tabs::Transfer>),
    Activities {
        expected: Vec<String>,
        destination: Vec<String>,
    },
    Geometry(Box<Geometry>),
    Projects {
        expected: Vec<u64>,
        destination: Vec<u64>,
    },
}

impl Step {
    fn on_project(&self, project: Option<u64>) -> bool {
        match self {
            Self::Geometry(change) => Some(change.destination.scope) == project,
            Self::Pin(change) => Some(change.scope) == project,
            Self::Transfer(change) => Some(change.scope()) == project,
            Self::Projects { .. } | Self::Activities { .. } => true,
        }
    }

    fn replay(&mut self, ws: &mut Workspace) -> CommandResult<()> {
        match self {
            Self::Geometry(step) => ws.projects.active_mut().replay_layout(step, None),
            Self::Pin(step) => step.replay(ws.projects.active_mut()),
            Self::Transfer(step) => step.replay(ws.projects.active_mut()),
            Self::Activities {
                expected,
                destination,
            } => {
                ws.activity.replay_order(expected, destination)?;
                std::mem::swap(expected, destination);
                Ok(())
            }
            Self::Projects {
                expected,
                destination,
            } => {
                if ws.projects.tab_order() != *expected {
                    return Err(stale());
                }
                let current = expected[ws.projects.selected];
                ws.projects
                    .tabs
                    .sort_by_key(|t| destination.iter().position(|id| *id == t.identity));
                ws.projects.selected = destination
                    .iter()
                    .position(|id| *id == current)
                    .expect("same set");
                ws.projects.revision += 1;
                std::mem::swap(expected, destination);
                Ok(())
            }
        }
    }
}

impl WorkspaceTabs {
    fn tab_order(&self) -> Vec<u64> {
        self.tabs.iter().map(|t| t.identity).collect()
    }
}

#[derive(Default)]
pub(in crate::grid::workspace) struct History {
    pub(in crate::grid::workspace) drag: Option<Layout>,
    back: Vec<Step>,
    forward: Vec<Step>,
    resizing: Option<(u64, PaneId, Focus, bool, Instant)>,
}

impl History {
    pub(in crate::grid::workspace) fn record_activity(
        &mut self,
        destination: Vec<String>,
        expected: &[String],
    ) {
        self.boundary();
        if destination != expected {
            self.push(
                Step::Activities {
                    destination,
                    expected: expected.to_vec(),
                },
                None,
            );
        }
    }
    pub(in crate::grid::workspace) fn boundary(&mut self) {
        self.resizing = None;
    }
    fn push(&mut self, step: Step, scope: Option<u64>) {
        self.forward.retain(|s| !s.on_project(scope));
        self.back.push(step);
        if self.back.len() > 80 {
            self.back.remove(0);
        }
    }
    fn index(&self, redo: bool, scope: Option<u64>) -> CommandResult<usize> {
        let steps = if redo { &self.forward } else { &self.back };
        steps
            .iter()
            .rposition(|step| step.on_project(scope))
            .ok_or_else(|| Failure::unavailable("empty_history"))
    }
}

impl Workspace {
    pub(in crate::grid::workspace) fn record_layout(
        &mut self,
        before: Layout,
        resize: Option<bool>,
    ) {
        let Some(p) = self
            .projects
            .active_project_mut()
            .filter(|p| p.plugin_scope == before.scope)
        else {
            return;
        };
        let parked = p.retiring.take().unwrap_or_default();
        let after = p.layout_before();
        let h = &mut self.layout_history;
        let last = h.resizing.take();
        if before.same_shape(&after) {
            return;
        }
        let scope = before.scope;
        if let Some(axis) = resize {
            let pane = p.active_editor_id();
            h.resizing = Some((scope, pane, p.focus, axis, Instant::now()));
            if let Some((s, id, focus, a, time)) = last
                && (s, id, focus, a) == (scope, pane, p.focus, axis)
                && time.elapsed() < Duration::from_millis(850)
                && let Some(Step::Geometry(previous)) = h.back.last_mut()
                && before.same_shape(&previous.expected)
            {
                previous.expected = after;
                if previous.destination.same_shape(&previous.expected) {
                    h.back.pop();
                }
                return;
            }
        }
        h.push(
            Step::Geometry(Box::new(Geometry {
                destination: before,
                expected: after,
                parked,
            })),
            Some(scope),
        );
    }

    pub(in crate::grid::workspace) fn move_project_tab(&mut self, index: usize) {
        let destination = self.projects.tab_order();
        self.projects.move_selected(index);
        self.layout_history.push(
            Step::Projects {
                destination,
                expected: self.projects.tab_order(),
            },
            None,
        );
    }

    fn layout_step(&self, redo: bool) -> CommandResult<usize> {
        if self.modal_open()
            || self.pane_resize.is_some()
            || self.close_receipt.is_some()
            || self.plugins.owns_input()
        {
            return Err(Failure::unavailable("inactive_focus"));
        }
        self.layout_history
            .index(redo, self.projects.active_project().map(|p| p.plugin_scope))
    }

    fn replay_layout(&mut self, redo: bool) -> CommandResult<()> {
        let index = self.layout_step(redo)?;
        self.layout_history.boundary();
        let mut step = if redo {
            &mut self.layout_history.forward
        } else {
            &mut self.layout_history.back
        }
        .remove(index);
        if let Err(error) = step.replay(self) {
            if redo {
                &mut self.layout_history.forward
            } else {
                &mut self.layout_history.back
            }
            .insert(index, step);
            return Err(error);
        }
        if redo {
            &mut self.layout_history.back
        } else {
            &mut self.layout_history.forward
        }
        .push(step);
        Ok(())
    }
}

pub(in crate::grid::workspace) fn register_commands(
    registry: &mut HostRegistry,
) -> CommandResult<()> {
    for (id, name) in [
        ("workspace.undo_layout", "project_command.undo_layout"),
        ("workspace.redo_layout", "project_command.redo_layout"),
    ] {
        registry.register_named::<serde_json::Value, ()>(
            id,
            Definition::new(name, TargetKind::Global)
                .permission(id)
                .risk(Risk::Low),
            |ws, req, _| ws.layout_step(req.id == "workspace.redo_layout").map(drop),
            |ws, ui, req, _| {
                let result = ws.replay_layout(req.id == "workspace.redo_layout");
                if result.is_ok() {
                    ws.last_cursor_space = None;
                    ws.dismiss_sequence_hint(ui.cx);
                    ws.sync(ui.window, ui.cx);
                }
                Execution::ready(result)
            },
        )?;
    }
    Ok(())
}
