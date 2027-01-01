//! Plugin supervisor events.

use super::*;
pub(super) enum ResultEvent {
    Catalog(anyhow::Result<Vec<CatalogEntry>>),
    Prepared(u64, anyhow::Result<Prepared>),
    Installed(String, anyhow::Result<Installed>),
    Started(String, u64, anyhow::Result<Worker>),
    Asset(Key, u64, anyhow::Result<PathBuf>),
    /// Prepared scene still needs current ownership/layout guards and atomic acceptance.
    UiCanvas(
        Key,
        u64,
        nanobug_plugin_sdk::ui::Publication,
        Result<ui_publication::canvas::Prepared, String>,
    ),
    Frame(
        Key,
        u64,
        u64,
        GridSurface,
        anyhow::Result<PreparedCanvas>,
        u64,
    ),
    TextPrepared(
        Option<u64>,
        TextMeasurement,
        anyhow::Result<Vec<Option<serde_json::Value>>>,
    ),
    Config(config::ConfigScope, u64, anyhow::Result<()>),
    /// Syntax-checked settings page awaiting a supervisor-owned compare-and-swap commit.
    SettingsChecked(
        super::super::SettingsWrite,
        async_channel::Sender<Result<super::super::SettingsWrite, String>>,
        anyhow::Result<()>,
    ),
    Credential(
        String,
        Option<String>,
        anyhow::Result<crate::plugins::credentials::DeleteOutcome>,
        Option<crate::plugins::session::PackageReply>,
    ),
    CredentialChanged(String, String),
    CredentialAccess(credential_control::AccessResult),
    Command(u64, crate::commands::CommandResult<serde_json::Value>),
    Service(Key, u64, ServiceResult),
    /// A rejected request has no reservation and cannot consume a later request's authority.
    ServiceDenied(Key, u64, ServiceResult),
    Syntax(Key, u64, Version, ServiceResult),
    BuiltinSyntax(builtin_syntax::Stamp, Option<super::super::DocumentSyntax>),
    LanguageService(language::Pending, Result<serde_json::Value, String>),
    Analyzer(Key, u64, tools::lsp::Event),
    Tool(Key, u64, ServiceResult),
    Comparison(
        Key,
        u64,
        u64,
        ServiceResult,
        Option<Arc<crate::comparison_service::Captured>>,
    ),
    BackgroundToolStarted(
        Key,
        String,
        u64,
        anyhow::Result<tools::background::BackgroundProcess>,
    ),
    BackgroundToolStatus(Key, u64, u32, String),
    ToolOperations(u64, String, OperationsReview),
    Development(String, String, anyhow::Result<developer::BuildOutcome>),
}

pub(super) struct OperationsReview {
    pub(super) tools: anyhow::Result<Vec<tools::ToolOperation>>,
    pub(super) files: anyhow::Result<Vec<crate::plugins::file_operations::FileOperationReceipt>>,
}

/// A confirmed editor-side write keeps its plugin version until the background task drops its lease.
pub(super) struct FileWrite {
    pub(super) owner: Key,
    pub(super) ended: async_channel::Receiver<()>,
}

