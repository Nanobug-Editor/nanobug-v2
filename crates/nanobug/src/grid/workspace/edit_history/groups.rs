//! Retain version-bound undo and redo groups per project, independently of current focus.
use super::super::file_history::RestoreGuard;
use super::{UNDO_GROUP, Workspace};
use crate::grid::windows::editor::EditReceipt;
use gpui::{Context, Window};
use nanobug::commands::{
    Alias, CommandResult, Definition, Execution, Failure, History, HistoryId, Invocation,
    Parameter, Risk, TargetKind, Type, Ui,
};
use nanobug::document::EditGroup;
use serde::{Deserialize, Serialize};
use serde_json::json;

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(in crate::grid::workspace) enum Kind {
    Latest,
    Batch,
    Plugin,
    Restore,
    Invocation,
}

#[derive(Serialize, Deserialize)]
pub(super) struct GroupArgs {
    kind: Kind,
}

pub(super) fn group_definition(redo: bool) -> Definition {
    let name = if redo {
        "commands.redo_group"
    } else {
        "commands.undo_group"
    };
    let definition = Definition::new(name, TargetKind::Project)
        .parameter(
            Parameter::new(
                "kind",
                Type::choices(["latest", "batch", "plugin", "restore", "invocation"]),
            )
            .default_value("latest"),
        )
        .permission("workspace.history")
        .history(History::Conditional("workspace".into()))
        .risk(Risk::Medium);
    if redo {
        definition
    } else {
        definition
            .alias(Alias::new("workspace.undo_batch", json!({"kind": "batch"})))
            .alias(Alias::new(
                "workspace.undo_plugin",
                json!({"kind": "plugin"}),
            ))
    }
}

struct Group {
    kind: Kind,
    receipt: EditReceipt,
    disks: Vec<RestoreGuard>,
    // Preserve ownership even after sealing. Rollback must detect a history split
    // instead of undoing only the tail or a later, unrelated operation.
    owner: Option<HistoryId>,
    segment: Option<EditGroup>,
}

#[derive(Default)]
pub(in crate::grid::workspace) struct Groups {
    undo: Vec<Group>,
    redo: Vec<Group>,
    active: Option<HistoryId>,
}

impl Groups {
    pub(in crate::grid::workspace) fn push(&mut self, kind: Kind, receipt: EditReceipt) {
        self.record(Group {
            kind,
            receipt,
            disks: Vec::new(),
            owner: None,
            segment: None,
        });
    }

    pub(in crate::grid::workspace) fn restore(
        &mut self,
        receipt: EditReceipt,
        disks: Vec<RestoreGuard>,
    ) {
        self.record(Group {
            kind: Kind::Restore,
            receipt,
            disks,
            owner: None,
            segment: None,
        });
    }

    fn record(&mut self, group: Group) {
        if group.receipt.is_empty() {
            return;
        }
        self.seal();
        self.redo.clear();
        self.undo.push(group);
        if self.undo.len() > 128 {
            self.undo.remove(0);
        }
    }

    /// Only the last uninterrupted call can acquire more writes.
    fn seal(&mut self) {
        if let Some(last) = self.undo.last_mut() {
            last.segment = None;
        }
    }

    fn find(&self, kind: Kind, redo: bool) -> CommandResult<(usize, &Group)> {
        let stack = if redo { &self.redo } else { &self.undo };
        stack
            .iter()
            .enumerate()
            .rev()
            .find(|(_, group)| kind == Kind::Latest || group.kind == kind)
            .ok_or_else(|| Failure::unavailable("empty_group_history"))
    }
}

fn stale() -> Failure {
    Failure::unavailable("stale_group")
}

pub(super) fn group_available(
    ws: &Workspace,
    invocation: &Invocation,
    args: &GroupArgs,
    redo: bool,
) -> CommandResult<()> {
    let scope = invocation.target.project.ok_or_else(stale)?;
    let project = ws
        .projects
        .ordered()
        .find(|p| p.plugin_scope == scope)
        .ok_or_else(stale)?;
    let (_, group) = ws
        .edit_groups
        .get(&scope)
        .ok_or_else(|| Failure::unavailable("empty_group_history"))?
        .find(args.kind, redo)?;
    if group.receipt.ready(project.editors().map(|(_, e)| e), redo) {
        Ok(())
    } else {
        Err(stale())
    }
}

pub(super) fn reverse_group(
    ws: &mut Workspace,
    ui: Ui<'_, '_, Workspace>,
    invocation: &Invocation,
    args: GroupArgs,
    redo: bool,
) -> Execution<()> {
    Execution::ready((|| {
        let scope = invocation.target.project.ok_or_else(stale)?;
        reverse(ws, ui, scope, args.kind, redo)
    })())
}

fn reverse(
    ws: &mut Workspace,
    ui: Ui<'_, '_, Workspace>,
    scope: u64,
    kind: Kind,
    redo: bool,
) -> CommandResult<()> {
    ws.end_history_segment(scope);
    let project = ws.projects.project_by_scope_mut(scope).ok_or_else(stale)?;
    let groups = ws.edit_groups.get_mut(&scope).ok_or_else(stale)?;
    let (index, group) = groups.find(kind, redo)?;
    if !group.disks.iter().all(|guard| guard.valid(project)) {
        return Err(stale());
    }
    let (inverse, edits) = group
        .receipt
        .reverse(project.editors_mut(), redo)
        .ok_or_else(stale)?;
    project.refresh_shared_documents();
    let (from, to) = if redo {
        (&mut groups.redo, &mut groups.undo)
    } else {
        (&mut groups.undo, &mut groups.redo)
    };
    let mut group = from.remove(index);
    for prior in from.iter_mut() {
        prior.receipt.follow(&group.receipt, &inverse);
    }
    group.receipt = inverse;
    group.segment = None;
    to.push(group);
    for edit in edits {
        ws.apply_edit(edit, ui.window, ui.cx);
    }
    ws.sync(ui.window, ui.cx);
    Ok(())
}

