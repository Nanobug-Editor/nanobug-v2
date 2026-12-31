//! Local project trust; canonical directory identities never come from project configuration.

use super::*;
use crate::plugins::session::{ProjectTrust, TrustChoice};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// User decisions stored outside the project, independent of plugin installation permissions.
#[derive(Clone, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Rules {
    /// Explicit project choices override inherited directory trust.
    projects: BTreeMap<PathBuf, bool>,
    /// Trusted physical folders; containment uses path components, never string prefixes.
    #[serde(default)]
    directories: BTreeSet<PathBuf>,
    /// Unidentified old hashes, imported once from execution.json and retained until encountered.
    #[serde(default)]
    legacy: BTreeMap<String, bool>,
}

/// Persistent choices and cached physical roots, owned by the supervisor rather than UI threads.
pub(super) struct Trust {
    /// Profile-local location; never resolved against an opened project.
    path: PathBuf,
    /// Last successfully loaded or committed choices.
    rules: Rules,
    /// Canonical roots resolved once per opened spelling, avoiding I/O on each authority check.
    roots: BTreeMap<PathBuf, PathBuf>,
    /// A malformed file cannot silently become an empty, writable trust database.
    error: Option<String>,
    /// Last load failure forwarded to the editor's shared notifications; avoid repeated toasts.
    reported_error: Option<String>,
    /// Last observed local file version, including deletion, shared by all editor windows.
    stamp: Option<(std::time::SystemTime, u64)>,
    /// Bound metadata polling; authority checks themselves perform no disk I/O.
    refresh_due: Instant,
}

/// Observe the atomic state file at `path`; a missing file is distinct from an unreadable file.
fn stamp(path: &Path) -> anyhow::Result<Option<(std::time::SystemTime, u64)>> {
    match std::fs::metadata(path) {
        Ok(metadata) => Ok(Some((metadata.modified()?, metadata.len()))),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error.into()),
    }
}

impl Trust {
    /// Load local decisions from `state`, retaining read failures so later writes cannot erase them.
    pub(super) fn load(state: &Path) -> Self {
        let path = state.join("project-trust.json");
        let rules = read_json::<Rules>(&path, 1024 * 1024).and_then(|rules| match rules {
            Some(rules) => Ok(rules),
            None => Ok(Rules {
                legacy: read_json(&state.join("execution.json"), 512 * 1024)?.unwrap_or_default(),
                ..Rules::default()
            }),
        });
        let error = rules.as_ref().err().map(|error| format!("{error:#}"));
        let stamp = stamp(&path).ok().flatten();
        Self {
            path,
            rules: rules.unwrap_or_default(),
            roots: BTreeMap::new(),
            error,
            reported_error: None,
            stamp,
            refresh_due: Instant::now(),
        }
    }

    /// Reload decisions saved by another window, failing closed if the new local file is unreadable.
    pub(super) fn refresh(&mut self) -> bool {
        if Instant::now() < self.refresh_due {
            return false;
        }
        self.refresh_due = Instant::now() + Duration::from_secs(1);
        let result = stamp(&self.path);
        if result.as_ref().is_ok_and(|stamp| *stamp == self.stamp) {
            return false;
        }
        let result = result.and_then(|stamp| {
            self.stamp = stamp;
            Ok(read_json::<Rules>(&self.path, 1024 * 1024)?.unwrap_or_default())
        });
        match result {
            Ok(rules) => {
                self.rules = rules;
                self.error = None;
                true
            }
            Err(error) => {
                let error = format!("{error:#}");
                if self.error.as_ref() == Some(&error) {
                    return false;
                }
                self.error = Some(error);
                true
            }
        }
    }

    /// Read under the writer lock. A deleted state file revokes its grants. Only
    /// pre-migration choices can exist in memory before the first file is written.
    fn rules_for_update(&self) -> anyhow::Result<Rules> {
        Ok(
            read_json(&self.path, 1024 * 1024)?.unwrap_or_else(|| Rules {
                legacy: if self.stamp.is_none() {
                    self.rules.legacy.clone()
                } else {
                    BTreeMap::new()
                },
                ..Rules::default()
            }),
        )
    }

