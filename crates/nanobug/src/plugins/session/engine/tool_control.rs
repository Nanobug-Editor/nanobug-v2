//! Link native tool work to the installed plugin, project, and current module.
use super::services::ToolCall;
use crate::{
    commands::{CommandResult, Failure},
    plugins::session::{PackageOperation, PackageRequest},
};

use super::{Backoff, CallKind, Engine, Key, ResultEvent};
use crate::plugins::{
    package::{Installed, ToolDecl},
    tools::{
        self, Run, Source,
        background::{BackgroundProcess, BackgroundToolPhase, BackgroundToolStatus, Executable},
    },
};
use anyhow::{Context, Result, ensure};
use nanobug_plugin_sdk::{Permission, ServiceResult};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

const MAX_BACKGROUND_TOOLS: usize = 8;
const CLOSE_DRAIN_TIMEOUT: Duration = Duration::from_secs(30);

/// A close acknowledgement held until the scope's confirmed operations settle.
pub(super) struct CloseDrain {
    reply: async_channel::Sender<Result<(), String>>,
    deadline: Instant,
}

/// One rebuildable service and its independent recovery allowance.
pub(super) struct BackgroundJob {
    source: Source,
    running: Option<BackgroundProcess>,
    launching: Option<(u64, Arc<AtomicBool>)>,
    backoff: Backoff,
    recovering: bool,
    verified: Option<Executable>,
    memory_pause: Option<u64>,
}

impl BackgroundJob {
    fn new(source: Source) -> Self {
        Self {
            source,
            running: None,
            launching: None,
            backoff: Backoff::default(),
            recovering: false,
            verified: None,
            memory_pause: None,
        }
    }

    fn suspend(&mut self) {
        self.running.take();
        if let Some((_, cancelled)) = &self.launching {
            cancelled.store(true, Ordering::Release);
        }
    }

    fn fail(&mut self, now: Instant) {
        self.running.take();
        self.recovering = true;
        if self.verified.is_some() {
            self.backoff.failed(now);
        } else {
            // A process that never acknowledged the safe protocol must not be replayed.
            self.backoff.paused = true;
        }
    }

    fn paused(&self) -> bool {
        self.backoff.paused() || self.memory_pause.is_some()
    }

    fn retry(&mut self) {
        self.backoff = Backoff::default();
        self.recovering = false;
        self.verified = None;
        self.memory_pause = None;
    }

    fn status(&self) -> BackgroundToolStatus {
        let phase = if self.paused() {
            BackgroundToolPhase::Paused
        } else if self.recovering {
            BackgroundToolPhase::Recovering
        } else {
            BackgroundToolPhase::Starting
        };
        BackgroundToolStatus {
            memory_paused: self.memory_pause.is_some(),
            private_bytes: self.memory_pause,
            ..BackgroundToolStatus::idle(phase)
        }
    }
}

impl Drop for BackgroundJob {
    fn drop(&mut self) {
        self.suspend();
    }
}

impl Engine {
    pub(super) fn drain_for_close(
        &mut self,
        project: Option<u64>,
        reply: async_channel::Sender<Result<(), String>>,
    ) {
        // UI cancellation may precede this queued action or the next drain-advancement tick.
        if reply.is_closed() {
            return;
        }
        if self
            .close_drains
            .get(&project)
            .is_some_and(|drain| !drain.reply.is_closed())
        {
            let _ = reply.try_send(Err(
                "This scope is already waiting for plugin operations".into()
            ));
            return;
        }
        self.close_drains.insert(
            project,
            CloseDrain {
                reply,
                deadline: Instant::now() + CLOSE_DRAIN_TIMEOUT,
            },
        );
    }

    pub(super) fn is_draining(&self, project: u64) -> bool {
        // Release the command gate immediately when its UI acknowledgement is canceled.
        [None, Some(project)].iter().any(|scope| {
            self.close_drains
                .get(scope)
                .is_some_and(|drain| !drain.reply.is_closed())
        })
    }

