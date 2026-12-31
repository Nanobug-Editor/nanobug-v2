//! Deliver the result only after the supervisor has published the matching view.
use super::{Action, Engine, Installations};
use crate::{
    commands::{Cancellation, CommandResult, Failure},
    plugins::session::{
        ConfigEdit, ConfigScope, ConfigTarget, PackageOperation, PackageReceipt,
        PackageReply as Reply, PackageRequest,
    },
};

pub(super) type Receipt = (Reply, PackageReceipt);

pub(super) struct Pending {
    pub(super) cancellation: Cancellation,
    pub(super) digest: Option<String>,
    // The install request and its explicit approval both wait for the same filesystem commit.
    replies: Vec<Reply>,
}

enum Progress {
    Complete,
    Waiting(Option<String>),
}

impl Installations {
    pub(in crate::plugins::session::engine) fn queue_receipt(
        &mut self,
        reply: Reply,
        result: CommandResult<()>,
    ) {
        self.replies.push((reply, result.into()));
    }

    pub(in crate::plugins::session::engine) fn finish_change(&mut self, result: CommandResult<()>) {
        self.building = None;
        if let Some(waiting) = self.waiting.take() {
            self.replies.extend(
                waiting
                    .replies
                    .into_iter()
                    .map(|reply| (reply, result.clone().into())),
            );
        }
    }
    pub(in crate::plugins::session::engine) fn publish_receipts(&mut self) {
        for (sender, result) in self.replies.drain(..) {
            let _ = sender.try_send(result);
        }
    }
}

impl Engine {
    /// One supervisor step can publish a result before or after setting its message. Capture
    /// only the receipts and message produced by that step, before the next action can run.
    pub(in crate::plugins::session::engine) fn with_package_feedback(
        &mut self,
        step: impl FnOnce(&mut Self),
    ) {
        let start = self.installation.replies.len();
        let serial = self.message_serial;
        step(self);
        if self.message_serial != serial {
            for (_, receipt) in &mut self.installation.replies[start..] {
                if receipt.result != Err(Failure::cancelled()) {
                    receipt.message = Some(self.view.message.clone());
                }
            }
        }
    }

    pub(in crate::plugins::session::engine) fn resolve_package_config(
        &mut self,
        scope: ConfigScope,
        revision: u64,
        external: bool,
    ) -> CommandResult<()> {
        match self.config.resolve(scope, revision, external) {
            Ok(()) => {
                self.message(crate::i18n::text(if external {
                    "plugin_feedback.external_draft"
                } else {
                    "plugin_feedback.draft_kept"
                }));
                Ok(())
            }
            Err(error) => {
                self.message(format!("{error:#}"));
                Err(Failure::failed("configuration_resolution_failed"))
            }
        }
    }

    pub(in crate::plugins::session::engine) fn config_current(
        &mut self,
        target: &ConfigTarget,
    ) -> bool {
        if self.config.revision(target.scope) != Some(target.revision)
            || self
                .records
                .get(&target.namespace)
                .is_none_or(|record| record.release.digest != target.digest)
        {
            return false;
        }
        if self
            .store
            .reviewed(&target.namespace, &target.digest)
            .is_none()
        {
            self.reload();
            self.message(crate::i18n::text("plugin_manager.compare_changed_again"));
            return false;
        }
        true
    }

    pub(in crate::plugins::session::engine) fn edit_package_config(
        &mut self,
        scope: ConfigScope,
        edit: ConfigEdit,
    ) -> CommandResult<()> {
        match self.config.edit(scope, edit) {
            Ok(()) => {
                self.message(crate::i18n::text("plugin_feedback.draft_saved"));
                Ok(())
            }
            Err(error) => {
                self.message(format!("{error:#}"));
                Err(Failure::failed("plugin_edit_failed"))
            }
        }
    }

