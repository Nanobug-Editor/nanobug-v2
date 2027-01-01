//! Bind native language-server sessions to authorized plugin modules and editor revisions.

mod control;
mod hover;
pub(super) use control::ServerControls;

use super::{Answer, CallResult, Engine, Key, ResultEvent};
use crate::plugins::{
    package::Provider,
    session::{
        DocumentDiagnostics, DocumentSyntax, LanguageServerPhase, LanguageServerStatus, State,
        declared_server,
    },
    tools::lsp::{self, Analyzer, Event, ProjectSettings, Request, Server},
};
use nanobug_plugin_sdk::{
    Diagnostic, DiagnosticSeverity, DocumentSnapshot, Edit, Output, Permission, PluginEvent,
    language::{Completion, Definition},
};
use serde_json::Value;
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};

/// One running server and its versioned documents for a live language module.
pub(super) struct Binding {
    file_watches: Vec<lsp::watch_files::WatchPattern>,
    file_revision: u64,
    root: PathBuf,
    /// Adapter selected by the current package manifest.
    kind: Server,
    /// Automatic exclusions used to initialize this server generation.
    automatic_exclusions: Arc<[String]>,
    /// Identifies this process even if the language module reuses its WASM worker.
    server_id: u64,
    generation: u64,
    /// Active profile attachment supplied to the native process.
    profile_generation: Option<u64>,
    server: Option<Analyzer>,
    /// Last phase of this process generation.
    phase: LanguageServerPhase,
    /// Later indexing passes still update the live phase but do not repeat the startup hint.
    reached_ready: bool,
    documents: Vec<Arc<DocumentSnapshot>>,
    /// Language identifiers sent for the explicitly typed document overlays.
    languages: BTreeMap<u64, String>,
    saves: BTreeMap<u64, u64>,
    diagnostics: BTreeMap<u64, Arc<DocumentDiagnostics>>,
    semantics: BTreeMap<u64, Arc<DocumentSyntax>>,
    calls: BTreeMap<u64, Call>,
    error: Option<String>,
}

/// A user query awaiting a reply for exactly the supplied snapshot.
struct Call {
    request: Request,
    document: Arc<DocumentSnapshot>,
    /// Active profile routing at the time of the query.
    profile_generation: Option<u64>,
    offset: usize,
    answer: Answer,
    deadline: Instant,
}

