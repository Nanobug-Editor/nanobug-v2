//! Character rows and their corresponding keyboard or pointer actions.
use nanobug::filesystem::display_path;
pub(super) mod modules;

use super::{Detail, Input, ManagerWindow, Page, Prompt, comparison::Source};
use nanobug::{
    i18n,
    plugins::{
        file_operations::FileStepState,
        package::{Installed, Manifest, Provider, Release},
        session::{
            Action, BackgroundToolPhase, ConfigEdit, ConfigScope, Key, PROCESS_MEMORY_LABEL, Rule,
            State, ToolOperationState,
        },
    },
};
use nanobug_plugin_sdk::{Instance, Permission};

/// Immutable published state needed to describe packages; never owns a runtime or editor.
pub(in crate::grid) struct RowContext<'a> {
    /// Effective key for host-owned configuration actions, when bound.
    pub activate: Option<String>,
    /// Text metrics and available width for retry reasons in the Info pane.
    pub module_text: Option<(&'a crate::ui::text::TextSpacing, usize)>,
    /// Window-local selection, filters and detail tab.
    pub manager: &'a ManagerWindow,
    /// Last immutable snapshot published by the plugin session.
    pub view: &'a std::sync::Arc<nanobug::plugins::session::View>,
    /// Active project identity used to resolve configuration scope.
    pub active: Option<u64>,
    /// Project identities and roots visible to the session.
    pub projects: &'a [nanobug::plugins::session::Project],
    /// Published document metadata used to describe provider results.
    pub snapshots:
        &'a std::collections::BTreeMap<u64, std::sync::Arc<nanobug_plugin_sdk::DocumentSnapshot>>,
    /// Plugin window currently retained by the host.
    pub surface: Option<&'a Key>,
    /// Native text-layout allocation included in resource usage rows.
    pub native_field_bytes: usize,
}

pub(in crate::grid) enum Target {
    None,
    Details(String),
    Detail(Detail),
    Compare(Source),
    Action(Action),
    Scope,
    Prompt(Input),
    ConfigureShortcut(String),
    Surface(Key),
    ToggleModules,
    RetryModule(Action),
    Retained,
    CleanCredentials,
    CleanLocal,
    RetryDraftClose,
    ExportDraft,
    DiscardDraftClose,
    CancelDraftClose,
    ApplyCredential,
    EditCredential,
    DiscardCredential,
    Command(Key, String),
    ApplyEdits,
    ApplyFiles,
    Formatter(Key),
    Completion(String),
    /// An accepted completion that replaces a byte range in the current document.
    CompletionEdit(nanobug_plugin_sdk::Edit),
    Diagnostic(usize),
    /// Select a language provider's UTF-16 definition location.
    Definition(nanobug_plugin_sdk::language::Definition),
    /// Jump to an outline item in the same document opening and revision.
    Symbol(usize),
}

pub(in crate::grid) struct Row {
    /// A disabled action stays visible but routes to Target::None.
    pub disabled: bool,
    pub label: String,
    pub description: String,
    pub target: Target,
    /// The version and status of a package in the Installed or Marketplace list.
    pub(in crate::grid) package: Option<PackageColumns>,
}

/// Table cells for a package row. Action-only rows can use the full width.
pub(in crate::grid) struct PackageColumns {
    pub(in crate::grid) version: String,
    pub(in crate::grid) status: &'static str,
    /// Whether the local catalog contains a newer release of this identity.
    pub(in crate::grid) update_available: bool,
}

pub(in crate::grid) fn row(
    label: impl Into<String>,
    description: impl Into<String>,
    target: Target,
) -> Row {
    let label = label.into();
    Row {
        disabled: false,
        label: if label.contains(['\r', '\n']) {
            label.lines().collect::<Vec<_>>().join(" ")
        } else {
            label
        },
        description: description.into(),
        target,
        package: None,
    }
}

fn installed<'a>(ui: &RowContext<'a>) -> Option<&'a Installed> {
    let namespace = ui.manager.detail.as_ref()?;
    ui.view
        .installed
        .iter()
        .find(|record| record.release.manifest.identity().namespace() == *namespace)
}

pub(in crate::grid) fn manifest<'a>(ui: &RowContext<'a>) -> Option<&'a Manifest> {
    installed(ui)
        .map(|record| &record.release.manifest)
        .or_else(|| {
            ui.view
                .retained
                .get(ui.manager.detail.as_ref()?)
                .map(|release| &release.manifest)
        })
}

pub(in crate::grid) fn build(ui: &RowContext<'_>) -> Vec<Row> {
    if ui.view.waiting_for_operations {
        return vec![row(
            i18n::text("plugin_manager.later"),
            i18n::text("plugin_manager.later_description"),
            Target::Action(Action::CancelInstall),
        )];
    }
    if let Some(namespace) = &ui.manager.detail {
        return details(ui, namespace, ui.manager.detail_page);
    }
    source(ui)
}