    /// Resolve live `projects` once and discard identities belonging to closed roots.
    pub(super) fn sync(&mut self, projects: &BTreeMap<u64, Project>) -> anyhow::Result<()> {
        self.roots
            .retain(|root, _| projects.values().any(|project| &project.root == root));
        for project in projects.values() {
            if !self.roots.contains_key(&project.root)
                && let Ok(root) = std::fs::canonicalize(&project.root)
            {
                self.roots.insert(project.root.clone(), root);
            }
        }
        if self.error.is_none() && !self.rules.legacy.is_empty() {
            let identified: Vec<_> = self
                .roots
                .iter()
                .flat_map(|(original, canonical)| {
                    [query::project_key(original), query::project_key(canonical)]
                        .into_iter()
                        .filter(|key| self.rules.legacy.contains_key(key))
                        .map(|key| (key, canonical.clone()))
                })
                .collect();
            if !identified.is_empty() {
                std::fs::create_dir_all(self.path.parent().unwrap())?;
                let lock = std::fs::OpenOptions::new()
                    .create(true)
                    .truncate(false)
                    .write(true)
                    .open(self.path.with_extension("lock"))?;
                lock.lock()?;
                let mut rules = self.rules_for_update()?;
                for (key, canonical) in identified {
                    if let Some(allow) = rules.legacy.remove(&key) {
                        rules.projects.entry(canonical).or_insert(allow);
                    }
                }
                write_json(&self.path, &rules)?;
                self.stamp = stamp(&self.path)?;
                self.rules = rules;
            }
        }
        Ok(())
    }

    /// Return an explicit choice for `root`; unresolved or damaged state never grants execution.
    pub(super) fn decision(&self, root: &Path) -> Option<bool> {
        if self.error.is_some() {
            return Some(false);
        }
        let canonical = self.roots.get(root)?;
        self.rules
            .projects
            .get(canonical)
            .copied()
            .or_else(|| self.rules.legacy.get(&query::project_key(root)).copied())
            .or_else(|| {
                Self::containing(&self.rules, canonical)
                    .next()
                    .map(|_| true)
            })
    }

    /// Ancestors are ordered nearest first and only matched on component boundaries.
    fn containing<'a>(rules: &'a Rules, root: &'a Path) -> impl Iterator<Item = &'a PathBuf> {
        rules
            .directories
            .iter()
            .rev()
            .filter(|directory| root.starts_with(directory))
    }

    /// Describe `root` for the UI using the same decisions enforced by native tool checks.
    pub(super) fn status(&self, root: &Path) -> ProjectTrust {
        let canonical = self.roots.get(root).map_or(root, PathBuf::as_path);
        let decision = self.decision(root);
        let mut directories = Self::containing(&self.rules, canonical);
        ProjectTrust {
            root: canonical.into(),
            parent: canonical.parent().map(Path::to_path_buf),
            trusted_directory: directories.next().cloned(),
            outer_directory: directories.next().cloned(),
            explicit: self.rules.projects.contains_key(canonical),
            trusted: decision == Some(true),
            decided: decision.is_some(),
        }
    }

    /// Save `allow` for the physical directory at `root` before publishing the decision.
    pub(super) fn set(&mut self, root: &Path, allow: bool) -> anyhow::Result<()> {
        self.choose(
            root,
            if allow {
                TrustChoice::Project
            } else {
                TrustChoice::Restricted
            },
        )
    }

    /// Atomically apply `choice` to physical `root`, merging other windows' saved decisions.
    pub(super) fn choose(&mut self, root: &Path, choice: TrustChoice) -> anyhow::Result<()> {
        self.commit(root, choice, None)
    }

