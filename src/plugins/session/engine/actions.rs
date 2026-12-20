//! Plugin supervisor actions.

use super::*;

impl Engine {
    pub(super) fn action(&mut self, action: Action) {
        match action {
            Action::OpenFileHandled { key, generation, token } => {
                self.view.open_files.retain(|request| request.key != key || request.generation != generation || request.token != token);
                self.changed = true;
            }
            Action::LanguageFilesChanged { key, server, revision, changes } => self.receive_language_files(&key, server, revision, changes),
            Action::FilesChanged { key, generation, revision, root, batch } => self.receive_file_changes(key, generation, revision, root, batch),
            Action::HighlightSyntax { context, project, request, reply } => {
                self.highlight_syntax(project, request, preview_syntax::Answer::Public(reply, context));
            }
            Action::HighlightSnapshot { request, reply } => self.highlight_snapshot(request, reply),
            Action::HighlightPreview {
                project,
                document,
                reply,
            } => {
                self.highlight_preview(project, document, reply);
            }
            Action::SettingsCatalog { project, reply } => {
                let result = self.settings_catalog(project);
                let _ = reply.try_send(result.map_err(|error| format!("{error:#}")));
            }
            Action::WriteSettings(request, reply) => {
                self.request_settings_write(request, reply);
            }
            Action::ControlLanguageServer {
                operation,
                target,
                reply,
            } => {
                self.control_language_server(operation, target, reply);
            }
            Action::SyntaxNodes {
                language,
                document,
                reply,
            } => {
                let id = self.next();
                let syntax = Arc::clone(&self.syntax);
                let on_busy = reply.clone();
                if !self.syntax_io.submit(move || {
                    if !reply.is_closed() {
                        let result = syntax
                            .lock()
                            .unwrap()
                            .node_ranges(id, &language, document)
                            .map_err(|error| error.to_string());
                        let _ = reply.try_send(result);
                    }
                }) {
                    let _ = on_busy.try_send(Err("Syntax worker is busy".into()));
                }
            }
            Action::InspectZip(path) => self.inspect(path, None, false),
            Action::InstallZips { paths, reply } => self.install_zips(paths, reply),
            Action::InspectChosenZip(path) => self.inspect_chosen_zip(path),
            Action::InspectDevelopment(path) => self.inspect(path, None, true),
            Action::SetDeveloperSettings(namespace, settings)
                if self.view.development
                    && self
                        .releases
                        .get(&namespace)
                        .is_some_and(|release| release.development) =>
            {
                let mut next = self.view.developer_settings.clone();
                next.insert(namespace.clone(), settings);
                match write_json(&self.store.state_root().join("developer.json"), &next) {
                    Ok(()) => {
                        self.view.developer_settings = next;
                        self.development.developer_stamps.remove(&namespace);
                        self.cancel_development(&namespace);
                        self.message(crate::i18n::text("plugin_feedback.development_saved"));
                    }
                    Err(error) => self.message(format!("{error:#}")),
                }
            }
            Action::BuildDevelopment(namespace)
                if self.view.development
                    && self
                        .releases
                        .get(&namespace)
                        .is_some_and(|release| release.development) =>
            {
                self.development.developer_build.insert(namespace);
                self.development.developer_due = Instant::now();
            }
            Action::InspectCatalog(entry) => self.inspect(entry.zip.clone(), Some(entry), false),
            Action::OpenMarketplace => self.read_catalog(),
            Action::BeginFileWrite {
                owner,
                digest,
                generation,
                ended,
                reply,
            } => {
                if self.config_apply_waits_for(&owner) {
                    let _ = reply.try_send(Err("Configuration is waiting for plugin writes to finish. Try again after Apply.".into()));
                    return;
                }
                let valid = !ended.is_closed()
                    && !self.installation.busy(&owner.namespace)
                    && !self
                        .installation
                        .ready_candidates
                        .contains(&owner.namespace)
                    && self.lifecycle.wanted.contains_key(&owner)
                    && self.records.get(&owner.namespace).is_some_and(|record| {
                        record.release.digest == digest
                            && record.grants.contains(&Permission::ChangeFiles)
                    })
                    && self
                        .lifecycle
                        .runtimes
                        .get(&owner.namespace)
                        .is_some_and(|runtime| {
                            runtime.generation == generation
                                && runtime.worker.is_some()
                                && runtime.instances.get(&owner.instance).is_some_and(|live| {
                                    live.opened
                                        && live.failure.is_none()
                                        && live.settings_error.is_none()
                                })
                        });
                if !valid {
                    let _ = reply
                        .try_send(Err("Plugin changed after it prepared the file plan".into()));
                } else if reply.try_send(Ok(())).is_ok() {
                    *self
                        .requests
                        .service_pending
                        .entry(owner.namespace.clone())
                        .or_default() += 1;
                    self.requests.file_writes.push(FileWrite { owner, ended });
                }
            }
            Action::Approve(token) if !self.installation.direct_active() => {
                if self.installation.approve(token) {
                    self.view.review = None;
                    self.view.installing = true;
                    self.message(crate::i18n::text("plugin_feedback.waiting_operations"));
                }
            }
            Action::CancelInstall if !self.installation.direct_active() => {
                if self.installation.cancel() {
                    self.view.review = None;
                    self.view.installing = false;
                    self.message(crate::i18n::text("plugin_feedback.cancelled"));
                }
            }
            Action::Uninstall(namespace)
                if self.records.contains_key(&namespace)
                    && !self.installation.direct_active()
                    && self.installation.mutating.is_none()
                    && self.installation.pending_change.is_none()
                    && self.installation.review.is_none()
                    && self.installation.inspecting.is_none() =>
            {
                self.installation.pending_change = Some(Change::Remove(namespace));
                self.view.installing = true;
                self.message(crate::i18n::text("plugin_feedback.waiting_operations"));
            }
            Action::SetEnabled(namespace, enabled)
                if !self.installation.direct_active()
                    && self.installation.mutating.is_none()
                    && self.installation.pending_change.is_none() =>
            {
                match self.store.set_enabled(&namespace, enabled) {
                    Ok(()) => {
                        self.reload();
                        self.message(if enabled {
                            crate::i18n::text("plugin_feedback.enabled")
                        } else {
                            crate::i18n::text("plugin_feedback.disabled")
                        });
                    }
                    Err(error) => self.message(error.to_string()),
                }
            }
            Action::Retry(namespace) => {
                let broken_ui = self.ui_publications.keys().any(|key| key.namespace == namespace)
                    && self.lifecycle.runtimes.get(&namespace).is_some_and(|runtime|
                        runtime.instances.values().any(|module| module.failure.is_some()));
                if broken_ui && let Some(mut runtime) = self.lifecycle.runtimes.remove(&namespace) {
                    // Never replay a failed user command. Reopen with fresh handles and restore
                    // separately persisted input after releasing the damaged guest and callbacks.
                    self.runtime_lost(&namespace, &mut runtime);
                    self.ui_publications.retain(|key, _| key.namespace != namespace);
                    self.lifecycle.runtimes.insert(namespace.clone(), runtime);
                }
                if let Some(runtime) = self.lifecycle.runtimes.get_mut(&namespace) {
                    runtime.backoff = Backoff::default();
                    runtime.memory = MemoryProtection::default();
                    for module in runtime.instances.values_mut() {
                        module.failure = None;
                        module.last = None;
                        module.refresh = None;
                    }
                }
                // Re-resolve newly installed language-server dependencies on an explicit retry.
                self.retire_plugin_servers(&namespace);
                self.rules.retry(&namespace);
            }
            Action::RetrySettings(key) => {
                if let Some(live) = self
                    .lifecycle
                    .runtimes
                    .get_mut(&key.namespace)
                    .and_then(|runtime| runtime.instances.get_mut(&key.instance))
                    .filter(|live| live.settings_error.is_some())
                {
                    live.retry_settings = true;
                }
            }
            Action::SampleRuntime(namespace, enabled) => {
                if enabled {
                    self.view.sampling.insert(namespace);
                } else {
                    self.view.sampling.remove(&namespace);
                }
                self.changed = true;
            }
            Action::TextMeasured(id, value) => {
                if let Some(request) = self.view.text_measurements.remove(&id) {
                    self.changed = true;
                    self.reply_text_measurement(request, Ok(value));
                }
            }
            Action::RepositorySaved(id,result) => self.repository_saved(id,result),
            Action::WorkspaceResult(id,result)=>self.workspace_result(id,result),
            Action::RetryBackgroundTool(key, tool) => self.retry_background_tool(key, tool),
            Action::ReviewToolOperations(namespace) => self.review_tool_operations(namespace),
            Action::SetProjectProfile {
                owner,
                project,
                profile,
                reply,
            } => {
                let result = self
                    .profiles
                    .set(&owner, project, profile)
                    .map_err(|error| error.to_string());
                if result.is_ok() {
                    self.reconcile();
                }
                let _ = reply.try_send(result);
            }
            Action::SetProjectExecution(id, allow) => {
                let Some(project) = self.projects.get(&id) else {
                    return;
                };
                match self.trust.set(&project.root, allow) {
                    Ok(()) => {
                        self.publish_project_trust();
                        self.message(if allow {
                            crate::i18n::text("plugin_feedback.execution_allowed")
                        } else {
                            crate::i18n::text("plugin_feedback.execution_blocked")
                        });
                    }
                    Err(error) => self.message(crate::i18n::format("plugin_feedback.save_execution", &[("error", &format!("{error:#}"))])),
                }
            }
            Action::SetProjectTrust { project, choice, reply } => {
                let result = self.projects.get(&project).context("Project was closed")
                    .and_then(|project| self.trust.choose(&project.root, choice));
                if result.is_ok() { self.publish_project_trust(); }
                let _ = reply.try_send(result.map_err(|error| format!("{error:#}")));
            }
            Action::ConfirmProjectTrust {
                project,
                expected,
                choice,
                reply,
            } => {
                let result = self
                    .projects
                    .get(&project)
                    .context("Project was closed")
                    .and_then(|project| self.trust.commit(&project.root, choice, Some(&expected)));
                self.publish_project_trust();
                let result = result.and_then(|()| {
                    self.view
                        .project_trust
                        .get(&project)
                        .cloned()
                        .context("Project was closed")
                });
                let _ = reply.try_send(result.map_err(|error| format!("{error:#}")));
            }
            Action::RequestProjectTrust(project) => self.request_project_trust(project),
            Action::SetDraft(key, text) => self.set_draft(key, text),
            Action::DrainForClose { project, reply } => self.drain_for_close(project, reply),
            Action::FlushDrafts { project, reply } => {
                let result = self
                    .draft_scope(Some(project))
                    .and_then(|scope| self.flush_drafts(true, scope.as_deref()))
                    .map_err(|error| error.to_string());
                let _ = reply.try_send(result);
            }
            Action::FlushForExit(reply) => {
                let result = self
                    .flush_drafts(true, None)
                    .and_then(|()| {
                        if let Some(startup) = &mut self.startup
                            && startup.pending()
                        {
                            startup.clean()?;
                        }
                        Ok(())
                    })
                    .map_err(|error| error.to_string());
                let _ = reply.try_send(result);
            }
            Action::ResumePlugins if self.view.core_only => {
                if let Some(startup) = &mut self.startup
                    && let Err(error) = startup.clean()
                {
                    self.message(crate::i18n::format("plugin_feedback.clear_recovery", &[("error", &format!("{error:#}"))]));
                    return;
                }
                self.view.core_only = false;
                self.enabled = true;
                self.message(crate::i18n::text("plugin_feedback.resumed"));
            }
            Action::ExportDrafts {
                path,
                project,
                reply,
            } => {
                let result = self
                    .draft_scope(project)
                    .and_then(|scope| self.draft.export(&path, scope.as_deref()))
                    .map_err(|error| error.to_string());
                let _ = reply.try_send(result);
            }
            Action::DiscardDrafts(scope, reply) => {
                let result = self
                    .draft_scope(scope)
                    .map(|scope| {
                        self.draft.discard(scope.as_deref());
                        self.publish_draft_state();
                    })
                    .map_err(|error| error.to_string());
                let _ = reply.try_send(result);
            }
            Action::CleanLocalData {
                namespace,
                local,
                credentials,
            } => {
                if self.records.contains_key(&namespace)
                    || !self.view.retained.contains_key(&namespace)
                {
                    self.message(crate::i18n::text("plugin_feedback.cleanup_uninstalled"));
                    return;
                }
                if local {
                    if let Err(error) = self.clean_local(&namespace) {
                        self.message(crate::i18n::format("plugin_feedback.clean_data", &[("error", &format!("{error:#}"))]));
                        return;
                    }
                    self.message(crate::i18n::text("plugin_feedback.cleanup_done"));
                }
                if credentials {
                    self.action(Action::DeleteCredential {
                        namespace,
                        slot: None,
                    });
                }
            }
            Action::Resize(key, viewport) => {
                if self
                    .lifecycle
                    .wanted
                    .get(&key)
                    .is_some_and(|module| module.interactive)
                    && viewport.width.is_finite()
                    && viewport.height.is_finite()
                    && viewport.scale.is_finite()
                    && viewport.width > 0.
                    && viewport.height > 0.
                    && viewport.scale > 0.
                {
                    self.resize_canvas(key, viewport);
                }
            }
            Action::PanelAction {
                key,
                generation,
                surface_revision,
                panel_id,
                panel_revision,
                menu,
                pane,
                action,
                mut argument,
            } => {
                let latest = self
                    .view
                    .surfaces
                    .get(&key)
                    .and_then(|surface| self.current_surface_revision(&key, surface.revision));
                let available = latest.filter(|surface| surface.generation == generation).is_some_and(|surface| {
                    let Some(panel) = &surface.frame.panel else { return false; };
                    if panel.id != panel_id { return false; }
                    if pane == "@menu" && let Some(menu) = &panel.context_menu {
                        return surface_revision <= surface.revision && panel_revision <= panel.revision
                            && menu.validates_action(&action, &argument);
                    }
                    if surface.revision == surface_revision && panel.revision == panel_revision
                        && panel.validated_action(&pane, &action) { return true; }
                    // Preview completion may repaint an open legacy menu. Only the exact
                    // host-displayed menu retains authority; changed targets/options do not.
                    let same_menu = pane == "@menu" && menu.is_some() && menu == panel.menu
                        && surface_revision <= surface.revision && panel_revision <= panel.revision
                        && panel.validated_action(&pane, &action);
                    // Full-text edit reports may outlive a paint revision, but never their document or worker.
                    let same_document_edit = panel.panes.iter().find(|candidate| candidate.id == pane).is_some_and(|pane| {
                        matches!(&pane.content, nanobug_plugin_sdk::panel::Content::Text { document }
                            if !document.read_only && document.on_change.as_deref() == Some(&action)
                                && argument.get("document_id").and_then(serde_json::Value::as_str) == Some(document.id.as_str()))
                    });
                    // A scroll callback may race a selection repaint, but must still name the exact loaded tail.
                    let same_pagination = panel.validated_pagination(&pane, &action, &argument);
                    let same_navigation = surface_revision <= surface.revision && panel_revision <= panel.revision
                        && (panel.validated_navigation(&pane, &action, &argument)
                            || panel.validated_return(&pane, &action, &argument)
                            || panel.validated_row_activation(&pane, &action, &argument)
                            || panel.validated_row_menu(&pane, &action, &argument)
                            // Dismissal belongs to the panel, not a transient form pane. Escape
                            // may remove that pane before an already queued q is dispatched.
                            || (action=="close" && panel.metadata_actions.contains(&action)
                                && panel.panes.iter().any(|candidate| panel.validated_action(&candidate.id,&action))));
                    same_menu || same_document_edit || same_pagination || same_navigation
                });
                if available {
                    // These identities come from the displayed host pane, not guest-controlled arguments.
                    if let Some(fields) = argument.as_object_mut() {
                        // Keep the current return focus when the dismissed form has already gone.
                        if action == "close" && let Some(panel) = latest.and_then(|surface| surface.frame.panel.as_ref())
                            && !panel.panes.iter().any(|candidate| candidate.id == pane)
                            && let Some(focus) = &panel.focus
                        {
                            fields.insert("focus".into(), serde_json::Value::String(focus.clone()));
                        }
                        fields.insert("pane".into(), serde_json::Value::String(pane));
                        fields.insert("panel_revision".into(), panel_revision.into());
                    }
                    self.invoke(
                        key,
                        PluginEvent::Ui { action, argument },
                        None,
                        Duration::from_secs(2),
                    );
                }
            }
            Action::SurfaceAction {
                key,
                revision,
                action,
                argument,
            } => {
                let available =
                    self.current_surface_revision(&key, revision)
                        .is_some_and(|surface| {
                            action == "submit"
                                && (surface.frame.input.is_some()
                                    || surface
                                        .frame
                                        .canvas
                                        .as_ref()
                                        .is_some_and(|canvas| canvas.has_input()))
                                || surface.frame.canvas.as_ref().is_some_and(|canvas| {
                                    canvas.hits.iter().any(|hit| hit.action == action)
                                })
                        });
                if available {
                    self.invoke(
                        key,
                        PluginEvent::Ui { action, argument },
                        None,
                        Duration::from_secs(2),
                    );
                }
            }
            Action::CanvasAction {
                key,
                revision,
                viewport,
                kind,
                action,
                argument,
            } => {
                if self
                    .layouts
                    .get(&key)
                    .is_some_and(|layout| layout.id == viewport)
                    && self
                        .current_surface_revision(&key, revision)
                        .is_some_and(|surface| {
                            surface
                                .frame
                                .canvas
                                .as_ref()
                                .is_some_and(|canvas| canvas.interaction.declares(kind, &action))
                                && (kind != EventKind::NextFrame
                                    || surface
                                        .drawing
                                        .as_ref()
                                        .is_some_and(|drawing| drawing.reports_underlines)
                                        == argument.get("underlines").is_some())
                        })
                    && (kind != EventKind::NextFrame
                        || self.frame_callbacks.get(&key) != Some(&revision))
                {
                    let call = if kind.is_passive() {
                        CallKind::CanvasPassive(kind)
                    } else {
                        CallKind::User
                    };
                    if self.invoke_with_kind(
                        key.clone(),
                        PluginEvent::Ui { action, argument },
                        None,
                        Duration::from_secs(2),
                        call,
                        None,
                    ) && kind == EventKind::NextFrame
                    {
                        self.frame_callbacks.insert(key, revision);
                    }
                }
            }
            Action::StageConfig(scope, value) => match self.config.stage(scope, value) {
                Ok(()) => self.message(crate::i18n::text("plugin_feedback.draft_saved")),
                Err(error) => self.message(format!("{error:#}")),
            },
            Action::EditConfig(scope, edit) => match self.config.edit(scope, edit) {
                Ok(()) => self.message(crate::i18n::text("plugin_feedback.draft_saved")),
                Err(error) => self.message(format!("{error:#}")),
            },
            Action::ResolveConfig(scope, revision, external) => {
                match self.config.resolve(scope, revision, external) {
                    Ok(()) if external => {
                        self.message(crate::i18n::text("plugin_feedback.external_draft"))
                    }
                    Ok(()) => self.message(crate::i18n::text("plugin_feedback.draft_kept")),
                    Err(error) => self.message(format!("{error:#}")),
                }
            }
            Action::SetCredential {
                namespace,
                slot,
                value,
                reply,
            } => {
                let credential = self.credentials.clone();
                let answer = reply.clone();
                let finish = self.finish.clone();
                if !self.can_use_credential(&namespace, &slot) {
                    let _ = reply.try_send(Err("Credential access is not granted".into()));
                } else if !self.credential_io.submit(move || {
                    let result = credential.set(&namespace, &slot, &value);
                    if result.is_ok() {
                        let _ = finish.send(ResultEvent::CredentialChanged(namespace, slot));
                    }
                    let result = result
                        .and_then(crate::plugins::credentials::SaveOutcome::confirmed)
                        .map_err(|error| error.to_string());
                    let _ = answer.try_send(result);
                }) {
                    let _ = reply.try_send(Err(crate::i18n::text("plugin_feedback.credentials_busy").into()));
                }
            }
            Action::DeleteCredential { namespace, slot } => {
                if slot
                    .as_ref()
                    .is_some_and(|slot| !self.can_use_credential(&namespace, slot))
                {
                    return;
                }
                let credential = self.credentials.clone();
                let finish = self.finish.clone();
                if !self.credential_io.submit(move || {
                    let result = credential.delete(&namespace, slot.as_deref());
                    let _ = finish.send(ResultEvent::Credential(namespace, slot, result));
                }) {
                    self.message(crate::i18n::text("plugin_feedback.credentials_busy"));
                }
            }
            Action::ApplyConfig(scope) => match self.config.prepare(scope, &self.records) {
                Ok((revision, scripts)) => {
                    let finish = self.finish.clone();
                    if self.install.submit(move || {
                        let result = check_scripts(scripts);
                        let _ = finish.send(ResultEvent::Config(scope, revision, result));
                    }) {
                        self.message(crate::i18n::text("plugin_feedback.checking_config"));
                    } else {
                        self.message(crate::i18n::text("plugin_feedback.manager_busy"));
                    }
                }
                Err(error) => {
                    self.config
                        .note_apply_issue(scope, None, config::ApplyIssue::Validation);
                    self.message(format!("{error:#}"));
                }
            },
            Action::Invoke {
                key,
                event,
                reply,
                timeout,
            } => {
                self.dispatch_invocation(key, event, reply, timeout);
            }
            _ => {}
        }
    }
}
