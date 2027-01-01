//! Request per-file native preview policies without tying inactive panes to editor focus.

use super::{Answer, Call, CallKind, Engine, Key, Runtime};
use crate::plugins::{
    package::Provider,
    session::{CallResult, FilePreviewPresentation, State},
};
use nanobug_plugin_sdk::{DocumentSnapshot, Output, Permission, PluginEvent};
use nanobug_plugin_wire::{Reply, Request};
use std::{
    collections::BTreeMap,
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};

/// In-flight and completed checks, scoped to both provider and document opening.
#[derive(Default)]
pub(super) struct Previews {
    checks: BTreeMap<(Key, u64), Check>,
}

/// One observed file version and the asynchronous result of its provider invocation.
struct Check {
    /// Revision that the provider received.
    revision: u64,
    /// Path that the host supplied, checked again after renames.
    path: PathBuf,
    /// Worker generation owning this result.
    generation: u64,
    /// Settings changes require a fresh policy even when file contents are unchanged.
    settings: [u64; 3],
    /// Pending reply; clearing it records a completed check, including no-preview results.
    response: Option<async_channel::Receiver<Result<CallResult, String>>>,
    /// Validated policy retained while the originating file and provider remain available.
    published: Option<Arc<FilePreviewPresentation>>,
}

impl Check {
    /// Collect a finished response for `opening`, discarding stale or invalid policies.
    fn collect(&mut self, opening: u64) {
        let Some(response) = &self.response else {
            return;
        };
        let result = match response.try_recv() {
            Err(async_channel::TryRecvError::Empty) => return,
            Ok(Ok(result)) => Some(result),
            _ => None,
        };
        self.response = None;
        let Some(result) = result.filter(|result| {
            result.generation == self.generation && result.version == Some((opening, self.revision))
        }) else {
            return;
        };
        let Some(preview) = result
            .output
            .file_preview
            .filter(|preview| preview.validate())
        else {
            return;
        };
        self.published = Some(Arc::new(FilePreviewPresentation {
            version: (opening, self.revision),
            path: self.path.clone(),
            generation: self.generation,
            preview,
        }));
    }
}

impl Engine {
    /// Synchronize policies for every open snapshot, including unfocused restored splits.
    pub(super) fn sync_file_previews(&mut self) {
        let mut previous = std::mem::take(&mut self.file_previews.checks);
        let mut published = BTreeMap::new();
        let mut providers = BTreeMap::new();
        let mut ready = Vec::new();
        for (key, module) in &self.lifecycle.wanted {
            if !module.provides.contains(&Provider::Preview)
                || self.view.modules.get(key) != Some(&State::Ready)
                || self.is_draining(key.instance.project)
                || !self.records.get(&key.namespace).is_some_and(|record| {
                    record.enabled && record.grants.contains(&Permission::ReadDocument)
                })
            {
                continue;
            }
            let Some(runtime) = self.lifecycle.runtimes.get(&key.namespace) else {
                continue;
            };
            if runtime.worker.is_none()
                || !runtime.instances.get(&key.instance).is_some_and(|live| {
                    live.opened && live.failure.is_none() && live.settings_error.is_none()
                })
            {
                continue;
            }
            let Some(project) = self.projects.get(&key.instance.project) else {
                continue;
            };
            let generation = runtime.generation;
            let Some(release) = self.releases.get(&key.namespace) else {
                continue;
            };
            let provider = self
                .view
                .preview_providers
                .get(key)
                .filter(|old| old.generation == generation && old.release.digest == release.digest)
                .cloned()
                .unwrap_or_else(|| {
                    Arc::new(crate::plugins::preview::SurfaceProvider {
                        module: key.instance.module.clone(),
                        generation,
                        store: self.store.clone(),
                        release: Arc::clone(release),
                    })
                });
            providers.insert(key.clone(), provider.clone());
            let settings = self.config.settings_revision(project.id);
            for document in project.document.iter().chain(&project.open_documents) {
                let Some(path) = document.path.as_ref() else {
                    continue;
                };
                if document.text.len() > super::MAX_DOC
                    || !module.accepts_document(Some(path))
                    || !provider.accepts_view(crate::view::ViewContext::Editor, path)
                {
                    continue;
                }
                let id = (key.clone(), document.opening);
                if self.file_previews.checks.contains_key(&id) {
                    continue;
                }
                let existing = previous.remove(&id).filter(|check| {
                    check.revision == document.revision
                        && check.path == *path
                        && check.generation == generation
                        && check.settings == settings
                });
                if let Some(mut check) = existing {
                    check.collect(document.opening);
                    if let Some(policy) = &check.published {
                        published.insert(id.clone(), Arc::clone(policy));
                    }
                    self.file_previews.checks.insert(id, check);
                } else {
                    ready.push((key.clone(), Arc::clone(document), generation, settings));
                }
            }
        }
        self.changed |= published.len() != self.view.file_previews.len()
            || published.iter().any(|(id, policy)| {
                self.view
                    .file_previews
                    .get(id)
                    .is_none_or(|old| !Arc::ptr_eq(old, policy))
            });
        self.changed |= providers.len() != self.view.preview_providers.len()
            || providers.iter().any(|(id, p)| {
                self.view
                    .preview_providers
                    .get(id)
                    .is_none_or(|old| !Arc::ptr_eq(old, p))
            });
        self.view.preview_providers = providers;
        self.view.file_previews = published;
        for (key, document, generation, settings) in ready {
            let (reply, response) = async_channel::bounded(1);
            if self.invoke_file_preview(key.clone(), Arc::clone(&document), reply) {
                self.file_previews.checks.insert(
                    (key, document.opening),
                    Check {
                        revision: document.revision,
                        path: document.path.clone().expect("preview file path"),
                        generation,
                        settings,
                        response: Some(response),
                        published: None,
                    },
                );
            }
        }
    }