    pub(super) fn advance_close_drains(&mut self) {
        if self.close_drains.is_empty() {
            return;
        }
        let now = Instant::now();
        let mut drains = std::mem::take(&mut self.close_drains);
        drains.retain(|&project, drain| {
            if drain.reply.is_closed() {
                return false;
            }
            let pending = self.close_work_pending(project);
            if pending && now < drain.deadline {
                return true;
            }
            let result = if pending {
                Err(
                    "Plugin operations are still running. Try closing again after they settle."
                        .into(),
                )
            } else {
                Ok(())
            };
            let _ = drain.reply.try_send(result);
            false
        });
        self.close_drains = drains;
    }

    fn close_work_pending(&self, project: Option<u64>) -> bool {
        self.has_native_writes(project, None)
            // A completed tool may still be in its authorized guest callback. Keep the gate
            // until those callbacks settle, so a late continuation cannot resume after the ACK.
            || self.requests.continuations.iter().any(|((owner, _, _), authority)| {
                project.is_none_or(|scope| scope == owner.instance.project)
                    && authority.is_some_and(|(user, _, _)| user)
            })
            || self.lifecycle.runtimes.iter().any(|(namespace, runtime)| {
                runtime.calls.values().any(|call| {
                    matches!(call.kind, CallKind::UserContinuation { .. })
                        && project.is_none_or(|scope| scope == call.instance.project)
                }) || self.records.get(namespace).is_some_and(|record| {
                    record.grants.contains(&Permission::RunTool)
                        && record
                            .release
                            .manifest
                            .tools
                            .values()
                            .any(|tool| tool.background.is_none())
                }) && runtime.calls.values().any(|call| {
                    call.kind == CallKind::User
                        && project.is_none_or(|scope| scope == call.instance.project)
                })
            })
    }

    /// Check accepted one-shot writes in an Apply or close scope.
    pub(super) fn has_native_writes(&self, project: Option<u64>, namespace: Option<&str>) -> bool {
        self.tool_writes.keys().any(|owner| {
            project.is_none_or(|scope| scope == owner.instance.project)
                && namespace.is_none_or(|name| name == owner.namespace)
        })
    }

    pub(super) fn finish_tool_write(&mut self, owner: &Key) {
        if let Some(count) = self.tool_writes.get_mut(owner) {
            *count -= 1;
            if *count == 0 {
                self.tool_writes.remove(owner);
            }
        }
    }

    fn configured_tool_path(
        &self,
        key: &Key,
        record: &Installed,
        declaration: &ToolDecl,
    ) -> Option<String> {
        let setting = declaration.path_setting.as_ref()?;
        let settings = self.config.settings(
            key.instance.project,
            &key.namespace,
            &record.release.manifest,
        );
        settings
            .get(setting)?
            .as_str()
            .filter(|value| !value.is_empty())
            .map(str::to_owned)
    }

    pub(super) fn tool_source(
        &mut self,
        key: &Key,
        tool: &str,
        user_event: bool,
    ) -> Result<Source> {
        ensure!(
            user_event
                && !self.installation.busy(&key.namespace)
                && self.lifecycle.wanted.contains_key(key),
            "Native tools require an explicit command for a permitted module"
        );
        let record = Arc::clone(
            self.records
                .get(&key.namespace)
                .context("Plugin is unavailable")?,
        );
        ensure!(
            record.enabled && record.grants.contains(&Permission::RunTool),
            "Native tool access is not granted"
        );
        let declaration = record
            .release
            .manifest
            .tools
            .get(tool)
            .cloned()
            .context("Undeclared native tool")?;
        let project = self
            .projects
            .get(&key.instance.project)
            .context("Project was closed")?
            .clone();
        self.request_project_trust(project.id);
        ensure!(
            self.trust.decision(&project.root) == Some(true),
            "Project is in Restricted Mode. Open Project Trust to enable native tools."
        );
        let configured_path = self.configured_tool_path(key, &record, &declaration);
        Ok(Source {
            store: self.store.clone(),
            record,
            declaration,
            configured_path,
            project: project.root.clone(),
            closed: Arc::clone(self.project_flags.entry(key.instance.project).or_default()),
        })
    }

