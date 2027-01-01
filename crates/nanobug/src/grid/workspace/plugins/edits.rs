//! Preview edits from explicit plugin commands and apply or undo the whole group.

use super::{
    Workspace,
    rows::{Row, Target, row},
};
use crate::grid::windows::editor::{EditReceipt, EditorWindow, TextChange, TextTarget};
use crate::grid::workspace::{edit_history::Kind, editor_splits::PaneId};
use gpui::{Context, Window};
use nanobug::commands::{CommandResult, Execution, Failure, Invocation};
use nanobug::document::Document;
use nanobug::filesystem::display_path;
use nanobug::plugins::{
    edits,
    session::{CallResult, Key, State, View},
};
use nanobug_plugin_sdk::{DocumentEdits, ProjectFileEdits};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
};

/// The installed version and live worker that offered an edit or file plan.
pub(super) struct PlanOwner {
    pub(super) key: Key,
    pub(super) digest: String,
    pub(super) generation: u64,
}

/// Pending edit group scoped to the editor that supplied the plugin's documents.
pub(super) struct Plan {
    owner: PlanOwner,
    /// Editor identity inside the owner's project, stable across focus changes.
    pane: PaneId,
    root: PathBuf,
    documents: Vec<Change>,
}

enum Source {
    Open {
        opening: u64,
        revision: u64,
    },
    Disk {
        requested: String,
        resolved: PathBuf,
        version: String,
    },
}

struct Change {
    source: Source,
    title: String,
    before: String,
    after: String,
}

impl PlanOwner {
    pub(super) fn current(&self, view: &View) -> bool {
        view.modules.get(&self.key) == Some(&State::Ready)
            && view
                .runtime_status
                .get(&self.key.namespace)
                .is_some_and(|runtime| runtime.generation == self.generation)
            && view.installed.iter().any(|record| {
                record.enabled
                    && record.release.digest == self.digest
                    && record.release.manifest.identity().namespace() == self.key.namespace
            })
    }
}

impl Plan {
    /// Transfer verified replacements to the editor's all-or-nothing buffer operation.
    fn apply(
        self,
        editor: &mut EditorWindow,
        mut files: BTreeMap<PathBuf, Document>,
    ) -> anyhow::Result<(EditReceipt, Vec<PathBuf>)> {
        let changes = self
            .documents
            .into_iter()
            .map(|change| {
                let target = match change.source {
                    Source::Open { opening, revision } => TextTarget::Open { opening, revision },
                    Source::Disk { resolved, .. } => TextTarget::New(Box::new(
                        files
                            .remove(&resolved)
                            .ok_or_else(|| anyhow::anyhow!("Project file was not verified"))?,
                    )),
                };
                Ok(TextChange {
                    target,
                    text: change.after,
                })
            })
            .collect::<anyhow::Result<Vec<_>>>()?;
        editor.apply_text_changes(changes)
    }

    /// Resolve and prepare disk-only edits away from native input and drawing.
    fn prepare_files(&mut self, groups: Vec<ProjectFileEdits>) -> anyhow::Result<()> {
        let mut seen = BTreeSet::new();
        for group in groups {
            let doc = edits::prepare_project_text(&self.root, &group.path, &group.version)?;
            let path = doc.path.clone().expect("project file path");
            anyhow::ensure!(
                seen.insert(path.clone()),
                "Plugin returned two groups for the same project file"
            );
            let after = edits::prepare(&doc, Some((doc.opening, doc.revision)), group.edits, None)?;
            if after != doc.text {
                self.documents.push(Change {
                    source: Source::Disk {
                        requested: group.path,
                        resolved: path.clone(),
                        version: group.version,
                    },
                    title: display_path(&path).into_owned(),
                    before: doc.into_text(),
                    after,
                });
            }
        }
        self.preview_limit()
    }

    fn preview_limit(&self) -> anyhow::Result<()> {
        let mut bytes = 0;
        let mut lines = 0;
        for change in &self.documents {
            bytes += change.before.len() + change.after.len();
            lines += change.before.split('\n').count() + change.after.split('\n').count();
        }
        anyhow::ensure!(
            bytes <= 768 * 1024 && lines <= 4096,
            "Plugin edit preview is too large"
        );
        Ok(())
    }

