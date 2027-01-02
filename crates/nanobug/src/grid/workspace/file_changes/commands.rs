//! A watcher publishes observations. Only this adapter is allowed to consume the captured bytes.
use super::*;
use crate::grid::workspace::command_bus::HostRegistry;
use nanobug::{
    commands::{
        Call, CommandResult, Definition, Execution, Failure, History, Host, Invocation, NoArgs,
        Origin, OriginKind, Parameter, Risk, Status, Target, TargetKind, Type, Ui, Visibility,
        declare_commands,
    },
    document::Document,
    filesystem::changes::FileObservation,
    i18n,
};

pub(super) struct Observation {
    target: DocumentTarget,
    file: FileObservation,
}

impl DocumentTarget {
    pub(super) fn request(&self) -> Target {
        Target {
            project: Some(self.project),
            buffer_number: Some(self.number),
            opening: Some(self.opening),
            revision: Some(self.revision),
            save_generation: Some(self.save_generation),
            ..Default::default()
        }
    }
}

#[derive(Default, serde::Serialize, serde::Deserialize)]
pub(super) struct Reload {
    force: bool,
}

declare_commands! {
    pub(in crate::grid::workspace) fn register_commands(registry: &mut HostRegistry) {
        const CHANGES: Command<NoArgs,()> = "files.observe_changes" {
            definition: Definition::new("file_actions.observe_changes",TargetKind::Global)
                .visibility(Visibility::Internal).sources([OriginKind::Background])
                .permission("files.observe_changes").risk(Risk::Low),
            available: |ws:&Workspace,_,_| ws.file_changes.publication.as_ref()
                .filter(|p|p.batch.sequence > ws.file_changes.sequence).map(|_|())
                .ok_or_else(||Failure::unavailable("stale_observation")),
            handler: |ws:&mut Workspace,ui: Ui<'_, '_, Workspace>,_,_| {
                let publication = ws.file_changes.publication.take().expect("validated publication");
                ws.apply_file_changes(
                    &publication.targets, &publication.captures, publication.batch,
                    publication.approved_roots, ui.window, ui.cx,
                );
                Execution::success(())
            },
        }
        pub(super) const DIRECTORY: Command<NoArgs,bool> = "files.observe_directory" {
            definition: Definition::new("file_actions.observe_directory",TargetKind::Global)
                .visibility(Visibility::Internal).sources([OriginKind::Background])
                .permission("files.observe_directory").returns(Type::Bool).risk(Risk::Low),
            available: |ws:&Workspace,_,_| ws.file_changes.directory.as_ref().map(|_|())
                .ok_or_else(||Failure::unavailable("stale_directory")),
            handler: |ws:&mut Workspace,ui: Ui<'_, '_, Workspace>,_,_|Execution::ready(ws.apply_directory_update(ui.window,ui.cx)),
        }
        pub(super) const RELOAD: Command<Reload,bool> = "file.reload" {
            definition: Definition::new("commands.file_reload",TargetKind::File)
                .visibility(Visibility::Workspace)
                .sources([OriginKind::Background,OriginKind::User,OriginKind::Macro,OriginKind::Composite])
                .permission("file.reload")
                .returns(Type::Bool)
                .parameter(Parameter::new("force",Type::Bool).default_value(false).risk_when(true,Risk::High))
                .history(History::Conditional("document".into()))
                .risk(Risk::Medium),
            available: reload_available,
            handler: reload,
        }
        pub(super) const KEEP: Command<NoArgs,()> = "file.keep" {
            definition: Definition::new("commands.file_keep",TargetKind::File)
                .permission("file.keep").risk(Risk::Low),
            available: |ws:&Workspace,invocation,_| ws.disk_response_allowed(invocation),
            handler: |ws:&mut Workspace,ui: Ui<'_, '_, Workspace>,_,_| {
                ws.finish_disk_conflict(ui.window,ui.cx);
                Execution::ready(Ok(()))
            },
        }
        pub(super) const MERGE: Command<NoArgs,()> = "file.merge" {
            definition: Definition::new("commands.file_merge",TargetKind::File)
                .permission("file.merge").risk(Risk::Medium)
                .history(History::Undoable("document".into())),
            available: |ws:&Workspace,invocation,_|ws.disk_choice_available(invocation,true),
            handler: |ws:&mut Workspace,ui:Ui<'_, '_, Workspace>,invocation:&Invocation,_|
                Execution::ready(ws.accept_disk_change(&invocation.target,true,ui.window,ui.cx)),
        }
    }
}

fn reload_available(ws: &Workspace, invocation: &Invocation, args: &Reload) -> CommandResult<()> {
    let target = &invocation.target;
    let doc = &ws
        .file_buffer(target)
        .ok_or_else(|| Failure::unavailable("document_unavailable"))?
        .vim
        .doc;
    if invocation
        .call
        .chain()
        .any(|source| matches!(source, Origin::Background))
    {
        let Some(observed) = ws.file_changes.observed.as_ref() else {
            return Err(Failure::denied("missing_observation"));
        };
        if args.force
            || Some(observed.target.project) != target.project
            || !observed.target.matches(doc)
            || observed.target.path != observed.file.path
        {
            return Err(Failure::unavailable("stale_observation"));
        }
    } else if ws.file_changes.conflict.is_some() {
        return ws.disk_choice_available(invocation, false);
    } else if doc.path.is_none() || doc.modified() && !args.force || target.focus.is_some() {
        return Err(Failure::unavailable("reload_not_safe"));
    }
    Ok(())
}

