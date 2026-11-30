//! Resolve SQL documents and keep legacy dialect packages usable in existing profiles.

use super::*;
use nanobug_plugin_sdk::sql;
use std::path::Path;

mod directory;
use directory::DirectoryRules;

/// Origin of the dialect used for the current SQL buffer.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SqlDialectSource {
    /// Explicit override for the active buffer.
    Buffer,
    /// Dedicated suffix such as `.pgsql`.
    Extension,
    /// Most specific configured project directory.
    Directory,
    /// Saved preference for the current project.
    Project,
    /// A shared `.sql` suffix without a configured dialect.
    Generic,
}

/// The dialect selected for the active SQL document's opening and path.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ActiveSqlDialect {
    /// Buffer opening used to ignore a selection belonging to the previous buffer.
    pub opening: u64,
    /// Path used to reject a selection from before a rename.
    pub path: PathBuf,
    /// Canonical dialect ID supplied to the selected guest.
    pub id: &'static str,
    /// Reason this dialect was chosen.
    pub source: SqlDialectSource,
    /// Feedback about an invalid project directory rule, independent of the chosen dialect.
    pub directory_warning: Option<Arc<str>>,
    /// Identity of this active routing even if the buffer's text revision is unchanged.
    generation: u64,
}

impl ActiveSqlDialect {
    /// Match the current buffer's `opening` and `path`, independent of text changes.
    pub fn matches(&self, opening: u64, path: Option<&Path>) -> bool {
        self.opening == opening && path == Some(self.path.as_path())
    }
}

/// Follow other editor windows' changes without file I/O on each reconciliation.
const REFRESH_INTERVAL: Duration = Duration::from_millis(750);

/// Persist preferences per project and hold each open project's active buffer override.
pub(super) struct Dialects {
    /// Profile-local directory keyed by project root through the existing project key.
    directory: PathBuf,
    /// SQL configuration associated with each open project scope.
    projects: BTreeMap<u64, ProjectPolicy>,
    /// Last readable preference for each open root's file, including inherited defaults.
    preferences: BTreeMap<PathBuf, Option<String>>,
    /// Explicit dialects on the currently selected buffers.
    overrides: BTreeMap<u64, String>,
    /// Earliest time to refresh preferences from other editor windows.
    next_read: Instant,
}

/// Project-local routing and its separately persisted default dialect.
struct ProjectPolicy {
    /// Real project root, which can change when a standalone buffer is saved elsewhere.
    root: PathBuf,
    /// Preference file under the active profile.
    file: PathBuf,
    /// Last parsed SQL directory rules for the root.
    rules: DirectoryRules,
}

impl Dialects {
    /// Initialize the preference store inside the selected plugin profile.
    pub(super) fn new(state: &Path) -> Self {
        Self {
            directory: state.join("sql-dialects"),
            projects: BTreeMap::new(),
            preferences: BTreeMap::new(),
            overrides: BTreeMap::new(),
            next_read: Instant::now(),
        }
    }

    /// Track open project roots and their current SQL buffer overrides.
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
                .or_insert_with(|| read_dialect(&file).ok().flatten());
            self.projects.insert(
                id,
                ProjectPolicy {
                    root: project.root.clone(),
                    file,
                    rules: DirectoryRules::read(&project.root),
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
            if let Ok(value) = read_dialect(file) {
                *preference = value;
            }
        }
        for policy in self.projects.values_mut() {
            policy.rules = DirectoryRules::read(&policy.root);
        }
    }

    /// Persist a dialect or automatic selection for an open project.
    pub(super) fn set(&mut self, project: u64, dialect: Option<String>) -> anyhow::Result<()> {
        anyhow::ensure!(
            dialect.as_deref().is_none_or(is_sql_dialect),
            "Unknown SQL dialect"
        );
        let file = &self
            .projects
            .get(&project)
            .context("Project was closed")?
            .file;
        write_json(file, &dialect)?;
        self.preferences.insert(file.clone(), dialect);
        Ok(())
    }

    /// Resolve the selected buffer's preference before its project's saved dialect.
    fn preferred(&self, project: u64) -> Option<&str> {
        self.overrides
            .get(&project)
            .map(String::as_str)
            .or_else(|| self.project_preference(project))
    }