    /// Send `document` to its `key` provider and return whether `reply` was queued.
    fn invoke_file_preview(
        &mut self,
        key: Key,
        document: Arc<DocumentSnapshot>,
        reply: Answer,
    ) -> bool {
        let Some(input) =
            self.input_with_document(&key, PluginEvent::Preview, false, Some(&document))
        else {
            return false;
        };
        let id = self.next();
        let Some(runtime) = self.lifecycle.runtimes.get_mut(&key.namespace) else {
            return false;
        };
        // Keep ordinary user commands responsive and send one preview per module at a time.
        if runtime.calls.len() >= super::MAX_RUNTIME_CALLS
            || runtime
                .calls
                .values()
                .any(|call| call.instance == key.instance)
            || self.installation.busy(&key.namespace)
        {
            return false;
        }
        let Some(worker) = &runtime.worker else {
            return false;
        };
        if worker
            .post(Request::Call {
                id,
                instance: key.instance.clone(),
                input: Box::new(input),
                interactive: false,
            })
            .is_err()
        {
            return false;
        }
        runtime.calls.insert(
            id,
            Call {
                command: None,
                ui_session: None,
                instance: key.instance,
                version: Some((document.opening, document.revision)),
                profile_generation: None,
                documents: Vec::new(),
                format_path: None,
                format_document: None,
                deadline: Instant::now() + Duration::from_secs(5),
                started: Instant::now(),
                kind: CallKind::Preview,
                syntax_reply: false,
                reply: Some(reply),
                credential_read: None,
            },
        );
        true
    }

    /// Return only preview metadata from a background `call`; discard all guest side effects.
    pub(super) fn file_preview_reply(&mut self, runtime: &Runtime, call: Call, response: Reply) {
        let Some(reply) = call.reply else { return };
        let result = if Instant::now() > call.deadline {
            Err("File preview request timed out".into())
        } else if let Reply::Result { output, .. } = response {
            Ok(CallResult {
                panel: None,
                generation: runtime.generation,
                version: call.version,
                output: Output {
                    file_preview: output.file_preview,
                    ..Output::default()
                },
            })
        } else {
            Err("File preview provider failed".into())
        };
        let _ = reply.try_send(result);
    }
}
