//! Instance-owned disk subscriptions; neither guests nor language adapters own OS watchers.

use super::*;
use nanobug_plugin_sdk::files;

/// Generation and replacement revision fence late observations across restart and unsubscribe.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileSubscriptions {
    pub generation: u64,
    pub revision: u64,
    pub root: PathBuf,
    pub watches: Vec<files::Watch>,
    /// Only the host's implicit file decoration watch is present.
    pub status_only: bool,
}

/// A language process publishes only patterns it successfully registered with the client.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LanguageFileSubscriptions {
    pub server: u64,
    pub revision: u64,
    pub patterns: Vec<crate::filesystem::changes::PatternInterest>,
}

impl Engine {
    /// Only an opted-in installation with its preexisting read grant sees this event variant.
    pub(super) fn file_changes_enabled(&self, key: &Key) -> bool {
        self.records.get(&key.namespace).is_some_and(|record| {
            record.grants.contains(&Permission::ReadProject)
                && record
                    .release
                    .manifest
                    .experiments
                    .get("file_changes")
                    .map(String::as_str)
                    == Some(files::CONTRACT)
        })
    }

    /// Publish live ownership, including revocation and completed runtime teardown.
    pub(super) fn publish_file_subscriptions(&mut self) {
        let watches: BTreeMap<_, _> = self
            .lifecycle
            .runtimes
            .iter()
            .flat_map(|(namespace, runtime)| {
                runtime
                    .instances
                    .iter()
                    .filter_map(move |(instance, live)| {
                        let key = Key {
                            namespace: namespace.clone(),
                            instance: instance.clone(),
                        };
                        (live.opened && live.failure.is_none()).then_some((
                            key,
                            runtime.generation,
                            live.file_revision,
                            live.file_watches.clone(),
                        ))
                    })
            })
            .filter_map(|(key, generation, revision, mut watches)| {
                if !self.lifecycle.wanted.contains_key(&key) || !self.file_changes_enabled(&key) {
                    return None;
                }
                let root = self.projects.get(&key.instance.project)?.root.clone();
                let status_only = watches.is_empty();
                // A status provider can update editor tabs before any panel opens.
                // Keep its watch out of live.file_watches: only a guest subscription
                // may deliver events to the WASM instance.
                if let Some(record) = self.records.get(&key.namespace)
                    && let Some(provider) = &record.release.manifest.file_status
                    && provider.module == key.instance.module
                    && record.enabled
                    && record.grants.contains(&Permission::RunTool)
                    && self.trust.decision(&root) == Some(true)
                    && !watches.contains(&provider.watch)
                {
                    watches.push(provider.watch.clone());
                }
                if watches.is_empty() {
                    return None;
                }
                Some((
                    key,
                    FileSubscriptions {
                        generation,
                        revision,
                        root,
                        watches,
                        status_only,
                    },
                ))
            })
            .collect();
        if self.view.file_subscriptions != watches {
            self.view.file_subscriptions = watches;
            self.changed = true;
        }
        let language: BTreeMap<_, _> = self
            .analyzers
            .iter()
            .filter_map(|(key, binding)| {
                binding
                    .file_subscriptions()
                    .map(|watches| (key.clone(), watches))
            })
            .collect();
        if self.view.language_file_subscriptions != language {
            self.view.language_file_subscriptions = language;
            self.changed = true;
        }
    }

