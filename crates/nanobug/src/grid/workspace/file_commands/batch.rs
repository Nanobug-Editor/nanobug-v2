//! Freeze all participants before the first write. A retained view may never
//! substitute a later buffer just because it occupies the same tab position.
use super::{SAVE, SaveArgs, Workspace, save::SaveScope};
use crate::grid::workspace::projects::WorkspaceTabs;
use gpui::{Context, Window};
use nanobug::commands::{
    Call, CommandResult, Completion, Execution, Failure, Host, Invocation, Status, Target,
    TargetKind, Ui,
};
use std::{collections::VecDeque, path::Path};

struct Batch {
    remaining: VecDeque<Call>,
    done: Completion<()>,
    close: Option<Target>,
    repository: Option<Call>,
}

pub(super) fn save(
    ws: &mut Workspace,
    ui: Ui<'_, '_, Workspace>,
    invocation: &Invocation,
    args: SaveArgs,
) -> Execution<()> {
    for project in ws.projects.iter_mut() {
        project.refresh_shared_documents();
    }
    let remaining = match ws.save_batch_members(&invocation.call, args.scope) {
        Ok(members) => members,
        Err(failure) => return Execution::failure(failure),
    };
    let (execution, done) = invocation.pending();
    let close = args.close.then(|| invocation.target.clone());
    let repository = (args.scope == SaveScope::Repository).then(|| invocation.call.clone());
    ws.write_next(
        Batch {
            remaining,
            done,
            close,
            repository,
        },
        ui.window,
        ui.cx,
    );
    execution
}

impl Workspace {
    pub(in crate::grid::workspace) fn write_ex_buffers(
        &mut self,
        all: bool,
        close: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Execution<()> {
        self.invoke_command(
            SAVE,
            SaveArgs {
                scope: if all {
                    SaveScope::All
                } else {
                    SaveScope::Project
                },
                close,
                ..Default::default()
            },
            self.vim_call(),
            window,
            cx,
        )
    }

    fn save_batch_members(&self, caller: &Call, scope: SaveScope) -> CommandResult<VecDeque<Call>> {
        let root = (scope == SaveScope::Repository)
            .then(|| self.authorized_repository(caller))
            .transpose()?;
        let project = if scope == SaveScope::All {
            None
        } else {
            caller.target().project
        };
        self.projects
            .save_targets(project, root.as_deref())?
            .into_iter()
            .map(|request| {
                let target = self.resolve(TargetKind::File, &request)?;
                Ok(caller.clone().with_target(target))
            })
            .collect()
    }

    fn write_next(&mut self, mut batch: Batch, window: &mut Window, cx: &mut Context<Self>) {
        while let Some(call) = batch.remaining.pop_front() {
            let execution = self.invoke_command(SAVE, SaveArgs::default(), call, window, cx);
            if execution.status() == Status::Running {
                cx.spawn_in(window, async move |ws, cx| match execution.wait().await {
                    Err(failure) => batch.done.finish(Err(failure)),
                    Ok(()) => {
                        let _ = cx.update(|window, cx| {
                            ws.update(cx, |ws, cx| ws.write_next(batch, window, cx))
                        });
                    }
                })
                .detach();
                return;
            }
            if let Some(Err(error)) = execution.into_ready() {
                batch.done.finish(Err(error));
                return;
            }
        }
        if let Some(repository) = batch.repository
            && !self
                .save_batch_members(&repository, SaveScope::Repository)
                .is_ok_and(|remaining| remaining.is_empty())
        {
            batch
                .done
                .finish(Err(Failure::unavailable("repository_changed")));
            return;
        }
        if let Some(target) = batch.close {
            if batch.done.is_cancelled()
                || !self.current_file(&target)
                || self.modal_open()
                || self.projects.ordered().any(|p| {
                    p.detached_documents().any(|d| d.modified())
                        || p.editors().any(|(_, e)| e.modified())
                })
            {
                batch
                    .done
                    .finish(Err(Failure::unavailable("close_not_safe")));
                return;
            }
            self.close_after_write(batch.done, SaveScope::All, window, cx);
            return;
        }
        batch.done.finish(Ok(()));
    }
}

impl WorkspaceTabs {
    /// Identify each loaded dirty Session document only once, including detached views.
    pub(in crate::grid::workspace) fn save_targets(
        &self,
        scope: Option<u64>,
        root: Option<&Path>,
    ) -> CommandResult<Vec<Target>> {
        let mut targets = Vec::new();
        for project in self
            .ordered()
            .filter(|p| scope.is_none_or(|s| p.plugin_scope == s))
        {
            for (number, buffer) in project.session_buffer_entries() {
                let doc = &buffer.vim.doc;
                if !doc.modified() || !project.session_buffer_loaded(number) {
                    continue;
                }
                if let Some(root) = root
                    && !in_repository(doc.path.as_deref(), root)?
                {
                    continue;
                }
                targets.push(Target {
                    project: Some(project.plugin_scope),
                    pane: project.document_owner(doc.opening).map(|(pane, _)| pane),
                    buffer: Some(buffer.id),
                    buffer_number: Some(number),
                    opening: Some(doc.opening),
                    revision: Some(doc.revision),
                    save_generation: Some(doc.save_generation()),
                    ..Default::default()
                });
            }
        }
        Ok(targets)
    }
}

/// This is an execution-time filesystem check. A catalog query must never touch disk.
pub(super) fn in_repository(path: Option<&Path>, root: &Path) -> CommandResult<bool> {
    let invalid = || Failure::unavailable("invalid_repository_path");
    let path = path.ok_or_else(|| Failure::unavailable("unnamed_repository_document"))?;
    let resolved = match path.canonicalize() {
        Ok(path) => path,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => path
            .parent()
            .ok_or_else(invalid)?
            .canonicalize()
            .map_err(|_| invalid())?
            .join(path.file_name().ok_or_else(invalid)?),
        Err(_) => return Err(invalid()),
    };
    Ok(resolved.starts_with(root))
}