    pub(in crate::plugins::session::engine) fn manage_package(&mut self, request: PackageRequest) {
        if let PackageOperation::ReviewOperations { namespace, .. } = &request.operation {
            self.request_operation_review(namespace.clone(), Some(request));
            return;
        }
        let PackageRequest {
            operation,
            cancellation,
            reply,
        } = request;
        if let PackageOperation::RetrySettings { key, generation } = operation {
            let live = self
                .lifecycle
                .runtimes
                .get_mut(&key.namespace)
                .filter(|runtime| {
                    self.enabled && runtime.generation == generation && runtime.worker.is_some()
                })
                .and_then(|runtime| runtime.instances.get_mut(&key.instance))
                .filter(|live| {
                    live.opened
                        && live.settings_error.is_some()
                        && !live.retry_settings
                        && live.settings_retry.is_none()
                        && live.failure.is_none()
                        && live.refresh.as_ref().is_none_or(|r| !r.settings)
                        && self.lifecycle.wanted.contains_key(&key)
                        && !self.installation.occupied()
                });
            if cancellation.is_cancelled() {
                self.installation
                    .queue_receipt(reply, Err(Failure::cancelled()));
            } else if let Some(live) = live {
                live.retry_settings = true;
                live.settings_retry = Some(super::super::SettingsRetry {
                    outcome: None,
                    cancellation,
                    reply,
                    deadline: std::time::Instant::now() + super::super::PREPARE_TIMEOUT,
                });
            } else {
                self.installation
                    .queue_receipt(reply, Err(Failure::unavailable("plugin_runtime_changed")));
            }
            self.changed = true;
            return;
        }
        if let PackageOperation::CleanLocalData(target) = operation {
            self.clean_retained(target, Some((cancellation, reply)));
            return;
        }
        if let PackageOperation::DeleteCredential(target) = operation {
            self.delete_credential(
                target.namespace.clone(),
                Some(target.slot.clone()),
                Some((target, cancellation, reply)),
            );
            return;
        }
        if let PackageOperation::ApplyConfig(target) = operation {
            self.start_config_apply(target.scope, Some((target, cancellation, reply)));
            return;
        }
        let result = if cancellation.is_cancelled() {
            Err(Failure::cancelled())
        } else {
            self.change_package(operation)
        };
        match result {
            Ok(Progress::Waiting(digest)) => {
                self.installation
                    .waiting
                    .get_or_insert_with(|| Pending {
                        cancellation,
                        digest,
                        replies: Vec::new(),
                    })
                    .replies
                    .push(reply);
            }
            other => self.installation.queue_receipt(reply, other.map(drop)),
        }
        self.changed = true;
    }