impl Engine {
    /// Drop servers that lost authorization and sync newly opened or edited source documents.
    pub(super) fn sync_analyzers(&mut self) {
        self.server_controls
            .retain(|project| self.projects.contains_key(&project));
        // Only selected language modules with an actual document/startup need ask for trust.
        // Syntax-only modules and ordinary file browsing remain available without native execution.
        let needs_trust: Vec<_> = self
            .lifecycle
            .wanted
            .iter()
            .filter_map(|(key, module)| {
                let project = self.projects.get(&key.instance.project)?;
                (self.enabled
                    && self.analyzer_kind(key).is_some()
                    && self.view.modules.get(key) == Some(&State::Ready)
                    && self.server_controls.can_attach(key)
                    && !self.installation.busy(&key.namespace)
                    && !self.is_draining(project.id)
                    && self.records.get(&key.namespace).is_some_and(|record| {
                        record.enabled
                            && record
                                .grants
                                .contains(&nanobug_plugin_sdk::Permission::ReadDocument)
                            && record
                                .grants
                                .contains(&nanobug_plugin_sdk::Permission::RunTool)
                    })
                    && (self.rules.start_language_server(key)
                        || project
                            .document
                            .iter()
                            .chain(project.open_documents.iter())
                            .any(|document| {
                                document.path.as_deref().is_some_and(|path| {
                                    path.starts_with(&project.root)
                                        && module.accepts_filetype(
                                            Some(path),
                                            self.document_filetype(project.id, document.opening),
                                        )
                                })
                            })))
                .then_some(project.id)
            })
            .collect();
        for project in needs_trust {
            self.request_project_trust(project);
        }
        let keys: Vec<_> = self
            .lifecycle
            .wanted
            .keys()
            .filter(|key| self.analyzer_allowed(key) && self.server_controls.can_attach(key))
            .cloned()
            .collect();
        let mut old = std::mem::take(&mut self.analyzers);
        // Retire active-only servers before switching this project's profile.
        let obsolete_profiles = old
            .iter()
            .filter(|(key, binding)| binding.kind.active_only() && !keys.contains(key))
            .map(|(key, _)| key.clone())
            .collect::<Vec<_>>();
        for key in obsolete_profiles {
            let binding = old.remove(&key).expect("known active binding");
            self.server_controls.retire(key, binding);
        }
        let mut visible = BTreeMap::new();
        let mut semantic = BTreeMap::new();
        let mut statuses = BTreeMap::<u64, LanguageServerStatus>::new();
        let mut loading = BTreeMap::new();
        let mut errors = BTreeMap::new();
        for key in keys {
            let project = self.projects[&key.instance.project].clone();
            let server_kind = self.analyzer_kind(&key).expect("selected language server");
            if server_kind.active_only() && self.server_controls.profile_retiring(project.id) {
                continue;
            }
            let generation = self.lifecycle.runtimes[&key.namespace].generation;
            let profile_generation = self.profile_generation(&key);
            let starts_early = self.rules.start_language_server(&key);
            // Active-only servers must not receive overlays belonging to other profiles.
            let overlays = (!server_kind.active_only()).then_some(&project.open_documents);
            let mut languages = BTreeMap::new();
            let documents: Vec<_> = project
                .document
                .iter()
                .chain(overlays.into_iter().flatten())
                .filter_map(|document| {
                    let path = document.path.as_ref()?;
                    if !path.starts_with(&project.root) {
                        return None;
                    }
                    let module = &self.lifecycle.wanted[&key];
                    let filetype = self.document_filetype(project.id, document.opening);
                    if !module.accepts_filetype(Some(path), filetype)
                        && !(filetype.is_none() && server_kind.accepts_project_overlay(path))
                    {
                        return None;
                    }
                    if let Some(filetype) =
                        filetype.filter(|_| !module.document_filetypes.is_empty())
                    {
                        languages.insert(
                            document.opening,
                            server_kind.explicit_language_id(filetype)?.to_owned(),
                        );
                    }
                    Some(Arc::clone(document))
                })
                .collect();
            if !starts_early
                && documents.is_empty()
                && !old.contains_key(&key)
                && !self.server_controls.restart_requested(&key)
            {
                continue;
            }
            let automatic_exclusions = self.rules.language_server_exclude_dirs(&key);
            let retained = match old.remove(&key) {
                Some(binding)
                    if binding.root == project.root
                        && binding.generation == generation
                        && binding.kind == server_kind
                        && binding.automatic_exclusions.as_ref() == automatic_exclusions =>
                {
                    Some(binding)
                }
                Some(binding) => {
                    self.server_controls.retire(key.clone(), binding);
                    if !self.server_controls.can_attach(&key) {
                        continue;
                    }
                    None
                }
                None => None,
            };
            let mut binding = match retained {
                Some(binding) => binding,
                None => {
                    let automatic_exclusions = Arc::from(automatic_exclusions);
                    let settings = ProjectSettings {
                        plugin_id: self.records[&key.namespace].release.manifest.id.clone(),
                        automatic_exclusions: Arc::clone(&automatic_exclusions),
                    };
                    let server_id = self.next();
                    let finish = self.finish.clone();
                    let supervisor = std::thread::current();
                    let owner = key.clone();
                    let root = project.root.clone();
                    let closed =
                        Arc::clone(self.project_flags.entry(key.instance.project).or_default());
                    let adapter = server_kind.needs_adapter().then(|| {
                        let store = self.store.clone();
                        let record = self.records[&key.namespace].clone();
                        let wasm = self.lifecycle.wanted[&key]
                            .wasm
                            .clone()
                            .expect("validated language module");
                        Box::new(move || {
                            Ok(lsp::AdapterModule {
                                wasm: store.verified_asset(&record.release, &wasm)?,
                                cache: store.cache_config().ok(),
                            })
                        }) as lsp::LoadAdapter
                    });
                    let result = Analyzer::start_with_adapter(
                        adapter,
                        server_kind.clone(),
                        root.clone(),
                        Some(settings),
                        closed,
                        move |event| {
                            let interactive = matches!(event, Event::Response { .. });
                            if finish
                                .send(ResultEvent::Analyzer(owner.clone(), server_id, event))
                                .is_ok()
                                && interactive
                            {
                                supervisor.unpark();
                            }
                        },
                    );
                    let (server, phase, error) = match result {
                        Ok(server) => (Some(server), LanguageServerPhase::Starting, None),
                        Err(error) => (None, LanguageServerPhase::Failed, Some(error.to_string())),
                    };
                    Binding {
                        file_watches: Vec::new(),
                        file_revision: 0,
                        root,
                        kind: server_kind,
                        automatic_exclusions,
                        server_id,
                        generation,
                        profile_generation: None,
                        server,
                        phase,
                        reached_ready: false,
                        documents: Vec::new(),
                        languages: BTreeMap::new(),
                        saves: BTreeMap::new(),
                        diagnostics: BTreeMap::new(),
                        semantics: BTreeMap::new(),
                        calls: BTreeMap::new(),
                        error,
                    }
                }
            };
            let saves: BTreeMap<_, _> = documents
                .iter()
                .filter_map(|doc| {
                    Some((
                        doc.opening,
                        *self.document_saves.get(&(project.id, doc.opening))?,
                    ))
                })
                .collect();
            if !same_documents(&binding.documents, &documents)
                || binding.languages != languages
                || binding.saves != saves
                || binding.profile_generation != profile_generation
            {
                if let Some(server) = &binding.server {
                    server.sync_with_languages(
                        documents.clone(),
                        languages.clone(),
                        saves.clone(),
                        profile_generation,
                    );
                }
                if binding.profile_generation != profile_generation {
                    binding.diagnostics.clear();
                    binding.semantics.clear();
                    binding.profile_generation = profile_generation;
                }
                binding.saves = saves;
                binding.semantics.retain(|opening, entry| {
                    binding.languages.get(opening) == languages.get(opening)
                        && documents.iter().any(|doc| {
                            version(doc) == entry.version && doc.path.as_ref() == Some(&entry.path)
                        })
                });
                binding.diagnostics.retain(|opening, entry| {
                    binding.languages.get(opening) == languages.get(opening)
                        && documents.iter().any(|doc| {
                            doc.opening == *opening
                                && version(doc) == entry.version
                                && doc.path == entry.path
                        })
                });
                binding.documents = documents;
                if binding.languages != languages {
                    binding.calls.retain(|_, call| {
                        let opening = &call.document.opening;
                        let current = binding.languages.get(opening) == languages.get(opening);
                        if !current {
                            let _ = call
                                .answer
                                .try_send(Err("Document file type changed".into()));
                        }
                        current
                    });
                    binding.languages = languages;
                }
            }
            binding.calls.retain(|_, call| {
                if call.answer.is_closed() {
                    return false;
                }
                if Instant::now() >= call.deadline {
                    let _ = call
                        .answer
                        .try_send(Err("Language server request timed out".into()));
                    return false;
                }
                true
            });
            if let Some(layer) = project.document.as_ref().and_then(|d| {
                binding
                    .semantics
                    .get(&d.opening)
                    .filter(|s| s.version == version(d) && d.path.as_ref() == Some(&s.path))
            }) {
                semantic.insert(key.clone(), Arc::clone(layer));
            }
            for (opening, data) in &binding.diagnostics {
                visible.insert((key.clone(), *opening), Arc::clone(data));
            }
            if let Some(error) = &binding.error {
                errors.insert(key.clone(), error.clone());
            }
            let current_document = project.document.as_ref().and_then(|document| {
                let path = document.path.as_ref()?;
                binding
                    .documents
                    .iter()
                    .any(|attached| same_snapshot(attached, document))
                    .then_some((document.opening, path))
            });
            let status = LanguageServerStatus {
                document: current_document.map(|(opening, path)| (opening, path.clone())),
                name: binding.kind.name().to_owned(),
                phase: binding.phase,
            };
            // Each process has its own initial load, independent of the selected file.
            if !binding.reached_ready
                && matches!(
                    binding.phase,
                    LanguageServerPhase::Starting | LanguageServerPhase::Indexing
                )
            {
                loading.insert(key.clone(), status.clone());
            }
            // A server for the selected document takes priority over a project startup.
            if (starts_early || current_document.is_some())
                && statuses
                    .get(&project.id)
                    .is_none_or(|status| status.document.is_none() && current_document.is_some())
            {
                statuses.insert(project.id, status);
            }
            self.analyzers.insert(key, binding);
        }
        for (key, binding) in old {
            self.server_controls.retire(key, binding);
        }
        self.server_controls.complete(&self.analyzers);
        self.changed |= self.view.document_diagnostics.len() != visible.len()
            || visible.iter().any(|(key, value)| {
                self.view
                    .document_diagnostics
                    .get(key)
                    .is_none_or(|previous| !Arc::ptr_eq(previous, value))
            });
        self.view.document_diagnostics = visible;
        self.changed |= self.view.semantic_syntax.len() != semantic.len()
            || semantic.iter().any(|(k, v)| {
                self.view
                    .semantic_syntax
                    .get(k)
                    .is_none_or(|old| !Arc::ptr_eq(old, v))
            });
        self.view.semantic_syntax = semantic;
        if self.view.language_servers != statuses {
            self.view.language_servers = statuses;
            self.changed = true;
        }
        if self.view.language_server_loading != loading {
            self.view.language_server_loading = loading;
            self.changed = true;
        }
        if self.view.analyzer_errors != errors {
            self.view.analyzer_errors = errors;
            self.changed = true;
        }
    }

