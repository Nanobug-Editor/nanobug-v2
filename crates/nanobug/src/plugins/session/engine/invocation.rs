//! Plugin supervisor invocation.

use super::*;

impl Engine {
    /// Route an explicit `event` to the available analyzer or its ordinary plugin worker.
    /// Preserve `reply` and `timeout` for the selected execution path.
    pub(super) fn dispatch_invocation(
        &mut self,
        key: Key,
        event: PluginEvent,
        reply: Option<Answer>,
        timeout: Duration,
    ) {
        if matches!(
            event,
            PluginEvent::CommandCompleted { .. } | PluginEvent::BeforeSave { .. }
        ) {
            if let Some(reply) = reply {
                let _ = reply.try_send(Err("command_subscription_required".into()));
            }
            return;
        }
        if !self.invoke_analyzer(&key, &event, reply.as_ref(), timeout) {
            self.invoke(key, event, reply, timeout);
        }
    }

    pub(super) fn input(&self, key: &Key, event: PluginEvent, user: bool) -> Option<Input> {
        self.input_with_document(key, event, user, self.active_document(key))
    }

    pub(super) fn active_document(&self, key: &Key) -> Option<&Arc<DocumentSnapshot>> {
        input_document(
            self.projects.get(&key.instance.project)?,
            self.records.get(&key.namespace)?,
        )
    }

    pub(super) fn input_with_document(
        &self,
        key: &Key,
        event: PluginEvent,
        user: bool,
        document: Option<&Arc<DocumentSnapshot>>,
    ) -> Option<Input> {
        let project = self.projects.get(&key.instance.project)?;
        let record = self.records.get(&key.namespace)?;
        // A document refresh can send a delta in place of the full snapshot.
        let filetype_document = document.or_else(|| {
            matches!(event, PluginEvent::DocumentChanged)
                .then(|| self.active_document(key))
                .flatten()
        });
        let document_filetype = filetype_document
            .filter(|_| record.grants.contains(&Permission::ReadDocument))
            .and_then(|snapshot| self.document_filetype(project.id, snapshot.opening))
            .filter(|filetype| {
                self.lifecycle
                    .wanted
                    .get(key)
                    .is_some_and(|module| module.document_filetypes.contains(*filetype))
            })
            .map(str::to_owned);
        let document_profile = filetype_document
            .filter(|_| {
                self.profiles
                    .families
                    .contains_key(&record.release.manifest.id)
                    && record.grants.contains(&Permission::ReadDocument)
                    && self.profile_dispatch_allowed(key)
            })
            .zip(self.view.active_profiles.get(&project.id))
            .filter(|(snapshot, selection)| {
                selection.owner == record.release.manifest.id
                    && selection.matches(snapshot.opening, snapshot.path.as_deref())
            })
            .map(|(_, selection)| selection.id.to_owned());
        let document = document.map(|snapshot| snapshot.as_ref().clone());
        let settings = self
            .config
            .settings(project.id, &key.namespace, &record.release.manifest);
        let draft = self.draft_for(key).cloned().unwrap_or_default();
        let mut space = MAX_DOC.saturating_sub(document.as_ref().map_or(0, |doc| doc.text.len()));
        let open_documents = if user && record.grants.contains(&Permission::ReadDocument) {
            project
                .open_documents
                .iter()
                .filter_map(|snapshot| {
                    if snapshot.text.len() > space
                        || document
                            .as_ref()
                            .is_some_and(|active| active.opening == snapshot.opening)
                    {
                        return None;
                    }
                    space -= snapshot.text.len();
                    Some(snapshot.as_ref().clone())
                })
                .take(16)
                .collect()
        } else {
            Vec::new()
        };
        let canvas_sync = self.canvas_sync_for(key, &event);
        let ui_state = matches!(event, PluginEvent::Open)
            .then(|| self.restore_ui_state(key))
            .flatten();
        Some(Input {
            ui: self.ui_grant(key),
            file_changes_contract: self
                .file_changes_enabled(key)
                .then(|| nanobug_plugin_sdk::files::CONTRACT.into()),
            syntax_highlighting: matches!(&event, PluginEvent::ServiceResult { result }
                if result.value.as_ref().ok().is_some_and(|value|
                    value.get("highlights").is_some_and(serde_json::Value::is_array)
                    && value.get("opening").is_some_and(serde_json::Value::is_u64)
                    && value.get("status").is_some_and(serde_json::Value::is_string))),
            event,
            document,
            document_filetype,
            document_profile,
            settings,
            draft,
            viewport: self.layouts.get(key).copied(),
            canvas_sync,
            native_panel_contract: record
                .release
                .manifest
                .experiments
                .get("native_panel")
                .filter(|contract| nanobug_plugin_sdk::panel::supports_large_documents(contract))
                .cloned(),
            open_documents,
            ui_state_enabled: self.ui_state_enabled(key),
            ui_state,
        })
    }