    fn change_package(&mut self, operation: PackageOperation) -> CommandResult<Progress> {
        use PackageOperation::*;
        if self.installation.direct_active() {
            return Err(Failure::unavailable("package_busy"));
        }
        if let CancelPending(id) = operation {
            if !self.view.installing
                || self.view.installation_id != id
                || self.view.review.is_some()
                || self.installation.mutating.is_some()
            {
                return Err(Failure::unavailable("package_review_changed"));
            }
            self.action(Action::CancelInstall);
            return Ok(Progress::Complete);
        }
        if let Approve(token) | Cancel(token) = operation {
            if self
                .view
                .review
                .as_ref()
                .is_none_or(|review| review.token != token)
            {
                return Err(Failure::unavailable("package_review_changed"));
            }
            if matches!(operation, Cancel(_)) {
                self.action(Action::CancelInstall);
                return Ok(Progress::Complete);
            }
            if self
                .installation
                .waiting
                .as_ref()
                .is_some_and(|p| p.cancellation.is_cancelled())
            {
                return Err(Failure::cancelled());
            }
            self.action(Action::Approve(token));
            if self.installation.pending_change.is_none() {
                return Err(Failure::unavailable("package_review_changed"));
            }
            return Ok(Progress::Waiting(None));
        }
        if self.installation.occupied() {
            return Err(Failure::unavailable("package_busy"));
        }
        let removing = matches!(operation, Remove { .. });
        match operation {
            RetryTool { key, digest, tool } => {
                if self
                    .records
                    .get(&key.namespace)
                    .is_none_or(|record| record.release.digest != digest)
                    || !self.retry_background_tool(key, tool)
                {
                    return Err(Failure::unavailable("plugin_tool_changed"));
                }
                return Ok(Progress::Complete);
            }
            ResumePlugins if self.view.core_only => {
                self.action(Action::ResumePlugins);
                if self.view.core_only {
                    return Err(Failure::failed("plugin_recovery_failed"));
                }
                return Ok(Progress::Complete);
            }
            Reinstall { namespace, digest } => {
                let release = self
                    .view
                    .retained
                    .get(&namespace)
                    .filter(|release| release.digest == digest)
                    .ok_or_else(|| Failure::unavailable("package_changed"))?;
                self.store
                    .with_retained(&namespace, &digest, || Ok(()))
                    .map_err(|_| Failure::unavailable("package_changed"))?;
                self.action(Action::InspectZip(release.source.clone()));
            }
            ReloadDevelopment { namespace, digest } if self.view.development => {
                let release = self
                    .store
                    .reviewed(&namespace, &digest)
                    .filter(|record| record.release.development)
                    .ok_or_else(|| Failure::unavailable("package_changed"))?;
                self.action(Action::InspectDevelopment(release.release.source));
            }
            SampleRuntime {
                namespace,
                generation,
                enabled,
            } => {
                if self
                    .lifecycle
                    .runtimes
                    .get(&namespace)
                    .is_none_or(|runtime| runtime.generation != generation)
                    || self.view.sampling.contains(&namespace) == enabled
                {
                    return Err(Failure::unavailable("plugin_runtime_changed"));
                }
                self.action(Action::SampleRuntime(namespace, enabled));
                return Ok(Progress::Complete);
            }
            ResolveConfig(target, external) => {
                if !self.config_current(&target) {
                    return Err(Failure::unavailable("configuration_changed"));
                }
                self.resolve_package_config(target.scope, target.revision, external)?;
                return Ok(Progress::Complete);
            }
            BuildDevelopment(target, settings) => {
                if !self.view.development
                    || !self.enabled
                    || self.development.developer_job.is_some()
                    || self.development.developer_ready.is_some()
                    || !self.config_current(&target)
                    || !self
                        .releases
                        .get(&target.namespace)
                        .is_some_and(|release| release.development)
                    || settings.source.is_none()
                    || self.view.developer_settings.get(&target.namespace) != Some(&settings)
                {
                    return Err(Failure::unavailable("development_build_changed"));
                }
                let cancelled = self
                    .start_development_build(target.namespace, true)
                    .ok_or_else(|| Failure::unavailable("plugin_manager_busy"))?;
                self.installation.building = Some(cancelled);
                self.begin_installation();
                return Ok(Progress::Waiting(None));
            }
            DeveloperSettings {
                target,
                original,
                settings,
            } => {
                if !self.config_current(&target)
                    || self
                        .view
                        .developer_settings
                        .get(&target.namespace)
                        .cloned()
                        .unwrap_or_default()
                        != original
                {
                    return Err(Failure::unavailable("configuration_changed"));
                }
                self.save_developer_settings(target.namespace, settings)?;
                return Ok(Progress::Complete);
            }
            EditConfig(target, edit) => {
                if !self.config_current(&target) {
                    return Err(Failure::unavailable("configuration_changed"));
                }
                self.edit_package_config(target.scope, *edit)?;
                return Ok(Progress::Complete);
            }
            SetEnabled {
                namespace,
                digest,
                enabled,
            } => {
                let result =
                    self.store
                        .change_enabled(&namespace, Some((&digest, !enabled)), enabled);
                self.reload();
                if let Err(error) = result {
                    self.message(error.to_string());
                    return Err(Failure::failed("package_enable_failed"));
                }
                self.message(crate::i18n::text(if enabled {
                    "plugin_feedback.enabled"
                } else {
                    "plugin_feedback.disabled"
                }));
                return Ok(Progress::Complete);
            }
            Remove { namespace, digest } | Retry { namespace, digest } => {
                if self
                    .records
                    .get(&namespace)
                    .is_none_or(|r| r.release.digest != digest)
                {
                    return Err(Failure::unavailable("package_changed"));
                }
                if removing {
                    self.action(Action::Uninstall(namespace));
                    return Ok(Progress::Waiting(Some(digest)));
                }
                self.action(Action::Retry(namespace));
                return Ok(Progress::Complete);
            }
            InspectCatalog(entry) => {
                if !self.view.catalog.iter().any(|item| {
                    item.identity == entry.identity
                        && item.version == entry.version
                        && item.zip == entry.zip
                }) {
                    return Err(Failure::unavailable("package_changed"));
                }
                self.action(Action::InspectCatalog(entry));
            }
            InspectZip(path) => self.action(Action::InspectChosenZip(path)),
            InspectDevelopment(path) if self.view.development => {
                self.action(Action::InspectDevelopment(path))
            }
            _ => return Err(Failure::unavailable("package_changed")),
        }
        self.installation
            .inspecting
            .map(|_| Progress::Waiting(None))
            .ok_or_else(|| Failure::unavailable("package_busy"))
    }
}
