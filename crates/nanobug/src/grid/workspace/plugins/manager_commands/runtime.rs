//! Row actions are resolved against the release or runtime that supplied the visible inspector.
use super::*;
use crate::grid::workspace::plugins::{Action, Target};
use nanobug::plugins::session::CleanupTarget;

type Operation = Command<NoArgs, ()>;
const SAMPLE: Operation = Command::new("plugins.sample_runtime");
const REVIEW: Operation = Command::new("plugins.review_operations");
const CLEAN: Operation = Command::new("plugins.clean_local_data");
const RESUME: Operation = Command::new("plugins.resume");
pub(super) const CANCEL_INSTALL: Operation = Command::new("plugins.cancel_install");
const RETRY_SETTINGS: Operation = Command::new("plugins.retry_settings");
const RETRY_TOOL: Operation = Command::new("plugins.retry_tool");
const REINSTALL: Operation = Command::new("plugins.reinstall");
const RELOAD: Operation = Command::new("plugins.reload_development");

pub(super) fn register(registry: &mut HostRegistry) -> CommandResult<()> {
    registry.register(
        CANCEL_INSTALL,
        definition(CANCEL_INSTALL.id, "plugin_controls.cancel_review")
            .sources([OriginKind::User])
            .risk(Risk::Medium)
            .history(History::Irreversible),
        |ws, req, _| {
            if !genuine(req) {
                return Err(Failure::denied("user_confirmation_required"));
            }
            check(ws.manager_ready() && ws.pending_install_visible())
        },
        |ws, _, req, _| {
            ws.request_package(
                PackageOperation::CancelPending(ws.plugins.view.installation_id),
                req,
            )
        },
    )?;
    for (cmd, title) in [
        (SAMPLE, "plugin_controls.sample_runtime"),
        (REVIEW, "plugin_manager.read_operations"),
        (CLEAN, "plugin_manager.cleanup_apply"),
        (RESUME, "plugin_manager.resume"),
        (RETRY_SETTINGS, "plugin_manager.retry_module_settings"),
        (RETRY_TOOL, "plugin_manager.retry"),
        (REINSTALL, "plugin_manager.install_again"),
        (RELOAD, "plugin_manager.reload"),
    ] {
        let mut def = definition(cmd.id, title).sources([OriginKind::User]);
        if cmd.id != REVIEW.id {
            def = def.risk(Risk::Medium).history(History::Irreversible);
        }
        if cmd.id == CLEAN.id {
            def = def.risk(Risk::High).confirm_each_time();
        }
        registry.register(
            cmd,
            def,
            move |ws, req, _| {
                if !genuine(req) {
                    return Err(Failure::denied("user_confirmation_required"));
                }
                check(
                    ws.manager_ready()
                        && ws
                            .runtime_operation()
                            .is_some_and(|(actual, _)| actual.id == cmd.id),
                )
            },
            |ws, ui, req, _| ws.run_runtime_operation(req, ui),
        )?;
    }
    Ok(())
}

impl Workspace {
    pub(super) fn selected_catalog_update(&self) -> Option<usize> {
        if self.plugin_manager_mode() != "detail" {
            return None;
        }
        let Target::Action(Action::InspectCatalog(entry)) = self.selected_manager_action()? else {
            return None;
        };
        if self.plugins.manager.detail.as_deref()? != entry.identity.namespace() {
            return None;
        }
        self.plugins.view.catalog.iter().position(|item| {
            item.identity == entry.identity
                && item.version == entry.version
                && item.zip == entry.zip
        })
    }

    pub(super) fn dispatch_manager_row(
        &mut self,
        req: &Invocation,
        ui: Ui<'_, '_, Self>,
    ) -> Option<Execution<()>> {
        let (window, cx) = (ui.window, ui.cx);
        let (action, namespace) = if let Some(index) = self
            .plugin_manager_view()
            .market_index()
            .or_else(|| self.selected_catalog_update())
        {
            let entry = &self.plugins.view.catalog[index];
            let installed = self
                .plugins
                .view
                .installed
                .iter()
                .any(|r| r.release.manifest.identity() == entry.identity);
            (
                if installed {
                    BrowserAction::Update
                } else {
                    BrowserAction::Install
                },
                entry.identity.namespace(),
            )
        } else {
            match self.selected_manager_action()? {
                Target::RetryModule(Action::Retry(namespace)) => (BrowserAction::Retry, namespace),
                Target::ConfigureShortcut(command) => {
                    self.plugins.open = false;
                    let job = self.execute_command(
                        "keymap.open",
                        json!({"command":command}),
                        req.call.clone(),
                        window,
                        cx,
                    );
                    if !matches!(
                        job.status(),
                        nanobug::commands::Status::Success | nanobug::commands::Status::Running
                    ) {
                        self.plugins.open = true;
                    } else {
                        self.plugins.composition.clear();
                    }
                    self.plugin_refresh(window, cx);
                    return Some(Self::control_result(job, req, cx));
                }
                Target::Action(_) | Target::RetryModule(_) => {
                    return Some(Execution::failure(Failure::unavailable("package_changed")));
                }
                _ => return None,
            }
        };
        Some(self.invoke_command(
            Command::<Package, ()>::new(action.id()),
            Package {
                namespace: Some(namespace),
            },
            req.call.clone(),
            window,
            cx,
        ))
    }