    pub(super) fn run_tool(
        &mut self,
        ToolCall {
            key,
            generation,
            token,
            user_event,
        }: ToolCall,
        tool: String,
        args: Vec<String>,
        stdin: Option<String>,
    ) {
        if self.config_apply_waits_for(&key) {
            self.tool_reply(
                key,
                generation,
                token,
                Err(
                    "Configuration is waiting for plugin writes to finish. Try again after Apply."
                        .into(),
                ),
            );
            return;
        }
        let source = self
            .tool_source(&key, &tool, user_event)
            .and_then(|source| {
                tools::check_args(&args)?;
                ensure!(
                    source.declaration.background.is_none(),
                    "Use StartBackgroundTool for a declared background service"
                );
                Ok(source)
            });
        let source = match source {
            Ok(source) => source,
            Err(error) => {
                self.tool_reply(key, generation, token, Err(format!("{error:#}")));
                return;
            }
        };
        let finish = self.finish.clone();
        let owner = key.clone();
        if self.tool_io.submit(move || {
            let value = source
                .executable()
                .and_then(|executable| {
                    // The negotiated large-document contract keeps legacy tool output bounds unchanged.
                    let output_limit = if source
                        .record
                        .release
                        .manifest
                        .experiments
                        .get("native_panel")
                        .is_some_and(|contract| {
                            nanobug_plugin_sdk::panel::supports_large_documents(contract)
                        }) {
                        8 * 1024 * 1024
                    } else {
                        256 * 1024
                    };
                    let run = Run {
                        profile: source.store.state_root().to_path_buf(),
                        namespace: owner.namespace.clone(),
                        tool,
                        project: source.project,
                        executable: executable.path().to_path_buf(),
                        args,
                        closed: source.closed,
                        timeout: Duration::from_secs(30),
                    };
                    let result = if stdin.is_some() {
                        tools::execute_input_bounded(run, stdin, output_limit)
                    } else {
                        tools::execute(run)
                    };
                    drop(executable);
                    result
                })
                .map_err(|error| format!("{error:#}"));
            let _ = finish.send(ResultEvent::Tool(
                owner,
                generation,
                ServiceResult { token, value },
            ));
        }) {
            *self.tool_writes.entry(key.clone()).or_default() += 1;
            *self
                .requests
                .service_pending
                .entry(key.namespace)
                .or_default() += 1;
        } else {
            self.tool_reply(
                key,
                generation,
                token,
                Err("Native tool queue is busy".into()),
            );
        }
    }

    pub(super) fn start_background_tool(
        &mut self,
        key: Key,
        generation: u64,
        token: u32,
        user_event: bool,
        tool: String,
    ) {
        let value = (|| -> Result<Value> {
            let source = self.tool_source(&key, &tool, user_event)?;
            ensure!(
                source.declaration.background.is_some(),
                "Native tool is not a declared background service"
            );
            let address = (key.clone(), tool);
            ensure!(
                self.backgrounds.contains_key(&address)
                    || self.backgrounds.len() < MAX_BACKGROUND_TOOLS,
                "Background tool limit reached"
            );
            let job = self
                .backgrounds
                .entry(address)
                .or_insert_with(|| BackgroundJob::new(source));
            if job.paused() {
                job.retry();
            }
            let status = job.running.as_ref().map_or_else(
                || job.status(),
                |process| {
                    process
                        .current(
                            &self.projects[&key.instance.project],
                            job.source.record.grants.contains(&Permission::ReadDocument),
                        )
                        .0
                },
            );
            Ok(json!({ "status": status }))
        })()
        .map_err(|error| error.to_string());
        self.tool_reply(key, generation, token, value);
    }

