//! Keep package changes associated with the selected release until durable completion.
use super::{BrowserAction, Execution, Failure, Input, Invocation, Workspace};
use crate::grid::render::MessageLevel;
use crate::grid::windows::plugin_manager::RemovalTarget;
use crate::grid::workspace::plugins::{ManagerRecipient, PluginCoordinator};
use gpui::{Context, Window};
use nanobug::{
    commands::{Completion, Interaction, Ui},
    plugins::session::{Action, PackageOperation, PackageReceipt, PackageRequest},
};

pub(in crate::grid::workspace::plugins) struct PendingPackage {
    done: Completion<()>,
    reply: async_channel::Receiver<PackageReceipt>,
    recipient: Option<ManagerRecipient>,
    pub(super) prompt: Option<Box<Input>>,
    pub(super) comparison: Option<nanobug::plugins::session::ConfigTarget>,
}

impl PluginCoordinator {
    /// Snapshot ready replies before reading the published view. A reply that races with the
    /// read must wait for the next notification, or it could acknowledge the previous view.
    pub(in crate::grid::workspace::plugins) fn ready_packages(&mut self) -> Vec<PendingPackage> {
        self.management
            .extract_if(.., |p| p.reply.is_closed() || !p.reply.is_empty())
            .collect()
    }
}

impl Workspace {
    /// Leaving an owner severs its UI attachment, even if it is reselected before the reply.
    pub(in crate::grid::workspace::plugins) fn detach_stale_package_requests(&mut self) {
        if self.plugins.management.is_empty() {
            return;
        }
        let current = self.plugin_manager_recipient();
        for pending in &mut self.plugins.management {
            if pending.recipient != current {
                pending.recipient = None;
                pending.prompt = None;
                pending.comparison = None;
            }
        }
    }

    pub(in crate::grid::workspace::plugins) fn finish_package_requests(
        &mut self,
        requests: Vec<PendingPackage>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        if requests.is_empty() {
            return;
        }
        let current = self.plugin_manager_recipient();
        for request in requests {
            let PackageReceipt {
                result,
                message: mut feedback,
            } = request
                .reply
                .try_recv()
                .unwrap_or_else(|_| Err(Failure::failed("plugin_session_ended")).into());
            if current.is_none() || current != request.recipient {
                if let Err(failure) = &result {
                    self.notifications
                        .mark_reported(request.done.invocation(), failure);
                }
                request.done.finish(result);
                continue;
            }
            let manager = &mut self.plugins.manager;
            if result.is_err()
                && manager.prompt.is_none()
                && let Some(input) = request.prompt
            {
                manager.prompt = Some(*input);
            }
            if let Some(target) = request.comparison {
                let restored = manager.finish_comparison(&target);
                if restored && result.is_err() {
                    feedback =
                        Some(nanobug::i18n::text("plugin_manager.compare_changed_again").into());
                }
            }
            if let Some(message) = feedback
                && !request.done.is_cancelled()
            {
                let level = if let Err(failure) = &result {
                    self.notifications
                        .mark_reported(request.done.invocation(), failure);
                    MessageLevel::Warning
                } else {
                    MessageLevel::Info
                };
                self.plugin_manager_notice(level, message, window, cx);
            }
            request.done.finish(result);
        }
    }
}

pub(in crate::grid::workspace::plugins) struct Removal {
    approval: Interaction,
    complete: Completion<serde_json::Value>,
    _cancel: gpui::Task<()>,
}

impl Workspace {
    fn removal_target(&self, id: &str) -> Option<RemovalTarget> {
        match id {
            "plugins.uninstall" => {
                let namespace = self.plugin_manager_view().browser_namespace()?;
                let record = self
                    .plugins
                    .view
                    .installed
                    .iter()
                    .find(|r| r.release.manifest.identity().namespace() == namespace)?;
                Some(RemovalTarget::Package {
                    namespace,
                    digest: record.release.digest.clone(),
                })
            }
            "plugins.delete_credential" => {
                self.selected_credential().map(RemovalTarget::Credential)
            }
            "plugins.clean_local_data" => self.selected_cleanup().map(RemovalTarget::Cleanup),
            _ => None,
        }
    }

    pub(in crate::grid::workspace) fn ask_plugin_removal(
        &mut self,
        approval: Interaction,
        ui: Ui<'_, '_, Self>,
    ) -> Execution {
        let Some(target) = self.removal_target(&approval.review().id) else {
            return Execution::failure(Failure::unavailable("package_changed"));
        };
        let (job, complete) = approval.pending();
        let cancellation = approval.cancellation().clone();
        let cancel = ui.cx.spawn_in(ui.window, async move |workspace, cx| {
            cancellation.cancelled().await;
            let _ = cx.update(|window, cx| {
                workspace.update(cx, |ws, cx| {
                    if ws
                        .plugins
                        .removal
                        .as_ref()
                        .is_some_and(|q| q.complete.is_cancelled())
                    {
                        ws.cancel_plugin_removal();
                        ws.plugin_refresh(window, cx);
                    }
                })
            });
        });
        self.plugins.manager.confirm_remove = Some(target);
        self.plugins.removal = Some(Removal {
            approval,
            complete,
            _cancel: cancel,
        });
        self.plugin_refresh(ui.window, ui.cx);
        job
    }

