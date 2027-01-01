//! Project preferences, document module selection and handoff to previous packages.
use super::*;
use crate::plugins::profiles::PREVIOUS;
use nanobug_plugin_sdk::profiles::{Profiles, Source};
use std::path::Path;

mod directory;
use directory::DirectoryRules;

/// The profile selected for the active document's opening and path.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ActiveProfile {
    /// Buffer opening used to ignore a selection belonging to the previous buffer.
    pub opening: u64,
    /// Path used to reject a selection from before a rename.
    pub path: PathBuf,
    /// Canonical profile ID supplied to the selected guest.
    pub id: String,
    /// Plugin owning this profile.
    pub owner: String,
    /// Presentation supplied by the plugin.
    pub definition: Arc<Profiles>,
    /// Reason this profile was chosen.
    pub source: Source,
    /// Feedback about an invalid project directory rule, independent of the chosen profile.
    pub directory_warning: Option<Arc<str>>,
    /// Identity of this active routing even if the buffer's text revision is unchanged.
    generation: u64,
}

impl ActiveProfile {
    /// Match the current buffer's `opening` and `path`, independent of text changes.
    pub fn matches(&self, opening: u64, path: Option<&Path>) -> bool {
        self.opening == opening && path == Some(self.path.as_path())
    }
}

/// Follow other editor windows' changes without file I/O on each reconciliation.
const REFRESH_INTERVAL: Duration = Duration::from_millis(750);

pub(super) struct Store {
    directory: PathBuf,
    pub(super) families: BTreeMap<String, Family>,
    overrides: BTreeMap<u64, String>,
}

impl Store {
    pub(super) fn new(state: &Path) -> Self {
        Self {
            directory: state.into(),
            families: BTreeMap::new(),
            overrides: BTreeMap::new(),
        }
    }

    /// Rebuild only changed families on install, reload and uninstall.
    pub(super) fn sync(
        &mut self,
        records: &BTreeMap<String, Arc<Installed>>,
        projects: &BTreeMap<u64, Project>,
    ) -> bool {
        let mut declared = BTreeMap::new();
        for record in records.values() {
            let manifest = &record.release.manifest;
            if let Some(definition) = &manifest.profiles {
                declared.insert(manifest.id.as_str(), definition);
            }
            if crate::plugins::profiles::previous(manifest).is_none() {
                continue;
            }
            for (owner, old) in &PREVIOUS.packages {
                if manifest.id == *owner || old.profiles.choices.contains_key(&manifest.id) {
                    declared.entry(owner.as_str()).or_insert(&old.profiles);
                }
            }
        }
        let count = self.families.len();
        self.families
            .retain(|owner, _| declared.contains_key(owner.as_str()));
        let mut changed = count != self.families.len();
        for (id, profile) in declared {
            if self
                .families
                .get(id)
                .is_some_and(|family| family.definition.as_ref() == profile)
            {
                continue;
            }
            let mut family = Family::new(&self.directory, id, Arc::new(profile.clone()));
            family.update(projects, self.overrides.clone());
            self.families.insert(id.to_owned(), family);
            changed = true;
        }
        changed
    }

    pub(super) fn update(
        &mut self,
        projects: &BTreeMap<u64, Project>,
        overrides: BTreeMap<u64, String>,
    ) -> bool {
        let mut changed = self.overrides != overrides;
        self.overrides = overrides;
        for family in self.families.values_mut() {
            changed |= family.update(projects, self.overrides.clone());
        }
        changed
    }

    pub(super) fn refresh(&mut self) {
        for family in self.families.values_mut() {
            family.refresh();
        }
    }

    pub(super) fn family(&self, id: &str) -> Option<&Family> {
        self.families
            .get(id)
            .or_else(|| self.families.values().find(|f| f.previous(id)))
    }

    pub(super) fn set(
        &mut self,
        owner: &str,
        project: u64,
        profile: Option<String>,
    ) -> anyhow::Result<()> {
        self.families
            .get_mut(owner)
            .context("Profile provider unavailable")?
            .set(project, profile)
    }
}

/// Persist preferences per project and hold each open project's active buffer override.
pub(super) struct Family {
    pub(super) owner: String,
    pub(super) definition: Arc<Profiles>,
    /// Profile-local directory keyed by project root through the existing project key.
    directory: PathBuf,
    /// configuration associated with each open project scope.
    projects: BTreeMap<u64, ProjectPolicy>,
    /// Last readable preference for each open root's file, including inherited defaults.
    preferences: BTreeMap<PathBuf, Option<String>>,
    /// Explicit profiles on the currently selected buffers.
    overrides: BTreeMap<u64, String>,
    /// Earliest time to refresh preferences from other editor windows.
    next_read: Instant,
}

