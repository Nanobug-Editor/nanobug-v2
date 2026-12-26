//! Unified, bounded syntax-only execution for host views and plugin-supplied virtual documents.
use super::*;
use crate::view::{ViewCapability, ViewContext, ViewPolicy};
use crate::plugins::{
    package::Provider,
    session::{DocumentSyntax, PreviewSyntaxError},
};
use nanobug_plugin_sdk::{
    Output,
    language::Highlight,
    syntax::{SyntaxRequest, SyntaxResponse, SyntaxStatus},
};

mod cache;
pub(super) mod large;
mod markdown;

/// A document and its fenced snippets share the same provider snapshot and work budget.
#[derive(Clone, Copy)]
struct HighlightContext<'a> {
    store: &'a InstallStore,
    providers: &'a [ProviderInput],
    reply: &'a Answer,
    deadline: Instant,
}

/// One bounded lane reuses compiled guests and content caches; parsers never attach an LSP.
#[derive(Default)]
pub(super) struct PreviewSyntax {
    worker: Option<Worker>,
    parser: Syntax,
    cache: cache::Cache,
    /// Unique parser identity across all parent requests and their embedded documents.
    opening: u64,
}

/// Immutable matching provider and configuration captured on the supervisor thread.
#[derive(Clone)]
struct ProviderInput {
    record: Arc<Installed>,
    module: String,
    wasm: String,
    settings: BTreeMap<String, serde_json::Value>,
    profile: Option<String>,
    fence_profiles: Option<markdown::FenceProfiles>,
    explicit: bool,
}

/// Completion adapters all share provider resolution, scheduling and result validation.
pub(super) enum Answer {
    Public(async_channel::Sender<SyntaxResponse>, ViewContext),
    Preview(
        async_channel::Sender<Result<Option<DocumentSyntax>, PreviewSyntaxError>>,
        PathBuf,
    ),
    Service(mpsc::Sender<ResultEvent>, Key, u64, u32),
    Awaited(mpsc::Sender<ResultEvent>, language::Pending),
    Editor(mpsc::Sender<ResultEvent>, builtin_syntax::Stamp),
}
impl Answer {
    fn policy(&self) -> ViewPolicy {
        ViewPolicy(match self {
            Self::Public(_, context) => *context,
            Self::Preview(..) => ViewContext::Preview,
            Self::Editor(..) => ViewContext::Editor,
            Self::Service(..) | Self::Awaited(..) => ViewContext::Embedded,
        })
    }

    fn is_closed(&self) -> bool {
        match self {
            Self::Public(r, _) => r.is_closed(),
            Self::Preview(r, _) => r.is_closed(),
            _ => false,
        }
    }
    fn send(self, response: SyntaxResponse) {
        match self {
            Self::Editor(finish, stamp) => {
                let data = stamp.presentation(response);
                let _ = finish.send(ResultEvent::BuiltinSyntax(stamp, data));
            }
            Self::Service(finish, key, generation, token) => {
                let value = serde_json::to_value(response).map_err(|e| e.to_string());
                let _ = finish.send(ResultEvent::Service(
                    key,
                    generation,
                    ServiceResult { token, value },
                ));
            }
            Self::Awaited(finish, pending) => {
                let value = serde_json::to_value(response).map_err(|e| e.to_string());
                let _ = finish.send(ResultEvent::LanguageService(pending, value));
            }
            Self::Public(reply, _) => {
                let _ = reply.try_send(response);
            }
            Self::Preview(reply, path) => {
                let value = match response.status {
                    SyntaxStatus::Ready => Ok(Some(DocumentSyntax {
                        grammar: None,
                        path,
                        version: (response.opening, response.revision),
                        highlights: response.highlights,
                    })),
                    SyntaxStatus::Unavailable => Ok(None),
                    SyntaxStatus::Busy => Err(PreviewSyntaxError::Busy),
                    _ => {
                        Err(PreviewSyntaxError::Failed(response.message.unwrap_or_else(
                            || format!("Syntax: {:?}", response.status),
                        )))
                    }
                };
                let _ = reply.try_send(value);
            }
        }
    }
}

impl Engine {
    /// Compatibility entry; all native callers can migrate without changing provider semantics.
    pub(super) fn highlight_preview(
        &mut self,
        project: u64,
        document: DocumentSnapshot,
        reply: async_channel::Sender<Result<Option<DocumentSyntax>, PreviewSyntaxError>>,
    ) {
        let path = document.path.clone().unwrap_or_default();
        self.highlight_syntax(
            Some(project),
            SyntaxRequest {
                document,
                filetype: None,
            },
            Answer::Preview(reply, path),
        );
    }