    pub(super) fn background_tool_status(
        &mut self,
        key: Key,
        generation: u64,
        token: u32,
        tool: String,
    ) {
        *self
            .requests
            .service_pending
            .entry(key.namespace.clone())
            .or_default() += 1;
        // Evaluate the result when the reply is dispatched using the latest host snapshots.
        let _ = self.finish.send(ResultEvent::BackgroundToolStatus(
            key, generation, token, tool,
        ));
    }

    pub(super) fn current_background_tool_status(
        &self,
        key: &Key,
        tool: String,
    ) -> std::result::Result<Value, String> {
        (|| -> Result<Value> {
            let job = self
                .backgrounds
                .get(&(key.clone(), tool))
                .context("Background tool was not started")?;
            ensure!(
                self.background_is_authorized(key, job),
                "Background tool is no longer permitted"
            );
            let (status, result) = if !self.lifecycle.wanted.contains_key(key)
                || self.installation.busy(&key.namespace)
            {
                (
                    BackgroundToolStatus::idle(BackgroundToolPhase::Suspended),
                    None,
                )
            } else if let Some(process) = &job.running {
                process.current(
                    &self.projects[&key.instance.project],
                    job.source.record.grants.contains(&Permission::ReadDocument),
                )
            } else {
                (job.status(), None)
            };
            Ok(json!({ "status": status, "result": result }))
        })()
        .map_err(|error| error.to_string())
    }

    pub(super) fn tool_reply(
        &mut self,
        key: Key,
        generation: u64,
        token: u32,
        value: std::result::Result<Value, String>,
    ) {
        if let Err(error) = &value {
            self.log(&key.namespace, error);
        }
        *self
            .requests
            .service_pending
            .entry(key.namespace.clone())
            .or_default() += 1;
        let _ = self.finish.send(ResultEvent::Service(
            key,
            generation,
            ServiceResult { token, value },
        ));
    }

    fn background_is_authorized(&self, key: &Key, job: &BackgroundJob) -> bool {
        self.enabled
            && !job.source.closed.load(Ordering::Acquire)
            && self.records.get(&key.namespace).is_some_and(|record| {
                record.enabled
                    && record.release.digest == job.source.record.release.digest
                    && record.grants == job.source.record.grants
                    && self.configured_tool_path(key, record, &job.source.declaration)
                        == job.source.configured_path
            })
            && self
                .projects
                .get(&key.instance.project)
                .is_some_and(|project| {
                    project.root == job.source.project
                        && self.trust.decision(&project.root) == Some(true)
                })
    }

    pub(super) fn retry_background_tool(&mut self, key: Key, tool: String) -> bool {
        let address = (key, tool);
        if !self.lifecycle.wanted.contains_key(&address.0)
            || self.installation.busy(&address.0.namespace)
            || !self
                .backgrounds
                .get(&address)
                .is_some_and(|job| self.background_is_authorized(&address.0, job))
        {
            self.message(crate::i18n::text("plugin_feedback.tool_unavailable"));
            return false;
        }
        if let Some(job) = self.backgrounds.get_mut(&address)
            && job.paused()
        {
            job.retry();
            return true;
        }
        false
    }

    pub(super) fn advance_background_tools(&mut self) {
        let mut statuses = BTreeMap::<Key, BTreeMap<String, BackgroundToolStatus>>::new();
        for ((key, tool), mut job) in std::mem::take(&mut self.backgrounds) {
            if !self.background_is_authorized(&key, &job) {
                continue;
            }
            let status = if !self.lifecycle.wanted.contains_key(&key)
                || self.installation.busy(&key.namespace)
            {
                job.suspend();
                BackgroundToolStatus::idle(BackgroundToolPhase::Suspended)
            } else {
                self.advance_background_tool(&key, &tool, &mut job)
            };
            statuses
                .entry(key.clone())
                .or_default()
                .insert(tool.clone(), status);
            self.backgrounds.insert((key, tool), job);
        }
        if self.view.background_tools != statuses {
            self.view.background_tools = statuses;
            self.changed = true;
        }
    }