impl Engine {
    pub(super) fn event(&mut self, event: ResultEvent) {
        match event {
            ResultEvent::Catalog(result) => match result {
                Ok(entries) => {
                    self.view.catalog = Arc::new(entries);
                    self.changed = true;
                }
                Err(error) => self.message(crate::i18n::format(
                    "plugin_feedback.read_marketplace",
                    &[("error", &format!("{error:#}"))],
                )),
            },
            ResultEvent::Prepared(id, result) if self.installation.inspecting == Some(id) => {
                self.installation.inspecting = None;
                self.view.installing = false;
                match result {
                    Ok(package) => {
                        self.review_package(id, Change::Install(Box::new(package)));
                        if self.installation.direct_active() {
                            // The explicit batch request approved these exact staged bytes.
                            self.installation.approve(id);
                            self.view.review = None;
                            self.view.installing = true;
                            self.message(crate::i18n::text("plugin_feedback.waiting_operations"));
                        } else {
                            self.message(crate::i18n::text("plugin_feedback.zip_review"));
                        }
                    }
                    Err(error) => {
                        self.message(crate::i18n::format(
                            "plugin_feedback.install_rejected",
                            &[("error", &format!("{error:#}"))],
                        ));
                        self.finish_direct_install(Err(format!("{error:#}")));
                        self.installation
                            .finish_change(Err(crate::commands::Failure::failed(
                                "package_inspection_failed",
                            )));
                    }
                }
            }
            ResultEvent::Installed(key, result) => {
                self.installation.mutating = None;
                self.view.installing = false;
                let development = self.development.developer_install.take().is_some();
                self.installation.finish_change(
                    result
                        .as_ref()
                        .map(|_| ())
                        .map_err(|_| crate::commands::Failure::failed("package_install_failed")),
                );
                let receipt = self.installation.direct_active().then(|| {
                    result
                        .as_ref()
                        .cloned()
                        .map_err(|error| format!("{error:#}"))
                });
                match result {
                    Ok(record) => {
                        let prior = self.lifecycle.runtimes.remove(&key);
                        if development && let Some(prior) = prior {
                            self.lifecycle.runtimes.insert(
                                key.clone(),
                                Runtime {
                                    backoff: prior.backoff,
                                    memory: MemoryProtection {
                                        paused: prior.memory.paused,
                                        ..MemoryProtection::default()
                                    },
                                    ..Runtime::default()
                                },
                            );
                        }
                        self.view.surfaces.retain(|key, _| {
                            key.namespace != record.release.manifest.identity().namespace()
                        });
                        self.frames.remove_plugin(&key);
                        self.message(crate::i18n::format(
                            "plugin_feedback.installed",
                            &[
                                (
                                    "name",
                                    &record
                                        .release
                                        .manifest
                                        .display(crate::i18n::locale().tag())
                                        .0,
                                ),
                                ("version", &record.release.manifest.version),
                            ],
                        ));
                    }
                    Err(error) if development => {
                        self.log(&key, &format!("Development reload: {error:#}"));
                        self.message(crate::i18n::text("plugin_feedback.reload_skipped"));
                    }
                    Err(error) => self.message(crate::i18n::format(
                        "plugin_feedback.install_failed",
                        &[("error", &format!("{error:#}"))],
                    )),
                }
                self.reload();
                if let Some(receipt) = receipt {
                    self.finish_direct_install(receipt);
                }
            }
            ResultEvent::Started(key, id, result) => {
                let Some(runtime) = self
                    .lifecycle
                    .runtimes
                    .get_mut(&key)
                    .filter(|runtime| runtime.starting == Some(id))
                else {
                    return;
                };
                runtime.starting = None;
                match result {
                    Ok(worker) => {
                        runtime.generation = id;
                        runtime.worker = Some(worker);
                    }
                    Err(error) => {
                        runtime.backoff.failed(Instant::now());
                        self.log(&key, &format!("Could not start plugin worker: {error:#}"));
                        self.recover_candidate(&key);
                    }
                }
            }
            ResultEvent::Asset(key, generation, result) => self.open_asset(key, generation, result),
            ResultEvent::UiCanvas(key, generation, publication, result) => {
                self.ui_canvas_prepared(key, generation, publication, result)
            }
            ResultEvent::Frame(key, generation, revision, frame, result, prepare_us) => {
                self.last_canvas_prepare_us
                    .insert(key.namespace.clone(), prepare_us);
                self.canvas_prepared(key, generation, revision, frame, result);
            }
            ResultEvent::TextPrepared(ticket, mut request, result) => {
                if let Some(ticket) = ticket {
                    self.requests.pending_measurements.remove(&ticket);
                }
                if self.text_measurement_live(&request) {
                    match result {
                        Ok(prepared) if prepared.iter().all(Option::is_some) => {
                            let lines = prepared.into_iter().flatten().collect();
                            self.reply_text_measurement(
                                request,
                                Ok(serde_json::Value::Array(lines)),
                            );
                        }
                        Ok(prepared) if self.view.text_measurements.len() < 16 => {
                            request.prepared = prepared.into();
                            let id = self.next();
                            self.view.text_measurements.insert(id, request);
                            self.changed = true;
                        }
                        Ok(_) => self.reply_text_measurement(
                            request,
                            Err("Text measurement queue is busy".into()),
                        ),
                        Err(error) => self.reply_text_measurement(request, Err(error.to_string())),
                    }
                } else {
                    self.cancel_text_measurement(request);
                }
            }
            ResultEvent::SettingsChecked(request, reply, checked) => {
                self.finish_settings_write(request, reply, checked);
            }
            ResultEvent::Config(scope, revision, result) => {
                self.config_checked(scope, revision, result)
            }
            ResultEvent::Credential(namespace, slot, result, reply) => {
                if let Some(reply) = reply {
                    let status = if matches!(
                        result,
                        Ok(crate::plugins::credentials::DeleteOutcome::Removed)
                    ) {
                        Ok(())
                    } else {
                        Err(crate::commands::Failure::failed(
                            "credential_removal_failed",
                        ))
                    };
                    self.installation.queue_receipt(reply, status);
                }
                self.credential_removal_finished(&namespace, slot, result);
            }
            ResultEvent::CredentialChanged(namespace, slot) => {
                self.refresh_credentials();
                self.changed_credential(&namespace, Some(slot));
            }
            ResultEvent::CredentialAccess(access) => self.credential_access_finished(access),
            ResultEvent::Syntax(key, generation, version, mut result) => {
                let current = self
                    .projects
                    .get(&key.instance.project)
                    .and_then(|project| project.document.as_ref())
                    .map(|doc| (doc.opening, doc.revision));
                if version.is_some() && version != current {
                    result.value = Err("Document changed while parsing".into());
                }
                self.event(ResultEvent::Service(key, generation, result));
            }
            ResultEvent::BuiltinSyntax(stamp, data) => self.finish_builtin_syntax(stamp, data),
            ResultEvent::LanguageService(pending, result) => {
                self.language_service_finished(pending, result);
            }
            ResultEvent::Analyzer(key, generation, event) => {
                self.analyzer_event(&key, generation, event);
            }
            ResultEvent::ServiceDenied(key, generation, result) => {
                self.finish_service(&key.namespace);
                if self.lifecycle.wanted.contains_key(&key)
                    && self
                        .lifecycle
                        .runtimes
                        .get(&key.namespace)
                        .is_some_and(|runtime| {
                            runtime.generation == generation && runtime.worker.is_some()
                        })
                {
                    self.invoke_with_kind(
                        key,
                        PluginEvent::ServiceResult { result },
                        None,
                        Duration::from_secs(2),
                        CallKind::RejectedService,
                        None,
                    );
                }
            }
            ResultEvent::Command(id, result) => self.command_result(id, result),
            ResultEvent::Service(key, generation, result) => {
                self.finish_service(&key.namespace);
                let authority = self
                    .requests
                    .continuations
                    .remove(&(key.clone(), generation, result.token))
                    .flatten();
                if self.lifecycle.wanted.contains_key(&key)
                    && self
                        .lifecycle
                        .runtimes
                        .get(&key.namespace)
                        .is_some_and(|runtime| {
                            runtime.generation == generation && runtime.worker.is_some()
                        })
                {
                    self.invoke_with_kind(
                        key,
                        PluginEvent::ServiceResult { result },
                        None,
                        Duration::from_secs(2),
                        authority
                            .filter(|(_, _, expires)| *expires > Instant::now())
                            .map_or(CallKind::Service, |(user, remaining, expires)| {
                                if user {
                                    CallKind::UserContinuation { remaining, expires }
                                } else {
                                    CallKind::ReadContinuation { remaining, expires }
                                }
                            }),
                        None,
                    );
                }
            }
            ResultEvent::Tool(key, generation, result) => {
                self.finish_tool_write(&key);
                if result.value.is_err() {
                    self.log(
                        &key.namespace,
                        "Native tool request failed. Review operation results.",
                    );
                }
                let reviewed = self
                    .tool_review
                    .as_ref()
                    .map(|review| &review.namespace)
                    .or_else(|| self.view.tool_operations.as_ref().map(|(owner, _)| owner));
                if reviewed == Some(&key.namespace) {
                    self.request_operation_review(key.namespace.clone(), None);
                }
                self.event(ResultEvent::Service(key, generation, result));
            }
            ResultEvent::Comparison(key, generation, handle, mut result, data) => {
                let current = self
                    .lifecycle
                    .runtimes
                    .get(&key.namespace)
                    .is_some_and(|runtime| {
                        runtime.generation == generation && runtime.worker.is_some()
                    })
                    && self.lifecycle.wanted.contains_key(&key)
                    && self
                        .projects
                        .get(&key.instance.project)
                        .is_some_and(|project| self.trust.decision(&project.root) == Some(true))
                    && self.comparison_previews.finish(
                        &key,
                        generation,
                        handle,
                        &result,
                        data.as_ref(),
                    );
                if current {
                    if let Some(data) = data {
                        let previous = self
                            .view
                            .comparison_bindings
                            .iter()
                            .filter(|(_, grant)| grant.owner == key)
                            .map(|(id, _)| *id)
                            .collect::<Vec<_>>();
                        for id in previous.iter().take(previous.len().saturating_sub(3)) {
                            self.view.comparison_bindings.remove(id);
                        }
                        self.view.comparison_bindings.insert(
                            handle,
                            super::super::ComparisonBinding {
                                owner: key.clone(),
                                generation,
                                data,
                            },
                        );
                        // Retain recent grants, bounded globally as well as by owner. Existing native
                        // panes pin their shared sources independently until they close.
                        while self.view.comparison_bindings.len() > 1
                            && self
                                .view
                                .comparison_bindings
                                .values()
                                .map(|g| {
                                    g.data.documents.iter().map(|d| d.text.len()).sum::<usize>()
                                        + g.data
                                            .files
                                            .iter()
                                            .flatten()
                                            .map(|(_, bytes)| bytes.len())
                                            .sum::<usize>()
                                })
                                .sum::<usize>()
                                > 192 * 1024 * 1024
                        {
                            let oldest = *self.view.comparison_bindings.keys().next().unwrap();
                            self.view.comparison_bindings.remove(&oldest);
                        }
                        self.changed = true;
                    }
                    self.event(ResultEvent::Tool(key, generation, result));
                } else {
                    // Retire the exact continuation without reporting supersession as a failed tool.
                    result.value = Err(nanobug_plugin_sdk::comparison::CAPTURE_SUPERSEDED.into());
                    self.finish_tool_write(&key);
                    self.event(ResultEvent::Service(key, generation, result));
                }
            }
            ResultEvent::BackgroundToolStarted(key, tool, id, result) => {
                self.background_tool_started(key, tool, id, result);
            }
            ResultEvent::BackgroundToolStatus(key, generation, token, tool) => {
                let value = self.current_background_tool_status(&key, tool);
                self.event(ResultEvent::Service(
                    key,
                    generation,
                    ServiceResult { token, value },
                ));
            }
            ResultEvent::ToolOperations(id, namespace, result) => {
                if let Some(review) = self
                    .tool_review
                    .take_if(|r| r.id == id && r.namespace == namespace)
                {
                    if let Some(request) = review.request {
                        if let Err(error) = self.validate_operation_review(&request) {
                            self.installation.queue_receipt(request.reply, Err(error));
                            self.changed = true;
                            return;
                        }
                        let outcome = if result.tools.is_ok() && result.files.is_ok() {
                            Ok(())
                        } else {
                            Err(crate::commands::Failure::failed(
                                "operation_history_unavailable",
                            ))
                        };
                        self.installation.queue_receipt(request.reply, outcome);
                    }
                    match result.tools {
                        Ok(operations) => {
                            self.view.tool_operations = Some((namespace.clone(), operations));
                            self.changed = true;
                        }
                        Err(error) => self.message(crate::i18n::format(
                            "plugin_feedback.read_tools",
                            &[("error", &format!("{error:#}"))],
                        )),
                    }
                    match result.files {
                        Ok(operations) => {
                            self.view.file_operations = Some((namespace, operations));
                            self.changed = true;
                        }
                        Err(error) => self.message(crate::i18n::format(
                            "plugin_feedback.read_files",
                            &[("error", &format!("{error:#}"))],
                        )),
                    }
                }
            }
            ResultEvent::Development(namespace, digest, result) => {
                let Some((job, cancelled)) = self.development.developer_job.take() else {
                    return;
                };
                let managed = self
                    .installation
                    .building
                    .as_ref()
                    .is_some_and(|token| Arc::ptr_eq(&cancelled, token));
                if job != namespace
                    || cancelled.load(Ordering::Acquire)
                    || self
                        .releases
                        .get(&namespace)
                        .is_none_or(|release| release.digest != digest)
                {
                    if managed {
                        self.installation
                            .finish_change(Err(crate::commands::Failure::cancelled()));
                        self.view.installing = false;
                        self.changed = true;
                    }
                    return;
                }
                let succeeded = result
                    .as_ref()
                    .is_ok_and(|outcome| outcome.prepared.as_ref().is_some_and(Result::is_ok));
                match result {
                    Ok(outcome) => {
                        self.development
                            .developer_stamps
                            .insert(namespace.clone(), outcome.stamp.clone());
                        if let Some(result) = outcome.prepared {
                            match result {
                                Ok(package) if package.release.digest != digest => {
                                    self.development.developer_ready = Some(Change::Development(
                                        Box::new(package),
                                        developer::Candidate {
                                            source: outcome.source,
                                            stamp: outcome.stamp,
                                            base: digest,
                                            cancelled,
                                            permissions_reviewed: false,
                                        },
                                    ));
                                }
                                Ok(_) => self
                                    .message(crate::i18n::text("plugin_feedback.build_unchanged")),
                                Err(error) => {
                                    self.log(&namespace, &format!("Development build: {error:#}"))
                                }
                            }
                        }
                    }
                    Err(error) => {
                        self.development.developer_stamps.remove(&namespace);
                        self.log(&namespace, &format!("Development source: {error:#}"));
                        self.development.developer_due = Instant::now() + Duration::from_secs(3);
                    }
                }
                if managed && self.development.developer_ready.is_none() {
                    self.installation.finish_change(if succeeded {
                        Ok(())
                    } else {
                        Err(crate::commands::Failure::failed("development_build_failed"))
                    });
                    self.view.installing = false;
                    self.changed = true;
                }
            }
            _ => {}
        }
    }
}