/// Project-local routing and its separately persisted default profile.
struct ProjectPolicy {
    /// Real project root, which can change when a standalone buffer is saved elsewhere.
    root: PathBuf,
    /// Preference file under the active profile.
    file: PathBuf,
    /// Last parsed directory rules for the root.
    rules: DirectoryRules,
}

impl Family {
    /// Initialize the preference store inside the selected plugin profile.
    pub(super) fn new(state: &Path, owner: &str, definition: Arc<Profiles>) -> Self {
        Self {
            directory: PREVIOUS.packages.get(owner).map_or_else(
                || state.join("language-profiles").join(owner),
                |old| state.join(&old.preferences),
            ),
            owner: owner.to_owned(),
            definition,
            projects: BTreeMap::new(),
            preferences: BTreeMap::new(),
            overrides: BTreeMap::new(),
            next_read: Instant::now(),
        }
    }

    /// Track open project roots and their current buffer overrides.
    pub(super) fn update(
        &mut self,
        projects: &BTreeMap<u64, Project>,
        overrides: BTreeMap<u64, String>,
    ) -> bool {
        let before = self.projects.len();
        self.projects.retain(|id, _| projects.contains_key(id));
        let mut changed = before != self.projects.len() || self.overrides != overrides;
        for (&id, project) in projects {
            if self
                .projects
                .get(&id)
                .is_some_and(|policy| policy.root == project.root)
            {
                continue;
            }
            let file = self
                .directory
                .join(format!("{}.json", query::project_key(&project.root)));
            self.preferences
                .entry(file.clone())
                .or_insert_with(|| read_profile(&file, &self.definition).ok().flatten());
            self.projects.insert(
                id,
                ProjectPolicy {
                    root: project.root.clone(),
                    file,
                    rules: DirectoryRules::read(&project.root, &self.owner, &self.definition),
                },
            );
            changed = true;
        }
        self.preferences
            .retain(|file, _| self.projects.values().any(|policy| &policy.file == file));
        self.overrides = overrides;
        changed
    }

    /// Reload preferences atomically written by other windows, retaining the last readable value.
    pub(super) fn refresh(&mut self) {
        let now = Instant::now();
        if now < self.next_read {
            return;
        }
        self.next_read = now + REFRESH_INTERVAL;
        for (file, preference) in &mut self.preferences {
            if let Ok(value) = read_profile(file, &self.definition) {
                *preference = value;
            }
        }
        for policy in self.projects.values_mut() {
            policy.rules = DirectoryRules::read(&policy.root, &self.owner, &self.definition);
        }
    }

    /// Persist a profile or automatic selection for an open project.
    pub(super) fn set(&mut self, project: u64, profile: Option<String>) -> anyhow::Result<()> {
        anyhow::ensure!(
            profile
                .as_deref()
                .is_none_or(|id| self.definition.choices.contains_key(id)),
            "Unknown profile"
        );
        let file = &self
            .projects
            .get(&project)
            .context("Project was closed")?
            .file;
        write_json(file, &profile)?;
        self.preferences.insert(file.clone(), profile);
        Ok(())
    }

    pub(super) fn preferred(&self, project: u64) -> Option<&str> {
        self.overrides
            .get(&project)
            .map(String::as_str)
            .or_else(|| self.project_preference(project))
    }

    pub(super) fn project_preference(&self, project: u64) -> Option<&str> {
        self.preferences
            .get(&self.projects.get(&project)?.file)?
            .as_deref()
    }

    fn previous(&self, id: &str) -> bool {
        PREVIOUS
            .packages
            .get(&self.owner)
            .is_some_and(|old| old.profiles.choices.contains_key(id))
    }

    pub(super) fn previous_module(
        &self,
        manifest: &crate::plugins::package::Manifest,
        module: &Module,
    ) -> bool {
        crate::plugins::profiles::previous(manifest).is_some()
            && self.previous(&manifest.id)
            && module
                .document_extensions
                .contains(&self.definition.extension)
            && !module.provides.is_empty()
    }

    pub(super) fn select(
        &self,
        project: Option<u64>,
        path: &Path,
        buffer: Option<&str>,
    ) -> Option<(&str, Source)> {
        let directory = project
            .and_then(|id| self.projects.get(&id))
            .and_then(|policy| policy.rules.select(&policy.root, path));
        self.definition.select(
            path,
            buffer,
            directory,
            project.and_then(|id| self.project_preference(id)),
        )
    }