    /// Resolve installed providers independent of activation rules and capture settings once.
    pub(super) fn highlight_syntax(
        &mut self,
        project: Option<u64>,
        request: SyntaxRequest,
        reply: Answer,
    ) {
        if !request.valid() {
            let mut response = SyntaxResponse::empty(&request.document, SyntaxStatus::TooLarge);
            response.message = Some("Syntax source exceeds its text or metadata budget".into());
            reply.send(response);
            return;
        }
        let mut providers = Vec::new();
        let policy = reply.policy();
        if self.enabled {
            for (namespace, record) in &self.records {
                if !record.enabled
                    || !record.grants.contains(&Permission::ReadDocument)
                    || self
                        .store
                        .compatibility()
                        .check(&record.release.manifest)
                        .is_err()
                {
                    continue;
                }
                for module in &record.release.manifest.modules {
                    let explicit = module.provides.contains(&Provider::Syntax);
                    if !(explicit || module.provides.contains(&Provider::Document))
                        || !policy.permits(ViewCapability::SyntaxHighlight, module.view.as_ref())
                        || (!markdown::matches(&request)
                            && !module.accepts_filetype(
                                request.document.path.as_deref(),
                                request.filetype.as_deref(),
                            ))
                    {
                        continue;
                    }
                    let Some(wasm) = &module.wasm else {
                        continue;
                    };
                    let family = self.profiles.families.get(&record.release.manifest.id);
                    let profile = family
                        .and_then(|family| {
                            family.select(project, request.document.path.as_deref()?, None)
                        })
                        .map(|(id, _)| id.to_owned());
                    let fence_profiles =
                        family
                            .filter(|_| markdown::matches(&request))
                            .map(|family| markdown::FenceProfiles {
                                definition: family.definition.clone(),
                                project: project
                                    .and_then(|id| family.project_preference(id))
                                    .map(str::to_owned),
                            });
                    providers.push(ProviderInput {
                        record: Arc::clone(record),
                        module: module.id.clone(),
                        wasm: wasm.clone(),
                        settings: self.config.settings(
                            project.unwrap_or(0),
                            namespace,
                            &record.release.manifest,
                        ),
                        profile,
                        fence_profiles,
                        explicit,
                    });
                }
            }
        }
        // Explicit syntax providers precede legacy Document providers; namespace/module order breaks ties.
        providers.sort_by_key(|p| !p.explicit);
        let id = self.next();
        let preview = Arc::clone(&self.preview_syntax);
        let store = self.store.clone();
        // Own the reply in a cell so queue rejection can return Busy without an unbounded relay thread.
        let job = Arc::new(Mutex::new(Some((request, reply))));
        let queued = Arc::clone(&job);
        let registry = crate::syntax::registry::current();
        if !self.preview_syntax_io.submit(move || {
            crate::syntax::registry::bind(registry);
            let (request, reply) = queued.lock().unwrap().take().expect("syntax job");
            if reply.is_closed() {
                return;
            }
            let mut id = id;
            let response = preview.lock().unwrap().highlight(
                &mut id,
                HighlightContext {
                    store: &store,
                    providers: &providers,
                    reply: &reply,
                    deadline: Instant::now() + PREPARE_TIMEOUT,
                },
                request,
                true,
            );
            reply.send(response);
        }) {
            let (request, reply) = job.lock().unwrap().take().expect("rejected syntax job");
            reply.send(SyntaxResponse::empty(&request.document, SyntaxStatus::Busy));
        }
    }
}