    pub(super) fn pending_install_visible(&self) -> bool {
        self.plugins.view.installing
            && !self.plugins.has_operation_rows()
            && !self.plugins.manager.showing_commands()
            && matches!(self.plugin_manager_mode(), "detail" | "list" | "browse")
    }

    pub(super) fn selected_cleanup(&self) -> Option<CleanupTarget> {
        let Target::Action(Action::CleanLocalData {
            namespace,
            local,
            credentials,
        }) = self.selected_manager_action()?
        else {
            return None;
        };
        let release = self.plugins.view.retained.get(&namespace)?;
        let current = self.plugins.session.as_ref()?.view();
        if current
            .installed
            .iter()
            .any(|record| record.release.manifest.identity().namespace() == namespace)
            || current.retained.get(&namespace)?.digest != release.digest
            || credentials && !current.credential_owners.contains(&namespace)
        {
            return None;
        }
        Some(CleanupTarget {
            namespace,
            digest: release.digest.clone(),
            local,
            credentials,
        })
    }

    pub(super) fn runtime_operation(&self) -> Option<(Operation, PackageOperation)> {
        if !matches!(self.plugin_manager_mode(), "detail" | "browse" | "list") {
            return None;
        }
        let view = &self.plugins.view;
        let row = self.selected_manager_action()?;
        if matches!(row, Target::Action(Action::ResumePlugins)) && view.core_only {
            return Some((RESUME, PackageOperation::ResumePlugins));
        }
        let selected = self.plugins.manager.detail.as_ref()?;
        match row {
            Target::Action(Action::RetrySettings(key))
            | Target::RetryModule(Action::RetrySettings(key))
                if key.namespace == *selected =>
            {
                let generation = view.runtime_status.get(selected)?.generation;
                Some((
                    RETRY_SETTINGS,
                    PackageOperation::RetrySettings { key, generation },
                ))
            }
            Target::RetryModule(Action::RetryBackgroundTool(key, tool))
                if key.namespace == *selected =>
            {
                let record = view
                    .installed
                    .iter()
                    .find(|r| r.release.manifest.identity().namespace() == *selected)?;
                Some((
                    RETRY_TOOL,
                    PackageOperation::RetryTool {
                        key,
                        digest: record.release.digest.clone(),
                        tool,
                    },
                ))
            }
            Target::Action(Action::InspectZip(_)) => {
                let release = view.retained.get(selected)?;
                Some((
                    REINSTALL,
                    PackageOperation::Reinstall {
                        namespace: selected.clone(),
                        digest: release.digest.clone(),
                    },
                ))
            }
            Target::Action(Action::InspectDevelopment(_)) => {
                let record = view
                    .installed
                    .iter()
                    .find(|r| r.release.manifest.identity().namespace() == *selected)?;
                Some((
                    RELOAD,
                    PackageOperation::ReloadDevelopment {
                        namespace: selected.clone(),
                        digest: record.release.digest.clone(),
                    },
                ))
            }
            Target::Action(Action::CleanLocalData { .. }) => Some((
                CLEAN,
                PackageOperation::CleanLocalData(self.selected_cleanup()?),
            )),
            Target::Action(Action::SampleRuntime(namespace, enabled)) if namespace == *selected => {
                let generation = view.runtime_status.get(&namespace)?.generation;
                Some((
                    SAMPLE,
                    PackageOperation::SampleRuntime {
                        namespace,
                        generation,
                        enabled,
                    },
                ))
            }
            Target::Detail(Detail::Operations)
            | Target::Action(Action::ReviewToolOperations(_)) => {
                let installed = view
                    .installed
                    .iter()
                    .find(|r| r.release.manifest.identity().namespace() == *selected);
                let release = installed
                    .map(|r| &r.release)
                    .or_else(|| view.retained.get(selected))?;
                Some((
                    REVIEW,
                    PackageOperation::ReviewOperations {
                        namespace: selected.clone(),
                        digest: release.digest.clone(),
                        retained: installed.is_none(),
                    },
                ))
            }
            _ => None,
        }
    }

    fn run_runtime_operation(&mut self, req: &Invocation, ui: Ui<'_, '_, Self>) -> Execution<()> {
        let Some((_, operation)) = self.runtime_operation() else {
            return Execution::failure(Failure::unavailable("package_changed"));
        };
        if matches!(operation, PackageOperation::ReviewOperations { .. }) {
            self.plugins.manager.open_detail_page(Detail::Operations);
        }
        let task = self.request_package(operation, req);
        self.plugin_refresh(ui.window, ui.cx);
        task
    }
}
