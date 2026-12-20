//! Own plugin children, live project instances, install transitions and editor replies.

mod actions;
mod trust;
mod file_changes;
mod file_status;
pub use file_changes::{FileSubscriptions, LanguageFileSubscriptions};
mod assets;
mod builtin_syntax;
mod events;
mod file_preview;
mod hot_reload;
mod installation;
mod invocation;
mod persistence;
mod preview_syntax;
mod queue;
mod runtime;
mod services;
mod repository_tool;
mod workspace_request;
mod document_binding;
mod comparison_capture;
mod settings_dialog;
mod syntax;
#[cfg(test)]
mod tests;
use events::{FileWrite, OperationsReview, ResultEvent};
use installation::Change;
use invocation::input_document;
pub(super) use queue::Pool;
pub(super) use runtime::Backoff;
use runtime::*;
use syntax::Syntax;

mod analyzer;
mod canvas;
pub(super) mod config;
mod credential_control;
pub(super) mod developer;
mod diagnostics;
mod drafts;
mod language;
mod resource;
pub(super) mod profiles;
mod startup;
mod tool_control;
mod ui_state;
mod ui_publication;
mod navigation;

use super::{
    Action, CallResult, CatalogEntry, InstallReview, Key, Project, Projects, RuntimeStatus,
    SharedDrafts, SharedProjects, SharedView, State, TextMeasurement, View, ZipInstallResult,
    rules::{Rules, Source},
};
use crate::plugins::{
    credentials::Credentials,
    drawing::{self, PreparedCanvas},
    edits,
    package::{
        ApprovedRulePaths, InstallStore, Installed, Module, Prepared, Release, read_json,
        write_json,
    },
    pipe::{Worker, check_scripts},
    query, tools,
};
use anyhow::Context;
use drafts::Drafts;
use nanobug_plugin_sdk::{
    CredentialChange, DocumentSnapshot, GridSurface,
    canvas::{EventKind, MeasureText, Viewport},
    MAX_DOCUMENT_BYTES,
};
use nanobug_plugin_wire::{DocumentDelta, ErrorKind, Reply, Request};
use nanobug_plugin_sdk::{Input, Instance, Permission, PluginEvent};
use nanobug_plugin_sdk::{Service, ServiceRequest, ServiceResult};
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    ffi::OsString,
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};

const TICK: Duration = Duration::from_millis(20);
const DRAFT_INTERVAL: Duration = Duration::from_millis(500);
const MAX_DRAFT: usize = 64 * 1024;
const MAX_DOC: usize = MAX_DOCUMENT_BYTES;
const PREPARE_TIMEOUT: Duration = Duration::from_secs(15);
const PEER_TIMEOUT: Duration = Duration::from_secs(2);
const MAX_PEER_CALLS: usize = 10;
const MAX_RUNTIME_CALLS: usize = 16;
const RUNTIME_PRIVATE_LIMIT: u64 = 384 * 1024 * 1024;
/// Last local ZIP directory, stored alongside the current profile's other state.
const LOCAL_ZIP_DIRECTORY: &str = "local-zip-directory.json";
/// Maximum JSON size for a native path, including the long Windows path form.
const LOCAL_ZIP_DIRECTORY_LIMIT: u64 = 512 * 1024;