pub(super) fn details(ui: &RowContext<'_>, namespace: &str, page: Detail) -> Vec<Row> {
    if page == Detail::Operations {
        return operations(ui, namespace);
    }
    let Some(record) = ui
        .view
        .installed
        .iter()
        .find(|record| record.release.manifest.identity().namespace() == namespace)
    else {
        return retained(ui, namespace);
    };
    match page {
        Detail::Info => {
            let mut items = modules::section(ui, namespace, record);
            items.extend(runtime_information(ui, namespace, record));
            for permission in &record.release.manifest.permissions {
                let description = permission_description(*permission);
                items.push(row(description, description, Target::None));
            }
            items
        }
        // The overview renders the package README, with no hidden selectable actions.
        Detail::Overview => Vec::new(),
        Detail::Rules => config(ui, namespace, &record.release, true),
        Detail::Settings => config(ui, namespace, &record.release, false),
        Detail::Logs => ui
            .view
            .logs
            .get(namespace)
            .into_iter()
            .flatten()
            .rev()
            .map(|line| row(line, line, Target::None))
            .collect(),
        Detail::Operations => unreachable!("handled before installed lookup"),
        Detail::Compare => compare(ui),
        Detail::Cleanup => Vec::new(),
    }
}

pub(super) fn source(ui: &RowContext<'_>) -> Vec<Row> {
    let query = ui.manager.search.to_lowercase();
    let matches = |name: &str, id: &str| {
        query.is_empty() || name.to_lowercase().contains(&query) || id.contains(&query)
    };
    match ui.manager.page {
        Page::Installed => {
            let mut rows = ui
                .view
                .installed
                .iter()
                .filter_map(|record| {
                    let manifest = &record.release.manifest;
                    let (title, description) = display(manifest);
                    if !matches(title, &manifest.id) && !matches(&manifest.name, &manifest.id) {
                        return None;
                    }
                    let identity = manifest.identity();
                    let status = if record.enabled {
                        "plugin_manager.status_enabled"
                    } else {
                        "plugin_manager.status_disabled"
                    };
                    let mut item = row(title, description, Target::Details(identity.namespace()));
                    item.package = Some(PackageColumns {
                        version: manifest.version.to_string(),
                        status: i18n::text(status),
                        update_available: ui.view.catalog.iter().any(|entry| {
                            entry.identity == identity && entry.version > manifest.version
                        }),
                    });
                    Some(item)
                })
                .collect::<Vec<_>>();
            if ui.view.core_only {
                rows.insert(
                    0,
                    row(
                        i18n::text("plugin_manager.resume"),
                        i18n::text("plugin_manager.resume_description"),
                        Target::Action(Action::ResumePlugins),
                    ),
                );
            }
            let retained =
                ui.view
                    .retained
                    .iter()
                    .filter(|(namespace, release)| {
                        !ui.view.installed.iter().any(|record| {
                            record.release.manifest.identity().namespace() == **namespace
                        }) && (matches(display(&release.manifest).0, &release.manifest.id)
                            || matches(&release.manifest.name, &release.manifest.id))
                    })
                    .collect::<Vec<_>>();
            if !retained.is_empty() {
                rows.push(row(
                    if ui.manager.retained_open {
                        i18n::text("plugin_manager.retained_open")
                    } else {
                        i18n::text("plugin_manager.retained_closed")
                    },
                    i18n::text("plugin_manager.retained_description"),
                    Target::Retained,
                ));
                if ui.manager.retained_open {
                    rows.extend(retained.into_iter().map(|(namespace, release)| {
                        row(
                            format!("  {}", display(&release.manifest).0),
                            display(&release.manifest).1,
                            Target::Details(namespace.clone()),
                        )
                    }));
                }
            }
            rows
        }
        Page::Marketplace => ui
            .view
            .catalog
            .iter()
            .filter_map(|entry| {
                let (title, description) = entry.display(i18n::locale().tag());
                if !matches(title, &entry.identity.id)
                    && !matches(&entry.identity.name, &entry.identity.id)
                {
                    return None;
                }
                let installed = ui
                    .view
                    .installed
                    .iter()
                    .find(|record| record.release.manifest.identity() == entry.identity);
                let update_available =
                    installed.is_some_and(|record| record.release.manifest.version < entry.version);
                let (status, target) = if installed.is_some() && !update_available {
                    (
                        "plugin_manager.status_installed",
                        Target::Details(entry.identity.namespace()),
                    )
                } else {
                    (
                        if update_available {
                            "plugin_manager.status_update"
                        } else {
                            "plugin_manager.status_install"
                        },
                        Target::Action(Action::InspectCatalog(entry.clone())),
                    )
                };
                let mut item = row(title, description, target);
                item.package = Some(PackageColumns {
                    version: entry.version.to_string(),
                    status: i18n::text(status),
                    update_available: false,
                });
                Some(item)
            })
            .collect(),
    }
}