fn reload(
    ws: &mut Workspace,
    ui: Ui<'_, '_, Workspace>,
    invocation: &Invocation,
    _: Reload,
) -> Execution<bool> {
    let target = &invocation.target;
    if matches!(invocation.call.origin(), Origin::Background) {
        let Some(observed) = ws.file_changes.observed.take() else {
            return Execution::failure(Failure::denied("missing_observation"));
        };
        return Execution::ready(ws.apply_observation(target, observed));
    }
    if ws.file_changes.conflict.is_some() {
        return Execution::ready(
            ws.accept_disk_change(target, false, ui.window, ui.cx)
                .map(|()| true),
        );
    }
    Execution::ready(ws.reload_document(target, ui.window, ui.cx))
}

impl Workspace {
    fn reload_document(
        &mut self,
        target: &Target,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> CommandResult<bool> {
        if let Err(error) = self.change_document(target, |doc, _| doc.reload_file()) {
            self.set_status(format!("{error:#}"));
            return Err(Failure::failed("reload_failed"));
        }
        self.set_status(String::new());
        self.sync(window, cx);
        Ok(true)
    }

    /// :checktime walks all loaded owners, including hidden documents. :drop refreshes
    /// only its clean destination. Neither operation can elevate a caller's reload grants.
    pub(in crate::grid::workspace) fn check_loaded_files(
        &mut self,
        call: &Call,
        number: Option<u64>,
        request: Option<&Invocation>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Execution {
        let checktime = request.is_some();
        let scope = self.projects.active().plugin_scope;
        let mut warnings = Vec::new();
        let mut failure = None;
        let mut conflicts = std::collections::VecDeque::new();
        for observed in self
            .file_change_targets()
            .into_iter()
            .filter(|target| target.project == scope && number.is_none_or(|n| target.number == n))
        {
            let Ok(target) = self.resolve(TargetKind::File, &observed.request()) else {
                continue;
            };
            let changed = self.change_document(&target, |doc, autoread| {
                if !checktime && doc.modified() {
                    return Ok(None);
                }
                Ok(doc
                    .check_external_change()?
                    .map(|missing| !missing && !doc.modified() && (!checktime || autoread)))
            });
            match changed {
                Ok(Some(true)) => {
                    let result = self.invoke_command(
                        RELOAD,
                        Reload::default(),
                        call.clone().with_target(target),
                        window,
                        cx,
                    );
                    if result.status() != Status::Success {
                        failure = result.into_ready().and_then(Result::err);
                        warnings.push(format!(
                            "{}: {}",
                            display_path(&observed.path),
                            i18n::text("document.disk_changed")
                        ));
                    }
                }
                Ok(Some(false)) if checktime => conflicts.push_back(observed),
                Err(error) => {
                    warnings.push(format!("{}: {error}", display_path(&observed.path)));
                    failure.get_or_insert_with(|| Failure::failed("file_check_failed"));
                }
                _ => {}
            }
        }
        self.set_status(warnings.join("  "));
        self.sync(window, cx);
        if let Some(request) = request {
            self.review_disk_conflicts(request, conflicts, failure, window, cx)
        } else {
            Execution::ready(failure.map_or(Ok(serde_json::Value::Null), Err))
        }
    }

    pub(in crate::grid::workspace) fn reload_active_file(
        &mut self,
        call: &Call,
        force: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        // An edit/find on the same file is already reviewed as a destructive open when
        // forced. Check the reload permission and exact opening without prompting twice.
        let captured = self.command_registry().capture(
            RELOAD.id,
            &serde_json::json!({"force":force}),
            call,
            self,
        );
        match captured {
            Ok(request) if self.current_file(request.target()) => {
                self.reload_document(request.target(), window, cx).is_ok()
            }
            _ => {
                self.set_status(i18n::text("ex.write_buffer_changed").into());
                false
            }
        }
    }

    /// Mutate the exact view or hidden buffer only. No navigation, modal input or register replay.
    pub(super) fn change_document<R>(
        &mut self,
        target: &Target,
        edit: impl FnOnce(&mut Document, bool) -> anyhow::Result<R>,
    ) -> anyhow::Result<R> {
        let missing = || anyhow::anyhow!(i18n::text("document.disk_changed"));
        let project = self
            .projects
            .project_by_scope_mut(target.project.ok_or_else(missing)?)
            .ok_or_else(missing)?;
        let number = target.buffer_number.ok_or_else(missing)?;
        let mut changed_path = None;
        let result = if let Some(pane) = target.pane {
            let editor = project.editor_by_id_mut(pane).ok_or_else(missing)?;
            let index = editor
                .buffer_index(target.buffer.ok_or_else(missing)?)
                .ok_or_else(missing)?;
            let mut result = None;
            let outcome = editor.edit_buffer(index, |vim, _| {
                let autoread = vim.autoread();
                result = Some(edit(&mut vim.doc, autoread));
                Action::None
            });
            changed_path = outcome.changed_path;
            result.ok_or_else(missing)?
        } else {
            let autoread = project
                .session_buffer(number)
                .ok_or_else(missing)?
                .vim
                .autoread();
            edit(
                project.detached_document_mut(number).ok_or_else(missing)?,
                autoread,
            )
        };
        if let Some(path) = changed_path {
            self.invalidate_transfer_history(&path);
        }
        result
    }

    pub(super) fn reload_observation(
        &mut self,
        target: &DocumentTarget,
        file: &FileObservation,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(project) = self
            .projects
            .ordered()
            .find(|p| p.plugin_scope == target.project)
        else {
            return false;
        };
        if !project.session_buffer_loaded(target.number) {
            return false;
        }
        let pending = self.pending_text_opening();
        if project.editors().any(|(_, editor)| {
            editor.buffers().iter().any(|buffer| {
                buffer.vim.doc.buffer_number() == target.number
                    && (Some(buffer.vim.doc.opening) == pending || !editor.composition().is_empty())
            })
        }) {
            self.file_changes
                .composing
                .insert((target.project, target.number));
            return false;
        }
        self.file_changes.observed = Some(Observation {
            target: target.clone(),
            file: file.clone(),
        });
        let call = Call::background([RELOAD.id]).with_target(target.request());
        let result = self
            .invoke_command(RELOAD, Reload::default(), call, window, cx)
            .into_ready();
        self.file_changes.observed = None;
        match result {
            Some(Ok(changed)) => changed,
            Some(Err(error)) if error.status == Status::Unavailable => {
                self.file_changes.force = true;
                false
            }
            _ => false,
        }
    }

    fn apply_observation(&mut self, target: &Target, observed: Observation) -> CommandResult<bool> {
        let file = &observed.file;
        let owner = FileWarningOwner::Editor(observed.target.project, observed.target.number);
        let result = self.change_document(target, |doc, autoread| {
            doc.apply_disk_observation(file, observed.target.autoread && autoread)
        });
        match result {
            Ok(DiskUpdate::Unchanged) => Ok(false),
            Ok(DiskUpdate::Reloaded | DiskUpdate::StatusChanged) => Ok(true),
            Ok(DiskUpdate::Conflict | DiskUpdate::Missing) => {
                self.queue_file_warning(
                    owner,
                    format!(
                        "{}: {}",
                        display_path(&file.path),
                        i18n::text("document.disk_changed")
                    ),
                );
                Ok(true)
            }
            Err(error) => {
                self.queue_file_warning(owner, format!("{}: {error}", display_path(&file.path)));
                Err(Failure::failed("observation_failed"))
            }
        }
    }
}

pub(super) struct DirectoryUpdate {
    owner: DirectoryOwner,
    observations: Vec<nanobug::filesystem::changes::DirectoryObservation>,
}

impl Workspace {
    pub(super) fn publish_file_changes(
        &mut self,
        publication: Publication,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if publication.batch.sequence <= self.file_changes.sequence {
            return;
        }
        self.file_changes.publication = Some(Box::new(publication));
        let result = self.invoke_command(
            CHANGES,
            NoArgs {},
            Call::background([CHANGES.id]),
            window,
            cx,
        );
        self.file_changes.publication = None;
        if result.status() != Status::Success {
            self.file_changes.force = true;
        }
    }

    pub(super) fn publish_directory_update(
        &mut self,
        owner: DirectoryOwner,
        observations: Vec<nanobug::filesystem::changes::DirectoryObservation>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        self.file_changes.directory = Some(DirectoryUpdate {
            owner,
            observations,
        });
        let result = self
            .invoke_command(
                DIRECTORY,
                NoArgs {},
                Call::background([DIRECTORY.id]),
                window,
                cx,
            )
            .into_ready();
        self.file_changes.directory = None;
        if let Some(Ok(changed)) = result {
            return changed;
        }
        self.file_changes.force = true;
        false
    }

    fn apply_directory_update(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> CommandResult<bool> {
        let stale = || Failure::unavailable("stale_directory");
        let DirectoryUpdate {
            owner,
            observations,
        } = self.file_changes.directory.take().ok_or_else(stale)?;
        match owner {
            DirectoryOwner::Project(scope, generation) => {
                let manager = self
                    .projects
                    .project_by_scope_mut(scope)
                    .and_then(|project| project.manager.as_mut())
                    .filter(|manager| manager.observation_generation() == generation)
                    .ok_or_else(stale)?;
                Ok(manager.observe_directories(&observations))
            }
            DirectoryOwner::Picker(id, generation) => {
                self.observe_picker_directories(id, generation, &observations, window, cx)
            }
        }
    }
}