    pub(super) fn invoke(
        &mut self,
        key: Key,
        event: PluginEvent,
        reply: Option<Answer>,
        timeout: Duration,
    ) {
        let kind = match event {
            PluginEvent::UiPublication { .. } => CallKind::UiControl,
            PluginEvent::ServiceResult { .. } => CallKind::Service,
            PluginEvent::ServiceCall { .. } => CallKind::PeerService,
            PluginEvent::Command { .. } | PluginEvent::Ui { .. } => CallKind::User,
            PluginEvent::Format { .. } => CallKind::Format,
            _ => CallKind::Explicit,
        };
        self.invoke_with_kind(key, event, reply, timeout, kind, None);
    }

    /// Limit in-flight background Canvas callbacks and keep their outputs non-authoritative.
    pub(super) fn invoke_with_kind(
        &mut self,
        key: Key,
        event: PluginEvent,
        reply: Option<Answer>,
        timeout: Duration,
        kind: CallKind,
        credential: Option<CredentialChange>,
    ) -> bool {
        self.invoke_scoped(
            key,
            event,
            reply,
            timeout,
            kind,
            credential.map(InvocationScope::Credential),
        )
    }

    pub(super) fn invoke_scoped(
        &mut self,
        key: Key,
        event: PluginEvent,
        reply: Option<Answer>,
        timeout: Duration,
        kind: CallKind,
        scope: Option<InvocationScope>,
    ) -> bool {
        let mut save_document = None;
        let mut save_deadline = None;
        let (credential, command, format_document) = match scope {
            Some(InvocationScope::BeforeSave(doc, deadline)) => {
                save_document = doc;
                save_deadline = Some(deadline);
                (None, None, None)
            }
            Some(InvocationScope::Credential(change)) => (Some(change), None, None),
            Some(InvocationScope::Command(scope)) => (None, Some(scope), None),
            Some(InvocationScope::Format(doc)) => (None, None, Some(doc)),
            None => (None, None, None),
        };
        let id = self.next();
        let allowed = !self.installation.busy(&key.namespace)
            && self.profile_dispatch_allowed(&key)
            && self.lifecycle.wanted.contains_key(&key)
            && (matches!(
                kind,
                CallKind::Service
                    | CallKind::RejectedService
                    | CallKind::Continued
                    | CallKind::UserContinuation { .. }
                    | CallKind::ReadContinuation { .. }
            ) || !self.installation.ready_candidates.contains(&key.namespace));
        let quiet = matches!(
            kind,
            CallKind::CanvasPassive(_)
                | CallKind::Continued
                | CallKind::UiControl
                | CallKind::CommandCompleted
        );
        let passive = matches!(kind, CallKind::CanvasPassive(_));
        if passive
            && self
                .lifecycle
                .runtimes
                .get(&key.namespace)
                .is_some_and(|runtime| {
                    runtime
                        .calls
                        .values()
                        .any(|call| call.kind == kind && call.instance == key.instance)
                })
        {
            return false;
        }
        let closing = (passive
            || matches!(
                kind,
                CallKind::User
                    | CallKind::Explicit
                    | CallKind::CommandCompleted
                    | CallKind::BeforeSave(_)
                    | CallKind::BackgroundDiagnose
                    | CallKind::BackgroundDiagnoseResult
                    | CallKind::Format
                    | CallKind::Continued
                    | CallKind::PeerService
                    | CallKind::CredentialChange
                    | CallKind::UiControl
            ))
            && self.is_draining(key.instance.project);
        if allowed && !closing && kind == CallKind::User {
            self.ui_request(&key, &event, id);
        }
        let input = if matches!(kind, CallKind::BeforeSave(_)) {
            self.input_with_document(&key, event, false, save_document.as_ref())
        } else if matches!(kind, CallKind::UiControl | CallKind::CommandCompleted) {
            self.input_with_document(&key, event, false, None)
        } else if let Some(doc) = &format_document {
            // A background tab is never temporarily advertised as the active document.
            self.records
                .get(&key.namespace)
                .filter(|record| {
                    doc.text.len() <= MAX_DOC
                        && record.enabled
                        && record.grants.contains(&Permission::ReadDocument)
                        && record.grants.contains(&Permission::EditDocument)
                        && self.lifecycle.wanted.get(&key).is_some_and(|module| {
                            module
                                .provides
                                .contains(&crate::plugins::package::Provider::Format)
                        })
                })
                .and_then(|_| self.input_with_document(&key, event, false, Some(doc)))
        } else {
            self.input(&key, event, kind == CallKind::User)
        };
        let profile_generation = self.profile_generation(&key);
        let send = || -> anyhow::Result<()> {
            anyhow::ensure!(
                !closing,
                "Project is waiting for confirmed plugin commands to finish"
            );
            anyhow::ensure!(allowed, "Module is not available");
            let input = input.context("Project or plugin was closed")?;
            let runtime = self
                .lifecycle
                .runtimes
                .get_mut(&key.namespace)
                .context("Plugin is starting")?;
            let live = runtime
                .instances
                .get_mut(&key.instance)
                .filter(|live| live.opened && live.failure.is_none())
                .context("Module is not ready")?;
            let settings_ui = live.module.settings_ui
                && (matches!(input.event, PluginEvent::Ui { .. })
                    || matches!(kind, CallKind::CanvasPassive(_)));
            if !settings_ui
                && !matches!(
                    kind,
                    CallKind::Service
                        | CallKind::RejectedService
                        | CallKind::UserContinuation { .. }
                        | CallKind::ReadContinuation { .. }
                        | CallKind::CredentialReply
                        | CallKind::CredentialChange
                        | CallKind::UiControl
                )
            {
                anyhow::ensure!(
                    live.settings_error.is_none(),
                    "Module could not use its saved settings"
                );
                anyhow::ensure!(
                    live.adopted_settings()
                        .is_some_and(|last| last.2 == input.settings),
                    "Module is adopting updated settings"
                );
            }
            let worker = runtime.worker.as_ref().context("Plugin is recovering")?;
            anyhow::ensure!(
                runtime.calls.len()
                    < MAX_RUNTIME_CALLS
                        + usize::from(matches!(
                            kind,
                            CallKind::CredentialReply | CallKind::UiControl
                        )),
                "Plugin is busy"
            );
            let version = if matches!(kind, CallKind::CredentialChange | CallKind::CredentialReply)
            {
                None
            } else {
                input
                    .document
                    .as_ref()
                    .map(|doc| (doc.opening, doc.revision))
            };
            let documents = input
                .open_documents
                .iter()
                .map(|doc| (doc.opening, doc.revision))
                .chain(version)
                .collect();
            let format_path = match &input.event {
                PluginEvent::Format { path, .. } => path.clone(),
                _ => None,
            };
            let syntax_reply = input.syntax_highlighting;
            let ui_session = input.ui.as_ref().map(|grant| grant.session);
            if let Some(deadline) = save_deadline {
                anyhow::ensure!(Instant::now() < deadline, "Save check timed out");
            }
            worker.post(Request::Call {
                id,
                instance: key.instance.clone(),
                input: Box::new(input),
                interactive: live.module.interactive,
            })?;
            if kind == CallKind::CredentialChange
                && let Some(change) = &credential
            {
                live.credential_seen
                    .insert(change.slot.clone(), change.revision);
            }
            runtime.calls.insert(
                id,
                Call {
                    command,
                    ui_session,
                    instance: key.instance.clone(),
                    version,
                    profile_generation,
                    documents,
                    format_path,
                    format_document,
                    deadline: save_deadline.unwrap_or_else(|| Instant::now() + timeout),
                    started: Instant::now(),
                    kind,
                    syntax_reply,
                    reply: reply.clone(),
                    credential_read: credential.filter(|_| kind == CallKind::CredentialReply),
                },
            );
            Ok(())
        };
        if let Err(error) = send() {
            if let Some(reply) = reply {
                let _ = reply.try_send(Err(error.to_string()));
            } else if !quiet
                && kind != CallKind::CredentialChange
                && kind != CallKind::CredentialReply
            {
                self.message(error.to_string());
            }
            return false;
        }
        true
    }

