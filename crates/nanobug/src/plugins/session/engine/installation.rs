//! Plugin supervisor installation.

use super::*;
mod management;
pub(super) enum Change {
    Install(Box<Prepared>),
    Development(Box<Prepared>, developer::Candidate),
    Remove(String),
}

impl Change {
    pub(super) fn namespace(&self) -> String {
        match self {
            Self::Install(package) | Self::Development(package, _) => {
                package.release.manifest.identity().namespace()
            }
            Self::Remove(key) => key.clone(),
        }
    }

    /// Bind the paths displayed in this review to the exact staged package.
    pub(super) fn approve_rule_paths(&mut self, paths: BTreeSet<String>) {
        match self {
            Self::Install(package) | Self::Development(package, _) => {
                package.reviewed_rule_paths = paths;
            }
            Self::Remove(_) => unreachable!("no permission review for removal"),
        }
    }
}

/// The pending change owns the exact staged package and the external paths shown with it.
pub(super) struct PackageReview {
    pub(super) token: u64,
    pub(super) change: Change,
    pub(super) rule_paths: BTreeSet<String>,
}

/// One explicit caller owns its pending paths, current archive and ordered final receipt.
struct DirectBatch {
    /// Archives not yet handed to the package verifier.
    pending: VecDeque<PathBuf>,
    /// Archive occupying the ordinary inspection or commit slots.
    current: Option<PathBuf>,
    /// Completed outcomes retained until every archive has been attempted.
    results: Vec<ZipInstallResult>,
    /// Receives the complete batch without sharing UI review state.
    reply: async_channel::Sender<Vec<ZipInstallResult>>,
}

/// State retained by the installation workflow across supervisor ticks.
#[derive(Default)]
pub(super) struct Installations {
    /// Installed candidates that remain eligible for startup rollback.
    pub(super) ready_candidates: BTreeSet<String>,
    /// Reviewed change waiting for active plugin operations to finish.
    pub(super) pending_change: Option<Change>,
    /// Namespace whose filesystem installation is currently being committed.
    pub(super) mutating: Option<String>,
    /// Exact staged package and paths awaiting the user decision.
    pub(super) review: Option<PackageReview>,
    /// Token of the archive inspection whose result is still current.
    pub(super) inspecting: Option<u64>,
    /// Explicit direct requests queued in arrival order, independent of the local picker.
    direct: VecDeque<DirectBatch>,
    replies: Vec<management::Receipt>,
    waiting: Option<management::Pending>,
    /// The manually requested build, owned by the same review and installation receipt.
    pub(super) building: Option<Arc<AtomicBool>>,
}

impl Engine {
    pub(super) fn begin_installation(&mut self) {
        self.view.installation_id = self.next();
        self.view.installing = true;
    }

    /// Queue approved `paths` for `reply`, or report an occupied interactive installer explicitly.
    pub(super) fn install_zips(
        &mut self,
        paths: Vec<PathBuf>,
        reply: async_channel::Sender<Vec<ZipInstallResult>>,
    ) {
        let rejection = if paths.is_empty() || paths.len() > super::super::MAX_INSTALL_ZIPS {
            Some(crate::i18n::text("plugin_feedback.zip_count"))
        } else if self.installation.direct.len() >= 16 {
            Some(crate::i18n::text("plugin_feedback.zip_queue_full"))
        } else if !self.installation.direct_active()
            && (self.installation.occupied()
                || self.development.developer_job.is_some()
                || self.development.developer_ready.is_some()
                || self.development.developer_install.is_some())
        {
            Some(crate::i18n::text("plugin_feedback.installer_finish_first"))
        } else {
            None
        };
        if let Some(message) = rejection {
            let results = paths
                .into_iter()
                .map(|path| ZipInstallResult {
                    path,
                    result: Err(message.into()),
                })
                .collect();
            let _ = reply.try_send(results);
            return;
        }
        self.installation.direct.push_back(DirectBatch {
            pending: paths.into(),
            current: None,
            results: Vec::new(),
            reply,
        });
        self.view.installing = true;
        self.message(crate::i18n::text("plugin_feedback.zip_queued"));
    }

    /// Start only the next archive, using the same verifier and commit slots as a reviewed ZIP.
    fn advance_direct_install(&mut self) {
        if self.installation.occupied() {
            return;
        }
        let Some(batch) = self.installation.direct.front_mut() else {
            return;
        };
        if batch.current.is_some() {
            return;
        }
        let Some(path) = batch.pending.pop_front() else {
            return;
        };
        batch.current = Some(path.clone());
        if !self.start_inspection(path, None, false) {
            self.finish_direct_install(Err(
                crate::i18n::text("plugin_feedback.installer_busy").into()
            ));
        }
    }

