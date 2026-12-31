//! Project files live in the local profile. Never load an executable recipe from a checkout.
use super::{
    BTreeMap, Catalog, Change, CommandResult, HostRegistry, Path, PathBuf, Problem, Workspace, read,
};
use std::{collections::BTreeSet, sync::Arc};
mod dependencies;
pub(in crate::grid::workspace) mod profile;

#[derive(Clone, Default, PartialEq)]
struct Source {
    catalog: Catalog,
    text: Option<Arc<str>>,
}

impl Source {
    fn load(path: &Path) -> Result<Self, Problem> {
        let mut text = None;
        let catalog = read(path, |_, raw| {
            text = Some(Arc::from(raw));
            Ok(())
        })?
        .unwrap_or_default();
        Ok(Self { catalog, text })
    }

    fn problem(&self, path: &Path, error: &nanobug::commands::Failure) -> Problem {
        Problem::composite(
            path,
            self.text.as_deref().unwrap_or_default(),
            error.field.as_deref(),
        )
    }
}

#[derive(Clone, Default, PartialEq)]
pub(super) struct Sources {
    global: Source,
    projects: BTreeMap<PathBuf, Source>,
    active: Option<PathBuf>,
}

// Plugin commands are published after the editor loads its own profile. A
// missing package or late runtime must not hide unrelated local commands.
fn published_catalog<'a>(
    registry: &HostRegistry,
    catalog: &'a Catalog,
) -> std::borrow::Cow<'a, Catalog> {
    let mut prepared = std::borrow::Cow::Borrowed(catalog);
    for step in catalog.commands.iter().flat_map(|command| &command.steps) {
        if nanobug::plugins::package::command_namespace(&step.command).is_some()
            && registry.definition(&step.command).is_none()
        {
            prepared.to_mut().missing.insert(step.command.clone());
        }
    }
    prepared
}

pub(super) fn compile(
    registry: &HostRegistry,
    global: &Catalog,
    local: &Catalog,
) -> CommandResult<HostRegistry> {
    if local.commands.is_empty() {
        return Workspace::registry_with_composites(registry, &published_catalog(registry, global));
    }
    Ok(compile_project(registry, global, local)?.0)
}

// Keep the inherited IDs from the global pass. A broken project override can
// suspend a caller in the merged registry until that override is removed.
fn compile_project(
    registry: &HostRegistry,
    global: &Catalog,
    local: &Catalog,
) -> CommandResult<(HostRegistry, BTreeSet<String>)> {
    let global = published_catalog(registry, global);
    // A local command with a matching ID cannot repair a missing global
    // dependency. Only globally viable definitions participate in the overlay.
    let mut inherited = global
        .compile(registry)?
        .into_iter()
        .map(|plan| plan.definition().id.clone())
        .collect::<BTreeSet<_>>();
    let shadows = local
        .commands
        .iter()
        .map(|item| &item.id)
        .collect::<BTreeSet<_>>();
    let mut merged = local.clone();
    merged.missing.extend(global.missing.iter().cloned());
    for item in &global.commands {
        if shadows.contains(&item.id) {
            inherited.remove(&item.id);
            continue;
        }
        if inherited.contains(&item.id) {
            merged.commands.push(item.clone());
        } else {
            merged.missing.insert(item.id.clone());
        }
    }
    let next =
        Workspace::registry_with_composites(registry, &published_catalog(registry, &merged))?;
    Ok((next, inherited))
}

impl Sources {
    pub(super) fn active_catalogs(&self) -> (&Catalog, Option<&Catalog>) {
        (
            &self.global.catalog,
            self.active
                .as_ref()
                .and_then(|path| self.projects.get(path))
                .map(|source| &source.catalog),
        )
    }

    // When a profile lock is inaccessible only an already-validated, cached
    // source may be reused. Never carry a previous project's commands forward.
    pub(super) fn switch_cached(
        &mut self,
        data: &Path,
        project: Option<&(u64, PathBuf)>,
        registry: &HostRegistry,
    ) -> Option<HostRegistry> {
        let active = project
            .and_then(|(_, path)| path.file_name())
            .map(|file| data.join("commands/projects").join(file));
        if active == self.active {
            return None;
        }
        self.active = active;
        let local = self
            .active
            .as_ref()
            .and_then(|p| self.projects.get(p))
            .cloned()
            .unwrap_or_default();
        compile(registry, &self.global.catalog, &local.catalog)
            .or_else(|_| {
                Workspace::registry_with_composites(
                    registry,
                    &published_catalog(registry, &self.global.catalog),
                )
            })
            .or_else(|_| Workspace::registry_with_composites(registry, &Catalog::default()))
            .ok()
    }