    pub(super) fn runtime_reply(&mut self, namespace: &str, runtime: &mut Runtime, reply: Reply) {
        let id = match &reply {
            Reply::Result { id, .. }
            | Reply::Closed { id, .. }
            | Reply::Error { id, .. }
            | Reply::DocumentResync { id } => *id,
            _ => return,
        };
        let Some(call) = runtime.calls.remove(&id) else {
            return;
        };
        if matches!(reply, Reply::DocumentResync { .. }) {
            if call.kind == CallKind::Refresh
                && let Some(live) = runtime.instances.get_mut(&call.instance)
            {
                live.document_base = None;
                live.pending_document = None;
                live.refresh = None;
                live.force_document_refresh = true;
                if self.view.sampling.contains(namespace) {
                    self.log(namespace, "Document base missing. Sending a full snapshot.");
                }
            }
            return;
        }
        if matches!(call.kind, CallKind::Open | CallKind::Refresh)
            && let Some(live) = runtime.instances.get_mut(&call.instance)
        {
            let pending = live.pending_document.take();
            let tracks_document = call.kind == CallKind::Open
                || live
                    .refresh
                    .as_ref()
                    .is_some_and(|refresh| refresh.document);
            if tracks_document && matches!(reply, Reply::Result { .. }) {
                live.document_base = pending;
            }
        }
        runtime.last_ms = call.started.elapsed().as_millis() as u64;
        let timing = match &reply {
            Reply::Result { timing, .. } => *timing,
            _ => None,
        };
        if timing.is_some() {
            runtime.last_worker_timing = timing;
        }
        if matches!(reply, Reply::Error { .. }) {
            runtime.errors += 1;
        } else {
            runtime.completed += 1;
        }
        if self.view.sampling.contains(namespace) {
            let mut message = format!(
                "Module {} · response in {} ms",
                call.instance.module, runtime.last_ms
            );
            if let Some(timing) = timing {
                message.push_str(&format!(
                    " · project {} · worker queue {} µs · compute {} µs",
                    call.instance.project, timing.queue_us, timing.compute_us
                ));
                if timing.compile_us != 0 || timing.initialize_us != 0 {
                    message.push_str(&format!(
                        " · compile {} µs · initialize {} µs",
                        timing.compile_us, timing.initialize_us
                    ));
                }
            }
            self.log(namespace, &message);
        }
        if call.kind == CallKind::Preview {
            self.file_preview_reply(runtime, call, reply);
            return;
        }
        if call.kind == CallKind::PeerService && Instant::now() >= call.deadline {
            if let Some(reply) = call.reply {
                let _ = reply.try_send(Err(call.kind.timeout_message().into()));
            }
            return;
        }
        let key = Key {
            namespace: namespace.to_owned(),
            instance: call.instance.clone(),
        };
        if matches!(
            call.kind,
            CallKind::CommandCompleted | CallKind::BeforeSave(_)
        ) {
            // No business output from observers. Never strand a negotiated UI publisher.
            if let Reply::Result { output, .. } = &reply {
                self.discard_ui(
                    &key,
                    runtime.generation,
                    call.ui_session,
                    output.ui.as_ref(),
                );
            }
            if let CallKind::BeforeSave(serial) = call.kind {
                self.save_check_result(&key, runtime, serial, call, reply);
            } else if matches!(reply, Reply::Error { .. }) || Instant::now() >= call.deadline {
                self.log(namespace, "Command notification failed or timed out");
            }
            return;
        }
        if let Some(scope) = &call.command
            && let Err(reason) = self.validate_command_scope(scope)
        {
            if let Reply::Result { output, .. } = &reply {
                self.discard_ui(
                    &key,
                    runtime.generation,
                    call.ui_session,
                    output.ui.as_ref(),
                );
            }
            if let Some(reply) = call.reply {
                let _ = reply.try_send(Err(reason.into()));
            }
            return;
        }
        let mut settings_reply = call.kind == CallKind::Open;
        if call.kind == CallKind::Refresh
            && let Some(live) = runtime.instances.get_mut(&call.instance)
            && let Some(refresh) = live.refresh.take()
            && !matches!(
                &reply,
                Reply::Error {
                    kind: ErrorKind::Busy,
                    ..
                }
            )
        {
            live.last = Some(refresh.observed);
            live.force_document_refresh &= !refresh.document;
            live.retry_settings &= !refresh.settings;
            settings_reply = refresh.settings;
        }
        let mut rejected_settings = false;
        let settings_current = settings_reply
            && Instant::now() <= call.deadline
            && self.lifecycle.wanted.contains_key(&key)
            && runtime
                .instances
                .get(&call.instance)
                .and_then(|live| live.last.as_ref())
                .is_some_and(|last| {
                    !self.config.settings_changed(
                        call.instance.project,
                        namespace,
                        &self.records[namespace].release.manifest,
                        &last.2,
                    )
                });
        if settings_current && let Some(live) = runtime.instances.get_mut(&call.instance) {
            match &reply {
                Reply::Result { output, .. } => {
                    let issue = output.settings_error.as_deref().map(|error| {
                        if error.trim().is_empty() {
                            "Plugin could not use the saved settings".into()
                        } else {
                            error.trim().chars().take(300).collect()
                        }
                    });
                    // Keep a restored rejection only while the same saved values are in use.
                    let restored = call.kind == CallKind::Open
                        && issue.is_none()
                        && live.settings_error.is_some()
                        && self.config.rejected_settings(
                            &key,
                            &self.releases[namespace].digest,
                            &self.records[namespace].release.manifest,
                        );
                    if !restored {
                        live.settings_error = issue;
                    }
                    rejected_settings = live.settings_error.is_some();
                }
                Reply::Error { .. } if call.kind == CallKind::Refresh => {
                    live.settings_error = Some("Plugin could not read the saved settings".into());
                }
                _ => {}
            }
            if let Some(last) = &live.last {
                self.config.note_settings_rejection(
                    &key,
                    &self.releases[namespace].digest,
                    &last.2,
                    live.settings_error.is_some(),
                );
            }
        }
        if settings_reply
            && call.kind == CallKind::Refresh
            && let Some(live) = runtime.instances.get_mut(&call.instance)
            && let Some(pending) = live.settings_retry.as_mut()
        {
            let result = if pending.cancellation.is_cancelled() {
                Err(crate::commands::Failure::cancelled())
            } else if !settings_current || live.settings_error.is_some() {
                Err(crate::commands::Failure::failed("plugin_settings_rejected"))
            } else {
                Ok(())
            };
            pending.outcome = Some(result);
        }
        match reply {
            Reply::Closed { project, .. }
                if call.kind == CallKind::Close && call.instance.project == project =>
            {
                runtime
                    .instances
                    .retain(|instance, _| instance.project != project);
                runtime.closing.remove(&project);
                self.view
                    .surfaces
                    .retain(|key, _| key.namespace != namespace || key.instance.project != project);
                self.changed = true;
            }
            Reply::Error { kind, message, .. } => {
                // A failed negotiated guest may have trapped mid-mutation. Keep its last frame,
                // stop control feedback, and require a fresh incarnation on explicit retry.
                if kind != ErrorKind::Busy
                    && self.ui_publications.contains_key(&key)
                    && let Some(live) = runtime.instances.get_mut(&call.instance)
                {
                    live.failure = Some(message.clone());
                }
                if call.kind == CallKind::Open
                    && let Some(live) = runtime.instances.get_mut(&call.instance)
                {
                    live.open_job = false;
                    if kind != ErrorKind::Busy {
                        live.failure = Some(message.clone());
                    }
                }
                if let Some(reply) = call.reply {
                    let _ = reply.try_send(Err(message.clone()));
                }
                // Include continuation failures, but never provider messages or input data.
                self.log(
                    namespace,
                    &format!(
                        "Module {} · request failed ({kind:?}, continuation={})",
                        call.instance.module,
                        call.kind.is_service()
                    ),
                );
            }
            Reply::Result { output, .. } => {
                let Some(live) = runtime.instances.get_mut(&call.instance) else {
                    return;
                };
                if call.kind == CallKind::Open {
                    live.open_job = false;
                    live.opened = true;
                    self.open_command_instance(&key, runtime.generation, id);
                    self.log(namespace, &format!("Module {} ready", call.instance.module));
                }
                let current = self
                    .projects
                    .get(&call.instance.project)
                    .and_then(|project| {
                        project
                            .document
                            .as_ref()
                            .map(|doc| (doc.opening, doc.revision))
                    });
                let valid = self.lifecycle.wanted.contains_key(&key)
                    && self.projects.contains_key(&call.instance.project)
                    && (call.version.is_none()
                        || call.version == current
                        || call.format_document.is_some())
                    && call.profile_generation == self.profile_generation(&key)
                    && Instant::now() <= call.deadline;
                if !valid || settings_reply && !settings_current {
                    self.discard_ui(
                        &key,
                        runtime.generation,
                        call.ui_session,
                        output.ui.as_ref(),
                    );
                    if let Some(reply) = call.reply {
                        let _ = reply.try_send(Err("Plugin result is out of date".into()));
                    }
                    return;
                }
                let mut output = *output;
                if let Some(scope) = &call.command
                    && !scope.restrict_output(&mut output)
                {
                    if let Some(reply) = call.reply {
                        let _ = reply.try_send(Err("permission_denied".into()));
                    }
                    return;
                }
                if call.kind == CallKind::UiControl {
                    // Presentation feedback cannot acknowledge a save, mutate a draft or start
                    // another business operation. Those results retain their original channel.
                    output.services.clear();
                    output.await_service = false;
                    output.draft_edit = None;
                    output.ui_state.clear();
                    output.file_subscriptions = None;
                    output.document_features = None;
                }
                // Definition jumps can open files outside the project. Only the native language
                // server, under the project's execution grant, supplies locations for that action.
                output.definitions.clear();
                // Hover details are returned by the native language-server path for this revision.
                output.hover = None;
                if let Some(change) = &call.credential_read {
                    self.credential_check_finished(&key, change, output.credential_rejected);
                    // Never publish free-form text from a callback which received a credential.
                    return;
                }
                if matches!(
                    call.kind,
                    CallKind::BackgroundDiagnose | CallKind::BackgroundDiagnoseResult
                ) {
                    self.background_diagnostic_reply(key, runtime.generation, call, output);
                    return;
                }
                if matches!(call.kind, CallKind::CanvasPassive(_))
                    || call.version.is_none()
                    || !self.records[namespace]
                        .grants
                        .contains(&Permission::EditDocument)
                {
                    output.edits.clear();
                    output.document_edits.clear();
                }
                if call.kind != CallKind::User {
                    output.document_edits.clear();
                }
                if call.kind != CallKind::User
                    || !self.records[namespace]
                        .grants
                        .contains(&Permission::ReadProject)
                    || !self.records[namespace]
                        .grants
                        .contains(&Permission::EditDocument)
                {
                    output.project_file_edits.clear();
                }
                if call.kind != CallKind::User
                    || !self.records[namespace]
                        .grants
                        .contains(&Permission::ChangeFiles)
                {
                    output.file_operations.clear();
                }
                if output
                    .document_edits
                    .iter()
                    .any(|group| !call.documents.contains(&(group.opening, group.revision)))
                {
                    if let Some(reply) = call.reply {
                        let _ = reply.try_send(Err(
                            "Plugin referred to a document version it was not given".into(),
                        ));
                    }
                    return;
                }
                if !rejected_settings
                    && self.file_changes_enabled(&key)
                    && id > live.file_reply
                    && let Some(watches) = output.file_subscriptions.take()
                    && nanobug_plugin_sdk::files::validate(&watches).is_ok()
                {
                    live.file_reply = id;
                    if live.file_watches != watches {
                        live.file_watches = watches;
                        live.file_revision += 1;
                        live.file_pending = None;
                    }
                }
                // Failure callbacks can acknowledge a denial, but cannot restart work through
                // either the ordinary service list or the separate awaited syntax route.
                if call.kind == CallKind::RejectedService {
                    output.services.clear();
                    output.await_service = false;
                }
                if output.await_service {
                    let request = (output.services.len() == 1)
                        .then(|| output.services.pop().expect("one service"));
                    if !rejected_settings
                        && live.settings_error.is_none()
                        && let Some(
                            request @ ServiceRequest {
                                operation: Service::Command { .. },
                                ..
                            },
                        ) = request
                    {
                        runtime.service_requests = runtime.service_requests.saturating_add(1);
                        self.await_command(key, runtime.generation, call, request);
                        return;
                    }
                    // A file/tool reply can feed the syntax service; a syntax reply cannot recurse.
                    let syntax_followup = !call.syntax_reply
                        && request.as_ref().is_some_and(|request| {
                            matches!(&request.operation, Service::HighlightSyntax { .. })
                        });
                    if (!call.kind.is_service() || syntax_followup)
                        && !rejected_settings
                        && live.settings_error.is_none()
                        && let Some(request) = request
                    {
                        runtime.service_requests = runtime.service_requests.saturating_add(1);
                        let settings_revision = live.last.as_ref().map_or_else(
                            || self.config.settings_revision(key.instance.project),
                            |last| last.4,
                        );
                        let pending = language::Pending::new(
                            key,
                            runtime.generation,
                            call,
                            request.token,
                            settings_revision,
                        );
                        if !self.begin_language_service(pending, request.operation) {
                            live.force_document_refresh = true;
                        }
                    } else if let Some(reply) = call.reply {
                        let _ = reply
                            .try_send(Err("Expected one awaited service per invocation".into()));
                    }
                    return;
                }
                if let Some(features) = output.document_features.take()
                    && live.settings_error.is_none()
                    && live
                        .module
                        .provides
                        .contains(&crate::plugins::package::Provider::Document)
                    && !rejected_settings
                    && !matches!(
                        call.kind,
                        CallKind::CredentialChange | CallKind::PeerService
                    )
                {
                    self.publish_presentation(&key, runtime.generation, call.version, features);
                }
                if call.kind != CallKind::User
                    && let Some(panel) = output
                        .surface
                        .as_mut()
                        .and_then(|surface| surface.panel.as_mut())
                {
                    panel.open_file = None;
                }
                let before = self.view.surfaces.get(&key).map(|s| s.revision);
                let surface = output.surface.take();
                let delta = output.canvas_delta.take();
                let publication = output.ui.take();
                self.request_ui_maintenance(
                    &key,
                    runtime.generation,
                    output.ui_maintenance,
                    call.kind == CallKind::UiControl,
                );
                if live.module.interactive
                    && !rejected_settings
                    && !self.installation.ready_candidates.contains(namespace)
                {
                    self.record_ui_state(&key, std::mem::take(&mut output.ui_state));
                }
                if live.module.interactive && (!rejected_settings || live.module.settings_ui) {
                    if let Some(publication) = publication {
                        if surface.is_none() && delta.is_none() {
                            self.publish_ui(
                                &key,
                                runtime.generation,
                                publication,
                                call.kind == CallKind::User,
                            );
                        }
                    } else {
                        match (surface, delta) {
                            (Some(frame), None)
                                if self.installation.ready_candidates.contains(namespace) =>
                            {
                                live.startup_frame = Some(frame);
                            }
                            (Some(frame), None) => {
                                self.set_surface(&key, runtime.generation, frame)
                            }
                            (None, Some(delta))
                                if !self.installation.ready_candidates.contains(namespace) =>
                            {
                                self.set_canvas_delta(&key, runtime.generation, delta);
                            }
                            (Some(_), Some(_)) => {
                                self.reject_canvas_delta(&key, runtime.generation)
                            }
                            _ => {}
                        }
                    }
                }
                // Only an accepted publication can contribute a panel request. A separate
                // navigation operation survives a busy or coalesced presentation.
                let accepted = self
                    .view
                    .surfaces
                    .get(&key)
                    .filter(|s| s.generation == runtime.generation && Some(s.revision) != before)
                    .and_then(|s| Some((s, s.frame.panel.as_ref()?)));
                let opened = accepted
                    .filter(|(_, panel)| !panel.closed && call.reply.is_some())
                    .map(
                        |(surface, panel)| crate::plugins::session::PanelPublication {
                            generation: surface.generation,
                            revision: surface.revision,
                            id: panel.id.clone(),
                        },
                    );
                let panel_path = accepted.map(|(_, panel)| panel).and_then(|panel| {
                    let request = panel.open_file.as_ref()?;
                    let identity = (panel.id.clone(), request.id);
                    if live.opened_panel_file.as_ref() == Some(&identity) {
                        return None;
                    }
                    live.opened_panel_file = Some(identity);
                    Some(request.path.clone())
                });
                if let Some(path) = output.open_file.take().or(panel_path)
                    && let Err(error) = self.open_file_intent(
                        &key,
                        runtime.generation,
                        id,
                        path,
                        call.kind == CallKind::User && !rejected_settings,
                    )
                {
                    output.message = error;
                }
                if !rejected_settings {
                    // A user invocation dispatched before the close barrier must finish its
                    // already accepted write. The barrier only seals newly emitted continuations.
                    let authority = (call.kind == CallKind::User
                        || !self.is_draining(key.instance.project))
                    .then(|| call.kind.service_authority())
                    .flatten();
                    let continuation_enabled = self.records.get(namespace).is_some_and(|record| {
                        record.release.manifest.command_contract()
                            || record
                                .release
                                .manifest
                                .experiments
                                .get("native_panel")
                                .is_some_and(|contract| {
                                    nanobug_plugin_sdk::panel::accepts_contract(
                                        contract,
                                        nanobug_plugin_sdk::panel::SHARED_DOCUMENT_CONTRACT,
                                    )
                                })
                    });
                    for (index, request) in
                        std::mem::take(&mut output.services).into_iter().enumerate()
                    {
                        if call.kind == CallKind::RejectedService {
                            continue;
                        }
                        // Legacy guests never negotiated callback chaining or rejection callbacks.
                        if !continuation_enabled
                            && (index >= 4
                                || (call.kind.is_service()
                                    && (call.syntax_reply
                                        || !matches!(
                                            &request.operation,
                                            Service::HighlightSyntax { .. }
                                        ))))
                        {
                            continue;
                        }
                        // A result token cannot replace another request's single-use authority.
                        let stamp = (key.clone(), runtime.generation, request.token);
                        if continuation_enabled
                            && (self.requests.continuations.contains_key(&stamp)
                                || self.command_token_pending(
                                    &key,
                                    runtime.generation,
                                    request.token,
                                ))
                        {
                            self.log(namespace, "Rejected duplicate in-flight service token");
                            continue;
                        }
                        let allowed = !continuation_enabled
                            || ((!call.kind.is_service()
                                || authority.is_some()
                                || (!call.syntax_reply
                                    && matches!(
                                        &request.operation,
                                        Service::HighlightSyntax { .. }
                                    )))
                                && index < if call.kind.is_service() { 1 } else { 4 }
                                && self.requests.continuations.len() < 256);
                        if !allowed {
                            // Clear the guest's pending request with a failure, without lending
                            // the rejected call any continuation authority or starting its work.
                            *self
                                .requests
                                .service_pending
                                .entry(namespace.to_owned())
                                .or_default() += 1;
                            let _=self.finish.send(ResultEvent::ServiceDenied(key.clone(),runtime.generation,ServiceResult {
                                token:request.token,value:Err("Service continuation expired, was cancelled, or exceeded its request budget".into())
                            }));
                            continue;
                        }
                        runtime.service_requests = runtime.service_requests.saturating_add(1);
                        if continuation_enabled {
                            self.requests.continuations.insert(
                                stamp,
                                authority.map(|(user, remaining, expires)| {
                                    (user, remaining - 1, expires)
                                }),
                            );
                        }
                        self.service(
                            key.clone(),
                            runtime.generation,
                            authority.is_some_and(|(user, _, _)| user),
                            request,
                        );
                    }
                }
                if let Some(edit) = output.draft_edit.take() {
                    let opted_in = self.records.get(&key.namespace).is_some_and(|record| {
                        record
                            .release
                            .manifest
                            .experiments
                            .contains_key("native_panel")
                    });
                    if opted_in
                        && self.draft_for(&key).map(String::as_str).unwrap_or("") == edit.expected
                    {
                        self.set_draft(key.clone(), edit.text);
                    }
                }
                if !output.message.is_empty()
                    && (matches!(
                        call.kind,
                        CallKind::Explicit | CallKind::Format | CallKind::User
                    ) || call.kind == CallKind::Continued && call.reply.is_some())
                {
                    self.message(output.message.chars().take(300).collect::<String>());
                }
                if let Some(reply) = call.reply {
                    let _ = reply.try_send(Ok(CallResult {
                        generation: runtime.generation,
                        version: call.version,
                        output,
                        panel: opened,
                    }));
                }
            }
            _ => {}
        }
    }
}

pub(super) fn input_document<'a>(
    project: &'a Project,
    record: &Installed,
) -> Option<&'a Arc<DocumentSnapshot>> {
    project.document.as_ref().filter(|doc| {
        doc.text.len() <= MAX_DOC && record.grants.contains(&Permission::ReadDocument)
    })
}