    fn advance_background_tool(
        &mut self,
        key: &Key,
        tool: &str,
        job: &mut BackgroundJob,
    ) -> BackgroundToolStatus {
        let now = Instant::now();
        if let Some(process) = &mut job.running {
            if let Some(bytes) = process.sample_memory(now) {
                return self.pause_tool_memory(key, tool, job, bytes);
            }
            let revision = self.next();
            let project = &self.projects[&key.instance.project];
            let read_document = job.source.record.grants.contains(&Permission::ReadDocument);
            match process.advance(project, read_document, revision, now) {
                Ok(()) => {
                    if job.verified.is_none() && process.acknowledged_snapshot() {
                        job.verified = Some(process.executable.clone());
                    }
                    return process.current(project, read_document).0;
                }
                Err(error) => {
                    if let Some(bytes) = process.reclaiming() {
                        return self.pause_tool_memory(key, tool, job, bytes);
                    }
                    job.fail(now);
                    self.log(&key.namespace, &format!("Background tool {tool}: {error}"));
                }
            }
        }
        if job.launching.is_none() && !job.paused() && job.backoff.ready(now) {
            let id = self.next();
            let cancelled = Arc::new(AtomicBool::new(false));
            let mut source = job.source.clone();
            source.closed = Arc::clone(&cancelled);
            let args = source
                .declaration
                .background
                .as_ref()
                .expect("background declaration")
                .args
                .clone();
            let finish = self.finish.clone();
            let owner = key.clone();
            let name = tool.to_owned();
            let expected = job.verified.clone();
            if self.tool_io.submit(move || {
                let result = BackgroundProcess::start(&source, &args, expected.as_ref());
                let _ = finish.send(ResultEvent::BackgroundToolStarted(owner, name, id, result));
            }) {
                job.launching = Some((id, cancelled));
                *self
                    .requests
                    .service_pending
                    .entry(key.namespace.clone())
                    .or_default() += 1;
            }
        }
        job.status()
    }

    fn pause_tool_memory(
        &mut self,
        key: &Key,
        tool: &str,
        job: &mut BackgroundJob,
        bytes: u64,
    ) -> BackgroundToolStatus {
        job.suspend();
        job.memory_pause = Some(bytes);
        self.log(
            &key.namespace,
            &format!("Background tool {tool} exceeded its memory budget and was paused"),
        );
        job.status()
    }

    pub(super) fn background_tool_started(
        &mut self,
        key: Key,
        tool: String,
        id: u64,
        result: Result<BackgroundProcess>,
    ) {
        if let Some(count) = self.requests.service_pending.get_mut(&key.namespace) {
            *count -= 1;
            if *count == 0 {
                self.requests.service_pending.remove(&key.namespace);
            }
        }
        let Some(job) = self.backgrounds.get_mut(&(key.clone(), tool.clone())) else {
            return;
        };
        if job
            .launching
            .as_ref()
            .is_none_or(|(current, _)| *current != id)
        {
            return;
        }
        let (_, cancelled) = job.launching.take().expect("matching tool launch");
        if cancelled.load(Ordering::Acquire) {
            return;
        }
        match result {
            Ok(process) => job.running = Some(process),
            Err(error) => {
                job.fail(Instant::now());
                self.log(
                    &key.namespace,
                    &format!("Could not start background tool {tool}: {error:#}"),
                );
            }
        }
    }

    pub(super) fn validate_operation_review(&self, request: &PackageRequest) -> CommandResult<()> {
        if request.cancellation.is_cancelled() {
            return Err(Failure::cancelled());
        }
        if let PackageOperation::ReviewOperations {
            namespace,
            digest,
            retained,
        } = &request.operation
        {
            let release = if *retained {
                self.view
                    .retained
                    .get(namespace)
                    .filter(|_| !self.records.contains_key(namespace))
            } else {
                self.records.get(namespace).map(|record| &record.release)
            };
            if release.is_some_and(|release| release.digest == *digest) {
                return Ok(());
            }
        }
        Err(Failure::unavailable("package_changed"))
    }