    /// Complete the current archive exactly once, publishing a batch only when all paths finish.
    pub(super) fn finish_direct_install(&mut self, result: Result<Installed, String>) {
        let Some(batch) = self.installation.direct.front_mut() else {
            return;
        };
        let Some(path) = batch.current.take() else {
            return;
        };
        batch.results.push(ZipInstallResult { path, result });
        if batch.pending.is_empty() {
            let batch = self
                .installation
                .direct
                .pop_front()
                .expect("completed batch");
            let _ = batch.reply.try_send(batch.results);
        }
        self.view.installing = self.installation.direct_active();
        self.changed = true;
    }

    pub(super) fn read_catalog(&mut self) {
        let root = self.store.state_root().to_path_buf();
        let finish = self.finish.clone();
        if !self.install.submit(move || {
            let result = (|| {
                let mut entries = read_json::<Vec<CatalogEntry>>(
                    &root.join("marketplace.json"),
                    2 * 1024 * 1024,
                )?
                .unwrap_or_default();
                anyhow::ensure!(entries.len() <= 1000, "Too many marketplace entries");
                for entry in &mut entries {
                    crate::plugins::package::Identity::new(
                        entry.identity.name.clone(),
                        entry.identity.id.clone(),
                    )?;
                    anyhow::ensure!(
                        entry.version.pre.is_empty(),
                        "Marketplace entry is not a stable release"
                    );
                    entry.zip = root.join(&entry.zip);
                }
                entries.sort_by(|a, b| {
                    a.identity
                        .cmp(&b.identity)
                        .then_with(|| b.version.cmp(&a.version))
                });
                Ok(entries)
            })();
            let _ = finish.send(ResultEvent::Catalog(result));
        }) {
            self.message(crate::i18n::text("plugin_feedback.marketplace_busy"));
        }
    }

    /// Inspect an `archive` chosen in the local file browser and save its parent for the next open.
    pub(super) fn inspect_chosen_zip(&mut self, archive: PathBuf) {
        if self.installation.direct_active() {
            self.message(crate::i18n::text("plugin_feedback.direct_installing"));
            return;
        }
        let saved = if let Some(directory) = archive.parent().filter(|path| path.is_absolute()) {
            self.view.local_zip_directory = Some(directory.to_path_buf());
            self.changed = true;
            // Keep the native name intact even for paths that cannot be represented as UTF-8.
            write_json(
                &self.store.state_root().join(LOCAL_ZIP_DIRECTORY),
                &directory.as_os_str(),
            )
        } else {
            Ok(())
        };
        self.inspect(archive, None, false);
        if let Err(error) = saved {
            self.message(crate::i18n::format(
                "plugin_feedback.remember_zip",
                &[("error", &format!("{error:#}"))],
            ));
        }
    }

    pub(super) fn inspect(
        &mut self,
        path: PathBuf,
        expected: Option<CatalogEntry>,
        development: bool,
    ) {
        if self.installation.direct_active() {
            self.message(crate::i18n::text("plugin_feedback.direct_installing"));
            return;
        }
        self.start_inspection(path, expected, development);
    }

    /// Submit the chosen `path` or catalog candidate to the existing package verifier.
    fn start_inspection(
        &mut self,
        path: PathBuf,
        expected: Option<CatalogEntry>,
        development: bool,
    ) -> bool {
        if self.installation.inspecting.is_some()
            || self.installation.pending_change.is_some()
            || self.installation.mutating.is_some()
        {
            return false;
        }
        if self.installation.waiting.is_some() {
            return false;
        }
        self.installation.review.take();
        self.view.review = None;
        let id = self.next();
        let store = self.store.clone();
        let finish = self.finish.clone();
        let candidates = expected.as_ref().map(|entry| {
            let installed = self
                .records
                .get(&entry.identity.namespace())
                .map(|record| &record.release.manifest.version);
            self.view
                .catalog
                .iter()
                .filter(|candidate| {
                    candidate.identity == entry.identity
                        && installed.is_none_or(|version| candidate.version > *version)
                })
                .take(16)
                .cloned()
                .collect::<Vec<_>>()
        });
        if self.install.submit(move || {
            let result = match candidates {
                None if development => store.prepare_directory(&path),
                None => store.prepare(&path),
                Some(candidates) => prepare_catalog(&store, candidates),
            };
            let _ = finish.send(ResultEvent::Prepared(id, result));
        }) {
            self.installation.inspecting = Some(id);
            self.begin_installation();
            self.message(crate::i18n::text("plugin_feedback.checking_zip"));
            true
        } else {
            self.message(crate::i18n::text("plugin_feedback.busy"));
            false
        }
    }