    /// A busy guest accumulates at most one bounded invalidation; transport loss requests repair.
    pub(super) fn receive_file_changes(
        &mut self,
        key: Key,
        generation: u64,
        revision: u64,
        root: PathBuf,
        mut batch: files::Batch,
    ) {
        if !self.file_changes_enabled(&key) || !self.lifecycle.wanted.contains_key(&key) {
            return;
        }
        if self
            .projects
            .get(&key.instance.project)
            .is_none_or(|project| project.root != root)
        {
            return;
        }
        let Some(runtime) = self
            .lifecycle
            .runtimes
            .get_mut(&key.namespace)
            .filter(|runtime| runtime.generation == generation)
        else {
            return;
        };
        let Some(live) = runtime
            .instances
            .get_mut(&key.instance)
            .filter(|live| live.file_revision == revision && live.opened && live.failure.is_none())
        else {
            return;
        };
        // Portable installs can live inside the project. A status query writes its
        // own tool receipt and must not schedule itself again through that write.
        if let Some(job) = self.file_status_jobs.get_mut(&key)
            && let Some(provider) = self
                .records
                .get(&key.namespace)
                .and_then(|record| record.release.manifest.file_status.as_ref())
        {
            use crate::filesystem::normalized_path;
            let receipts = normalized_path(self.store.state_root()).join("operations");
            if let Ok(relative) = receipts.strip_prefix(normalized_path(&root)) {
                batch
                    .changes
                    .retain(|change| !change.path.starts_with(relative));
            }
            if batch.rescan
                || batch
                    .changes
                    .iter()
                    .any(|change| provider.watch.matches(change))
            {
                job.invalidate();
            }
        }
        if live.file_watches.is_empty() {
            return;
        }
        batch
            .changes
            .retain(|change| live.file_watches.iter().any(|watch| watch.matches(change)));
        if !batch.rescan && batch.changes.is_empty() {
            return;
        }
        live.file_pending
            .get_or_insert_with(files::Batch::default)
            .merge(&batch);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nanobug_plugin_sdk::Instance;

    #[test]
    fn file_subscription_authority_lifecycle_and_scopes_reject_stale_delivery() -> anyhow::Result<()>
    {
        let temp = tempfile::tempdir()?;
        let mut engine = Engine::new(InstallStore::new(temp.path().join("plugins")), true);
        let mut record: Installed = serde_json::from_value(serde_json::json!({
            "release":{"manifest":{"name":"Watcher","id":"watcher","version":"0.1.0","engines":{"nanobug":"*"},
                "experiments":{"file_changes":files::CONTRACT},"modules":[{"id":"watch","wasm":"watch.wasm","interactive":true}]},"digest":"","files":{},"source":"test"},
            "grants":["read_project"],"previous":null,"enabled":true
        }))?;
        let key = Key {
            namespace: record.release.manifest.identity().namespace(),
            instance: Instance {
                project: 1,
                module: "watch".into(),
            },
        };
        let module = record.release.manifest.modules[0].clone();
        let root = temp.path().join("project");
        engine.projects.insert(
            1,
            Project {
                id: 1,
                root: root.clone(),
                document: None,
                open_documents: vec![],
            },
        );
        engine.lifecycle.wanted.insert(key.clone(), module.clone());
        engine
            .records
            .insert(key.namespace.clone(), Arc::new(record.clone()));
        let watches = vec![files::Watch {
            path: "target".into(),
            recursive: true,
            kinds: vec![files::Kind::Changed],
            exclude: vec![],
        }];
        engine.lifecycle.runtimes.insert(
            key.namespace.clone(),
            Runtime {
                generation: 7,
                instances: BTreeMap::from([(
                    key.instance.clone(),
                    Live {
                        module,
                        opened: true,
                        last: None,
                        refresh: None,
                        force_document_refresh: false,
                        document_base: None,
                        pending_document: None,
                        failure: None,
                        settings_error: None,
                        credential_seen: BTreeMap::new(),
                        startup_frame: None,
                        opened_panel_file: None,
                        retry_settings: false,
                        settings_retry: None,
                        open_job: false,
                        file_watches: watches.clone(),
                        file_revision: 3,
                        file_reply: 0,
                        file_pending: None,
                    },
                )]),
                ..Default::default()
            },
        );
        engine.publish_file_subscriptions();
        assert_eq!(engine.view.file_subscriptions.len(), 1);
        assert!(!engine.view.file_subscriptions[&key].status_only);
        let send = |engine: &mut Engine, generation, revision, root: PathBuf| {
            engine.receive_file_changes(
                key.clone(),
                generation,
                revision,
                root,
                files::Batch {
                    sequence: 1,
                    rescan: false,
                    changes: vec![
                        files::Change {
                            path: "target/generated.rs".into(),
                            kind: files::Kind::Changed,
                        },
                        files::Change {
                            path: "elsewhere.rs".into(),
                            kind: files::Kind::Changed,
                        },
                    ],
                },
            )
        };
        send(&mut engine, 6, 3, root.clone());
        send(&mut engine, 7, 2, root.clone());
        send(&mut engine, 7, 3, temp.path().into());
        assert!(
            engine.lifecycle.runtimes[&key.namespace].instances[&key.instance]
                .file_pending
                .is_none()
        );
        send(&mut engine, 7, 3, root.clone());
        assert_eq!(
            engine.lifecycle.runtimes[&key.namespace].instances[&key.instance]
                .file_pending
                .as_ref()
                .unwrap()
                .changes
                .len(),
            1
        );
        let live = engine
            .lifecycle
            .runtimes
            .get_mut(&key.namespace)
            .unwrap()
            .instances
            .get_mut(&key.instance)
            .unwrap();
        live.file_watches.clear();
        live.file_revision += 1;
        live.file_pending = None;
        send(&mut engine, 7, 3, root.clone());
        assert!(
            engine.lifecycle.runtimes[&key.namespace].instances[&key.instance]
                .file_pending
                .is_none()
        );
        engine.publish_file_subscriptions();
        assert!(engine.view.file_subscriptions.is_empty());
        // A declared provider needs trust, and can observe disk changes without
        // dispatching a guest event while the panel has no subscriptions.
        std::fs::create_dir_all(&root)?;
        record.release.manifest.file_status = Some(files::StatusProvider {
            module: key.instance.module.clone(),
            watch: watches[0].clone(),
            tool: "status".into(),
            path_setting: None,
        });
        record.grants.insert(Permission::RunTool);
        engine
            .records
            .insert(key.namespace.clone(), Arc::new(record.clone()));
        engine.publish_file_subscriptions();
        assert!(engine.view.file_subscriptions.is_empty());
        engine.trust.set(&root, true)?;
        engine.publish_file_subscriptions();
        assert_eq!(engine.view.file_subscriptions[&key].watches, watches);
        engine.sync_file_status();
        assert!(engine.file_status_jobs.contains_key(&key));
        send(&mut engine, 7, 4, root.clone());
        assert!(
            engine.lifecycle.runtimes[&key.namespace].instances[&key.instance]
                .file_pending
                .is_none()
        );
        engine.trust.set(&root, false)?;
        engine.publish_file_subscriptions();
        engine.sync_file_status();
        assert!(engine.view.file_subscriptions.is_empty());
        assert!(!engine.file_status_jobs.contains_key(&key));
        record.grants.clear();
        engine
            .records
            .insert(key.namespace.clone(), Arc::new(record.clone()));
        assert!(!engine.file_changes_enabled(&key));
        record.grants.insert(Permission::ReadProject);
        record.release.manifest.experiments.clear();
        engine
            .records
            .insert(key.namespace.clone(), Arc::new(record));
        assert!(!engine.file_changes_enabled(&key));
        engine.projects.clear();
        send(&mut engine, 7, 4, root);
        assert!(
            engine.lifecycle.runtimes[&key.namespace].instances[&key.instance]
                .file_pending
                .is_none()
        );
        Ok(())
    }
}