    pub(in crate::grid::workspace) fn cancel_plugin_removal(&mut self) {
        self.plugins.manager.confirm_remove = None;
        if let Some(request) = self.plugins.removal.take() {
            request.complete.finish(Err(Failure::cancelled()));
        }
    }

    pub(super) fn answer_plugin_removal(
        &mut self,
        accept: bool,
        req: &Invocation,
        window: &mut gpui::Window,
        cx: &mut gpui::Context<Self>,
    ) -> Execution<()> {
        if !accept {
            self.cancel_plugin_removal();
            self.plugin_refresh(window, cx);
            return Execution::success(());
        }
        let Some(request) = self.plugins.removal.take() else {
            return Execution::failure(Failure::unavailable("package_changed"));
        };
        let target = self.plugins.manager.confirm_remove.take();
        self.plugin_refresh(window, cx);
        if target.is_none() || target != self.removal_target(&request.approval.review().id) {
            let error = Failure::unavailable("package_changed");
            request.complete.finish(Err(error.clone()));
            return Execution::failure(error);
        }
        let registry = self.command_registry.clone();
        let execution = request
            .approval
            .approve(&registry, self, Ui::new(window, cx));
        let (job, done) = req.pending();
        cx.spawn(async move |_, _| {
            let result = execution.wait().await;
            request.complete.finish(result.clone());
            done.finish(result.map(drop));
        })
        .detach();
        job
    }

    pub(super) fn change_package(
        &mut self,
        action: BrowserAction,
        req: &Invocation,
    ) -> Execution<()> {
        let Some(namespace) = self.plugin_manager_view().browser_namespace() else {
            return Execution::failure(Failure::unavailable("package_changed"));
        };
        let Some(record) = self
            .plugins
            .view
            .installed
            .iter()
            .find(|r| r.release.manifest.identity().namespace() == namespace)
        else {
            return Execution::failure(Failure::unavailable("package_changed"));
        };
        let digest = record.release.digest.clone();
        let operation = if action == BrowserAction::Uninstall {
            PackageOperation::Remove { namespace, digest }
        } else if action == BrowserAction::Retry {
            PackageOperation::Retry { namespace, digest }
        } else {
            PackageOperation::SetEnabled {
                namespace,
                digest,
                enabled: action == BrowserAction::Enable,
            }
        };
        self.request_package(operation, req)
    }
    pub(super) fn request_package(
        &mut self,
        operation: PackageOperation,
        req: &Invocation,
    ) -> Execution<()> {
        let (execution, done) = req.pending();
        self.enqueue_package(operation, done);
        execution
    }
    pub(in crate::grid::workspace::plugins) fn enqueue_package(
        &mut self,
        operation: PackageOperation,
        done: Completion<()>,
    ) {
        let comparison = if let PackageOperation::ResolveConfig(target, _) = &operation {
            Some(target.clone())
        } else {
            None
        };
        let submitting_input = matches!(
            operation,
            PackageOperation::EditConfig(..) | PackageOperation::DeveloperSettings { .. }
        ) && self.plugin_manager_mode() == "input";
        let (reply, receive) = async_channel::bounded(1);
        let request = PackageRequest {
            operation,
            cancellation: done.invocation().call.cancellation().clone(),
            reply,
        };
        if !self.plugins.send(Action::ManagePackage(Box::new(request))) {
            done.finish(Err(Failure::unavailable("plugin_manager_busy")));
            return;
        }
        self.plugins.management.push(PendingPackage {
            recipient: self.plugin_manager_recipient(),
            done,
            reply: receive,
            comparison,
            prompt: if submitting_input {
                self.plugins.manager.prompt.take().map(Box::new)
            } else {
                None
            },
        });
    }

    pub(super) fn answer_install(
        &mut self,
        accept: bool,
        req: &Invocation,
        window: &mut gpui::Window,
        cx: &mut gpui::Context<Self>,
    ) -> Execution<()> {
        let Some(review) = self.plugins.view.review.as_ref() else {
            return Execution::failure(Failure::unavailable("package_review_changed"));
        };
        let token = review.token;
        if accept {
            let (pages, page) = self
                .plugin_manager_view()
                .install_review_page(review, self.plugin_manager_area());
            if page + 1 < pages.len() {
                self.advance_install_review(token, true);
                self.plugin_refresh(window, cx);
                return Execution::success(());
            }
        }
        self.request_package(
            if accept {
                PackageOperation::Approve(token)
            } else {
                PackageOperation::Cancel(token)
            },
            req,
        )
    }
}