struct Engine {
    file_status_jobs: BTreeMap<Key, file_status::Job>,
    /// Per-file preview requests and validated policies, independent of editor focus.
    file_previews: file_preview::Previews,
    /// Outstanding host services and instance-to-instance calls.
    requests: services::Requests,
    /// Live workers, project instances and desired runtime membership.
    lifecycle: runtime::Runtimes,
    /// Pending development builds and source-change polling.
    development: hot_reload::Development,
    /// Staged package review, installation and startup rollback candidates.
    installation: installation::Installations,
    store: InstallStore,
    enabled: bool,
    startup: Option<startup::Startup>,
    view: View,
    records: BTreeMap<String, Arc<Installed>>,
    releases: BTreeMap<String, Arc<Release>>,
    projects: BTreeMap<u64, Project>,
    /// Project preferences and overrides supplied by the editor's active buffers.
    profiles: profiles::Store,
    /// Explicit file types of editor-supplied openings, outside the guest document wire.
    document_filetypes: super::DocumentFiletypes,
    document_saves: super::DocumentSaves,
    active: Option<u64>,
    rules: Rules,
    config: config::Configurations,
    config_applies: BTreeMap<config::ConfigScope, u64>,
    draft: Drafts,
    draft_write: Instant,
    /// Plugin-owned checkpoints are scoped independently from durable input drafts.
    ui_state: Mutex<ui_state::UiState>,
    ui_state_write: Instant,
    package_prune_due: Instant,
    layouts: BTreeMap<Key, Viewport>,
    frames: canvas::Frames,
    /// Authenticated per-instance UI protocol. Its pure runtime is shared with host windows.
    ui_publications: BTreeMap<Key, ui_publication::Channel>,
    /// The last Canvas revision that received its single next-frame callback.
    frame_callbacks: BTreeMap<Key, u64>,
    serial: u64,
    finish: mpsc::Sender<ResultEvent>,
    events: mpsc::Receiver<ResultEvent>,
    io: Pool,
    launch: Pool,
    install: Pool,
    credentials: Credentials,
    credential_io: Pool,
    credential_events: credential_control::CredentialEvents,
    resource_sample_due: Instant,
    last_canvas_prepare_us: BTreeMap<String, u64>,
    has_parsers: bool,
    syntax: Arc<Mutex<Syntax>>,
    syntax_io: Pool,
    /// Isolated lexical guests never join ordinary runtime membership or project documents.
    preview_syntax: Arc<Mutex<preview_syntax::PreviewSyntax>>,
    preview_syntax_io: Pool,
    /// Large trees never block the ordinary editor's small-source syntax lane.
    snapshot_syntax: Arc<Mutex<preview_syntax::large::LargeSyntax>>,
    snapshot_syntax_io: Pool,
    builtin_syntax: builtin_syntax::State,
    tool_io: Pool,
    tool_writes: BTreeMap<Key, usize>,
    comparison_previews: comparison_capture::Previews,

    close_drains: BTreeMap<Option<u64>, tool_control::CloseDrain>,
    backgrounds: BTreeMap<(Key, String), tool_control::BackgroundJob>,
    tool_review: Option<(u64, String)>,
    trust: trust::Trust,
    project_flags: BTreeMap<u64, Arc<AtomicBool>>,
    analyzers: BTreeMap<Key, analyzer::Binding>,
    /// Debounced checks from language plugins that supply their own diagnostics.
    guest_diagnostics: diagnostics::Checks,
    /// Session-local native server policy and in-flight stop/restart operations.
    server_controls: analyzer::ServerControls,
    developer_io: Pool,
    changed: bool,
}

pub(super) fn run(
    store: InstallStore,
    enabled: bool,
    requests: mpsc::Receiver<Action>,
    projects: SharedProjects,
    view: SharedView,
    notify: async_channel::Sender<()>,
    drafts: SharedDrafts,
) {
    let mut engine = Engine::new(store, enabled);
    engine.read_catalog();
    let mut last_projects = Arc::default();
    loop {
        // Take the newest editor snapshots before accepting any asynchronous output or action.
        let current = Arc::clone(&projects.lock().unwrap());
        if !Arc::ptr_eq(&current, &last_projects) {
            engine.projects(current.as_ref().clone());
            last_projects = current;
        }
        let confirmed = std::mem::take(&mut *drafts.lock().unwrap());
        for (key, value) in confirmed {
            engine.set_draft(key, value);
        }
        for _ in 0..32 {
            match requests.try_recv() {
                Ok(action) => engine.action(action),
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => {
                    engine.comparison_previews.retain(|_, _| false);
                    for cancelled in engine.project_flags.values() {
                        cancelled.store(true, Ordering::Release);
                    }
                    if let Some((_, cancelled)) = engine
                        .development
                        .developer_job
                        .as_ref()
                        .or(engine.development.developer_install.as_ref())
                    {
                        cancelled.store(true, Ordering::Release);
                    }
                    let _ = engine.flush_drafts(true, None);
                    return;
                }
            }
        }
        engine.tick();
        if engine.changed {
            engine.changed = false;
            *view.lock().unwrap() = Arc::new(engine.view.clone());
            let _ = notify.try_send(());
        }
        let working = engine.rules.working(Instant::now())
            || engine.lifecycle.runtimes.values().any(|runtime| {
                runtime.starting.is_some()
                    || !runtime.calls.is_empty()
                    || runtime.instances.values().any(|live| live.open_job)
            });
        std::thread::park_timeout(if working {
            Duration::from_millis(5)
        } else {
            TICK
        });
    }
}