impl PreviewSyntax {
    pub(super) fn with_parser(parser: Syntax) -> Self {
        Self {
            parser,
            ..Default::default()
        }
    }
    /// Cache theme-independent spans by source and provider configuration, never caller version IDs.
    /// Parent and child requests share a protocol counter. Only the parent expands fences.
    fn highlight(
        &mut self,
        id: &mut u64,
        context: HighlightContext<'_>,
        request: SyntaxRequest,
        embedded: bool,
    ) -> SyntaxResponse {
        let HighlightContext {
            store,
            providers,
            reply,
            ..
        } = context;
        // The compatibility API retains its installed-provider-only contract.
        let include_builtins = !matches!(reply, Answer::Preview(..));
        let key = cache::key(
            self.parser.digests(),
            &request,
            providers,
            include_builtins,
            embedded,
        );
        if let Some(mut response) = self.cache.get(store.root(), &key) {
            response.opening = request.document.opening;
            response.revision = request.document.revision;
            if response.highlights.iter().all(|s| {
                s.range.start < s.range.end
                    && request.document.text.is_char_boundary(s.range.start)
                    && request.document.text.is_char_boundary(s.range.end)
            }) && response
                .highlights
                .windows(2)
                .all(|pair| pair[0].range.end <= pair[1].range.start)
            {
                return response;
            }
        }
        let mut response = SyntaxResponse::empty(&request.document, SyntaxStatus::Unavailable);
        let mut failure = None;
        // Parser identities are host-generated, so untrusted caller IDs cannot alias cached parse trees.
        let mut document = request.document.clone();
        self.opening = self.opening.wrapping_add(1);
        document.opening = self.opening;
        document.revision = 0;
        for provider in providers.iter().filter(|provider| {
            provider
                .record
                .release
                .manifest
                .modules
                .iter()
                .any(|module| {
                    module.id == provider.module
                        && module.accepts_filetype(
                            request.document.path.as_deref(),
                            request.filetype.as_deref(),
                        )
                })
        }) {
            if reply.is_closed() {
                return response;
            }
            let name = format!(
                "{}:{}",
                provider.record.release.manifest.identity().namespace(),
                provider.module
            );
            let mut parser = std::mem::take(&mut self.parser);
            let mut selected = provider.clone();
            if !embedded && let Some(profiles) = &provider.fence_profiles {
                selected.profile = profiles.select(document.path.as_deref());
            }
            let result = self.provider(
                id,
                context,
                &mut parser,
                selected,
                &document,
                request.filetype.clone(),
            );
            self.parser = parser;
            if self.close(id).is_err()
                || self
                    .worker
                    .as_ref()
                    .is_some_and(|w| w.private_bytes().is_some_and(|n| n > RUNTIME_PRIVATE_LIMIT))
            {
                self.worker.take();
            }
            match result {
                Ok(Some((spans, truncated))) => {
                    response.status = SyntaxStatus::Ready;
                    response.provider = Some(name);
                    response.highlights = spans;
                    response.truncated = truncated;
                    break;
                }
                Ok(None) => {}
                Err(error) => failure = Some(format!("{error:#}")),
            }
        }
        let contributed = self
            .parser
            .contributed(document.path.as_deref(), request.filetype.as_deref());
        if (include_builtins || contributed.is_some())
            && response.status != SyntaxStatus::Ready
            && !reply.is_closed()
        {
            if markdown::matches(&request) {
                response.highlights = crate::syntax::markdown::parse(&document.text).spans;
                response.provider = Some("builtin:markdown".into());
                response.status = SyntaxStatus::Ready;
                if embedded && self.markdown_fences(id, context, &request, &mut response) {
                    failure = Some("Some fenced code could not be highlighted".into());
                }
            } else if let Some(grammar) = contributed.clone().or_else(|| {
                crate::plugins::session::builtin_syntax_grammar(
                    document.path.as_deref(),
                    request.filetype.as_deref(),
                )
                .map(str::to_owned)
            }) {
                match self
                    .parser
                    .parse(
                        *id,
                        grammar.clone(),
                        document.clone(),
                        Some(nanobug_plugin_sdk::language::HIGHLIGHT_QUERY_PREFIX.into()),
                    )
                    .and_then(|value| {
                        Ok(serde_json::from_value::<
                            nanobug_plugin_sdk::language::SyntaxQuery,
                        >(value)?)
                    }) {
                    Ok(query) => {
                        response.truncated = !query.complete;
                        response.highlights =
                            nanobug_plugin_sdk::language::DocumentFeatures::from_captures(
                                &document.text,
                                query.captures,
                            )
                            .highlights;
                        response.status = SyntaxStatus::Ready;
                        response.provider = Some(if contributed.is_some() {
                            format!("parser:{grammar}")
                        } else {
                            format!("builtin:{grammar}")
                        });
                    }
                    Err(error) => failure = Some(format!("{error:#}")),
                }
            }
        }
        if response.status == SyntaxStatus::Ready {
            response.truncated |=
                response.highlights.len() > nanobug_plugin_sdk::syntax::MAX_HIGHLIGHTS;
            response
                .highlights
                .truncate(nanobug_plugin_sdk::syntax::MAX_HIGHLIGHTS);
            response.highlights.retain(|s| {
                s.range.start < s.range.end
                    && document.text.is_char_boundary(s.range.start)
                    && document.text.is_char_boundary(s.range.end)
            });
            response.highlights = Highlight::flatten(response.highlights);
            if failure.is_none() {
                self.cache.put(store.root(), key, &response);
            }
        } else if let Some(error) = failure {
            response.status = SyntaxStatus::Failed;
            response.message = Some(error);
        }
        response
    }
    /// A guest may await only parsing/querying its captured snapshot, at most eight times.
    fn provider(
        &mut self,
        id: &mut u64,
        context: HighlightContext<'_>,
        syntax: &mut Syntax,
        provider: ProviderInput,
        document: &DocumentSnapshot,
        filetype: Option<String>,
    ) -> anyhow::Result<Option<(Vec<Highlight>, bool)>> {
        let HighlightContext {
            store,
            reply,
            deadline,
            ..
        } = context;
        let wasm = store.verified_asset(&provider.record.release, &provider.wasm)?;
        if self.worker.is_none() {
            self.worker = Some(Worker::start(
                "wasm",
                Some(&store.root().join("wasmtime-cache.toml")),
            )?);
        }
        let worker = self.worker.as_ref().expect("preview worker started");
        let instance = Instance {
            project: 0,
            module: provider.module,
        };
        let mut input = Input {
            ui: None,
            syntax_highlighting: true,
            event: PluginEvent::Open,
            document: Some(document.clone()),
            document_filetype: filetype,
            document_profile: provider.profile,
            settings: provider.settings,
            draft: String::new(),
            viewport: None,
            canvas_sync: None,
            ui_state_enabled: false,
            ui_state: None,
            file_changes_contract: None,
            native_panel_contract: None,
            open_documents: Vec::new(),
        };
        *id = id.wrapping_add(1);
        let mut output = call(
            worker,
            *id,
            Request::Open {
                id: *id,
                compatibility: provider.record.release.worker_compatibility(),
                instance: instance.clone(),
                wasm,
                input: Box::new(input.clone()),
                interactive: false,
            },
            deadline,
        )?;
        let mut changed = false;
        let mut truncated = false;
        for _ in 0..8 {
            anyhow::ensure!(!reply.is_closed(), "Preview request was cancelled");
            if output.await_service {
                anyhow::ensure!(
                    output.services.len() == 1,
                    "Preview requires one syntax service at a time"
                );
                let service = output.services.remove(0);
                let (language, query) = match service.operation {
                    Service::ParseDocument { language } => (language, None),
                    Service::QuerySyntax { language, query } => (language, Some(query)),
                    _ => anyhow::bail!("Preview permits only syntax parsing and queries"),
                };
                anyhow::ensure!(
                    Instant::now() < deadline,
                    "Preview syntax request timed out"
                );
                *id = id.wrapping_add(1);
                let value = syntax
                    .parse(*id, language, document.clone(), query)
                    .map_err(|error| format!("{error:#}"));
                truncated |= value
                    .as_ref()
                    .ok()
                    .and_then(|v| v.get("complete"))
                    .and_then(serde_json::Value::as_bool)
                    == Some(false);
                input.event = PluginEvent::ServiceResult {
                    result: ServiceResult {
                        token: service.token,
                        value,
                    },
                };
            } else if let Some(features) = output.document_features {
                return Ok(Some((features.highlights, truncated)));
            } else if !changed {
                // Some existing providers reserve Open for initialization and color on change.
                changed = true;
                input.event = PluginEvent::DocumentChanged;
            } else {
                return Ok(None);
            }
            *id = id.wrapping_add(1);
            output = call(
                worker,
                *id,
                Request::Call {
                    id: *id,
                    instance: instance.clone(),
                    input: Box::new(input.clone()),
                    interactive: false,
                },
                deadline,
            )?;
        }
        anyhow::bail!("Preview syntax continuation limit exceeded")
    }