    /// Return the saved project preference, independent of the current buffer and defaults.
    pub(super) fn project_preference(&self, project: u64) -> Option<&str> {
        self.preferences
            .get(&self.projects.get(&project)?.file)?
            .as_deref()
    }

    /// Resolve a named SQL buffer using its dedicated suffix or current project preferences.
    fn select_document(&self, project: &Project) -> Option<ActiveSqlDialect> {
        let document = project.document.as_ref()?;
        let path = document.path.as_ref()?;
        let extension = path.extension()?.to_str()?;
        let directory = self.projects.get(&project.id).map(|policy| &policy.rules);
        let (id, source) = if !extension.eq_ignore_ascii_case("sql") {
            (sql::dedicated(extension)?.id, SqlDialectSource::Extension)
        } else if let Some(dialect) = self
            .overrides
            .get(&project.id)
            .and_then(|id| sql::dialect(id))
        {
            (dialect.id, SqlDialectSource::Buffer)
        } else if let Some(id) = directory.and_then(|rules| rules.select(&project.root, path)) {
            (id, SqlDialectSource::Directory)
        } else if let Some(dialect) = self.project_preference(project.id).and_then(sql::dialect) {
            (dialect.id, SqlDialectSource::Project)
        } else {
            (sql::GENERIC, SqlDialectSource::Generic)
        };
        Some(ActiveSqlDialect {
            opening: document.opening,
            path: path.clone(),
            id,
            source,
            directory_warning: directory.and_then(|rules| rules.warning.clone()),
            generation: 0,
        })
    }
}

/// Read one bounded profile preference and validate its stored manifest ID.
fn read_dialect(file: &Path) -> anyhow::Result<Option<String>> {
    let value = read_json::<Option<String>>(file, 1024)?.flatten();
    anyhow::ensure!(
        value.as_deref().is_none_or(is_sql_dialect),
        "Unknown SQL dialect"
    );
    Ok(value)
}

/// Check whether an ID names a SQL dialect handled by the editor.
pub fn is_sql_dialect(id: &str) -> bool {
    sql::dialect(id).is_some()
}

/// Generic SQL files require selection because the suffix identifies no dialect.
pub fn is_generic_sql(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| extension.eq_ignore_ascii_case("sql"))
}

/// Apply dialect routing to all SQL feature modules in a known dialect package.
pub(super) fn is_dialect_module(id: &str, module: &Module) -> bool {
    is_sql_dialect(id) && module.document_extensions.contains("sql") && !module.provides.is_empty()
}

/// Match shared SQL document modules and exactly one dialect completion module.
fn unified_module_matches(module: &Module, dialect: &str) -> bool {
    matches!(module.id.as_str(), "document" | "format") || module.id == dialect
}

/// Package selected for a SQL document or an authorized project prelaunch.
pub(super) struct UnifiedSql {
    /// Installation namespace selected by the host.
    pub(super) namespace: String,
    /// Actual selected buffer, absent when opening a server before a SQL file.
    document: Option<ActiveSqlDialect>,
    /// Canonical ID of the dialect module allowed to attach.
    dialect: &'static str,
    /// Whether this package has taken over from any usable legacy provider.
    pub(super) active: bool,
}

impl UnifiedSql {
    /// Match only shared modules for the selected document and the selected dialect module.
    pub(super) fn accepts(&self, module: &Module) -> bool {
        if let Some(selection) = &self.document {
            unified_module_matches(module, selection.id)
                && module.accepts_document(Some(&selection.path))
        } else {
            module.id == self.dialect && module.language_server.is_some()
        }
    }
}