    /// Recheck the exact bytes after confirmation, before publishing any buffer changes.
    fn verify_files(&self) -> anyhow::Result<BTreeMap<PathBuf, Document>> {
        let mut result = BTreeMap::new();
        for change in &self.documents {
            if let Source::Disk {
                requested,
                resolved,
                version,
            } = &change.source
            {
                let doc = edits::prepare_project_text(&self.root, requested, version)?;
                anyhow::ensure!(
                    doc.path.as_ref() == Some(resolved),
                    "Project file moved after preview"
                );
                result.insert(resolved.clone(), doc);
            }
        }
        Ok(result)
    }

    pub(super) fn rows(&self) -> Vec<Row> {
        let mut rows = vec![row(
            nanobug::i18n::text("plugin_feedback.apply_edits"),
            nanobug::i18n::text("plugin_feedback.apply_edits_description"),
            Target::ApplyEdits,
        )];
        for change in &self.documents {
            rows.push(row(
                &change.title,
                nanobug::i18n::text("plugin_feedback.edit_comparison"),
                Target::None,
            ));
            rows.extend(
                change
                    .before
                    .split('\n')
                    .map(|line| row(format!("− {line}"), line, Target::None)),
            );
            rows.extend(
                change
                    .after
                    .split('\n')
                    .map(|line| row(format!("+ {line}"), line, Target::None)),
            );
        }
        rows
    }
}