    /// Keep native analysis within the module's grants and the project's tool execution policy.
    fn analyzer_allowed(&self, key: &Key) -> bool {
        self.analyzer_kind(key).is_some()
            && self.view.modules.get(key) == Some(&State::Ready)
            && self.analyzer_authority(key)
    }

    /// Check launch authority independently of file matching and runtime readiness.
    fn analyzer_authority(&self, key: &Key) -> bool {
        self.enabled
            && !self.installation.busy(&key.namespace)
            && !self.is_draining(key.instance.project)
            && self.records.get(&key.namespace).is_some_and(|record| {
                record.enabled
                    && record.grants.contains(&Permission::ReadDocument)
                    && record.grants.contains(&Permission::RunTool)
            })
            && self
                .projects
                .get(&key.instance.project)
                .is_some_and(|project| self.trust.decision(&project.root) == Some(true))
    }

    /// Resolve the server declared by the current module, including the legacy flag.
    fn analyzer_kind(&self, key: &Key) -> Option<Server> {
        let mut server = declared_server(self.lifecycle.wanted.get(key)?)?;
        let manifest = &self.records.get(&key.namespace)?.release.manifest;
        if let Server::Plugin(spec) = &mut server
            && let Some(old) = crate::plugins::profiles::previous(manifest).and_then(|entry| {
                entry
                    .servers
                    .iter()
                    .filter_map(|name| crate::plugins::profiles::PREVIOUS.servers.get(name))
                    .find(|old| old.executable == spec.executable)
            })
            && old.client.status_method == spec.client.status_method
            && !spec
                .client
                .hooks
                .contains(&nanobug_plugin_sdk::language::adapter::Hook::Status)
            && spec.client.ready_pointer.is_none()
        {
            spec.client
                .declaration_field
                .clone_from(&old.client.declaration_field);
            spec.client
                .ready_pointer
                .clone_from(&old.client.ready_pointer);
            spec.client
                .experimental
                .clone_from(&old.client.experimental);
            spec.client.diagnostic_refresh = old.client.diagnostic_refresh;
            if let (Some(current), Some(previous)) =
                (&mut spec.client.companion, &old.client.companion)
            {
                current.package_levels = current.package_levels.or(previous.package_levels);
            }
        }
        Some(server)
    }