    /// Discard the transient instance while leaving the worker's compiled-module cache reusable.
    fn close(&mut self, id: &mut u64) -> anyhow::Result<()> {
        let Some(worker) = &self.worker else {
            return Ok(());
        };
        *id = id.wrapping_add(1);
        worker.post(Request::Close {
            id: *id,
            project: 0,
        })?;
        match worker.wait(Duration::from_secs(2))? {
            Reply::Closed {
                id: actual,
                project: 0,
            } if actual == *id => Ok(()),
            _ => anyhow::bail!("Preview syntax worker stopped"),
        }
    }
}

/// Match one isolated reply, rejecting unexpected requests instead of dispatching host services.
fn call(worker: &Worker, id: u64, request: Request, deadline: Instant) -> anyhow::Result<Output> {
    let timeout = deadline.saturating_duration_since(Instant::now());
    anyhow::ensure!(!timeout.is_zero(), "Preview syntax request timed out");
    worker.post(request)?;
    match worker.wait(timeout)? {
        Reply::Result {
            id: actual, output, ..
        } if actual == id => Ok(*output),
        Reply::Error {
            id: actual,
            message,
            ..
        } if actual == id => anyhow::bail!(message),
        _ => anyhow::bail!("Unexpected preview syntax reply"),
    }
}
