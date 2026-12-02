//! Syntax-only guest execution for transient panes, outside project document and LSP state.

use super::*;
use crate::plugins::{
    package::Provider,
    session::{DocumentSyntax, PreviewSyntaxError},
};
use nanobug_plugin_sdk::{Output, language::Highlight, sql};

/// One serial worker reuses compiled modules while every snapshot gets a fresh guest instance.
#[derive(Default)]
pub(super) struct PreviewSyntax {
    worker: Option<Worker>,
}

/// Immutable authorization and input captured before the background request is queued.
struct ProviderInput {
    record: Arc<Installed>,
    module: String,
    wasm: String,
    settings: BTreeMap<String, serde_json::Value>,
    dialect: Option<String>,
}

type Answer = async_channel::Sender<Result<Option<DocumentSyntax>, PreviewSyntaxError>>;

impl Engine {
    /// Select installed document providers without activating rules or project language servers.
    pub(super) fn highlight_preview(
        &mut self,
        project: u64,
        document: DocumentSnapshot,
        reply: Answer,
    ) {
        if !self.enabled || !self.projects.contains_key(&project) || document.path.is_none() {
            let _ = reply.try_send(Ok(None));
            return;
        }
        if document.text.len() > MAX_DOC {
            let _ = reply.try_send(Err(PreviewSyntaxError::Failed(
                "Preview exceeds the document size limit".into(),
            )));
            return;
        }
        let mut providers = Vec::new();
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
                if !module.provides.contains(&Provider::Document)
                    || !module.accepts_document(document.path.as_deref())
                {
                    continue;
                }
                let Some(wasm) = module.wasm.as_ref() else {
                    continue;
                };
                let dialect = (record.release.manifest.id == sql::PACKAGE_ID).then(|| {
                    document
                        .path
                        .as_ref()
                        .and_then(|path| path.extension())
                        .and_then(|extension| extension.to_str())
                        .and_then(sql::dedicated)
                        .map(|dialect| dialect.id)
                        .or_else(|| self.sql_dialects.project_preference(project))
                        .unwrap_or(sql::GENERIC)
                        .to_owned()
                });
                providers.push(ProviderInput {
                    record: Arc::clone(record),
                    module: module.id.clone(),
                    wasm: wasm.clone(),
                    settings: self
                        .config
                        .settings(project, namespace, &record.release.manifest),
                    dialect,
                });
            }
        }
        if providers.is_empty() {
            let _ = reply.try_send(Ok(None));
            return;
        }
        let id = self.next();
        let syntax = Arc::clone(&self.syntax);
        let preview = Arc::clone(&self.preview_syntax);
        let store = self.store.clone();
        let busy = reply.clone();
        if !self.preview_syntax_io.submit(move || {
            if reply.is_closed() {
                return;
            }
            let result = preview
                .lock()
                .unwrap()
                .highlight(id, &store, &syntax, providers, document, &reply)
                .map_err(|error| PreviewSyntaxError::Failed(format!("{error:#}")));
            let _ = reply.try_send(result);
        }) {
            let _ = busy.try_send(Err(PreviewSyntaxError::Busy));
        }
    }
}

impl PreviewSyntax {
    /// Run only the provider's presentation exchange; other output never reaches the session.
    fn highlight(
        &mut self,
        mut id: u64,
        store: &InstallStore,
        syntax: &Mutex<Syntax>,
        providers: Vec<ProviderInput>,
        document: DocumentSnapshot,
        reply: &Answer,
    ) -> anyhow::Result<Option<DocumentSyntax>> {
        let deadline = Instant::now() + PREPARE_TIMEOUT;
        let mut failure = None;
        for provider in providers {
            anyhow::ensure!(!reply.is_closed(), "Preview request was cancelled");
            anyhow::ensure!(
                Instant::now() < deadline,
                "Preview syntax request timed out"
            );
            let result =
                self.provider(&mut id, store, syntax, provider, &document, deadline, reply);
            // Close also clears the runtime's document cache; never retain one pane's bytes in
            // another guest instance. A broken or late pipe is discarded before the next job.
            if self.close(&mut id).is_err()
                || self.worker.as_ref().is_some_and(|worker| {
                    worker
                        .private_bytes()
                        .is_some_and(|bytes| bytes > RUNTIME_PRIVATE_LIMIT)
                })
            {
                self.worker.take();
            }
            match result {
                Ok(Some(mut highlights)) => {
                    language::validate_highlights(&mut highlights, &document.text);
                    return Ok(Some(DocumentSyntax {
                        grammar: None,
                        version: (document.opening, document.revision),
                        path: document.path.clone().expect("preview path was checked"),
                        highlights,
                    }));
                }
                Ok(None) => {}
                Err(error) => failure = Some(error),
            }
        }
        match failure {
            Some(error) => Err(error),
            None => Ok(None),
        }
    }

    /// A guest may await only parsing/querying its captured snapshot, at most eight times.
    fn provider(
        &mut self,
        id: &mut u64,
        store: &InstallStore,
        syntax: &Mutex<Syntax>,
        provider: ProviderInput,
        document: &DocumentSnapshot,
        deadline: Instant,
        reply: &Answer,
    ) -> anyhow::Result<Option<Vec<Highlight>>> {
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
            event: PluginEvent::Open,
            document: Some(document.clone()),
            document_filetype: None,
            document_sql_dialect: provider.dialect,
            settings: provider.settings,
            draft: String::new(),
            viewport: None,
            canvas_sync: None,
            open_documents: Vec::new(),
        };
        *id = id.wrapping_add(1);
        let mut output = call(
            worker,
            *id,
            Request::Open {
                id: *id,
                instance: instance.clone(),
                wasm,
                input: Box::new(input.clone()),
                interactive: false,
            },
            deadline,
        )?;
        let mut changed = false;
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
                    .lock()
                    .unwrap()
                    .parse(*id, language, document.clone(), query)
                    .map_err(|error| format!("{error:#}"));
                input.event = PluginEvent::ServiceResult {
                    result: ServiceResult {
                        token: service.token,
                        value,
                    },
                };
            } else if let Some(features) = output.document_features {
                return Ok(Some(features.highlights));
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
