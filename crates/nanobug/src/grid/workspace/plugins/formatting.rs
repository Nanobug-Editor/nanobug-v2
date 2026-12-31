//! Version-bound format requests and the shared save/manual deadline.

mod commands;
use super::super::file_commands::PendingSave as Save;
use super::language::Response;
use super::{
    Workspace,
    rows::{Row, Target, row},
};
use crate::grid::render::MessageLevel;
pub(super) use commands::register_commands;
use gpui::{Context, Window};
use nanobug::commands::Failure;
use nanobug::{
    i18n,
    plugins::{
        edits,
        package::Provider,
        session::{Action, CallResult, ConfigScope, Formatting, Key},
    },
};
use nanobug_plugin_sdk::{Instance, Permission, PluginEvent};
use std::{
    collections::BTreeMap,
    ops::Range,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

const SAVE_WAIT: Duration = Duration::from_secs(1);
const MANUAL_WAIT: Duration = Duration::from_secs(10);

type Result = std::result::Result<CallResult, String>;

/// Only the latest task for an opening may apply a result or fulfill a waiting save.
#[derive(Default)]
pub(super) struct Tasks {
    next: u64,
    pending: BTreeMap<u64, Pending>,
    selected: BTreeMap<(u64, String), Key>,
    pub(super) choices: Option<Choices>,
}

pub(super) struct Choices {
    version: (u64, u64),
    scope: u64,
    selection: Option<Range<usize>>,
    providers: Vec<(Key, String, u64)>,
    response: Option<Response>,
}

impl Choices {
    pub(super) fn rows(&self) -> Vec<Row> {
        self.providers
            .iter()
            .map(|(key, name, _)| {
                row(
                    name,
                    nanobug::i18n::text("plugin_feedback.formatter_session"),
                    Target::Formatter(key.clone()),
                )
            })
            .collect()
    }
}

struct Pending {
    token: u64,
    project: u64,
    buffer_number: u64,
    revision: u64,
    /// The buffer can move to another path without changing its revision.
    document_path: Option<PathBuf>,
    deadline: Instant,
    provider: Key,
    generation: u64,
    selection: Option<Range<usize>>,
    save: Option<Save>,
    response: Option<Response>,
}

impl Pending {
    /// A plain save can finish while a manual formatter is still running.
    /// It publishes no new text. Keep explicit generation constraints and
    /// every check on the original document revision, route and path.
    fn check_manual(&self, ws: &Workspace) -> nanobug::commands::CommandResult<()> {
        let Some(response) = &self.response else {
            return Ok(());
        };
        let mut request = response.invocation()?.clone();
        if request.call.interactive()
            && !request.call.has_explicit_target()
            && let Some(buffer) = ws.file_buffer(&request.target)
            && buffer.vim.doc.path == self.document_path
        {
            request.target.save_generation = Some(buffer.vim.doc.save_generation());
        }
        request.revalidate(ws)
    }

    /// A save can join the same job and only shorten its existing deadline.
    fn constrain_save_deadline(&mut self, requested: Instant) {
        self.deadline = self.deadline.min(requested + SAVE_WAIT);
    }

    fn check_deadline(&self, now: Instant) -> anyhow::Result<()> {
        anyhow::ensure!(
            now < self.deadline,
            nanobug::i18n::text("plugin_feedback.formatter_timeout")
        );
        Ok(())
    }

    /// Compare the result to the document and provider originally dispatched by the editor.
    fn check_reply(
        &self,
        opening: u64,
        generation: Option<u64>,
        result: &CallResult,
        now: Instant,
    ) -> anyhow::Result<()> {
        self.check_deadline(now)?;
        anyhow::ensure!(
            result.version == Some((opening, self.revision)),
            "Document changed while the formatter was working"
        );
        anyhow::ensure!(
            generation == Some(self.generation) && result.generation == self.generation,
            "Formatter changed while the result was pending"
        );
        Ok(())
    }
}

impl Workspace {
    /// Resolve the active file's project overrides before falling back to global values.
    fn formatting_preferences(&self, project: u64, extension: &str) -> Formatting {
        let mut options = Formatting::default();
        for scope in [ConfigScope::Project(project), ConfigScope::AllProjects] {
            if let Some(config) = self.plugins.view.configurations.get(&scope)
                && let Some(format) = config.applied.formatters.get(extension)
            {
                options.provider = options.provider.or_else(|| format.provider.clone());
                options.on_save = options.on_save.or(format.on_save);
            }
        }
        options
    }

    /// List the ready format providers that accept the current file.
    fn formatters(
        &self,
        project: u64,
        path: Option<&Path>,
        filetype: Option<&str>,
        options: &Formatting,
    ) -> Vec<(Key, String, u64)> {
        let mut providers = Vec::new();
        for installed in self.plugins.view.installed.iter() {
            let manifest = &installed.release.manifest;
            if !installed.enabled
                || !installed.grants.contains(&Permission::ReadDocument)
                || !installed.grants.contains(&Permission::EditDocument)
                || options.provider.as_ref().is_some_and(|provider| {
                    *provider != manifest.identity()
                        && !nanobug::plugins::profiles::same_provider(&provider.id, &manifest.id)
                })
            {
                continue;
            }
            let namespace = manifest.identity().namespace();
            for module in &manifest.modules {
                if !module.provides.contains(&Provider::Format)
                    || !module.accepts_filetype(path, filetype)
                {
                    continue;
                }
                let key = Key {
                    namespace: namespace.clone(),
                    instance: Instance {
                        project,
                        module: module.id.clone(),
                    },
                };
                if let Some(generation) = self.language_generation(&key, Provider::Format) {
                    providers.push((
                        key,
                        format!(
                            "{} ({}) · {}",
                            manifest.display(i18n::locale().tag()).0,
                            manifest.id,
                            module.id
                        ),
                        generation,
                    ));
                }
            }
        }
        providers
    }

    /// Match a cached chooser key to `candidate`, following known package migrations.
    fn same_formatter(&self, selected: &Key, candidate: &Key) -> bool {
        if selected == candidate {
            return true;
        }
        let id = |key: &Key| {
            self.plugins
                .view
                .installed
                .iter()
                .find(|installed| {
                    installed.release.manifest.identity().namespace() == key.namespace
                })
                .map(|installed| installed.release.manifest.id.as_str())
        };
        selected.instance.project == candidate.instance.project
            && id(selected)
                .zip(id(candidate))
                .is_some_and(|(a, b)| nanobug::plugins::profiles::same_provider(a, b))
    }

    pub(in crate::grid::workspace) fn format_before_save(
        &mut self,
        save: Save,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.start_format(None, Some(save), None, None, window, cx);
    }

    fn cancel_format(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(project) = self.projects.active_project() else {
            return;
        };
        let opening = project.editor.vim().doc.opening;
        if let Some(job) = self.plugins.formatting.pending.get_mut(&opening) {
            if let Some(mut response) = job.response.take() {
                response.finish(Err(Failure::cancelled()));
            }
            if job.save.is_none() {
                let owner = (job.project, job.buffer_number);
                self.take_format(opening, window, cx);
                self.editor_notice(
                    owner,
                    MessageLevel::Info,
                    i18n::text("plugin_feedback.format_cancelled").into(),
                    window,
                    cx,
                );
                self.sync(window, cx);
                return;
            }
            let token = job.token;
            self.finish_format(
                opening,
                token,
                Err(nanobug::i18n::text("plugin_feedback.format_cancelled").into()),
                window,
                cx,
            );
        }
    }

    fn take_format(
        &mut self,
        opening: u64,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<Pending> {
        let job = self.plugins.formatting.pending.remove(&opening)?;
        self.editor_progress((job.project, job.buffer_number), "", window, cx);
        Some(job)
    }

    fn reject_manual_format(
        &mut self,
        response: &mut Response,
        error: Failure,
        message: &str,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        if let Ok(request) = response.invocation() {
            self.editor_failure(request, &error, message.into(), window, cx);
        }
        response.finish(Err(error));
    }

    fn start_format(
        &mut self,
        selection: Option<Range<usize>>,
        save: Option<Save>,
        selected: Option<Key>,
        mut response: Option<Response>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let requested = Instant::now();
        let (scope, vim) = if let Some(save) = &save {
            let Some(buffer) = self.file_buffer(&save.target) else {
                return;
            };
            (save.target.project.unwrap(), &buffer.vim)
        } else if let Some(project) = self.projects.active_project() {
            (project.plugin_scope, project.editor.vim())
        } else {
            return;
        };
        let doc = &vim.doc;
        let (opening, revision) = (doc.opening, doc.revision);
        let buffer_number = doc.buffer_number();
        let document_path = doc.path.clone();
        let path = save
            .as_ref()
            .and_then(|save| save.path.as_deref())
            .or(doc.path.as_deref());
        let extension = path.and_then(file_extension).unwrap_or_default();
        let options = self.formatting_preferences(scope, &extension);
        if options.on_save != Some(true)
            && let Some(save) = save
        {
            self.finish_save(save, Ok(None), window, cx);
            return;
        }
        let filetype = vim.filetype_override();
        let mut providers = self.formatters(scope, path, filetype.as_deref(), &options);
        if let Some(selected) = &selected {
            providers.retain(|(key, _, _)| key == selected);
        } else if let Some(previous) = self
            .plugins
            .formatting
            .selected
            .get(&(scope, extension.clone()))
            && options
                .provider
                .as_ref()
                .is_none_or(|identity| identity.namespace() == previous.namespace)
        {
            providers.retain(|(key, _, _)| self.same_formatter(previous, key));
        }
        let (provider, generation) = match providers.as_slice() {
            [(key, _, generation)] => (key.clone(), *generation),
            [_, _, ..] if save.is_none() => {
                self.plugins.formatting.choices = Some(Choices {
                    version: (opening, revision),
                    scope,
                    selection,
                    providers,
                    response,
                });
                self.plugins.open = true;
                self.plugins.manager.selection = 0;
                self.plugins.manager.offset = 0;
                self.plugin_refresh(window, cx);
                return;
            }
            _ => {
                let error = if providers.is_empty() {
                    nanobug::i18n::text("plugin_feedback.formatter_none")
                } else {
                    nanobug::i18n::text("plugin_feedback.formatter_default")
                };
                if let Some(save) = save {
                    self.take_format(opening, window, cx);
                    self.finish_save(save, Err(error.into()), window, cx);
                } else if let Some(done) = response.as_mut() {
                    self.reject_manual_format(
                        done,
                        Failure::unavailable("formatter_unavailable"),
                        error,
                        window,
                        cx,
                    );
                }
                return;
            }
        };
        if doc.text.len() > nanobug_plugin_sdk::MAX_DOCUMENT_BYTES {
            let error = nanobug::i18n::text("plugin_feedback.snapshot_limit");
            if let Some(save) = save {
                self.take_format(opening, window, cx);
                self.finish_save(save, Err(error.into()), window, cx);
            } else if let Some(done) = response.as_mut() {
                self.reject_manual_format(
                    done,
                    Failure::unavailable("document_too_large"),
                    error,
                    window,
                    cx,
                );
            }
            return;
        }
        let wait = if save.is_some() {
            SAVE_WAIT
        } else {
            MANUAL_WAIT
        };
        let deadline = requested + wait;
        let snapshot = std::sync::Arc::new(super::snapshot_from(doc));
        if let Some(prior) = self.plugins.formatting.pending.get_mut(&opening) {
            if prior.project == scope
                && prior.revision == revision
                && prior.document_path == document_path
                && prior.selection == selection
                && prior.provider == provider
                && prior.generation == generation
                && prior.save.as_ref().and_then(|save| save.path.as_ref())
                    == save.as_ref().and_then(|save| save.path.as_ref())
            {
                if let Some(save) = save {
                    prior.save = Some(save);
                    prior.constrain_save_deadline(requested);
                    let (token, deadline) = (prior.token, prior.deadline);
                    self.watch_format_deadline(opening, token, deadline, window, cx);
                } else if let Some(done) = response.as_mut() {
                    done.finish(Err(Failure::unavailable("format_in_progress")));
                }
                return;
            }
            if save.is_none() && prior.save.is_some() {
                if let Some(done) = response.as_mut() {
                    self.reject_manual_format(
                        done,
                        Failure::unavailable("format_save_pending"),
                        i18n::text("plugin_feedback.formatter_save_wait"),
                        window,
                        cx,
                    );
                }
                return;
            }
        }
        self.take_format(opening, window, cx);
        self.sync_plugin_projects();
        let (reply, receive) = async_channel::bounded(1);
        let event = PluginEvent::Format {
            selection: selection.as_ref().map(|range| [range.start, range.end]),
            path: save.as_ref().and_then(|save| save.path.clone()),
        };
        let queued = self.plugins.session.as_ref().is_some_and(|session| {
            session
                .send(Action::FormatDocument {
                    key: provider.clone(),
                    event,
                    snapshot,
                    reply,
                    timeout: deadline.saturating_duration_since(Instant::now()),
                })
                .is_ok()
        });
        if !queued {
            let error = i18n::text("plugin_feedback.formatter_unavailable");
            if let Some(save) = save {
                self.finish_save(save, Err(error.into()), window, cx);
            } else if let Some(done) = response.as_mut() {
                self.reject_manual_format(
                    done,
                    Failure::failed("formatter_queue_unavailable"),
                    error,
                    window,
                    cx,
                );
            }
            return;
        }
        if let Some(selected) = selected {
            self.plugins
                .formatting
                .selected
                .insert((scope, extension), selected);
        }
        self.plugins.formatting.next += 1;
        let token = self.plugins.formatting.next;
        self.plugins.formatting.pending.insert(
            opening,
            Pending {
                token,
                project: scope,
                buffer_number,
                revision,
                document_path,
                deadline,
                provider,
                generation,
                selection,
                save,
                response,
            },
        );
        self.editor_progress(
            (scope, buffer_number),
            i18n::text("plugin_feedback.formatting"),
            window,
            cx,
        );
        self.watch_format_deadline(opening, token, deadline, window, cx);
        cx.spawn_in(window, async move |workspace, cx| {
            let result = receive.recv().await.unwrap_or_else(|_| {
                Err(nanobug::i18n::text("plugin_feedback.formatter_stopped").into())
            });
            let _ = cx.update(|window, cx| {
                workspace.update(cx, |workspace, cx| {
                    workspace.finish_format(opening, token, result, window, cx);
                })
            });
        })
        .detach();
    }

    pub(super) fn choose_formatter(
        &mut self,
        key: Key,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(mut choices) = self.plugins.formatting.choices.take() else {
            return;
        };
        self.plugins.open = false;
        if let Some(response) = choices.response.as_mut()
            && let Err(error) = response.check(self)
        {
            self.reject_manual_format(
                response,
                error,
                i18n::text("plugin_feedback.formatter_changed"),
                window,
                cx,
            );
            return;
        }
        if !choices.providers.iter().any(|(offered, _, generation)| {
            offered == &key && self.language_generation(&key, Provider::Format) == Some(*generation)
        }) {
            if let Some(done) = choices.response.as_mut() {
                self.reject_manual_format(
                    done,
                    Failure::unavailable("formatter_unavailable"),
                    i18n::text("plugin_feedback.formatter_unavailable"),
                    window,
                    cx,
                );
            }
            return;
        }
        if self.projects.active_project().is_none_or(|project| {
            let doc = &project.editor.vim().doc;
            project.plugin_scope != choices.scope || (doc.opening, doc.revision) != choices.version
        }) {
            if let Some(done) = choices.response.as_mut() {
                self.reject_manual_format(
                    done,
                    Failure::unavailable("stale_formatter"),
                    i18n::text("plugin_feedback.formatter_changed"),
                    window,
                    cx,
                );
            }
            return;
        }
        self.start_format(
            choices.selection,
            None,
            Some(key),
            choices.response,
            window,
            cx,
        );
    }

    fn watch_format_deadline(
        &self,
        opening: u64,
        token: u64,
        deadline: Instant,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let timer = super::deadline::timeout(cx.background_executor(), deadline);
        cx.spawn_in(window, async move |workspace, cx| {
            timer.await;
            let _ = cx.update(|window, cx| {
                workspace.update(cx, |workspace, cx| {
                    workspace.finish_format(
                        opening,
                        token,
                        Err(nanobug::i18n::text("plugin_feedback.formatter_timeout").into()),
                        window,
                        cx,
                    );
                })
            });
        })
        .detach();
    }

    fn finish_format(
        &mut self,
        opening: u64,
        token: u64,
        result: Result,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self
            .plugins
            .formatting
            .pending
            .get(&opening)
            .is_none_or(|job| job.token != token)
        {
            return;
        }
        let mut job = self
            .take_format(opening, window, cx)
            .expect("current format task");
        let owner = (job.project, job.buffer_number);
        // Save and manual callers have separate authority. A cancelled or
        // stale manual request cannot prevent an independently valid save.
        if let Err(error) = job.check_manual(self)
            && let Some(done) = job.response.as_mut()
        {
            if job.save.is_none() {
                if error.status == nanobug::commands::Status::Cancelled {
                    self.editor_notice(
                        owner,
                        MessageLevel::Info,
                        i18n::text("plugin_feedback.format_cancelled").into(),
                        window,
                        cx,
                    );
                } else if let Ok(request) = done.invocation() {
                    self.editor_failure(
                        request,
                        &error,
                        i18n::text("plugin_feedback.format_stale").into(),
                        window,
                        cx,
                    );
                }
            }
            done.finish(Err(error));
            job.response = None;
            if job.save.is_none() {
                self.sync(window, cx);
                return;
            }
        }
        let mut changed_path = None;
        let outcome = (|| -> anyhow::Result<Option<String>> {
            let result = result.map_err(anyhow::Error::msg)?;
            let generation = self.language_generation(&job.provider, Provider::Format);
            job.check_reply(opening, generation, &result, Instant::now())?;
            if let Some(error) = result.output.format_error {
                let summary: String = error
                    .chars()
                    .filter(|c| !c.is_control())
                    .take(300)
                    .collect();
                anyhow::bail!("{summary}");
            }
            if let Some(save) = &job.save {
                let buffer = self
                    .file_buffer(&save.target)
                    .ok_or_else(|| anyhow::anyhow!("Document was closed"))?;
                let updated =
                    edits::prepare(&buffer.vim.doc, result.version, result.output.edits, None)?;
                job.check_deadline(Instant::now())?;
                return Ok(Some(updated));
            }
            let project = self
                .projects
                .iter_mut()
                .find(|project| project.plugin_scope == job.project)
                .ok_or_else(|| anyhow::anyhow!("Project was closed"))?;
            let (pane, index) = project
                .document_owner(opening)
                .ok_or_else(|| anyhow::anyhow!("Document was closed"))?;
            let editor = project.editor_by_id_mut(pane).expect("retained editor");
            let doc = &editor.buffers()[index].vim.doc;
            anyhow::ensure!(
                doc.path == job.document_path,
                "Document path changed while the formatter was working"
            );
            let updated = edits::prepare(
                doc,
                result.version,
                result.output.edits,
                job.selection.clone(),
            )?;
            // Validation is part of the same manual or save budget.
            job.check_deadline(Instant::now())?;
            if doc.text != updated {
                changed_path = doc.path.clone();
                editor.edit_buffer(index, |vim, _| {
                    edits::apply(&mut vim.doc, &updated);
                    nanobug::vim::Action::None
                });
            }
            Ok(None)
        })();
        if let Some(path) = changed_path {
            for manager in self
                .projects
                .iter_mut()
                .filter_map(|project| project.manager.as_mut())
            {
                manager.invalidate_history(&path);
            }
        }
        if let Some(save) = &job.save
            && let Some(done) = job.response.as_mut()
            && let Err(error) = save.validate(self)
        {
            done.finish(Err(error));
            job.response = None;
        }
        let command_result = outcome.as_ref().map(|_| ()).map_err(|error| {
            let failure = Failure::failed("format_failed");
            if let Some(done) = &job.response
                && let Ok(request) = done.invocation()
            {
                if job.save.is_some() {
                    // A joined provider failure is explained by the write result below.
                    self.notifications.mark_reported(request, &failure);
                } else {
                    self.editor_failure(request, &failure, format!("{error:#}"), window, cx);
                }
            }
            failure
        });
        if let Some(save) = job.save {
            self.finish_save(
                save,
                outcome.map_err(|error| format!("{error:#}")),
                window,
                cx,
            );
        } else {
            if command_result.is_ok() {
                self.editor_notice(
                    owner,
                    MessageLevel::Info,
                    i18n::text("plugin_feedback.formatted").into(),
                    window,
                    cx,
                );
            }
            self.sync(window, cx);
        }
        if let Some(mut done) = job.response {
            if command_result.is_ok() {
                done.record_edit(self);
            }
            done.finish(command_result);
        }
    }
}

pub(super) fn file_extension(path: &Path) -> Option<String> {
    path.extension()?.to_str().map(str::to_ascii_lowercase)
}

#[cfg(test)]
mod tests {
    use super::*;
    use nanobug_plugin_sdk::Output;

    fn manual(requested: Instant) -> Pending {
        Pending {
            token: 1,
            project: 2,
            buffer_number: 8,
            revision: 3,
            document_path: None,
            deadline: requested + MANUAL_WAIT,
            provider: Key {
                namespace: "test".into(),
                instance: Instance {
                    project: 2,
                    module: "format".into(),
                },
            },
            generation: 4,
            selection: None,
            save: None,
            response: None,
        }
    }

    #[test]
    fn save_join_only_shortens_the_original_format_deadline() {
        let requested = Instant::now();
        let mut job = manual(requested);
        job.constrain_save_deadline(requested + Duration::from_secs(3));
        assert_eq!(job.deadline, requested + Duration::from_secs(4));
        job.constrain_save_deadline(requested + Duration::from_millis(3_500));
        assert_eq!(job.deadline, requested + Duration::from_secs(4));

        let mut almost_finished = manual(requested);
        almost_finished.constrain_save_deadline(requested + Duration::from_millis(9_500));
        assert_eq!(almost_finished.deadline, requested + MANUAL_WAIT);
        assert!(
            job.check_deadline(requested + Duration::from_millis(3_999))
                .is_ok()
        );
        assert!(
            job.check_deadline(requested + Duration::from_secs(4))
                .is_err()
        );
    }

    #[test]
    fn formatter_reply_needs_the_dispatched_document_and_live_provider() {
        let now = Instant::now();
        let job = manual(now);
        let mut result = CallResult {
            panel: None,
            generation: 4,
            version: Some((5, 3)),
            output: Output::default(),
        };
        assert!(job.check_reply(5, Some(4), &result, now).is_ok());
        assert!(job.check_reply(6, Some(4), &result, now).is_err());
        assert!(job.check_reply(5, Some(7), &result, now).is_err());
        assert!(
            job.check_reply(5, Some(4), &result, now + MANUAL_WAIT)
                .is_err()
        );
        result.version = Some((5, 4));
        assert!(job.check_reply(5, Some(4), &result, now).is_err());
    }
}