impl Workspace {
    /// A plugin may propose an edit or a file plan. Only the owning UI action may preview it.
    pub(super) fn present_plugin_response(
        &mut self,
        owner: PlanOwner,
        pane: PaneId,
        request: u64,
        mut result: CallResult,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> nanobug::commands::CommandResult<()> {
        if !owner.current(&self.plugins.view)
            || self.plugins.active != Some(owner.key.instance.project)
        {
            return Err(Failure::unavailable("stale_plugin_command"));
        }
        let published = result.panel.take().map(|panel| {
            (
                owner.key.clone(),
                super::native_panel::Opening::Published(panel),
            )
        });
        if !result.output.message.is_empty() {
            self.show_notice(
                crate::grid::render::MessageLevel::Info,
                result.output.message.chars().take(300).collect(),
                window,
                cx,
            );
        }
        if !result.output.file_operations.is_empty() {
            if !result.output.edits.is_empty()
                || !result.output.document_edits.is_empty()
                || !result.output.project_file_edits.is_empty()
            {
                return Err(Failure::failed("mixed_plugin_plans"));
            }
            self.preview_file_operations(owner, request, result.output.file_operations, window, cx);
        } else {
            let files = std::mem::take(&mut result.output.project_file_edits);
            if let Some(plan) = self
                .edit_plan(owner, pane, result, files.len())
                .map_err(|_| Failure::failed("plugin_edit_rejected"))?
            {
                self.preview_plugin_edits(plan, files, request, window, cx);
            }
        }
        if published.is_some() {
            self.plugins.pending_native_open = published;
        }
        self.plugin_refresh(window, cx);
        Ok(())
    }

    /// Prepare versioned replacements from `result` in `owner`'s originating `pane`.
    /// `file_count` is the number of additional disk files to check off the UI thread.
    fn edit_plan(
        &self,
        owner: PlanOwner,
        pane: PaneId,
        result: CallResult,
        file_count: usize,
    ) -> anyhow::Result<Option<Plan>> {
        let mut groups = result.output.document_edits;
        if !result.output.edits.is_empty() {
            let (opening, revision) = result
                .version
                .ok_or_else(|| anyhow::anyhow!("Plugin edit has no document version"))?;
            groups.push(DocumentEdits {
                opening,
                revision,
                edits: result.output.edits,
            });
        }
        if groups.is_empty() && file_count == 0 {
            return Ok(None);
        }
        anyhow::ensure!(
            groups.len() + file_count <= 16,
            "Plugin edit plan has too many files"
        );
        let project = self
            .projects
            .ordered()
            .find(|project| project.plugin_scope == owner.key.instance.project)
            .ok_or_else(|| anyhow::anyhow!("Project was closed"))?;
        let editor = project
            .editor_by_id(pane)
            .ok_or_else(|| anyhow::anyhow!("Editor pane was closed"))?;
        let mut seen = BTreeSet::new();
        let mut documents = Vec::new();
        for group in groups {
            anyhow::ensure!(
                seen.insert(group.opening),
                "Plugin returned two groups for the same document"
            );
            let doc = editor
                .buffers()
                .iter()
                .find(|buffer| buffer.vim.doc.opening == group.opening)
                .map(|buffer| &buffer.vim.doc)
                .ok_or_else(|| anyhow::anyhow!("Document was closed"))?;
            let after = edits::prepare(
                doc,
                Some((group.opening, group.revision)),
                group.edits,
                None,
            )?;
            if after != doc.text {
                documents.push(Change {
                    source: Source::Open {
                        opening: doc.opening,
                        revision: doc.revision,
                    },
                    title: doc
                        .path
                        .as_ref()
                        .map_or_else(|| "Untitled".into(), |path| display_path(path).into_owned()),
                    before: doc.text.clone(),
                    after,
                });
            }
        }
        let plan = Plan {
            owner,
            pane,
            root: project.root.clone(),
            documents,
        };
        plan.preview_limit()?;
        Ok(Some(plan))
    }

    fn preview_plugin_edits(
        &mut self,
        mut plan: Plan,
        files: Vec<ProjectFileEdits>,
        request: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if files.is_empty() {
            self.show_edit_preview(plan);
            return;
        }
        let job = cx.background_executor().spawn(async move {
            plan.prepare_files(files)?;
            Ok::<_, anyhow::Error>(plan)
        });
        cx.spawn_in(window, async move |workspace, cx| {
            let result = job.await;
            let _ = cx.update(|window, cx| {
                workspace.update(cx, |workspace, cx| {
                    if workspace.plugins.request_id != request {
                        return;
                    }
                    match result {
                        Ok(plan) => workspace.show_edit_preview(plan),
                        Err(error) => workspace.set_status(nanobug::i18n::format(
                            "plugin_feedback.edit_preview_error",
                            &[("error", &error)],
                        )),
                    }
                    workspace.plugin_refresh(window, cx);
                })
            });
        })
        .detach();
    }

    fn show_edit_preview(&mut self, plan: Plan) {
        if !plan.documents.is_empty()
            && plan.owner.current(&self.plugins.view)
            && self.plugins.active == Some(plan.owner.key.instance.project)
        {
            self.plugins.edit_plan = Some(plan);
            self.plugins.open = true;
            self.plugins.manager.selection = 0;
            self.plugins.manager.offset = 0;
        }
    }

    pub(super) fn apply_plugin_edits(
        &mut self,
        req: &Invocation,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Execution<()> {
        let Some(plan) = self.plugins.edit_plan.take() else {
            return Execution::failure(Failure::unavailable("no_edit_plan"));
        };
        if plan
            .documents
            .iter()
            .all(|change| matches!(change.source, Source::Open { .. }))
        {
            return Execution::ready(self.publish_plugin_edits(
                req,
                plan,
                BTreeMap::new(),
                window,
                cx,
            ));
        }
        self.plugins.request_id += 1;
        let id = self.plugins.request_id;
        self.plugins.edit_check = Some(id);
        let (task, done) = req.pending();
        let job = cx.background_executor().spawn(async move {
            let checked = plan.verify_files();
            (plan, checked)
        });
        cx.spawn_in(window, async move |workspace, cx| {
            let (plan, checked) = job.await;
            let _ = cx.update(|window, cx| {
                workspace.update(cx, |workspace, cx| {
                    if workspace.plugins.edit_check != Some(id) {
                        done.finish(Err(Failure::cancelled()));
                        return;
                    }
                    workspace.plugins.edit_check = None;
                    match checked {
                        Ok(files) => done.commit(workspace, |ws, req| {
                            ws.publish_plugin_edits(req, plan, files, window, cx)
                        }),
                        Err(error) => {
                            let failure = workspace.plugin_manager_failure(
                                done.invocation(),
                                Failure::unavailable("stale_plugin_plan"),
                                nanobug::i18n::format(
                                    "plugin_feedback.edits_not_applied",
                                    &[("error", &error)],
                                ),
                                window,
                                cx,
                            );
                            done.finish(Err(failure));
                        }
                    }
                    workspace.plugin_refresh(window, cx);
                })
            });
        })
        .detach();
        task
    }

    fn publish_plugin_edits(
        &mut self,
        req: &Invocation,
        plan: Plan,
        mut files: BTreeMap<PathBuf, Document>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> CommandResult<()> {
        let scope = plan.owner.key.instance.project;
        let result = (|| -> anyhow::Result<EditReceipt> {
            anyhow::ensure!(
                self.plugins.active == Some(scope)
                    && self
                        .plugins
                        .session
                        .as_ref()
                        .is_some_and(|s| plan.owner.current(&s.view())),
                "Plugin changed after it prepared the preview"
            );
            let overlap = self
                .projects
                .ordered()
                .flat_map(|project| project.editors())
                .flat_map(|(_, editor)| editor.buffers())
                .any(|buffer| {
                    buffer
                        .vim
                        .doc
                        .path
                        .as_ref()
                        .is_some_and(|path| files.contains_key(path))
                });
            anyhow::ensure!(
                !overlap,
                "A file in the plan is now open. Prepare the edits using its open buffer."
            );
            let project = self
                .projects
                .iter_mut()
                .find(|project| project.plugin_scope == scope && project.root == plan.root)
                .ok_or_else(|| anyhow::anyhow!("Project was closed"))?;
            if let Some(store) = &self.file_history.store {
                let scope = project.manager.as_ref().map(|_| project.root.clone());
                for document in files.values_mut() {
                    let _ = document.attach_history_deferred(store.clone(), scope.clone());
                }
            }
            let editor = project
                .editor_by_id_mut(plan.pane)
                .ok_or_else(|| anyhow::anyhow!("Editor pane was closed"))?;
            let (undo, paths) = plan.apply(editor, files)?;
            for manager in self
                .projects
                .iter_mut()
                .filter_map(|project| project.manager.as_mut())
            {
                for path in &paths {
                    manager.invalidate_history(path);
                }
            }
            Ok(undo)
        })();
        let status = match result {
            Ok(undo) => {
                self.edit_groups
                    .entry(scope)
                    .or_default()
                    .push(Kind::Plugin, undo);
                self.plugins.open = false;
                self.set_status(nanobug::i18n::text("plugin_feedback.edits_applied").into());
                Ok(())
            }
            Err(error) => Err(self.plugin_manager_failure(
                req,
                Failure::unavailable("stale_plugin_plan"),
                error.to_string(),
                window,
                cx,
            )),
        };
        self.sync(window, cx);
        status
    }

    pub(in crate::grid::workspace) fn undo_plugin_edits(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let message = match self.undo_group_from_ex(Kind::Plugin, window, cx) {
            Ok(()) => "plugin_feedback.undone",
            Err(error) if error.code == "empty_group_history" => "plugin_feedback.no_undo",
            Err(_) => "plugin_feedback.undo_kept",
        };
        self.set_status(nanobug::i18n::text(message).into());
        self.sync(window, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nanobug_plugin_sdk::{Edit, Instance};

    fn owner() -> PlanOwner {
        PlanOwner {
            key: Key {
                namespace: "fixture".into(),
                instance: Instance {
                    project: 1,
                    module: "editor".into(),
                },
            },
            digest: "fixture".into(),
            generation: 1,
        }
    }

    #[test]
    fn changing_one_unopened_file_invalidates_the_whole_preview() -> anyhow::Result<()> {
        let folder = tempfile::tempdir()?;
        let root = folder.path();
        let groups = ["first.txt", "second.txt"]
            .into_iter()
            .map(|path| -> anyhow::Result<_> {
                std::fs::write(root.join(path), "original")?;
                let snapshot = edits::read_project_text(root, path.into())?;
                Ok(ProjectFileEdits {
                    path: snapshot.path,
                    version: snapshot.version,
                    edits: vec![Edit {
                        start: 0,
                        end: 8,
                        text: "changed".into(),
                    }],
                })
            })
            .collect::<anyhow::Result<Vec<_>>>()?;
        let mut plan = Plan {
            owner: owner(),
            pane: 0,
            root: root.to_path_buf(),
            documents: Vec::new(),
        };
        plan.prepare_files(groups)?;
        assert_eq!(plan.verify_files()?.len(), 2);
        std::fs::write(root.join("second.txt"), "new text")?;
        assert!(plan.verify_files().is_err());
        assert_eq!(std::fs::read_to_string(root.join("first.txt"))?, "original");
        Ok(())
    }

    #[test]
    fn mixed_plan_checks_every_buffer_and_undoes_the_group_together() -> anyhow::Result<()> {
        let folder = tempfile::tempdir()?;
        let root = folder.path();
        let open_path = root.join("open.txt");
        let closed_path = root.join("closed.txt");
        std::fs::write(&open_path, "open")?;
        std::fs::write(&closed_path, "closed")?;
        let mut doc = Document::open(&open_path)?;
        doc.replace(4..4, " unsaved", true);
        let mut editor = EditorWindow::new(doc);
        let make_plan = |doc: &Document| -> anyhow::Result<Plan> {
            let mut plan = Plan {
                owner: owner(),
                pane: 0,
                root: root.to_path_buf(),
                documents: vec![Change {
                    source: Source::Open {
                        opening: doc.opening,
                        revision: doc.revision,
                    },
                    title: "open.txt".into(),
                    before: doc.text.clone(),
                    after: format!("{} formatted", doc.text),
                }],
            };
            let closed = edits::read_project_text(root, "closed.txt".into())?;
            plan.prepare_files(vec![ProjectFileEdits {
                path: closed.path,
                version: closed.version,
                edits: vec![Edit {
                    start: 6,
                    end: 6,
                    text: " formatted".into(),
                }],
            }])?;
            Ok(plan)
        };
        let stale = make_plan(&editor.vim().doc)?;
        let files = stale.verify_files()?;
        editor.test_buffers_mut()[0]
            .vim
            .doc
            .replace(0..0, "user ", true);
        assert!(stale.apply(&mut editor, files).is_err());
        assert_eq!(editor.buffers().len(), 1);

        let fresh = make_plan(&editor.vim().doc)?;
        let files = fresh.verify_files()?;
        let (undo, _) = fresh.apply(&mut editor, files)?;
        assert_eq!(
            editor.buffers()[0].vim.doc.text,
            "user open unsaved formatted"
        );
        assert_eq!(editor.buffers()[1].vim.doc.text, "closed formatted");
        assert_eq!(std::fs::read_to_string(&open_path)?, "open");
        assert_eq!(std::fs::read_to_string(&closed_path)?, "closed");
        let permissions = std::fs::metadata(&closed_path)?.permissions();
        let mut locked = permissions.clone();
        locked.set_readonly(true);
        std::fs::set_permissions(&closed_path, locked)?;
        let save = editor.test_buffers_mut()[1].vim.doc.save(None);
        std::fs::set_permissions(&closed_path, permissions)?;
        assert!(save.is_err());
        assert_eq!(editor.buffers()[1].vim.doc.text, "closed formatted");
        assert_eq!(std::fs::read_to_string(&closed_path)?, "closed");
        assert!(undo.reverse(std::iter::once(&mut editor), false).is_some());
        assert_eq!(editor.buffers()[0].vim.doc.text, "user open unsaved");
        assert_eq!(editor.buffers()[1].vim.doc.text, "closed");

        let changes = editor
            .buffers()
            .iter()
            .map(|buffer| TextChange {
                target: TextTarget::Open {
                    opening: buffer.vim.doc.opening,
                    revision: buffer.vim.doc.revision,
                },
                text: format!("{} again", buffer.vim.doc.text),
            })
            .collect();
        let (receipt, _) = editor.apply_text_changes(changes)?;
        editor.test_buffers_mut()[1]
            .vim
            .doc
            .replace(0..0, "changed ", true);
        assert!(
            receipt
                .reverse(std::iter::once(&mut editor), false)
                .is_none()
        );
        assert_eq!(editor.buffers()[0].vim.doc.text, "user open unsaved again");
        assert_eq!(editor.buffers()[1].vim.doc.text, "changed closed again");
        Ok(())
    }
}