impl Engine {
    /// Load the `store`'s installation and user state, starting modules when `enabled`.
    fn new(store: InstallStore, enabled: bool) -> Self {
        let (finish, events) = mpsc::channel();
        let state = store.state_root().to_path_buf();
        let (drafts, draft_error) = Drafts::load(state.clone());
        let trust = trust::Trust::load(&state);
        let mut engine = Self {
            file_previews: Default::default(),
            file_status_jobs: BTreeMap::new(),
            requests: services::Requests::default(),
            lifecycle: runtime::Runtimes::default(),
            development: hot_reload::Development::default(),
            installation: installation::Installations::default(),
            rules: Rules::new(store.clone()),
            config: config::Configurations::new(state.clone()),
            config_applies: BTreeMap::new(),
            credentials: Credentials::new(state.clone()),
            credential_io: Pool::new(1, 4),
            credential_events: credential_control::CredentialEvents::default(),
            resource_sample_due: Instant::now(),
            last_canvas_prepare_us: BTreeMap::new(),
            has_parsers: false,
            syntax: Arc::new(Mutex::new(Syntax::default())),
            syntax_io: Pool::new(1, 8),
            preview_syntax: Arc::new(Mutex::new(preview_syntax::PreviewSyntax::default())),
            preview_syntax_io: Pool::new(1, 8),
            snapshot_syntax: Arc::new(Mutex::new(preview_syntax::large::LargeSyntax::default())),
            snapshot_syntax_io: Pool::new(1, 4),
            builtin_syntax: Default::default(),
            tool_io: Pool::new(2, 8),
            tool_writes: BTreeMap::new(),
            comparison_previews: Default::default(),

            close_drains: BTreeMap::new(),
            backgrounds: BTreeMap::new(),
            tool_review: None,
            trust,
            project_flags: BTreeMap::new(),
            analyzers: BTreeMap::new(),
            guest_diagnostics: Default::default(),
            server_controls: analyzer::ServerControls::default(),
            developer_io: Pool::new(1, 1),
            store,
            enabled,
            startup: None,
            view: View::default(),
            records: BTreeMap::new(),
            releases: BTreeMap::new(),
            projects: BTreeMap::new(),
            profiles: profiles::Store::new(&state),
            document_filetypes: Default::default(),
            document_saves: Default::default(),
            active: None,
            draft: drafts,
            draft_write: Instant::now(),
            ui_state: Mutex::new(ui_state::UiState::new(state.clone())),
            ui_state_write: Instant::now(),
            package_prune_due: Instant::now() + Duration::from_secs(5),
            layouts: BTreeMap::new(),
            frames: canvas::Frames::default(),
            ui_publications: BTreeMap::new(),
            frame_callbacks: BTreeMap::new(),
            serial: 0,
            finish,
            events,
            io: Pool::new(4, 16),
            launch: Pool::new(2, 8),
            install: Pool::new(1, 2),
            changed: true,
        };
        engine.view.local_zip_directory =
            read_json::<OsString>(&state.join(LOCAL_ZIP_DIRECTORY), LOCAL_ZIP_DIRECTORY_LIMIT)
                .ok()
                .flatten()
                .map(PathBuf::from)
                .filter(|path| path.is_absolute());
        engine.view.operation_root = Some(state.clone());
        engine.reload();
        engine.view.development = engine.store.compatibility().experiments.contains_key("ui");
        if engine.view.development {
            engine.view.developer_settings = read_json(&state.join("developer.json"), 512 * 1024)
                .ok()
                .flatten()
                .unwrap_or_default();
        }
        if enabled && !engine.records.is_empty() {
            match startup::Startup::arm(engine.store.root()) {
                Ok(Some((startup, paused))) => {
                    engine.view.startup_pending = startup.pending();
                    engine.startup = Some(startup);
                    if paused {
                        engine.enabled = false;
                        engine.view.core_only = true;
                        engine.message("Plugins paused after repeated interrupted startups. Resume in Installed.");
                    }
                }
                Ok(None) => {}
                Err(error) => {
                    engine.message(format!("Could not record startup recovery: {error:#}"))
                }
            }
        }
        engine.refresh_credentials();
        if !enabled {
            engine.message("Plugins are paused for this editor session");
        }
        if draft_error.is_some() {
            engine.message("Could not read saved plugin drafts. The draft file was kept.");
        }
        engine
    }