    /// Handle declared language queries in the host, leaving unrelated plugin events on WASM.
    pub(super) fn invoke_analyzer(
        &mut self,
        key: &Key,
        event: &PluginEvent,
        reply: Option<&Answer>,
        timeout: Duration,
    ) -> bool {
        let (provider, request, offset) = match *event {
            PluginEvent::Complete { offset } => (Provider::Complete, Request::Completion, offset),
            PluginEvent::Definition { offset } => {
                (Provider::Definition, Request::Definition, offset)
            }
            PluginEvent::Hover { offset } => (Provider::Hover, Request::Hover, offset),
            _ => return false,
        };
        let Some(reply) = reply else { return false };
        let Some(server) = self.analyzer_kind(key) else {
            return false;
        };
        // The plugin may reserve completion for the guest, even with a native server.
        if matches!(request, Request::Completion) && server.guest_completion() {
            return false;
        }
        if !self
            .lifecycle
            .wanted
            .get(key)
            .is_some_and(|module| module.provides.contains(&provider))
        {
            return false;
        }
        if !self.server_controls.can_attach(key) {
            return false;
        }
        let fail = |error| {
            if provider == Provider::Complete {
                return false;
            }
            let _ = reply.try_send(Err(error));
            true
        };
        if !self.analyzer_allowed(key) {
            return fail(crate::i18n::format(
                "plugin_manager.server_permission",
                &[("name", &server.name())],
            ));
        }
        self.sync_analyzers();
        let Some(document) = self.active_document(key).cloned() else {
            return fail(format!(
                "Open a supported source file to use {}.",
                server.name()
            ));
        };
        let id = self.next();
        let profile_generation = self.profile_generation(key);
        let Some(binding) = self.analyzers.get_mut(key) else {
            return fail(format!(
                "{} is unavailable for this document.",
                server.name()
            ));
        };
        let Some(server) = binding
            .server
            .as_ref()
            .filter(|_| binding.phase != LanguageServerPhase::Failed)
        else {
            return fail(
                binding
                    .error
                    .clone()
                    .unwrap_or_else(|| "Language server has stopped.".into()),
            );
        };
        let Some(path) = document
            .path
            .as_ref()
            .filter(|_| document.text.is_char_boundary(offset))
        else {
            return fail("The language server needs an open file in this project.".into());
        };
        let deadline = Instant::now() + timeout;
        let queued = if binding
            .documents
            .iter()
            .any(|open| same_snapshot(open, &document))
        {
            server.request(
                id,
                request,
                path.clone(),
                offset,
                version(&document),
                deadline,
            )
        } else if binding.kind.client().indexed_navigation
            && !path.starts_with(&binding.root)
            && binding.kind.language_id(path).is_some()
            && matches!(request, Request::Definition | Request::Hover)
        {
            // An indexed dependency can be queried without opening an overlay.
            server.request_indexed(id, request, document.clone(), offset, deadline)
        } else {
            return fail("The language server needs an open file in this project.".into());
        };
        if let Err(error) = queued {
            return fail(error);
        }
        binding.calls.insert(
            id,
            Call {
                request,
                document,
                profile_generation,
                offset,
                answer: reply.clone(),
                deadline,
            },
        );
        true
    }