fn retained(ui: &RowContext<'_>, namespace: &str) -> Vec<Row> {
    let Some(release) = ui.view.retained.get(namespace) else {
        return vec![row(
            i18n::text("plugin_manager.not_installed"),
            "",
            Target::None,
        )];
    };
    if ui.manager.detail_page == Detail::Cleanup {
        let controls = ui
            .manager
            .controls
            .view(ui.view.credential_owners.contains(namespace));
        let mut rows = vec![row(
            if controls.local {
                i18n::text("plugin_manager.cleanup_local_selected")
            } else {
                i18n::text("plugin_manager.cleanup_local_unselected")
            },
            i18n::text("plugin_manager.cleanup_keep_project"),
            Target::CleanLocal,
        )];
        if controls.available {
            rows.push(row(
                if controls.credentials {
                    i18n::text("plugin_manager.cleanup_credentials_selected")
                } else {
                    i18n::text("plugin_manager.cleanup_credentials_unselected")
                },
                i18n::text("plugin_manager.cleanup_credentials_description"),
                Target::CleanCredentials,
            ));
        }
        rows.push(row(
            i18n::text("plugin_manager.cleanup_apply"),
            i18n::text("plugin_manager.cleanup_apply_description"),
            if controls.enabled {
                Target::Action(Action::CleanLocalData {
                    namespace: namespace.into(),
                    local: controls.local,
                    credentials: controls.credentials,
                })
            } else {
                Target::None
            },
        ));
        rows.last_mut().expect("cleanup action").disabled = !controls.enabled;
        return rows;
    }
    vec![
        row(
            i18n::text("plugin_manager.install_again"),
            i18n::text("plugin_manager.install_again_description"),
            Target::Action(Action::InspectZip(release.source.clone())),
        ),
        row(
            i18n::text("plugin_manager.cleanup"),
            i18n::text("plugin_manager.cleanup_description"),
            Target::Detail(Detail::Cleanup),
        ),
        review_operations(),
    ]
}

fn review_operations() -> Row {
    row(
        i18n::text("plugin_manager.operations"),
        i18n::text("plugin_manager.operations_description"),
        Target::Detail(Detail::Operations),
    )
}

fn operations(ui: &RowContext<'_>, namespace: &str) -> Vec<Row> {
    let mut rows = vec![row(
        i18n::text("plugin_manager.read_operations"),
        i18n::text("plugin_manager.read_operations_description"),
        Target::Action(Action::ReviewToolOperations(namespace.into())),
    )];
    if let Some((owner, operations)) = &ui.view.tool_operations
        && owner == namespace
    {
        for operation in operations {
            let state = match operation.state {
                ToolOperationState::Pending => {
                    i18n::text("plugin_manager.operation_pending").into()
                }
                ToolOperationState::NotStarted => {
                    i18n::text("plugin_manager.operation_not_started").into()
                }
                ToolOperationState::Exited => operation.code.map_or_else(
                    || i18n::text("plugin_manager.operation_exited").into(),
                    |code| i18n::format("plugin_manager.operation_exit", &[("code", &(code))]),
                ),
            };
            rows.push(row(
                format!("{}  ·  {state}", operation.tool),
                &operation.id,
                Target::None,
            ));
        }
    }
    if let Some((owner, operations)) = &ui.view.file_operations
        && owner == namespace
    {
        for operation in operations {
            for step in &operation.steps {
                let state = match step.state {
                    FileStepState::NotRun => i18n::text("plugin_manager.operation_not_started"),
                    FileStepState::Pending => i18n::text("plugin_manager.operation_pending"),
                    FileStepState::Done => i18n::text("plugin_manager.operation_done"),
                    FileStepState::Failed => i18n::text("plugin_manager.operation_failed"),
                };
                let evidence = if step.destination_matches {
                    i18n::format(
                        "plugin_manager.operation_destination",
                        &[("id", &(operation.id))],
                    )
                } else {
                    operation.id.clone()
                };
                rows.push(row(
                    format!("{}  ·  {state}", step.label),
                    evidence,
                    Target::None,
                ));
            }
        }
        if rows.len() == 1
            && ui
                .view
                .tool_operations
                .as_ref()
                .is_some_and(|(owner, _)| owner == namespace)
        {
            rows.push(row(
                i18n::text("plugin_manager.operations_empty"),
                "",
                Target::None,
            ));
        }
    }
    rows
}

/// Localized OS memory metric; sampling continues to use the platform's original metric.
fn memory_label() -> &'static str {
    i18n::text(match PROCESS_MEMORY_LABEL {
        "private committed memory" => "plugin_manager.memory_private",
        "private resident memory" => "plugin_manager.memory_resident",
        "physical footprint" => "plugin_manager.memory_footprint",
        _ => "plugin_manager.memory_process",
    })
}