    fn next(&mut self) -> u64 {
        self.serial += 1;
        self.serial
    }

    fn message(&mut self, message: impl Into<String>) {
        self.view.message = message.into();
        self.changed = true;
    }

    fn log(&mut self, namespace: &str, message: &str) {
        let log = self.view.logs.entry(namespace.into()).or_default();
        if log.len() == 80 {
            log.remove(0);
        }
        log.push(
            message
                .lines()
                .next()
                .unwrap_or("")
                .chars()
                .take(240)
                .collect(),
        );
        self.changed = true;
    }

    fn reload(&mut self) {
        if let Ok(retained) = self.store.retained() {
            self.view.retained = Arc::new(retained);
            self.changed = true;
        }
        match self.store.list_leased() {
            Ok(list) => {
                self.records.clear();
                self.releases.clear();
                self.installation.ready_candidates.clear();
                for record in &list {
                    let key = record.release.manifest.identity().namespace();
                    if record.pending_takeover {
                        self.installation.ready_candidates.insert(key.clone());
                    }
                    self.releases
                        .insert(key.clone(), Arc::new(record.release.clone()));
                    self.records.insert(key, Arc::new(record.clone()));
                }
                self.sync_parsers();
                crate::syntax::registry::bind(crate::syntax::registry::Registry::build(
                    list.iter().filter(|record| self.enabled && record.enabled)
                        .flat_map(|record| &record.release.manifest.languages)));
                self.view.installed = Arc::new(list);
                self.view.installations_loaded = true;
                self.changed = true;
            }
            Err(error) => self.message(crate::i18n::format("plugin_feedback.read_installed", &[("error", &format!("{error:#}"))])),
        }
    }

    fn refresh_credentials(&mut self) {
        if let Ok(owners) = self.credentials.names() {
            self.view.credential_owners = owners;
            self.changed = true;
        }
    }

    fn projects(
        &mut self,
        (active, projects, profiles, filetypes, visible_syntax, saves): Projects,
    ) {
        let types_changed = self.document_filetypes != filetypes;
        let profile_document_changed = self
            .records
            .values()
            .any(|record| self.profiles.family(&record.release.manifest.id).is_some())
            && (self.projects.len() != projects.len()
                || projects.iter().any(|project| {
                    let old = self
                        .projects
                        .get(&project.id)
                        .and_then(|old| old.document.as_deref());
                    old.map(|doc| (doc.opening, doc.path.as_deref()))
                        != project
                            .document
                            .as_deref()
                            .map(|doc| (doc.opening, doc.path.as_deref()))
                }));
        self.document_filetypes = filetypes;
        self.document_saves = saves;
        self.builtin_syntax.visible = visible_syntax;
        self.active = active;
        self.projects = projects
            .into_iter()
            .map(|project| (project.id, project))
            .collect();
        self.project_flags.retain(|id, flag| {
            let live = self.projects.contains_key(id);
            if !live {
                flag.store(true, Ordering::Release);
            }
            live
        });
        self.publish_project_trust();
        self.config.projects(self.projects.values());
        if self.profiles.update(&self.projects, profiles)
            || types_changed
            || profile_document_changed
        {
            self.reconcile();
            if profile_document_changed {
                self.sync_analyzers();
            }
        }
    }