    /// Reject events from replaced servers and translate LSP ranges against the originating text.
    pub(super) fn analyzer_event(&mut self, key: &Key, server_id: u64, event: Event) {
        if !self.analyzer_allowed(key) {
            return;
        }
        let current = self.active_document(key).cloned();
        let profile_generation = self.profile_generation(key);
        let Some(binding) = self
            .analyzers
            .get_mut(key)
            .filter(|binding| binding.server_id == server_id)
        else {
            return;
        };
        match event {
            Event::FileWatches(watches) => {
                binding.file_watches = watches;
                binding.file_revision += 1;
            }
            Event::FileWatchOverflow => {
                binding.file_revision += 1;
            }
            Event::FileWatchRestricted(count) => {
                self.log(
                    &key.namespace,
                    &format!(
                        "{count} watched-file patterns outside the project read scope were omitted"
                    ),
                );
            }
            Event::Phase(phase) => {
                binding.phase = phase;
                binding.reached_ready |= phase == LanguageServerPhase::Ready;
            }
            Event::Response { id, result } => {
                let Some(call) = binding.calls.remove(&id) else {
                    return;
                };
                let now = Instant::now();
                let current_matches = current.as_ref().is_some_and(|doc| {
                    version(doc) == version(&call.document) && doc.path == call.document.path
                });
                let response = if now >= call.deadline
                    || !current_matches
                    || profile_generation != call.profile_generation
                {
                    Err("Document changed or language server request expired".into())
                } else {
                    let output = match call.request {
                        Request::Completion => {
                            let items = result
                                .ok()
                                .map(|value| completions(&call.document.text, call.offset, &value))
                                .unwrap_or_default();
                            if items.is_empty() {
                                // Diagnostic-only or failing servers leave completion to WASM.
                                self.invoke(
                                    key.clone(),
                                    PluginEvent::Complete {
                                        offset: call.offset,
                                    },
                                    Some(call.answer),
                                    call.deadline.saturating_duration_since(now),
                                );
                                return;
                            }
                            Ok(Output {
                                completion_items: items,
                                ..Output::default()
                            })
                        }
                        Request::Definition => result.map(|value| Output {
                            definitions: definitions(&value),
                            ..Output::default()
                        }),
                        Request::Hover => result.map(|value| Output {
                            hover: hover::details(&value),
                            ..Output::default()
                        }),
                    };
                    output.map(|output| CallResult {
                        panel: None,
                        generation: binding.generation,
                        version: Some(version(&call.document)),
                        output,
                    })
                };
                let _ = call.answer.try_send(response);
            }
            Event::Semantic { snapshot, spans } => {
                if binding
                    .documents
                    .iter()
                    .any(|d| same_snapshot(d, &snapshot))
                    && let Some(path) = &snapshot.path
                {
                    binding.semantics.insert(
                        snapshot.opening,
                        Arc::new(DocumentSyntax {
                            grammar: None,
                            version: version(&snapshot),
                            path: path.clone(),
                            highlights: spans,
                        }),
                    );
                }
            }
            Event::Diagnostics {
                snapshot,
                items,
                profile_generation: received,
            } => {
                if profile_generation != received {
                    return;
                }
                if self.lifecycle.wanted[key]
                    .provides
                    .contains(&Provider::Diagnose)
                    && binding
                        .documents
                        .iter()
                        .any(|doc| same_snapshot(doc, &snapshot))
                    && let Some(path) = &snapshot.path
                {
                    binding.diagnostics.insert(
                        snapshot.opening,
                        Arc::new(DocumentDiagnostics {
                            version: version(&snapshot),
                            path: Some(path.clone()),
                            diagnostics: diagnostics(&snapshot.text, &items),
                        }),
                    );
                }
            }
            Event::Failed(error) => {
                // Keep the worker receipt so a restart can wait for its exact teardown.
                binding.phase = LanguageServerPhase::Failed;
                binding.diagnostics.clear();
                binding.semantics.clear();
                for (_, call) in std::mem::take(&mut binding.calls) {
                    let _ = call.answer.try_send(Err(error.clone()));
                }
                binding.error = Some(error.clone());
                self.log(&key.namespace, &error);
            }
        }
    }
}

impl Binding {
    /// Failed or stopped processes no longer retain observations.
    pub(super) fn file_subscriptions(&self) -> Option<super::LanguageFileSubscriptions> {
        if self.file_watches.is_empty() || self.error.is_some() || self.server.is_none() {
            return None;
        }
        Some(super::LanguageFileSubscriptions {
            server: self.server_id,
            revision: self.file_revision,
            patterns: self
                .file_watches
                .iter()
                .map(|watch| watch.interest.clone())
                .collect(),
        })
    }
}

