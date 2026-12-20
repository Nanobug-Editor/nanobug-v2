//! Version-guarded adapter between document conflicts and the existing native comparison window.

use nanobug::filesystem::display_path;
use super::*;
use crate::grid::windows::{file_conflict::ConflictWindow, native_panel::Effect};
use nanobug::{document::Document, filesystem::changes::FileObservation, i18n};

/// A single immutable disk decision, bound to its project opening and document/save revisions.
pub(in crate::grid::workspace) struct ConflictSession {
    /// Window-local input and layout; document mutation remains in this adapter.
    pub(in crate::grid::workspace) window: ConflictWindow,
    /// Exact participating buffer state captured before the disk read.
    target: DocumentTarget,
    /// Exact bytes and version actually shown to the user.
    observation: FileObservation,
}

impl DocumentTarget {
    /// Confirm that a decision still belongs to these live contents and their save permission.
    fn matches(&self, doc: &Document) -> bool {
        doc.buffer_number() == self.number
            && doc.revision == self.revision
            && doc.save_generation() == self.save_generation
            && doc.disk_baseline() == self.baseline
            && doc.path.as_deref().map(normalized_path).as_ref() == Some(&self.path)
    }
}

impl Workspace {
    /// Continue the explicit command while its project and buffer still exist.
    pub(in crate::grid::workspace) fn open_next_disk_conflict(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        while let Some((scope, number)) = self.file_changes.conflict_queue.pop_front() {
            if self.projects.active_project().is_some_and(|project| {
                project.plugin_scope == scope
                    && project.session_buffer_loaded(number)
                    && project
                        .session_buffer(number)
                        .is_some_and(|buffer| buffer.vim.doc.path.is_some())
            }) {
                self.open_disk_conflict(scope, number, window, cx);
                break;
            }
        }
    }
    /// Read a fresh comparison for explicit `number` in `scope`; late results cannot reopen owners.
    pub(in crate::grid::workspace) fn open_disk_conflict(
        &mut self,
        scope: u64,
        number: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(target) = self
            .file_change_targets()
            .into_iter()
            .find(|target| target.project == scope && target.number == number)
        else {
            return;
        };
        self.file_changes.request += 1;
        let request = self.file_changes.request;
        let path = target.path.clone();
        let task = cx
            .background_executor()
            .spawn(async move { FileObservation::read(path, MAX_FILE_BYTES) });
        cx.spawn_in(window, async move |weak, cx| {
            let observation = task.await;
            let _ = cx.update(|window, cx| {
                weak.update(cx, |workspace, cx| {
                    if workspace.file_changes.request != request {
                        return;
                    }
                    if workspace
                        .projects
                        .active_project()
                        .is_none_or(|project| project.plugin_scope != scope)
                    {
                        workspace.file_changes.conflict_queue.clear();
                        return;
                    }
                    let result = (|| -> anyhow::Result<ConflictWindow> {
                        let project = workspace
                            .projects
                            .project_by_scope_mut(scope)
                            .ok_or_else(|| anyhow::anyhow!(i18n::text("document.disk_changed")))?;
                        let buffer = project
                            .session_buffer(number)
                            .filter(|buffer| target.matches(&buffer.vim.doc))
                            .ok_or_else(|| anyhow::anyhow!(i18n::text("document.disk_changed")))?;
                        let disk = Document::observed_text(&observation)?;
                        Ok(ConflictWindow::new(
                            buffer.vim.doc.text.clone(),
                            disk,
                            buffer.vim.doc.common_disk_base(),
                            format!(
                                "{} · {}",
                                i18n::text("file_sync.title"),
                                display_path(&target.path)
                            ),
                        ))
                    })();
                    match result {
                        Ok(panel) => {
                            workspace.close_plugin_surface();
                            workspace.plugins.open = false;
                            workspace.file_history.window = None;
                            workspace.prefix = None;
                            workspace.file_changes.conflict = Some(ConflictSession {
                                window: panel,
                                target,
                                observation,
                            });
                            workspace.sync(window, cx);
                        }
                        Err(error) => {
                            workspace.warn_file_change(format!("{error:#}"), window, cx);
                            workspace.open_next_disk_conflict(window, cx);
                        }
                    }
                })
            });
        })
        .detach();
    }

    /// Route native effects to their owning document without accepting a stale merge or reload.
    pub(in crate::grid::workspace) fn flush_file_conflict_actions(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(mut session) = self.file_changes.conflict.take() else {
            return;
        };
        let mut close = false;
        for effect in std::mem::take(&mut session.window.pending) {
            match effect {
                Effect::Draft(text) => session.window.result = Some(text),
                Effect::Clipboard(text) => {
                    cx.write_to_clipboard(gpui::ClipboardItem::new_string(text))
                }
                Effect::Close => close = true,
                Effect::Action { action, .. } if action == "keep" => close = true,
                Effect::Action { action, .. } if action == "reload" || action == "apply-merge" => {
                    let result = (|| -> anyhow::Result<_> {
                        let project = self
                            .projects
                            .project_by_scope_mut(session.target.project)
                            .ok_or_else(|| anyhow::anyhow!(i18n::text("document.disk_changed")))?;
                        let buffer = project
                            .session_buffer(session.target.number)
                            .ok_or_else(|| anyhow::anyhow!(i18n::text("document.disk_changed")))?;
                        anyhow::ensure!(
                            session.target.matches(&buffer.vim.doc),
                            i18n::text("document.disk_changed")
                        );
                        let replacement = if action == "apply-merge" {
                            Some(session.window.result.as_deref().ok_or_else(|| {
                                anyhow::anyhow!(i18n::text("document.disk_changed"))
                            })?)
                        } else {
                            None
                        };
                        let location =
                            project
                                .session_buffers()
                                .into_iter()
                                .find(|&(pane, index)| {
                                    project.editor_by_id(pane).unwrap().buffers()[index]
                                        .vim
                                        .doc
                                        .buffer_number()
                                        == session.target.number
                                });
                        let mut accepted = Ok(());
                        if let Some((pane, index)) = location {
                            let edit = project.editor_by_id_mut(pane).unwrap().edit_buffer(
                                index,
                                |vim, _| {
                                    accepted = vim
                                        .doc
                                        .accept_disk_choice(&session.observation, replacement);
                                    Action::None
                                },
                            );
                            accepted?;
                            Ok(Some(edit))
                        } else {
                            project
                                .detached_document_mut(session.target.number)
                                .ok_or_else(|| {
                                    anyhow::anyhow!(i18n::text("document.disk_changed"))
                                })?
                                .accept_disk_choice(&session.observation, replacement)?;
                            Ok(None)
                        }
                    })();
                    match result {
                        Ok(edit) => {
                            if let Some(edit) = edit {
                                self.apply_edit(edit, window, cx);
                            }
                            close = true;
                            self.file_changes.force = true;
                        }
                        Err(error) => self.warn_file_change(format!("{error:#}"), window, cx),
                    }
                }
                _ => (),
            }
            if close {
                break;
            }
        }
        if close {
            self.file_changes.request += 1;
            self.sync(window, cx);
            self.open_next_disk_conflict(window, cx);
        } else {
            self.file_changes.conflict = Some(session);
        }
    }
}