    pub(super) fn load(
        &mut self,
        data: &Path,
        project: Option<&(u64, PathBuf)>,
        changes: Change,
        registry: &HostRegistry,
        errors: &mut Vec<Problem>,
    ) -> Option<HostRegistry> {
        let active = project
            .and_then(|(_, path)| path.file_name())
            .map(|file| data.join("commands/projects").join(file));
        let switched = self.active != active;
        if !switched && !changes.has(Change::COMMANDS) {
            return None;
        }
        let path = data.join("commands/user.toml");
        let mut global = self.global.clone();
        if changes.has(Change::COMMANDS) {
            match Source::load(&path) {
                Err(error) => errors.push(error),
                Ok(file) if file != self.global => {
                    // A currently open project must not make a global reference valid.
                    match published_catalog(registry, &file.catalog).compile(registry) {
                        Ok(_) => global = file,
                        Err(e) => errors.push(file.problem(&path, &e)),
                    }
                }
                Ok(_) => {}
            }
        }
        let previous = active
            .as_ref()
            .and_then(|p| self.projects.get(p))
            .cloned()
            .unwrap_or_default();
        let local = match active.as_ref().map(|p| Source::load(p)).transpose() {
            Ok(file) => file.unwrap_or_default(),
            Err(problem) => {
                errors.push(problem);
                previous.clone()
            }
        };
        if !switched && global == self.global && local == previous {
            return None;
        }
        let (next, applied) = match compile(registry, &global.catalog, &local.catalog) {
            Ok(next) => (next, local),
            Err(error) => {
                if let Some(p) = &active {
                    errors.push(local.problem(p, &error));
                } else {
                    errors.push(global.problem(&path, &error));
                }
                if !switched && self.active.is_some() {
                    return None;
                }
                // Even if the next file is damaged, never leak registrations from
                // the last project. Prefer this project's previous working file.
                match compile(registry, &global.catalog, &previous.catalog) {
                    Ok(next) => (next, previous),
                    Err(_) => (
                        Workspace::registry_with_composites(
                            registry,
                            &published_catalog(registry, &global.catalog),
                        )
                        .unwrap_or_else(|_| {
                            Workspace::registry_with_composites(registry, &Catalog::default())
                                .unwrap()
                        }),
                        Source::default(),
                    ),
                }
            }
        };
        self.global = global;
        self.active = active;
        if let Some(path) = &self.active {
            self.projects.insert(path.clone(), applied);
        }
        Some(next)
    }
}

use super::{Context, Failure, Location, Window};
use nanobug::commands::composites::Composite;