impl Workspace {
    pub(in crate::grid::workspace) fn rollback_invocation(
        &mut self,
        scope: u64,
        id: HistoryId,
        ui: Ui<'_, '_, Self>,
    ) -> CommandResult<()> {
        let conflict = || Failure::failed("rollback_conflict");
        let Some(groups) = self.edit_groups.get(&scope) else {
            return Ok(());
        };
        let owned = groups
            .undo
            .iter()
            .chain(&groups.redo)
            .filter(|group| group.owner == Some(id))
            .count();
        if owned == 0 {
            return Ok(());
        }
        if owned != 1
            || !groups
                .undo
                .last()
                .is_some_and(|group| group.owner == Some(id) && group.segment.is_some())
        {
            return Err(conflict());
        }
        reverse(self, ui, scope, Kind::Latest, false).map_err(|_| conflict())
    }

    /// An explicit history step ends the whole invocation segment, even if the
    /// focused document wasn't edited by that segment.
    pub(in crate::grid::workspace) fn end_history_segment(&mut self, scope: u64) {
        if let Some(parent) = self
            .edit_groups
            .get(&scope)
            .and_then(|groups| groups.active)
            && let Some(finished) = EditGroup::split()
        {
            self.collect_group(scope, finished, Kind::Invocation, Some(parent));
        }
        if let Some(groups) = self.edit_groups.get_mut(&scope) {
            groups.seal();
        }
    }

    /// A resumed call may extend only the immediately preceding intact segment.
    /// A user edit, explicit history step or another invocation ends that segment.
    pub(in crate::grid::workspace) fn with_document_history<T>(
        &mut self,
        invocation: &Invocation,
        run: impl FnOnce(&mut Self) -> T,
    ) -> T {
        if !matches!(&invocation.history, History::Undoable(stack) | History::Conditional(stack) if stack == "document")
        {
            return run(self);
        }
        let (Some(scope), Some(id)) = (invocation.target.project, invocation.call.history_id())
        else {
            return run(self);
        };
        let outer = self
            .edit_groups
            .get(&scope)
            .and_then(|groups| groups.active);
        if outer == Some(id) && EditGroup::current().is_some() {
            return run(self);
        }
        if outer.is_some() {
            self.end_history_segment(scope);
        }
        let group = self
            .edit_groups
            .get(&scope)
            .and_then(|groups| groups.undo.last())
            .and_then(|last| {
                let (prev, group) = (last.owner?, last.segment?);
                let project = self.projects.ordered().find(|p| p.plugin_scope == scope)?;
                (id == prev && last.receipt.ready(project.editors().map(|(_, e)| e), false))
                    .then_some(group)
            })
            .unwrap_or_default();
        self.edit_groups.entry(scope).or_default().active = Some(id);
        group.run(|| {
            let result = run(self);
            let finished = EditGroup::current().expect("inside the synchronous history scope");
            self.collect_group(scope, finished, Kind::Invocation, Some(id));
            if let Some(groups) = self.edit_groups.get_mut(&scope) {
                groups.active = outer;
            }
            result
        })
    }

    /// Include each changed shared buffer once, even across panes and partial executions.
    pub(in crate::grid::workspace) fn record_edit_group(
        &mut self,
        scope: u64,
        group: EditGroup,
        kind: Kind,
    ) {
        if EditGroup::current() == Some(group)
            && self
                .edit_groups
                .get(&scope)
                .is_some_and(|groups| groups.active.is_some())
        {
            return;
        }
        self.collect_group(scope, group, kind, None);
    }

    fn collect_group(&mut self, scope: u64, group: EditGroup, kind: Kind, id: Option<HistoryId>) {
        let Some(project) = self.projects.project_by_scope_mut(scope) else {
            return;
        };
        // A later window in :windo may have changed an earlier window's shared buffer.
        project.refresh_shared_documents();
        let mut receipt = EditReceipt::default();
        for buffer in project.editors().flat_map(|(_, editor)| editor.buffers()) {
            let doc = &buffer.vim.doc;
            if doc.changed_in_group(group) {
                receipt.record(doc);
            }
        }
        let groups = self.edit_groups.entry(scope).or_default();
        let segment = id.map(|_| group);
        if id.is_some()
            && groups
                .undo
                .last()
                .is_some_and(|last| last.owner == id && last.segment == segment)
        {
            groups.undo.pop();
        }
        groups.record(Group {
            kind,
            receipt,
            disks: Vec::new(),
            owner: id,
            segment,
        });
    }

    pub(in crate::grid::workspace) fn undo_group_from_ex(
        &mut self,
        kind: Kind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> CommandResult<()> {
        let result = self
            .invoke_command(
                UNDO_GROUP,
                GroupArgs { kind },
                self.command_line_call(UNDO_GROUP.id),
                window,
                cx,
            )
            .into_ready()
            .expect("synchronous group history");
        if let Err(error) = &result {
            self.set_vim_result(Execution::failure(error.clone()));
        }
        result
    }
}