    pub(super) fn request_operation_review(
        &mut self,
        namespace: String,
        mut request: Option<PackageRequest>,
    ) {
        if let Some(pending) = &request
            && let Err(error) = self.validate_operation_review(pending)
        {
            self.installation
                .queue_receipt(pending.reply.clone(), Err(error));
            self.changed = true;
            return;
        }
        if !self.records.contains_key(&namespace) && !self.view.retained.contains_key(&namespace) {
            self.message(crate::i18n::text("plugin_feedback.history_unavailable"));
            return;
        }
        let id = self.next();
        let owner = namespace.clone();
        let profile = self.store.state_root().to_path_buf();
        let finish = self.finish.clone();
        if self.tool_io.submit(move || {
            let result = super::OperationsReview {
                tools: tools::review(&profile, &owner),
                files: crate::plugins::file_operations::review(&profile, &owner),
            };
            let _ = finish.send(ResultEvent::ToolOperations(id, owner, result));
        }) {
            if let Some(previous) = self.tool_review.take()
                && let Some(old) = previous.request
            {
                // Follow the latest automatic refresh for this owner, but never a later user.
                if request.is_none() && previous.namespace == namespace {
                    request = Some(old);
                } else {
                    self.installation
                        .queue_receipt(old.reply, Err(Failure::cancelled()));
                    self.changed = true;
                }
            }
            self.tool_review = Some(PendingReview {
                id,
                namespace,
                request,
            });
        } else {
            if let Some(request) = request {
                self.installation
                    .queue_receipt(request.reply, Err(Failure::unavailable("tool_queue_busy")));
            }
            self.message(crate::i18n::text("plugin_feedback.tool_queue_busy"));
        }
    }
}

pub(super) struct PendingReview {
    pub(super) id: u64,
    pub(super) namespace: String,
    pub(super) request: Option<PackageRequest>,
}

#[cfg(test)]
mod close_tests {
    use super::*;
    use crate::plugins::{package::InstallStore, session::Action};

    /// UI cancellation can race the next command batch before close drains are advanced.
    #[test]
    fn canceled_close_unseals_commands_and_accepts_immediate_retry() {
        let directory = tempfile::tempdir().unwrap();
        let mut engine = Engine::new(InstallStore::new(directory.path().join("plugins")), false);
        for scope in [None, Some(7)] {
            let (first, canceled) = async_channel::bounded(1);
            engine.action(Action::DrainForClose {
                project: scope,
                reply: first,
            });
            assert!(engine.is_draining(7));
            assert_eq!(engine.is_draining(8), scope.is_none());
            canceled.close();
            assert!(
                !engine.is_draining(7),
                "canceled close still blocks plugin commands before the next tick"
            );

            let (retry, accepted) = async_channel::bounded(1);
            let retry_identity = retry.clone();
            engine.action(Action::DrainForClose {
                project: scope,
                reply: retry,
            });
            assert!(
                accepted.is_empty(),
                "immediate retry was rejected by the canceled close"
            );
            assert!(
                engine.close_drains[&scope]
                    .reply
                    .same_channel(&retry_identity)
            );
            assert!(engine.is_draining(7));

            let (duplicate, rejected) = async_channel::bounded(1);
            engine.action(Action::DrainForClose {
                project: scope,
                reply: duplicate,
            });
            assert!(
                rejected.try_recv().unwrap().is_err(),
                "a genuinely active close must still reject duplicates"
            );
            accepted.close();
        }
    }

    /// A watchdog may cancel a queued close before the supervisor has received its action.
    #[test]
    fn already_canceled_close_action_never_seals_commands() {
        let directory = tempfile::tempdir().unwrap();
        let mut engine = Engine::new(InstallStore::new(directory.path().join("plugins")), false);
        for scope in [None, Some(7)] {
            let (reply, canceled) = async_channel::bounded(1);
            canceled.close();
            engine.action(Action::DrainForClose {
                project: scope,
                reply,
            });
            assert!(!engine.close_drains.contains_key(&scope));
            assert!(!engine.is_draining(7));
        }
    }
}