impl Workspace {
    pub(in crate::grid::workspace) fn sequence_registry(
        &self,
        scope: Location,
    ) -> CommandResult<std::borrow::Cow<'_, HostRegistry>> {
        let registry = self.command_registry();
        if scope == Location::Project {
            return Ok(std::borrow::Cow::Borrowed(registry));
        }
        let global = &self.keymap.config.commands.global.catalog;
        Workspace::registry_with_composites(registry, &published_catalog(registry, global))
            .map(std::borrow::Cow::Owned)
    }

    /// Rebuild affected callers on removal and replacement as well as first
    /// publication. A stale plan could otherwise run steps before a missing guest.
    pub(in crate::grid::workspace) fn refresh_plugin_sequences(
        &mut self,
        changed: &std::collections::BTreeSet<String>,
    ) {
        let (global, local) = self.keymap.config.commands.active_catalogs();
        let affected = global
            .commands
            .iter()
            .chain(local.into_iter().flat_map(|catalog| &catalog.commands))
            .flat_map(|command| &command.steps)
            .any(|step| changed.contains(&step.command));
        if !affected {
            return;
        }
        let registry = self.command_registry();
        let empty = Catalog::default();
        if let Ok(next) = compile(registry, global, local.unwrap_or(&empty)) {
            self.command_registry = next.into();
        } else {
            Arc::make_mut(&mut self.command_registry).retire_stale_composites();
        }
    }

    pub(in crate::grid::workspace) fn sequence_catalog(&self, scope: Location) -> Catalog {
        let files = &self.keymap.config.commands;
        match scope {
            Location::Project => files
                .active
                .as_ref()
                .and_then(|p| files.projects.get(p))
                .map(|f| f.catalog.clone())
                .unwrap_or_default(),
            _ => files.global.catalog.clone(),
        }
    }

    pub(in crate::grid::workspace) fn sequence_source(&self, scope: Location) -> Option<String> {
        self.keymap_source(scope)
            .filter(|_| scope != Location::Session)
            .map(|path| path.replacen("keymaps/", "commands/", 1))
    }

    pub(in crate::grid::workspace) fn keymap_generation(&self) -> u64 {
        self.keymap.generation
    }

    pub(in crate::grid::workspace) fn save_sequence(
        &mut self,
        scope: Location,
        original: Option<&str>,
        item: Composite,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> CommandResult<()> {
        let mut profile = self.command_profile(scope == Location::Global)?;
        let (next, _) = profile.layer_mut(scope)?;
        next.missing.remove(&item.id);
        if let Some(id) = original {
            let old = next
                .commands
                .iter_mut()
                .find(|c| c.id == id && id == item.id)
                .ok_or_else(|| Failure::unavailable("stale_keymap"))?;
            *old = item;
        } else {
            next.commands.push(item);
        }
        profile.commit(self, window, cx)
    }

    pub(in crate::grid::workspace) fn promote_sequence(
        &mut self,
        id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> CommandResult<()> {
        let mut profile = self.command_profile(true)?;
        let (local, _) = profile.layer_mut(Location::Project)?;
        let index = local
            .commands
            .iter()
            .position(|c| c.id == id)
            .ok_or_else(|| Failure::unavailable("stale_keymap"))?;
        let promoted = local.commands.remove(index);
        let (global, _) = profile.layer_mut(Location::Global)?;
        global.missing.remove(id);
        global.commands.push(promoted);
        profile.commit(self, window, cx)
    }
}

impl Source {
    fn stage(&self, path: PathBuf, next: &Catalog) -> CommandResult<super::batch::FileEdit> {
        let original = self.text.as_deref().map(str::to_owned);
        let next = if *next == self.catalog {
            original.clone()
        } else {
            Some(
                self.render(next)
                    .map_err(|_| Failure::failed("keymap_write_failed"))?,
            )
        };
        Ok(super::batch::FileEdit {
            path,
            original,
            next,
        })
    }

    fn render(&self, next: &Catalog) -> anyhow::Result<String> {
        let mut document = self
            .text
            .as_deref()
            .unwrap_or_default()
            .parse::<toml_edit::DocumentMut>()?;
        if next.missing != self.catalog.missing {
            if next.missing.is_empty() {
                document.remove("missing");
            } else {
                document["missing"] = toml_edit::value(
                    next.missing
                        .iter()
                        .map(String::as_str)
                        .collect::<toml_edit::Array>(),
                );
            }
        }
        let mut tables = toml_edit::ArrayOfTables::new();
        let previous = document
            .remove("commands")
            .and_then(|v| v.into_array_of_tables().ok())
            .unwrap_or_default();
        let by_id = self
            .catalog
            .commands
            .iter()
            .zip(previous)
            .map(|(item, table)| (item.id.as_str(), (item, table)))
            .collect::<BTreeMap<_, _>>();
        for item in &next.commands {
            let mut table = toml_edit::ser::to_document(item)?.into_table();
            if let Some((old, existing)) = by_id.get(item.id.as_str()) {
                let mut kept = existing.clone();
                for (key, changed) in [
                    ("import_review", item.import_review != old.import_review),
                    ("name", item.name != old.name),
                    ("inputs", item.inputs != old.inputs),
                    ("steps", item.steps != old.steps),
                    ("output", item.output != old.output),
                    ("rollback", item.rollback != old.rollback),
                ] {
                    if changed {
                        if let Some(value) = table.remove(key) {
                            kept.insert(key, value);
                        } else {
                            kept.remove(key);
                        }
                    }
                }
                table = kept;
            }
            tables.push(table);
        }
        if !tables.is_empty() {
            document.insert("commands", toml_edit::Item::ArrayOfTables(tables));
        }
        let raw = document.to_string();
        anyhow::ensure!(toml::from_str::<Catalog>(&raw)? == *next);
        Ok(raw)
    }
}