    fn select_document(&self, project: &Project) -> Option<ActiveProfile> {
        let document = project.document.as_ref()?;
        let path = document.path.as_ref()?;
        let (id, source) = self.select(
            Some(project.id),
            path,
            self.overrides.get(&project.id).map(String::as_str),
        )?;
        Some(ActiveProfile {
            opening: document.opening,
            path: path.clone(),
            id: id.to_owned(),
            owner: self.owner.clone(),
            definition: self.definition.clone(),
            source,
            directory_warning: self
                .projects
                .get(&project.id)
                .and_then(|p| p.rules.warning.clone()),
            generation: 0,
        })
    }
}

fn read_profile(file: &Path, definition: &Profiles) -> anyhow::Result<Option<String>> {
    let value = read_json::<Option<String>>(file, 1024)?.flatten();
    anyhow::ensure!(
        value
            .as_deref()
            .is_none_or(|id| definition.choices.contains_key(id)),
        "Unknown language profile"
    );
    Ok(value)
}

pub(super) struct Route {
    pub(super) namespace: String,
    document: Option<ActiveProfile>,
    profile: String,
    pub(super) active: bool,
}

impl Route {
    pub(super) fn accepts(&self, module: &Module) -> bool {
        if let Some(selection) = &self.document {
            (selection.definition.shared.contains(&module.id) || module.id == selection.id)
                && module.accepts_document(Some(&selection.path))
        } else {
            module.id == self.profile && module.language_server.is_some()
        }
    }
}

impl Engine {
    pub(super) fn profile_route(&self, project: &Project, family: &Family) -> Option<Route> {
        let document = family.select_document(project);
        let profile = document
            .as_ref()
            .map(|s| s.id.as_str())
            .or_else(|| family.project_preference(project.id))?
            .to_owned();
        let mut route = Route {
            namespace: String::new(),
            document,
            profile,
            active: false,
        };
        let (namespace, _) = self.records.iter().find(|(namespace, record)| {
            let manifest = &record.release.manifest;
            manifest.id == family.owner
                && self.enabled
                && record.enabled
                && record.grants.contains(&Permission::ReadDocument)
                && self.store.compatibility().check(manifest).is_ok()
                && manifest.modules.iter().any(|module| {
                    route.accepts(module)
                        && module.wasm.is_some()
                        && self.config.rule(project.id, namespace, &module.id)
                            != Some(&config::Rule::Never)
                })
        })?;
        route.namespace.clone_from(namespace);
        Some(route)
    }

    /// Decide takeover after evaluating the current rules into `wanted`.
    pub(super) fn activate_profile_route(
        &self,
        routes: &mut BTreeMap<(u64, String), Route>,
        wanted: &BTreeMap<Key, Module>,
    ) {
        for ((project, owner), route) in routes {
            let project = *project;
            route.active = !self.previous_available(project, &self.profiles.families[owner], route)
                || self.profile_route_ready(project, route, wanted);
        }
    }

    /// Require the unified modules for `route` to match this reconciliation and be open.
    fn profile_route_ready(
        &self,
        project: u64,
        route: &Route,
        wanted: &BTreeMap<Key, Module>,
    ) -> bool {
        if self.installation.busy(&route.namespace)
            || self
                .installation
                .ready_candidates
                .contains(&route.namespace)
        {
            return false;
        }
        self.lifecycle
            .runtimes
            .get(&route.namespace)
            .is_some_and(|runtime| {
                runtime.worker.is_some()
                    && !runtime.closing.contains(&project)
                    && !runtime.memory.paused
                    && !runtime.backoff.paused()
                    && self.records[&route.namespace]
                        .release
                        .manifest
                        .modules
                        .iter()
                        .filter(|module| {
                            route.accepts(module)
                                && module.wasm.is_some()
                                && self.config.rule(project, &route.namespace, &module.id)
                                    != Some(&config::Rule::Never)
                        })
                        .all(|module| {
                            let key = Key {
                                namespace: route.namespace.clone(),
                                instance: Instance {
                                    project,
                                    module: module.id.clone(),
                                },
                            };
                            wanted.contains_key(&key)
                                && runtime.instances.get(&key.instance).is_some_and(|live| {
                                    live.opened
                                        && live.failure.is_none()
                                        && live.settings_error.is_none()
                                })
                        })
            })
    }