impl Engine {
    pub(super) fn receive_language_files(
        &self,
        key: &Key,
        server: u64,
        revision: u64,
        changes: Vec<crate::filesystem::changes::ScopeChange>,
    ) {
        if let Some(binding) = self
            .analyzers
            .get(key)
            .filter(|binding| binding.server_id == server && binding.file_revision == revision)
            && let Some(server) = &binding.server
        {
            server.changed_files(changes);
        }
    }
}

impl Drop for Binding {
    /// Release queries promptly when the module stops owning its language server.
    fn drop(&mut self) {
        for (_, call) in std::mem::take(&mut self.calls) {
            let _ = call
                .answer
                .try_send(Err("Language server session closed".into()));
        }
    }
}

fn version(doc: &DocumentSnapshot) -> (u64, u64) {
    (doc.opening, doc.revision)
}

fn same_documents(a: &[Arc<DocumentSnapshot>], b: &[Arc<DocumentSnapshot>]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(a, b)| same_snapshot(a, b))
}

/// Foreground and background snapshots may have different allocations for the same buffer revision.
fn same_snapshot(a: &DocumentSnapshot, b: &DocumentSnapshot) -> bool {
    version(a) == version(b) && a.path == b.path
}

/// Read an LSP range in UTF-16 units and return validated UTF-8 byte offsets.
fn range(text: &str, value: &Value) -> Option<(usize, usize)> {
    let start = lsp::offset_at(text, value.get("start")?)?;
    let end = lsp::offset_at(text, value.get("end")?)?;
    (start <= end).then_some((start, end))
}

/// Rank the server's suggestions at `offset` in `text`, then keep applicable plain-text edits.
fn completions(text: &str, offset: usize, value: &Value) -> Vec<Completion> {
    let (Some(before), Some(after), Some(items)) = (
        text.get(..offset),
        text.get(offset..),
        value.as_array().or_else(|| value["items"].as_array()),
    ) else {
        return Vec::new();
    };
    let ident = crate::plugins::completion::identifier_char;
    let word_start = before.trim_end_matches(ident).len();
    let word_end = text.len() - after.trim_start_matches(ident).len();
    let prefix = &before[word_start..];

    // A server can send a complete list in arbitrary order. Apply the display
    // limits after ranking so later prefix matches still reach the editor.
    let mut ranked: Vec<_> = items
        .iter()
        .filter_map(|item| {
            let label = item["label"].as_str().filter(|label| label.len() <= 2048)?;
            if item["insertTextFormat"].as_u64() == Some(2)
                || item["additionalTextEdits"]
                    .as_array()
                    .is_some_and(|edits| !edits.is_empty())
            {
                return None;
            }
            let filter = item["filterText"]
                .as_str()
                .filter(|filter| !filter.is_empty() && filter.len() <= 2048)
                .unwrap_or(label);
            let order = item["sortText"].as_str().unwrap_or(label);
            Some((
                crate::plugins::completion::rank(prefix, filter)?,
                order,
                label,
                item,
            ))
        })
        .collect();
    ranked.sort_by_key(|(rank, order, ..)| (*rank, *order));

    ranked
        .into_iter()
        .take(512)
        .filter_map(|(_, _, label, item)| {
            let (start, end, replacement) = if let Some(edit) = item.get("textEdit") {
                let selection = edit.get("range").or_else(|| edit.get("replace"))?;
                let (start, end) = range(text, selection)?;
                (start, end, edit["newText"].as_str()?)
            } else {
                (
                    word_start,
                    word_end,
                    item["insertText"].as_str().unwrap_or(label),
                )
            };
            (start <= offset && offset <= end && replacement.len() <= 2048).then(|| Completion {
                label: label.into(),
                edit: Edit {
                    start,
                    end,
                    text: replacement.into(),
                },
            })
        })
        .take(80)
        .collect()
}

/// Normalize both LSP Location and LocationLink to local file positions.
fn definitions(result: &Value) -> Vec<Definition> {
    let items = result
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_else(|| std::slice::from_ref(result));
    let mut definitions = Vec::new();
    for item in items.iter().take(80) {
        let location = || {
            let uri = item
                .get("targetUri")
                .or_else(|| item.get("uri"))?
                .as_str()?;
            let path = lsp::uri_path(uri)?;
            let position = item
                .get("targetSelectionRange")
                .or_else(|| item.get("range"))?
                .get("start")?;
            Some(Definition {
                path,
                line: u32::try_from(position["line"].as_u64()?).ok()?,
                character: u32::try_from(position["character"].as_u64()?).ok()?,
            })
        };
        if let Some(definition) =
            location().filter(|def| Path::is_absolute(&def.path) && !definitions.contains(def))
        {
            definitions.push(definition);
        }
    }
    definitions
}