    pub(super) fn review_package(&mut self, token: u64, change: Change) {
        let package = match &change {
            Change::Install(package) | Change::Development(package, _) => package,
            Change::Remove(_) => unreachable!("no permission review for removal"),
        };
        let manifest = &package.release.manifest;
        let previous = self.records.get(&manifest.identity().namespace());
        let mut additional: BTreeSet<_> = previous.map_or_else(
            || manifest.permissions.clone(),
            |old| {
                manifest
                    .permissions
                    .difference(&old.grants)
                    .copied()
                    .collect()
            },
        );
        // A deliberate reinstall of the same package also lets the user reapprove moved paths.
        let rule_paths = if matches!(change, Change::Install(_))
            && previous.is_some_and(|old| old.release.digest == package.release.digest)
        {
            manifest.rule_paths.clone()
        } else {
            ApprovedRulePaths::additional(&manifest.rule_paths, previous.map(|old| &old.rule_paths))
        };
        if !rule_paths.is_empty() {
            additional.insert(Permission::ReadRulePaths);
        }
        self.view.review = Some(InstallReview {
            readmes: package.release.readmes.clone(),
            token,
            manifest: manifest.clone(),
            additional,
            additional_rule_paths: rule_paths.iter().map(PathBuf::from).collect(),
        });
        self.installation.review = Some(PackageReview {
            token,
            change,
            rule_paths,
        });
    }

    pub(super) fn advance_install(&mut self) {
        self.advance_direct_install();
        if self
            .installation
            .waiting
            .as_ref()
            .is_some_and(|pending| pending.cancellation.is_cancelled())
            && self.installation.cancel()
        {
            self.view.installing = false;
            self.view.review = None;
            self.message(crate::i18n::text("plugin_feedback.cancelled"));
        }
        let Some(change) = &self.installation.pending_change else {
            return;
        };
        let key = change.namespace();
        if self.requests.service_pending.contains_key(&key) {
            return;
        }
        if self
            .lifecycle
            .runtimes
            .get(&key)
            .is_some_and(|runtime| !runtime.calls.is_empty())
        {
            return;
        }
        let change = self
            .installation
            .pending_change
            .take()
            .expect("pending change");
        match change {
            Change::Install(_) | Change::Development(..) => {
                let (package, candidate) = match change {
                    Change::Install(package) => (package, None),
                    Change::Development(package, candidate) => (package, Some(candidate)),
                    Change::Remove(_) => unreachable!("installation candidate"),
                };
                let cancelled = candidate.as_ref().map(|build| Arc::clone(&build.cancelled));
                let store = self.store.clone();
                let finish = self.finish.clone();
                let namespace = key.clone();
                if self.install.submit(move || {
                    let grants = package.release.manifest.permissions.clone();
                    let result = store.install_checked(*package, &grants, |installed| {
                        candidate.map_or(Ok(()), |build| {
                            build.verify(installed)?;
                            if !build.permissions_reviewed {
                                let prior =
                                    installed.context("Development plugin is not installed")?;
                                anyhow::ensure!(
                                    grants.is_subset(&prior.grants),
                                    "Review the new development permissions before installing"
                                );
                            }
                            Ok(())
                        })
                    });
                    let _ = finish.send(ResultEvent::Installed(namespace, result));
                }) {
                    self.development.developer_install =
                        cancelled.map(|cancelled| (key.clone(), cancelled));
                    self.installation.mutating = Some(key);
                    self.message(crate::i18n::text("plugin_feedback.installing"));
                } else {
                    self.view.installing = false;
                    self.message(crate::i18n::text("plugin_feedback.choose_zip_again"));
                    self.finish_direct_install(Err(crate::i18n::text(
                        "plugin_feedback.installer_busy",
                    )
                    .into()));
                    self.installation
                        .finish_change(Err(crate::commands::Failure::failed(
                            "package_install_busy",
                        )));
                }
            }
            Change::Remove(namespace) => {
                self.view.installing = false;
                let expected = self
                    .installation
                    .waiting
                    .as_ref()
                    .and_then(|pending| pending.digest.as_deref());
                let result = self.store.uninstall(&namespace, expected);
                if result.is_ok() {
                    self.lifecycle.runtimes.remove(&namespace);
                    self.view
                        .surfaces
                        .retain(|key, _| key.namespace != namespace);
                }
                self.installation.finish_change(
                    result
                        .as_ref()
                        .map(|_| ())
                        .map_err(|_| crate::commands::Failure::failed("package_remove_failed")),
                );
                self.reload();
                match result {
                    Ok(()) => self.message(crate::i18n::text("plugin_feedback.uninstalled")),
                    Err(error) => self.message(format!("{error:#}")),
                }
            }
        }
    }