    /// Recheck the displayed physical path and rule under the same lock as the write.
    pub(super) fn commit(
        &mut self,
        root: &Path,
        choice: TrustChoice,
        expected: Option<&ProjectTrust>,
    ) -> anyhow::Result<()> {
        anyhow::ensure!(
            self.error.is_none(),
            "Could not read saved project trust: {}",
            self.error.as_deref().unwrap_or_default()
        );
        let canonical =
            std::fs::canonicalize(root).context("Could not resolve the project directory")?;
        anyhow::ensure!(canonical.is_dir(), "Project trust requires a directory");
        std::fs::create_dir_all(self.path.parent().unwrap())?;
        let lock = std::fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(self.path.with_extension("lock"))?;
        lock.lock()?;
        let mut rules = self.rules_for_update()?;
        if let Some(expected) = expected {
            let mut directories = Self::containing(&rules, &canonical);
            anyhow::ensure!(
                canonical == expected.root
                    && directories.next() == expected.trusted_directory.as_ref()
                    && directories.next() == expected.outer_directory.as_ref()
                    && rules.projects.get(&canonical).copied()
                        == expected.explicit.then_some(expected.trusted),
                "{}",
                crate::i18n::text("project_trust.changed")
            );
        }
        // Once this root is known, old hash-only choices must not reappear after a directory grant.
        rules.legacy.remove(&query::project_key(root));
        rules.legacy.remove(&query::project_key(&canonical));
        match choice {
            TrustChoice::Project => {
                rules.projects.insert(canonical.clone(), true);
            }
            TrustChoice::Restricted => {
                rules.projects.insert(canonical.clone(), false);
            }
            TrustChoice::ParentDirectory => {
                let parent = canonical
                    .parent()
                    .context("This project has no parent directory")?;
                rules.directories.insert(parent.into());
            }
            TrustChoice::InheritDirectory => {
                anyhow::ensure!(
                    Self::containing(&rules, &canonical).next().is_some(),
                    "{}",
                    crate::i18n::text("project_trust.changed")
                );
                rules.projects.remove(&canonical);
            }
            TrustChoice::RemoveTrustedDirectory => {
                let directory = Self::containing(&rules, &canonical)
                    .next()
                    .cloned()
                    .context("This project has no trusted containing directory")?;
                rules.directories.remove(&directory);
            }
        }
        write_json(&self.path, &rules)?;
        self.stamp = stamp(&self.path)?;
        self.rules = rules;
        self.roots.insert(root.into(), canonical);
        Ok(())
    }
}

impl Engine {
    /// Ask once for `project` only when no saved project or directory choice resolves its authority.
    pub(super) fn request_project_trust(&mut self, project: u64) {
        if self
            .view
            .project_trust
            .get(&project)
            .is_some_and(|status| !status.decided)
        {
            self.changed |= self.view.trust_requests.insert(project);
        }
    }

    /// Publish one shared decision for each live project and cancel tools whose grant was removed.
    pub(super) fn publish_project_trust(&mut self) {
        if let Err(error) = self.trust.sync(&self.projects) {
            self.trust.error = Some(format!("{error:#}"));
        }
        if self.trust.reported_error != self.trust.error {
            self.trust.reported_error = self.trust.error.clone();
            if let Some(error) = &self.trust.error {
                self.message(crate::i18n::format(
                    "plugin_feedback.read_trust",
                    &[("error", &error.to_string())],
                ));
            }
        }
        let statuses = self
            .projects
            .iter()
            .map(|(&id, project)| (id, self.trust.status(&project.root)))
            .collect();
        if self.view.project_trust != statuses {
            self.view.project_trust = statuses;
            self.changed = true;
        }
        let old_requests = self.view.trust_requests.len();
        self.view.trust_requests.retain(|id| {
            self.view
                .project_trust
                .get(id)
                .is_some_and(|status| !status.decided)
        });
        self.changed |= old_requests != self.view.trust_requests.len();
        let execution: BTreeMap<_, _> = self
            .projects
            .iter()
            .filter_map(|(&id, project)| {
                self.trust.decision(&project.root).map(|allow| (id, allow))
            })
            .collect();
        for (&id, &allowed) in &self.view.project_execution {
            if allowed
                && execution.get(&id) != Some(&true)
                && let Some(flag) = self.project_flags.remove(&id)
            {
                flag.store(true, Ordering::Release);
            }
        }
        if self.view.project_execution != execution {
            self.view.project_execution = execution;
            // These calls have not started a process yet. Consume their save grants
            // now so restoring trust cannot revive an old acknowledgement.
            let revoked: Vec<_> = self
                .view
                .repository_tools
                .iter()
                .filter(|(_, tool)| self.view.project_execution.get(&tool.project) != Some(&true))
                .map(|(&id, _)| id)
                .collect();
            for id in revoked {
                self.repository_saved(id, Err("Project execution permission was revoked".into()));
            }
            self.changed = true;
        }
    }
}