/// Convert server warnings and errors from UTF-16 positions to byte ranges in `text`.
fn diagnostics(text: &str, items: &[Value]) -> Vec<Diagnostic> {
    items
        .iter()
        .take(512)
        .filter_map(|item| {
            let severity = match item["severity"].as_u64() {
                None | Some(1) => DiagnosticSeverity::Error,
                Some(2) => DiagnosticSeverity::Warning,
                _ => return None,
            };
            let (start, end) = range(text, &item["range"])?;
            let message = item["message"]
                .as_str()?
                .chars()
                .filter(|ch| !ch.is_control() || *ch == '\n')
                .take(500)
                .collect::<String>();
            (!message.is_empty()).then_some(Diagnostic {
                start,
                end,
                message,
                severity,
            })
        })
        .take(200)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugins::{
        package::{InstallStore, Installed},
        session::{Project, engine::runtime::Runtime, language_server_configs},
    };
    use serde_json::json;

    /// Attach a process-free `phase` fixture for module `name` in project `project`.
    /// Retaining a binding exercises normal publication without launching an executable.
    fn loading_binding(
        engine: &mut Engine,
        project: u64,
        name: &str,
        phase: LanguageServerPhase,
    ) -> Key {
        let package: Installed = serde_json::from_value(json!({
            "release": {
                "manifest": {
                    "name": name, "id": name, "version": "0.1.0", "engines": { "nanobug": "*" },
                    "modules": [{ "id": "complete", "language_server": "typescript" }]
                },
                "digest": "", "files": {}, "source": "test"
            },
            "grants": ["read_document", "run_tool"], "previous": null, "enabled": true
        }))
        .unwrap();
        let config = language_server_configs([&package], project).remove(0);
        let key = config.key;
        let module = config.module.clone();
        engine
            .records
            .insert(key.namespace.clone(), Arc::new(package));
        engine.lifecycle.runtimes.insert(
            key.namespace.clone(),
            Runtime {
                generation: 1,
                ..Runtime::default()
            },
        );
        engine.lifecycle.wanted.insert(key.clone(), module);
        engine.view.modules.insert(key.clone(), State::Ready);
        engine.analyzers.insert(
            key.clone(),
            Binding {
                file_watches: Vec::new(),
                file_revision: 0,
                root: engine.projects[&project].root.clone(),
                kind: Server::Typescript,
                automatic_exclusions: Arc::default(),
                server_id: 1,
                generation: 1,
                profile_generation: None,
                server: None,
                phase,
                reached_ready: phase == LanguageServerPhase::Ready,
                documents: Vec::new(),
                languages: BTreeMap::new(),
                saves: BTreeMap::new(),
                diagnostics: BTreeMap::new(),
                semantics: BTreeMap::new(),
                calls: BTreeMap::new(),
                error: None,
            },
        );
        key
    }

    /// Loading from every binding remains visible even while the selected server stays Ready.
    #[test]
    fn language_server_loading_tracks_all_bindings_and_publishes_completion() {
        use LanguageServerPhase::{Failed, Indexing, Ready, Starting};
        let directory = tempfile::tempdir().unwrap();
        let mut engine = Engine::new(InstallStore::new(directory.path().join("plugins")), true);
        for id in [1, 2] {
            let root = directory.path().join(id.to_string());
            std::fs::create_dir_all(&root).unwrap();
            engine.trust.set(&root, true).unwrap();
            engine.projects.insert(
                id,
                Project {
                    id,
                    document: Some(Arc::new(DocumentSnapshot {
                        path: Some(root.join("main.fixture")),
                        opening: id,
                        revision: 1,
                        text: "let value = 1;".into(),
                    })),
                    root,
                    open_documents: Vec::new(),
                },
            );
        }
        let selected = loading_binding(&mut engine, 1, "alpha", Indexing);
        engine.analyzer_event(&selected, 1, Event::Phase(Ready));
        let loading = loading_binding(&mut engine, 1, "beta", Indexing);
        let other = loading_binding(&mut engine, 2, "gamma", Starting);
        // Only alpha owns the selected file; HashMap iteration must not choose this fixture's winner.
        engine
            .lifecycle
            .wanted
            .get_mut(&loading)
            .unwrap()
            .document_extensions
            .insert("rs".into());
        engine.sync_analyzers();
        assert_eq!(engine.view.language_servers[&1].phase, Ready);
        assert_eq!(engine.view.language_server_loading.len(), 2);
        assert!(!engine.view.language_server_loading.contains_key(&selected));
        assert_eq!(
            engine.view.language_server_loading[&loading].phase,
            Indexing
        );
        assert_eq!(engine.view.language_server_loading[&other].phase, Starting);
        assert_eq!(
            engine.view.language_servers[&1].document,
            Some((1, engine.projects[&1].root.join("main.fixture")))
        );
        assert_eq!(engine.view.language_server_loading[&loading].document, None);

        let selected_status = engine.view.language_servers.clone();
        engine.changed = false;
        engine.sync_analyzers();
        assert!(
            !engine.changed,
            "unchanged loading must not publish redundant updates"
        );
        engine.analyzer_event(&loading, 1, Event::Phase(Ready));
        engine.sync_analyzers();
        assert!(
            engine.changed,
            "a non-selected server completing must notify the UI"
        );
        assert_eq!(engine.view.language_servers, selected_status);
        assert!(!engine.view.language_server_loading.contains_key(&loading));
        assert!(engine.view.language_server_loading.contains_key(&other));

        // The same process can become busy again without another startup.
        engine.analyzer_event(&selected, 1, Event::Phase(Indexing));
        engine.sync_analyzers();
        assert_eq!(engine.analyzers[&selected].server_id, 1);
        assert_eq!(engine.view.language_servers[&1].phase, Indexing);
        assert!(
            !engine.view.language_server_loading.contains_key(&selected),
            "background indexing reopened the startup hint for the same server"
        );
        engine.analyzer_event(&selected, 1, Event::Phase(Ready));

        // A new process gets its own initial loading hint, even without a selected document.
        engine.projects.get_mut(&1).unwrap().document = None;
        let loading = loading_binding(&mut engine, 1, "beta", Starting);
        engine.analyzers.get_mut(&loading).unwrap().server_id = 2;
        engine.analyzer_event(&loading, 1, Event::Phase(Ready));
        engine.sync_analyzers();
        assert_eq!(
            engine.view.language_server_loading[&loading].phase,
            Starting
        );
        assert_eq!(engine.view.language_server_loading[&loading].document, None);
        assert!(!engine.view.language_servers.contains_key(&1));

        engine.analyzer_event(&loading, 2, Event::Failed("test transport failure".into()));
        engine.sync_analyzers();
        assert_eq!(engine.analyzers[&loading].phase, Failed);
        assert!(!engine.view.language_server_loading.contains_key(&loading));
        assert_eq!(
            engine.view.analyzer_errors[&loading],
            "test transport failure"
        );
        engine.projects.remove(&2);
        engine.changed = false;
        engine.sync_analyzers();
        assert!(
            engine.changed,
            "closing a project must clear its loading notification"
        );
        assert!(engine.view.language_server_loading.is_empty());
    }

    /// A UTF-16 surrogate pair before a diagnostic shifts its UTF-8 byte range on screen.
    #[test]
    fn diagnostics_keep_severity_and_utf8_ranges_across_lines() {
        let text = "前🌱x\r\n错处";
        let range = json!({
            "start": {"line": 0, "character": 3},
            "end": {"line": 1, "character": 1}
        });
        let items = diagnostics(
            text,
            &[
                json!({"range": range, "severity": 2, "message": "warning"}),
                json!({"range": range, "severity": 1, "message": "error"}),
                json!({"range": range, "message": "unspecified"}),
            ],
        );
        assert_eq!(items.len(), 3);
        assert_eq!(items[0].severity, DiagnosticSeverity::Warning);
        assert_eq!(items[1].severity, DiagnosticSeverity::Error);
        assert_eq!(items[2].severity, DiagnosticSeverity::Error);
        assert!(
            items
                .iter()
                .all(|item| &text[item.start..item.end] == "x\r\n错")
        );
    }

    /// A server may send unfiltered symbols before the visible prefix match.
    #[test]
    fn prefix_matches_survive_completion_limits_and_replace_the_entire_token() {
        let text = "fn example() -> Result<String, ()>";
        let start = text.find("Result").unwrap();
        let end = start + "Result".len();
        let cursor = start + "Res".len();
        let mut items: Vec<_> = (0..530)
            .map(|n| json!({"label": format!("OtherType{n}")}))
            .collect();
        items.push(json!({
            "label": "unrelated display label",
            "filterText": "ResultAlias",
            "sortText": "1",
        }));
        items.push(json!({
            "label": "Result",
            "filterText": "Result",
            "sortText": "0",
            "textEdit": {
                "newText": "Result",
                "insert": {
                    "start": {"line": 0, "character": start},
                    "end": {"line": 0, "character": cursor},
                },
                "replace": {
                    "start": {"line": 0, "character": start},
                    "end": {"line": 0, "character": end},
                },
            },
        }));
        items.push(json!({"label": "Request", "sortText": "2"}));
        items.push(json!({"label": "REST", "sortText": "0"}));
        items.push(json!({"label": "Register", "sortText": "0"}));

        let displayed = completions(text, cursor, &json!({"items": items}));
        let labels: Vec<_> = displayed.iter().map(|item| item.label.as_str()).collect();
        assert!(labels.starts_with(&["Result", "unrelated display label", "REST", "Register"]));
        assert_eq!(
            displayed[0].edit,
            Edit {
                start,
                end,
                text: "Result".into()
            }
        );
    }
}