    /// Resolve the explicit file type of `opening` in `project` without consulting the disk.
    pub(super) fn document_filetype(&self, project: u64, opening: u64) -> Option<&str> {
        self.document_filetypes
            .get(&(project, opening))
            .map(String::as_str)
    }

    fn config_affects_write(&self, scope: config::ConfigScope, revision: u64, owner: &Key) -> bool {
        self.records.get(&owner.namespace).is_some_and(|record| {
            self.config
                .affects_write(scope, revision, owner, &record.release.manifest)
        })
    }

    pub(super) fn config_apply_waits_for(&self, owner: &Key) -> bool {
        self.config_applies
            .iter()
            .any(|(&scope, &revision)| self.config_affects_write(scope, revision, owner))
    }

    fn config_writes_pending(&self, scope: config::ConfigScope, revision: u64) -> bool {
        self.requests
            .file_writes
            .iter()
            .map(|write| &write.owner)
            .chain(self.tool_writes.keys())
            .any(|owner| self.config_affects_write(scope, revision, owner))
    }

    fn advance_config_applies(&mut self) {
        for (scope, revision) in std::mem::take(&mut self.config_applies) {
            if self.config_writes_pending(scope, revision) {
                self.config_applies.insert(scope, revision);
            } else {
                match self.config.commit(scope, revision) {
                    Ok(()) => self.message(crate::i18n::text("plugin_feedback.config_applied")),
                    Err(error) => {
                        self.config.note_apply_issue(
                            scope,
                            Some(revision),
                            config::ApplyIssue::Save,
                        );
                        self.message(crate::i18n::format("plugin_feedback.apply_failed", &[("error", &format!("{error:#}"))]));
                    }
                }
            }
        }
    }

    fn tick(&mut self) {
        if self.trust.refresh() {
            self.publish_project_trust();
        }
        self.dispatch_previews();
        if Instant::now() >= self.package_prune_due {
            let store = self.store.clone();
            if self.io.submit(move || {
                let _ = store.prune_unreferenced();
            }) {
                self.package_prune_due = Instant::now() + Duration::from_secs(30);
            }
        }
        self.requests.file_writes.retain(|write| {
            if !write.ended.is_closed() {
                return true;
            }
            let namespace = &write.owner.namespace;
            if let Some(count) = self.requests.service_pending.get_mut(namespace) {
                *count -= 1;
                if *count == 0 {
                    self.requests.service_pending.remove(namespace);
                }
            }
            false
        });
        if let Some(startup) = &mut self.startup {
            startup.tick();
            if self.view.startup_pending != startup.pending() {
                self.view.startup_pending = startup.pending();
                self.changed = true;
            }
        }
        while let Ok(event) = self.events.try_recv() {
            self.event(event);
        }
        let _ = self.flush_drafts(false, None);
        self.config.refresh();
        self.profiles.refresh();
        self.advance_config_applies();
        if let Some(configurations) = self.config.take_view() {
            self.view.configurations = Arc::new(configurations);
            self.changed = true;
        }
        self.reconcile();
        self.rules.tick(self.active, &self.projects, &self.io);
        let names = self.lifecycle.runtimes.keys().cloned().collect::<Vec<_>>();
        for name in names {
            let mut runtime = self
                .lifecycle
                .runtimes
                .remove(&name)
                .expect("known runtime");
            self.advance_runtime(&name, &mut runtime);
            if runtime.worker.is_some()
                || runtime.starting.is_some()
                || !runtime.instances.is_empty()
                || (self.records.contains_key(&name) && runtime.backoff.paused())
                || (self.records.contains_key(&name) && runtime.memory.paused)
            {
                self.lifecycle.runtimes.insert(name, runtime);
            }
        }
        self.sync_builtin_syntax();
        self.advance_ui_publications();
        self.publish_file_subscriptions();
        self.sync_file_status();
        self.sync_analyzers();
        self.sync_guest_diagnostics();
        self.sync_file_previews();
        self.advance_peer_calls();
        self.advance_credential_events();
        self.advance_background_tools();
        self.advance_close_drains();
        self.advance_install();
        if !self.installation.direct_active() {
            self.advance_development();
        }
        self.publish_status();
    }
}