    pub(super) fn recover_candidate(&mut self, namespace: &str) -> bool {
        if !self.installation.ready_candidates.contains(namespace) {
            return false;
        }
        let Some(release) = self.releases.get(namespace) else {
            return false;
        };
        match self.store.rollback(namespace, &release.digest) {
            Ok(()) => {
                self.lifecycle.runtimes.remove(namespace);
                self.view
                    .surfaces
                    .retain(|key, _| key.namespace != namespace);
                self.reload();
                self.message(crate::i18n::text("plugin_feedback.restored"));
                true
            }
            Err(error) => {
                self.message(crate::i18n::format(
                    "plugin_feedback.restore_failed",
                    &[("error", &format!("{error:#}"))],
                ));
                false
            }
        }
    }
}

pub(super) fn prepare_catalog(
    store: &InstallStore,
    candidates: Vec<CatalogEntry>,
) -> anyhow::Result<Prepared> {
    let mut first_error = None;
    for entry in candidates {
        match store.prepare(&entry.zip).and_then(|package| {
            let manifest = &package.release.manifest;
            anyhow::ensure!(
                manifest.identity() == entry.identity && manifest.version == entry.version,
                "Marketplace entry does not match the ZIP"
            );
            Ok(package)
        }) {
            Ok(package) => return Ok(package),
            Err(error) => {
                first_error.get_or_insert(error);
            }
        }
    }
    Err(first_error.unwrap_or_else(|| anyhow::anyhow!("No newer marketplace release is available")))
}

impl Installations {
    /// Direct batches own the install slots until their ordered receipts have been published.
    pub(super) fn direct_active(&self) -> bool {
        !self.direct.is_empty()
    }

    /// Interactive review and asynchronous work all reserve the single installation pipeline.
    pub(super) fn occupied(&self) -> bool {
        self.waiting.is_some()
            || self.inspecting.is_some()
            || self.review.is_some()
            || self.pending_change.is_some()
            || self.mutating.is_some()
    }

    /// A package remains busy while its staged change is pending or being committed.
    pub(super) fn busy(&self, namespace: &str) -> bool {
        self.mutating.as_deref() == Some(namespace)
            || self
                .pending_change
                .as_ref()
                .is_some_and(|change| change.namespace() == namespace)
    }

    /// Move the exact reviewed package into the pending slot only for its current `token`.
    pub(super) fn approve(&mut self, token: u64) -> bool {
        if !self
            .review
            .as_ref()
            .is_some_and(|review| review.token == token)
        {
            return false;
        }
        let PackageReview {
            mut change,
            rule_paths,
            ..
        } = self.review.take().expect("approved package");
        change.approve_rule_paths(rule_paths);
        if let Change::Development(_, candidate) = &mut change {
            candidate.permissions_reviewed = true;
        }
        self.pending_change = Some(change);
        true
    }

    /// Cancel staged work only before an installation has entered its filesystem commit.
    pub(super) fn cancel(&mut self) -> bool {
        if self.mutating.is_some() {
            return false;
        }
        if let Some(cancelled) = self.building.take() {
            cancelled.store(true, Ordering::Release);
        }
        self.finish_change(Err(crate::commands::Failure::cancelled()));
        self.inspecting.take();
        self.review.take();
        self.pending_change.take();
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Cancellation must not discard the state needed to finish an in-flight filesystem change.
    #[test]
    fn cancellation_preserves_in_flight_changes_and_releases_staged_work() {
        let mut state = Installations {
            pending_change: Some(Change::Remove("sample".into())),
            mutating: Some("sample".into()),
            inspecting: Some(7),
            ..Default::default()
        };
        assert!(state.busy("sample"));
        assert!(!state.busy("unrelated"));
        assert!(!state.cancel());
        assert!(state.pending_change.is_some());
        assert_eq!(state.inspecting, Some(7));
        state.mutating = None;
        assert!(state.cancel());
        assert!(!state.busy("sample"));
        assert!(state.inspecting.is_none());
        assert!(!state.approve(7));
    }
}