/// Translate host permission explanations without changing SDK permission identities.
pub(super) fn permission_description(permission: Permission) -> &'static str {
    i18n::text(match permission {
        Permission::ReadProject => "plugin_manager.permission_project",
        Permission::ReadDocument => "plugin_manager.permission_document",
        Permission::EditDocument => "plugin_manager.permission_edit",
        Permission::ChangeFiles => "plugin_manager.permission_files",
        Permission::RunTool => "plugin_manager.permission_tool",
        Permission::Network => "plugin_manager.permission_network",
        Permission::Credentials => "plugin_manager.permission_credentials",
        Permission::Collaborate => "plugin_manager.permission_collaborate",
        Permission::ExecuteCommands => "plugin_manager.permission_execute_commands",
        Permission::ObserveCommands => "plugin_manager.permission_observe_commands",
        Permission::BeforeSave => "plugin_manager.permission_before_save",
        Permission::ReadRulePaths => "plugin_manager.permission_rule_paths",
    })
}

fn display(manifest: &Manifest) -> (&str, &str) {
    let language = if nanobug::i18n::locale() == nanobug::i18n::Locale::SimplifiedChinese {
        "zh-CN"
    } else {
        "en"
    };
    manifest.display(language)
}

fn runtime_information(ui: &RowContext<'_>, namespace: &str, record: &Installed) -> Vec<Row> {
    let manifest = &record.release.manifest;
    let mut rows = vec![
        row(
            format!(
                "{}  {}  ·  {}",
                display(manifest).0,
                manifest.version,
                manifest.id
            ),
            display(manifest).1,
            Target::None,
        ),
        row(
            i18n::format(
                "plugin_manager.api_version",
                &[
                    ("api", &(manifest.api)),
                    ("host", &(manifest.engines.nanobug)),
                ],
            ),
            display(manifest).1,
            Target::None,
        ),
        row(
            ui.view.workers.get(namespace).map_or_else(
                || i18n::text("plugin_manager.runtime_inactive").into(),
                |pid| i18n::format("plugin_manager.runtime_pid", &[("pid", &(pid))]),
            ),
            i18n::format(
                "plugin_manager.module_count",
                &[("count", &(manifest.modules.len()))],
            ),
            Target::None,
        ),
    ];
    if let Some(stats) = ui.view.runtime_status.get(namespace) {
        rows.insert(
            3,
            row(
                i18n::format(
                    "plugin_manager.runtime_counts",
                    &[
                        ("ready", &(stats.ready_modules)),
                        ("pending", &(stats.pending)),
                        ("completed", &(stats.completed)),
                        ("errors", &(stats.errors)),
                    ],
                ),
                stats.private_bytes.map_or_else(
                    || i18n::format("plugin_manager.request_time", &[("ms", &(stats.last_ms))]),
                    |bytes| {
                        i18n::format(
                            "plugin_manager.request_memory",
                            &[
                                ("ms", &(stats.last_ms)),
                                ("mib", &(format!("{:.1}", bytes as f64 / 1_048_576.))),
                                ("memory", &(memory_label())),
                            ],
                        )
                    },
                ),
                Target::None,
            ),
        );
        if stats.canvas_bytes != 0 {
            rows.insert(
                4,
                row(
                    i18n::format(
                        "plugin_manager.canvas_memory",
                        &[(
                            "mib",
                            &(format!("{:.2}", stats.canvas_bytes as f64 / 1_048_576.)),
                        )],
                    ),
                    i18n::text("plugin_manager.canvas_memory_description"),
                    Target::None,
                ),
            );
        }
        let mut model_bytes = 0;
        let mut layout_bytes = 0;
        let mut shared_document_bytes = 0;
        for (key, usage) in &ui.view.host_resources {
            if key.namespace == namespace {
                model_bytes += usage.model_bytes;
                layout_bytes += usage.layout_queue_bytes;
                shared_document_bytes += usage.shared_document_bytes;
            }
        }
        if ui
            .surface
            .as_ref()
            .is_some_and(|key| key.namespace == namespace)
            && ui.native_field_bytes > 0
        {
            layout_bytes += ui.native_field_bytes;
        }
        if model_bytes + layout_bytes != 0 {
            rows.push(row(
                i18n::format(
                    "plugin_manager.model_memory",
                    &[("kib", &((model_bytes + layout_bytes).div_ceil(1024)))],
                ),
                i18n::text("plugin_manager.model_memory_description"),
                Target::None,
            ));
        }
        if shared_document_bytes != 0 {
            rows.push(row(
                i18n::format(
                    "plugin_manager.shared_memory",
                    &[("kib", &(ui.view.shared_plugin_resources.div_ceil(1024)))],
                ),
                i18n::text("plugin_manager.shared_memory_description"),
                Target::None,
            ));
        }
        if stats.peak_request_bytes != 0 || stats.peak_reply_wire_bytes != 0 {
            rows.push(row(
                i18n::format(
                    "plugin_manager.message_memory",
                    &[
                        ("sending", &(stats.request_bytes.div_ceil(1024))),
                        ("received", &(stats.reply_wire_bytes.div_ceil(1024))),
                    ],
                ),
                i18n::format(
                    "plugin_manager.message_peak",
                    &[
                        ("sending", &(stats.peak_request_bytes.div_ceil(1024))),
                        ("received", &(stats.peak_reply_wire_bytes.div_ceil(1024))),
                        ("wait", &(stats.last_write_wait_us)),
                    ],
                ),
                Target::None,
            ));
        }
        if let Some(timing) = stats.last_worker_timing {
            rows.push(row(
                i18n::format(
                    "plugin_manager.worker_time",
                    &[
                        ("wait", &(timing.queue_us)),
                        ("compute", &(timing.compute_us)),
                    ],
                ),
                i18n::format(
                    "plugin_manager.canvas_time",
                    &[("time", &(stats.last_canvas_prepare_us.unwrap_or(0)))],
                ),
                Target::None,
            ));
        }
        let sampling = ui.view.sampling.contains(namespace);
        rows.push(row(
            if sampling {
                i18n::text("plugin_manager.sampling_stop")
            } else {
                i18n::text("plugin_manager.sampling_start")
            },
            i18n::text("plugin_manager.sampling_description"),
            Target::Action(Action::SampleRuntime(namespace.into(), !sampling)),
        ));
    }
    if ui.view.development && record.release.development {
        rows.push(row(
            i18n::text("plugin_manager.reload"),
            i18n::text("plugin_manager.reload_description"),
            Target::Action(Action::InspectDevelopment(record.release.source.clone())),
        ));
    }
    if let Some(entry) = ui
        .view
        .catalog
        .iter()
        .find(|entry| entry.identity == manifest.identity() && entry.version > manifest.version)
    {
        rows.push(row(
            i18n::format(
                "plugin_manager.update_version",
                &[("version", &(entry.version))],
            ),
            entry.display(i18n::locale().tag()).1,
            Target::Action(Action::InspectCatalog(entry.clone())),
        ));
    }
    if !manifest.tools.is_empty() || manifest.permissions.contains(&Permission::ChangeFiles) {
        rows.push(review_operations());
    }
    rows
}