impl Engine {
    /// Select the eligible unified package and dialect for the project's active document.
    pub(super) fn unified_sql(&self, project: &Project) -> Option<UnifiedSql> {
        let document = self.sql_dialects.select_document(project);
        let dialect = document
            .as_ref()
            .map(|selection| selection.id)
            .or_else(|| {
                self.sql_dialects
                    .project_preference(project.id)
                    .and_then(sql::dialect)
                    .map(|dialect| dialect.id)
            })?;
        let mut route = UnifiedSql {
            namespace: String::new(),
            dialect,
            document,
            active: false,
        };
        let (namespace, _) = self.records.iter().find(|(namespace, record)| {
            let manifest = &record.release.manifest;
            manifest.id == sql::PACKAGE_ID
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
    pub(super) fn activate_unified_sql(
        &self,
        routes: &mut BTreeMap<u64, UnifiedSql>,
        wanted: &BTreeMap<Key, Module>,
    ) {
        for (&project, route) in routes {
            route.active = !self.legacy_sql_available(project, route)
                || self.unified_sql_ready(project, route, wanted);
        }
    }

    /// Require the unified modules for `route` to match this reconciliation and be open.
    fn unified_sql_ready(
        &self,
        project: u64,
        route: &UnifiedSql,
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
    fn legacy_sql_available(&self, project: u64, route: &UnifiedSql) -> bool {
        let path = route
            .document
            .as_ref()
            .map(|document| document.path.as_path());
        if path.is_some_and(is_generic_sql) {
            return self.sql_provider(project).is_some();
        }
        self.records.iter().any(|(namespace, record)| {
            let manifest = &record.release.manifest;
            record.enabled
                && manifest.id == route.dialect
                && record.grants.contains(&Permission::ReadDocument)
                && self.store.compatibility().check(manifest).is_ok()
                && manifest.modules.iter().any(|module| {
                    is_dialect_module(&manifest.id, module)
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
    pub(super) fn sql_dispatch_allowed(&self, key: &Key) -> bool {
        self.records
            .get(&key.namespace)
            .is_none_or(|record| record.release.manifest.id != sql::PACKAGE_ID)
            || self.lifecycle.sql_owners.get(&key.instance.project) == Some(&key.namespace)
    }

    /// Return the current document dispatch generation for a unified SQL module `key`.
    pub(super) fn sql_generation(&self, key: &Key) -> Option<u64> {
        if self.lifecycle.sql_owners.get(&key.instance.project) != Some(&key.namespace) {
            return None;
        }
        self.view
            .sql_dialects
            .get(&key.instance.project)
            .map(|selection| selection.generation)
    }

    /// Publish selected buffers with a fresh dispatch generation on each route change.
    pub(super) fn publish_sql_selections(&mut self, routes: BTreeMap<u64, UnifiedSql>) {
        let owners = routes
            .iter()
            .filter(|(_, route)| route.active)
            .map(|(&project, route)| (project, route.namespace.clone()))
            .collect::<BTreeMap<_, _>>();
        let selected = routes
            .into_iter()
            .filter_map(|(project, route)| {
                if !route.active {
                    return None;
                }
                let mut selection = route.document?;
                selection.generation = self
                    .view
                    .sql_dialects
                    .get(&project)
                    .filter(|old| {
                        old.id == selection.id
                            && old.matches(selection.opening, Some(&selection.path))
                            && self.lifecycle.sql_owners.get(&project) == Some(&route.namespace)
                    })
                    .map(|old| old.generation)
                    .unwrap_or_else(|| self.next());
                if let Some(runtime) = self.lifecycle.runtimes.get_mut(&route.namespace)
                    && self
                        .view
                        .sql_dialects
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
        self.lifecycle.sql_owners = owners;
        if self.view.sql_dialects != selected {
            self.view.sql_dialects = selected;
            self.changed = true;
        }
    }

    /// Select an available package namespace, keeping an explicit choice even if its plugin is absent.
    pub(super) fn sql_provider(&self, project: u64) -> Option<&str> {
        let preferred = self.sql_dialects.preferred(project);
        self.records
            .iter()
            .filter(|(namespace, record)| {
                let manifest = &record.release.manifest;
                record.enabled
                    && record.grants.contains(&Permission::ReadDocument)
                    && preferred.is_none_or(|dialect| dialect == manifest.id)
                    && manifest.modules.iter().any(|module| {
                        is_dialect_module(&manifest.id, module)
                            && module.wasm.is_some()
                            && self.config.rule(project, namespace, &module.id)
                                != Some(&config::Rule::Never)
                    })
                    && self.store.compatibility().check(manifest).is_ok()
            })
            .min_by_key(|(namespace, record)| {
                let id = record.release.manifest.id.as_str();
                (id != "postgresql", id, namespace.as_str())
            })
            .map(|(namespace, _)| namespace.as_str())
    }
}