    /// Check whether the legacy rules can cover the selected document or project prelaunch.
    fn previous_available(&self, project: u64, family: &Family, route: &Route) -> bool {
        let path = route
            .document
            .as_ref()
            .map(|document| document.path.as_path());
        if path.is_some_and(|path| family.definition.shared_path(path)) {
            return self.previous_provider(project, family).is_some();
        }
        self.records.iter().any(|(namespace, record)| {
            let manifest = &record.release.manifest;
            record.enabled
                && manifest.id == route.profile
                && record.grants.contains(&Permission::ReadDocument)
                && self.store.compatibility().check(manifest).is_ok()
                && manifest.modules.iter().any(|module| {
                    family.previous_module(manifest, module)
                        && module.wasm.is_some()
                        && path.map_or_else(
                            || module.language_server.is_some(),
                            |path| module.accepts_document(Some(path)),
                        )
                        && self.config.rule(project, namespace, &module.id)
                            != Some(&config::Rule::Never)
                })
        })
    }

    /// Keep warm unified guests from presenting or answering requests before takeover.
    pub(super) fn profile_dispatch_allowed(&self, key: &Key) -> bool {
        self.records.get(&key.namespace).is_none_or(|record| {
            !self
                .profiles
                .families
                .contains_key(&record.release.manifest.id)
        }) || self
            .lifecycle
            .profile_owners
            .contains(&(key.instance.project, key.namespace.clone()))
    }

    /// Return the current document dispatch generation for a profile module `key`.
    pub(super) fn profile_generation(&self, key: &Key) -> Option<u64> {
        if !self
            .lifecycle
            .profile_owners
            .contains(&(key.instance.project, key.namespace.clone()))
        {
            return None;
        }
        self.view
            .active_profiles
            .get(&key.instance.project)
            .filter(|s| {
                self.records
                    .get(&key.namespace)
                    .is_some_and(|r| r.release.manifest.id == s.owner)
            })
            .map(|selection| selection.generation)
    }

    /// Publish selected buffers with a fresh dispatch generation on each route change.
    pub(super) fn publish_profiles(&mut self, routes: BTreeMap<(u64, String), Route>) {
        let owners = routes
            .iter()
            .filter(|(_, route)| route.active)
            .map(|((project, _), route)| (*project, route.namespace.clone()))
            .collect::<BTreeSet<_>>();
        let selected = routes
            .into_iter()
            .filter_map(|((project, _), route)| {
                if !route.active {
                    return None;
                }
                let mut selection = route.document?;
                selection.generation = self
                    .view
                    .active_profiles
                    .get(&project)
                    .filter(|old| {
                        old.id == selection.id
                            && old.matches(selection.opening, Some(&selection.path))
                            && self
                                .lifecycle
                                .profile_owners
                                .contains(&(project, route.namespace.clone()))
                    })
                    .map(|old| old.generation)
                    .unwrap_or_else(|| self.next());
                if let Some(runtime) = self.lifecycle.runtimes.get_mut(&route.namespace)
                    && self
                        .view
                        .active_profiles
                        .get(&project)
                        .is_none_or(|old| old.generation != selection.generation)
                {
                    for (instance, live) in &mut runtime.instances {
                        if instance.project == project {
                            live.force_document_refresh = true;
                        }
                    }
                }
                Some((project, selection))
            })
            .collect();
        self.lifecycle.profile_owners = owners;
        if self.view.active_profiles != selected {
            self.view.active_profiles = selected;
            self.changed = true;
        }
    }

    /// Select an available package namespace, keeping an explicit choice even if its plugin is absent.
    pub(super) fn previous_provider(&self, project: u64, family: &Family) -> Option<&str> {
        let preferred = family.preferred(project);
        let fallback = &PREVIOUS.packages.get(&family.owner)?.fallback;
        self.records
            .iter()
            .filter(|(namespace, record)| {
                let manifest = &record.release.manifest;
                record.enabled
                    && record.grants.contains(&Permission::ReadDocument)
                    && preferred.is_none_or(|profile| profile == manifest.id)
                    && manifest.modules.iter().any(|module| {
                        family.previous_module(manifest, module)
                            && module.wasm.is_some()
                            && self.config.rule(project, namespace, &module.id)
                                != Some(&config::Rule::Never)
                    })
                    && self.store.compatibility().check(manifest).is_ok()
            })
            .min_by_key(|(namespace, record)| {
                let id = record.release.manifest.id.as_str();
                (id != fallback, id, namespace.as_str())
            })
            .map(|(namespace, _)| namespace.as_str())
    }
}