fn module_labels<'a>(state: Option<&'a State>, rule: Option<&'a str>) -> (&'a str, &'a str) {
    match state {
        Some(State::Failed(reason)) => (
            if rule.is_some() {
                i18n::text("plugin_manager.rule_error")
            } else {
                i18n::text("plugin_manager.operation_failed")
            },
            rule.unwrap_or(reason),
        ),
        Some(state) => (state.label(), rule.unwrap_or_else(|| state.label())),
        None => (
            i18n::text("plugin_manager.preparing"),
            rule.unwrap_or_else(|| i18n::text("plugin_manager.preparing")),
        ),
    }
}

fn activation_description(ui: &RowContext<'_>, action: &'static str, hint: &'static str) -> String {
    match &ui.activate {
        Some(key) => i18n::format(hint, &[("key", key)]),
        None => i18n::text(action).into(),
    }
}

fn config(ui: &RowContext<'_>, namespace: &str, release: &Release, rules: bool) -> Vec<Row> {
    let manifest = &release.manifest;
    let Some(scope) = ui.manager.scope(ui.active) else {
        return Vec::new();
    };
    let mut rows = vec![row(
        i18n::format(
            "plugin_manager.scope",
            &[("scope", &(ui.manager.scope_label(ui.active)))],
        ),
        activation_description(
            ui,
            "plugin_manager.scope_description",
            "plugin_manager.scope_hint",
        ),
        Target::Scope,
    )];
    // This shared entry is useful even before a local plugin settings journal exists.
    if !rules && let Some(record) = installed(ui) {
        for command in ui.view.user_commands(ui.active.unwrap_or_default(), record) {
            let id = nanobug::plugins::package::command_id(namespace, &command.id);
            let effective = ui
                .manager
                .command_keys
                .get(&id)
                .map(String::as_str)
                .unwrap_or(i18n::text("plugin_manager.unassigned"));
            let title = release.command_title(command, i18n::locale().tag());
            rows.push(row(
                i18n::format(
                    "plugin_manager.shortcut",
                    &[("title", &(title)), ("effective", &(effective))],
                ),
                i18n::text("plugin_manager.shortcut_description"),
                Target::ConfigureShortcut(id),
            ));
        }
    }
    let Some(view) = ui.view.configurations.get(&scope) else {
        return rows;
    };
    let target = || nanobug::plugins::session::ConfigTarget {
        namespace: namespace.into(),
        digest: release.digest.clone(),
        scope,
        revision: view.revision,
    };
    let config = view.draft.as_ref().unwrap_or(&view.applied);
    let values = config.plugin(namespace);
    let owner = manifest.identity();
    if let Some(error) = &view.error {
        rows.push(row(
            i18n::text("plugin_manager.configuration_error"),
            error,
            Target::None,
        ));
    }
    if let Some(issue) = view.apply_issue {
        rows.push(row(
            i18n::text("plugin_manager.last_apply"),
            issue,
            Target::None,
        ));
    }
    if view.external.is_some() || view.replacement_conflict {
        rows.push(row(
            i18n::text("plugin_manager.compare"),
            i18n::text(if view.replacement_conflict {
                "plugin_manager.compare_displaced"
            } else {
                "plugin_manager.compare_changed"
            }),
            Target::Detail(Detail::Compare),
        ));
    }
    if rules {
        for module in &manifest.modules {
            let override_value = values.and_then(|plugin| plugin.rules.get(&module.id));
            let (label, text) = match override_value {
                Some(Rule::Always) => ("true", "true"),
                Some(Rule::Never) => ("false", "false"),
                Some(Rule::Script(source)) => {
                    (i18n::text("plugin_manager.js_rule"), source.as_str())
                }
                None => (i18n::text("plugin_manager.inherited"), ""),
            };
            rows.push(row(
                format!("{}  ·  {label}", module.id),
                i18n::text("plugin_manager.rule_description"),
                Target::Prompt(Input::new(
                    Prompt::Rule {
                        target: target(),
                        owner: owner.clone(),
                        module: module.id.clone(),
                    },
                    text.into(),
                )),
            ));
        }
    } else {
        if scope == ConfigScope::AllProjects
            && let Some(project) = ui.active
        {
            for hook in ui.view.save_hook_ids(project, namespace) {
                let disabled = config.disabled_save_hooks.contains(&hook);
                let state = i18n::text(if disabled {
                    "plugin_manager.off"
                } else {
                    "plugin_manager.on"
                });
                let check = format!("{}/{}", hook.module, hook.subscription);
                rows.push(row(
                    i18n::format(
                        "plugin_manager.save_check",
                        &[("check", &check), ("state", &state)],
                    ),
                    i18n::text("plugin_manager.save_check_description"),
                    Target::Action(Action::EditConfig(
                        scope,
                        ConfigEdit::SetSaveHook {
                            hook,
                            enabled: disabled,
                        },
                    )),
                ));
            }
        }
        for (key, error) in &ui.view.settings_errors {
            if key.namespace == namespace && ui.active == Some(key.instance.project) {
                rows.push(row(
                    i18n::format(
                        "plugin_manager.retry_settings",
                        &[("module", &(key.instance.module))],
                    ),
                    error,
                    Target::Action(Action::RetrySettings(key.clone())),
                ));
            }
        }
        if scope == ConfigScope::AllProjects
            && ui.view.development
            && installed(ui).is_some_and(|record| record.release.development)
        {
            let settings = ui
                .view
                .developer_settings
                .get(namespace)
                .cloned()
                .unwrap_or_default();
            let value = settings
                .source
                .as_ref()
                .map(|path| display_path(path).into_owned())
                .unwrap_or_default();
            rows.push(row(
                i18n::format(
                    "plugin_manager.cargo_project",
                    &[(
                        "path",
                        &(if value.is_empty() {
                            i18n::text("plugin_manager.choose_path")
                        } else {
                            &value
                        }),
                    )],
                ),
                i18n::text("plugin_manager.dev_source_description"),
                Target::Prompt(Input::new(
                    Prompt::DevSource {
                        target: target(),
                        settings: settings.clone(),
                    },
                    value,
                )),
            ));
            if settings.source.is_some() {
                let mut toggled = settings.clone();
                toggled.automatic = !settings.automatic;
                rows.push(row(
                    i18n::format(
                        "plugin_manager.auto_build",
                        &[(
                            "state",
                            &(if settings.automatic {
                                i18n::text("plugin_manager.on")
                            } else {
                                i18n::text("plugin_manager.off")
                            }),
                        )],
                    ),
                    i18n::text("plugin_manager.dev_auto_description"),
                    Target::Action(Action::SetDeveloperSettings(namespace.into(), toggled)),
                ));
                rows.push(row(
                    i18n::text("plugin_manager.build_reload"),
                    i18n::text("plugin_manager.build_reload_description"),
                    Target::Action(Action::BuildDevelopment(namespace.into())),
                ));
            }
        }
        if !matches!(scope, ConfigScope::ProjectLocal(_))
            && let Some(path) = ui
                .active
                .and_then(|active| ui.snapshots.get(&active))
                .and_then(|doc| doc.path.as_deref())
            && manifest.modules.iter().any(|module| {
                module.provides.contains(&Provider::Format) && module.accepts_document(Some(path))
            })
            && let Some(extension) = path
                .extension()
                .and_then(|extension| extension.to_str())
                .map(str::to_ascii_lowercase)
        {
            rows.push(row(
                i18n::format(
                    "plugin_manager.formatter_extension",
                    &[("extension", &(extension))],
                ),
                i18n::text("plugin_manager.formatter_description"),
                Target::Action(Action::EditConfig(
                    scope,
                    ConfigEdit::Formatter {
                        extension: extension.clone(),
                        provider: owner.clone(),
                    },
                )),
            ));
            let prior = config
                .formatters
                .get(&extension)
                .and_then(|formatting| formatting.on_save)
                .unwrap_or(false);
            rows.push(row(
                i18n::format(
                    "plugin_manager.format_on_save",
                    &[
                        ("extension", &(extension)),
                        (
                            "state",
                            &(if prior {
                                i18n::text("plugin_manager.on")
                            } else {
                                i18n::text("plugin_manager.off")
                            }),
                        ),
                    ],
                ),
                i18n::text("plugin_manager.format_on_save_description"),
                Target::Action(Action::EditConfig(
                    scope,
                    ConfigEdit::ToggleFormatOnSave(extension),
                )),
            ));
        }
        for (id, decl) in &manifest.settings {
            let (title, description) = manifest.setting_display(id, decl, i18n::locale().tag());
            if decl.secret {
                if scope == ConfigScope::AllProjects {
                    let rejected = ui.view.credential_errors.iter().any(|(key, slots)| {
                        key.namespace == namespace
                            && ui.active == Some(key.instance.project)
                            && slots.contains(id)
                    });
                    rows.push(row(
                        title,
                        if rejected {
                            i18n::text("plugin_manager.credential_rejected")
                        } else {
                            i18n::text("plugin_manager.credential_description")
                        },
                        Target::Prompt(Input::new(
                            Prompt::Credential {
                                target: nanobug::plugins::session::CredentialTarget {
                                    namespace: namespace.into(),
                                    digest: release.digest.clone(),
                                    slot: id.clone(),
                                },
                                value: zeroize::Zeroizing::new(String::with_capacity(2048)),
                            },
                            String::new(),
                        )),
                    ));
                    rows.push(row(
                        i18n::format("plugin_manager.credential_remove", &[("title", &(title))]),
                        i18n::text("plugin_manager.credential_delete_description"),
                        Target::Action(Action::DeleteCredential {
                            namespace: namespace.into(),
                            slot: Some(id.clone()),
                        }),
                    ));
                }
                continue;
            }
            if scope != ConfigScope::AllProjects
                && decl.project != matches!(scope, ConfigScope::Project(_))
            {
                continue;
            }
            let current = values.and_then(|plugin| {
                plugin.settings.get(id).or_else(|| {
                    decl.renamed_from
                        .iter()
                        .find_map(|old| plugin.settings.get(old))
                })
            });
            let text = current.map(ToString::to_string).unwrap_or_default();
            rows.push(row(
                format!(
                    "{}  ·  {}",
                    title,
                    if text.is_empty() {
                        i18n::text("plugin_manager.inherited")
                    } else {
                        &text
                    }
                ),
                i18n::format(
                    "plugin_manager.setting_description",
                    &[
                        ("description", &(description)),
                        ("default", &(decl.default)),
                    ],
                )
                .trim_start()
                .to_owned(),
                Target::Prompt(Input::new(
                    Prompt::Setting {
                        target: target(),
                        owner: owner.clone(),
                        id: id.clone(),
                        renamed_from: decl.renamed_from.clone(),
                        original: current.cloned(),
                    },
                    text,
                )),
            ));
            if let Some(settings) = values.map(|plugin| &plugin.settings)
                && !settings.contains_key(id)
                && let Some(value) = current.filter(|value| decl.accepts_value(value))
            {
                rows.push(row(
                    i18n::format("plugin_manager.convert_setting", &[("title", &(title))]),
                    i18n::text("plugin_manager.convert_setting_description"),
                    Target::Action(Action::EditConfig(
                        scope,
                        ConfigEdit::Setting {
                            owner: owner.clone(),
                            id: id.clone(),
                            renamed_from: decl.renamed_from.clone(),
                            original: Some(value.clone()),
                            value: Some(value.clone()),
                        },
                    )),
                ));
            }
        }
        if let Some(project) = ui.active {
            for module in manifest.modules.iter().filter(|module| module.settings_ui) {
                let key = Key {
                    namespace: namespace.into(),
                    instance: Instance {
                        project,
                        module: module.id.clone(),
                    },
                };
                if ui.view.surfaces.contains_key(&key) {
                    rows.push(row(
                        i18n::text("plugin_manager.custom_settings"),
                        i18n::text("plugin_manager.custom_settings_description"),
                        Target::Surface(key),
                    ));
                }
            }
        }
        if let Some(plugin) = values {
            for (id, value) in &plugin.settings {
                let declaration = manifest.settings.get(id).or_else(|| {
                    manifest
                        .settings
                        .values()
                        .find(|setting| setting.renamed_from.contains(id))
                });
                if declaration.is_none_or(|setting| {
                    setting.secret
                        || !setting.accepts_value(value)
                        || scope != ConfigScope::AllProjects
                            && setting.project != matches!(scope, ConfigScope::Project(_))
                }) {
                    rows.push(row(
                        i18n::format("plugin_manager.kept_setting", &[("id", &(id))]),
                        i18n::text("plugin_manager.kept_setting_description"),
                        Target::None,
                    ));
                }
            }
        }
    }
    if view.draft.is_some() && view.external.is_none() && !view.replacement_conflict {
        rows.push(row(
            i18n::text("plugin_manager.apply"),
            i18n::text("plugin_manager.apply_description"),
            Target::Action(Action::ApplyConfig(scope)),
        ));
    }
    if let Some(previous) = &view.previous {
        let previous = previous.plugin(namespace);
        let changed = if rules {
            previous
                .map(|old| &old.rules)
                .filter(|value| !value.is_empty())
                != values
                    .map(|current| &current.rules)
                    .filter(|value| !value.is_empty())
        } else {
            previous
                .map(|old| &old.settings)
                .filter(|value| !value.is_empty())
                != values
                    .map(|current| &current.settings)
                    .filter(|value| !value.is_empty())
        };
        if changed {
            rows.push(row(
                i18n::text("plugin_manager.restore_values"),
                i18n::text("plugin_manager.restore_values_description"),
                Target::Action(Action::EditConfig(
                    scope,
                    ConfigEdit::Restore {
                        owner,
                        rules,
                        revision: view.revision,
                    },
                )),
            ));
        }
    }
    rows
}

fn compare(ui: &RowContext<'_>) -> Vec<Row> {
    let Some(comparison) = &ui.manager.comparison else {
        return Vec::new();
    };
    let view = comparison.config();
    if view.external.is_none() && !view.replacement_conflict {
        return vec![row(
            i18n::text("plugin_manager.compare_none"),
            "",
            Target::None,
        )];
    }
    let preview = |source: Source| {
        row(
            i18n::text(source.title()),
            activation_description(
                ui,
                "plugin_manager.compare_open",
                "plugin_manager.compare_open_hint",
            ),
            Target::Compare(source),
        )
    };
    let mut rows = vec![preview(Source::Local)];
    if view.external.is_some() {
        rows.push(preview(Source::External));
    }
    if view.preserved_external.is_some() {
        rows.push(preview(Source::Preserved));
    }
    if view.replacement_conflict
        && let Some(error) = &view.error
    {
        rows.push(row(
            i18n::text("plugin_manager.compare_error"),
            error,
            Target::None,
        ));
    }
    if view.external.is_some() {
        rows.push(row(
            i18n::text("plugin_manager.compare_use_external"),
            i18n::text("plugin_manager.compare_review_draft"),
            Target::Action(Action::ResolveConfig(
                comparison.target.scope,
                view.revision,
                true,
            )),
        ));
    }
    if !view.replacement_conflict || view.preserved_external.is_some() {
        rows.push(row(
            i18n::text("plugin_manager.compare_keep_draft"),
            i18n::text("plugin_manager.compare_review_draft"),
            Target::Action(Action::ResolveConfig(
                comparison.target.scope,
                view.revision,
                false,
            )),
        ));
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn module_rows_report_rule_and_runtime_state_separately() {
        let preparing = i18n::text("plugin_manager.preparing");
        let ready = i18n::text("plugin_manager.state_ready");
        let unmatched = i18n::text("plugin_manager.state_unmatched");
        assert_eq!(module_labels(None, None), (preparing, preparing));
        assert_eq!(module_labels(Some(&State::Ready), None), (ready, ready));
        assert_eq!(
            module_labels(Some(&State::Unmatched), None),
            (unmatched, unmatched)
        );
        let failed = State::Failed("wasm stopped".into());
        assert_eq!(
            module_labels(Some(&failed), None),
            (
                i18n::text("plugin_manager.operation_failed"),
                "wasm stopped"
            )
        );
        let failed = State::Failed("test rule returned an error".into());
        assert_eq!(
            module_labels(Some(&failed), Some("test rule returned an error")),
            (
                i18n::text("plugin_manager.rule_error"),
                "test rule returned an error"
            )
        );
        assert_eq!(
            module_labels(Some(&State::Ready), Some("Rule worker recovering")),
            (ready, "Rule worker recovering")
        );
    }
}
