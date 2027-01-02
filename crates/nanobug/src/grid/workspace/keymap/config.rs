//! The editor reads user bindings only from its own local data directory.
use super::{
    Binding, Context, Keymap, Window, Workspace, defaults,
    storage::{Change, Problem, read},
};
use crate::grid::workspace::command_bus::HostRegistry;
use nanobug::commands::{CommandResult, Failure, composites::Catalog};
use nanobug::{app_data::settings, filesystem::normalized_path, shortcuts::bindings::Layer};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    num::{NonZeroU32, NonZeroUsize},
    path::{Path, PathBuf},
};

#[derive(Default, Deserialize)]
struct Settings {
    #[serde(default)]
    keymap: Preferences,
}

#[derive(Clone, Default, Deserialize, Serialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
struct Preferences {
    profile: Option<String>,
    vim: Option<bool>,
    macro_max_depth: Option<NonZeroUsize>,
    macro_max_events: Option<NonZeroUsize>,
    macro_timeout_ms: Option<NonZeroU32>,
}

#[derive(Clone, Default, Deserialize, Serialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
struct Document {
    profile: Option<String>,
    vim: Option<bool>,
    enabled: Option<bool>,
    bindings: Vec<Entry>,
}

pub(in crate::grid::workspace) mod batch;
mod entry;
mod migration;
mod retirement;
pub(in crate::grid::workspace) mod sequences;
mod transfer;
pub(in crate::grid::workspace) use crate::grid::keymap::{Entry, Location};

impl Document {
    fn read(path: &Path, layer: Layer, registry: &HostRegistry) -> Result<Option<Self>, Problem> {
        read(path, |document: &Self, text| {
            if layer != Layer::Project && (document.profile.is_some() || document.vim.is_some()) {
                return Err(Problem::invalid(path, text, 0));
            }
            for (index, entry) in document.bindings.iter().enumerate() {
                if let Err(error) = entry.validate(registry, layer, true) {
                    return Err(Problem::binding(
                        path,
                        text,
                        index,
                        error.field.as_deref().unwrap_or("args"),
                    ));
                }
            }
            Ok(())
        })
    }
}

#[derive(Clone, Default, PartialEq)]
pub(super) struct Configuration {
    pub(super) data: Option<PathBuf>,
    global: Preferences,
    commands: sequences::Sources,
    user: Document,
    /// Read-only overrides until an interrupted migration can write the user file.
    legacy: Document,
    session: Document,
    profiles: BTreeMap<String, Document>,
    profile_scan_complete: bool,
    broken_profiles: BTreeSet<String>,
    unread_projects: retirement::UnreadProjects,
    retired: BTreeMap<PathBuf, String>,
    projects: BTreeMap<PathBuf, Document>,
    active: Option<(u64, PathBuf)>,
}

fn project_file(data: &Path, root: &Path) -> PathBuf {
    let root = normalized_path(root);
    let key = Sha256::digest(root.as_os_str().as_encoded_bytes());
    data.join("keymaps/projects").join(format!("{key:x}.toml"))
}

impl Configuration {
    pub(super) fn load(
        &mut self,
        changes: Change,
        registry: &HostRegistry,
    ) -> (Vec<Problem>, Option<HostRegistry>) {
        let mut errors = Vec::new();
        let Some(data) = self.data.as_ref() else {
            return (errors, None);
        };
        // A reader in a different window must never assemble a mixed snapshot
        // from the individual rename events of one multi-file commit.
        let Ok(_guard) = batch::lock(data) else {
            errors.push(Problem::read(&data.join("keymaps/configuration.lock")));
            let replacement = self
                .commands
                .switch_cached(data, self.active.as_ref(), registry);
            return (errors, replacement);
        };
        let replacement =
            self.commands
                .load(data, self.active.as_ref(), changes, registry, &mut errors);
        let registry = replacement.as_ref().unwrap_or(registry);
        if changes.has(Change::SETTINGS) {
            match read::<Settings>(&data.join("settings.toml"), |_, _| Ok(())) {
                Ok(value) => self.global = value.unwrap_or_default().keymap,
                Err(error) => errors.push(error),
            }
        }
        if changes.has(Change::USER) {
            match Document::read(&data.join("keymaps/user.toml"), Layer::User, registry) {
                Ok(value) => self.user = value.unwrap_or_default(),
                Err(error) => errors.push(error),
            }
        }
        let had_complete_scan = self.profile_scan_complete;
        let mut removed = BTreeSet::new();
        if changes.has(Change::PROFILES) {
            let profiles = data.join("keymaps/profiles");
            self.profile_scan_complete = false;
            match fs::read_dir(&profiles) {
                Ok(entries) => {
                    let mut next = BTreeMap::new();
                    let mut broken = BTreeSet::new();
                    let mut complete = true;
                    for file in entries {
                        let Ok(file) = file else {
                            complete = false;
                            errors.push(Problem::read(&profiles));
                            break;
                        };
                        let path = file.path();
                        if path.extension().is_some_and(|ext| ext == "toml")
                            && let Some(name) = path.file_stem().and_then(|name| name.to_str())
                            && name != "builtin"
                            && !name.starts_with("plugin.")
                        {
                            // A name seen in the listing but lost before opening is
                            // inconclusive until the next complete directory event.
                            match Document::read(&path, Layer::Profile, registry)
                                .and_then(|doc| doc.ok_or_else(|| Problem::read(&path)))
                            {
                                Ok(doc) => {
                                    next.insert(name.to_owned(), doc);
                                }
                                Err(error) => {
                                    errors.push(error);
                                    broken.insert(name.to_owned());
                                    if let Some(previous) = self.profiles.get(name) {
                                        next.insert(name.to_owned(), previous.clone());
                                    }
                                }
                            }
                        }
                    }
                    if complete {
                        self.profile_scan_complete = true;
                        // A damaged file seen at startup has no cached document.
                        // Recheck its id once we can confirm its state.
                        removed.extend(
                            self.profiles
                                .iter()
                                .filter(|(_, previous)| previous.enabled != Some(false))
                                .map(|(id, _)| id)
                                .chain(self.broken_profiles.difference(&broken))
                                .filter(|id| {
                                    next.get(*id).is_none_or(|doc| doc.enabled == Some(false))
                                })
                                .cloned(),
                        );
                        self.broken_profiles = broken;
                        self.profiles = next;
                    }
                }
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                    self.profile_scan_complete = true;
                    removed.append(&mut self.broken_profiles);
                    removed.extend(self.profiles.keys().cloned());
                    self.profiles.clear();
                }
                Err(_) => errors.push(Problem::read(&profiles)),
            }
        }
        let mut project_read = retirement::ProjectRead::Skipped;
        if changes.has(Change::PROJECT)
            && let Some((_, path)) = &self.active
        {
            project_read = retirement::ProjectRead::Complete;
            match Document::read(path, Layer::Project, registry) {
                Ok(Some(doc)) => {
                    self.projects.insert(path.clone(), doc);
                }
                Ok(None) => {
                    self.projects.remove(path);
                }
                Err(error) => {
                    project_read = retirement::ProjectRead::Failed;
                    errors.push(error);
                }
            }
        }
        let scan = if !changes.has(Change::PROFILES) || !self.profile_scan_complete {
            retirement::LocalScan::None
        } else if had_complete_scan {
            retirement::LocalScan::Refresh
        } else {
            retirement::LocalScan::Initial
        };
        self.record_removed_profiles(&removed, scan, project_read, &mut errors);
        (errors, replacement)
    }

    fn local(&self) -> Option<&Document> {
        self.projects.get(&self.active.as_ref()?.1)
    }

    pub(super) fn writable(&self, project: bool) -> bool {
        self.data.is_some() && (!project || self.active.is_some())
    }

    pub(super) fn preference(
        &self,
        registry: &HostRegistry,
        project: bool,
        name: &str,
        value: Option<toml_edit::Value>,
    ) -> anyhow::Result<()> {
        if project {
            let (_, path) = self
                .active
                .as_ref()
                .ok_or_else(|| anyhow::anyhow!("project_unavailable"))?;
            settings::update(path, |doc| {
                let current: Document = toml::from_str(&doc.to_string())?;
                anyhow::ensure!(
                    current == self.local().cloned().unwrap_or_default(),
                    "changed preferences"
                );
                for entry in &current.bindings {
                    entry.validate(registry, Layer::Project, true)?;
                }
                settings::edit_fields(doc, &[(&[name], value)], None)
            })
        } else {
            let data = self
                .data
                .as_ref()
                .ok_or_else(|| anyhow::anyhow!("data_unavailable"))?;
            settings::update(&data.join("settings.toml"), |doc| {
                let current: Settings = toml::from_str(&doc.to_string())?;
                anyhow::ensure!(current.keymap == self.global, "changed preferences");
                settings::edit_fields(doc, &[(&["keymap", name], value)], None)
            })
        }
    }
}

impl Workspace {
    pub(in crate::grid::workspace) fn keymap_preferences(
        &self,
        scope: Location,
    ) -> (Option<&str>, Option<bool>, bool) {
        let c = &self.keymap.config;
        match scope {
            Location::Global => (
                Some(c.global.profile.as_deref().unwrap_or("builtin")),
                Some(c.global.vim.unwrap_or(true)),
                c.user.enabled != Some(false),
            ),
            Location::Project => (
                c.local().and_then(|d| d.profile.as_deref()),
                c.local().and_then(|d| d.vim),
                c.local().is_none_or(|d| d.enabled != Some(false)),
            ),
            Location::Session => (None, None, true),
        }
    }

    pub(in crate::grid::workspace) fn keymap_source(&self, scope: Location) -> Option<String> {
        Some(match scope {
            Location::Global => "keymaps/user.toml".into(),
            Location::Project => format!(
                "keymaps/projects/{}",
                self.keymap
                    .config
                    .active
                    .as_ref()?
                    .1
                    .file_name()?
                    .to_string_lossy()
            ),
            Location::Session => "session".into(),
        })
    }

    pub(in crate::grid::workspace) fn macro_limits(&self) -> super::super::macros::Limits {
        let settings = &self.keymap.config.global;
        super::super::macros::Limits {
            depth: settings.macro_max_depth.map_or(16, NonZeroUsize::get),
            events: settings.macro_max_events.map_or(10_000, NonZeroUsize::get),
            timeout: std::time::Duration::from_millis(
                settings
                    .macro_timeout_ms
                    .map_or(30_000, NonZeroU32::get)
                    .into(),
            ),
        }
    }

    pub(in crate::grid::workspace) fn keymap_profiles(&self) -> impl Iterator<Item = &str> {
        std::iter::once("builtin")
            .chain(
                self.keymap
                    .config
                    .profiles
                    .iter()
                    .filter(|(_, doc)| doc.enabled != Some(false))
                    .map(|(name, _)| name.as_str()),
            )
            .chain(self.keymap.contributions.profiles())
    }

    pub(in crate::grid::workspace) fn start_keymaps(
        &mut self,
        data: Option<PathBuf>,
        journal: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.keymap.config.data = data;
        self.keymap.config.active = self.keymap_project();
        self.watch_keymaps(window, cx);
        self.refresh_keymap(window, cx);
        if let Some(journal) = journal {
            self.migrate_plugin_shortcuts(&journal, window, cx);
        }
    }

    fn keymap_project(&self) -> Option<(u64, PathBuf)> {
        let project = self
            .projects
            .active_project()
            .filter(|p| p.manager.is_some())?;
        Some((
            project.plugin_scope,
            project_file(self.keymap.config.data.as_ref()?, &project.root),
        ))
    }

    pub(in crate::grid::workspace) fn sync_keymap_project(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let active = self.keymap_project();
        if active != self.keymap.config.active {
            self.keymap.config.active = active;
            self.refresh_keymap_part(Change::PROJECT, window, cx);
        }
    }

    pub(in crate::grid::workspace) fn refresh_keymap(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.refresh_keymap_part(Change::ALL, window, cx);
    }

    pub(super) fn refresh_keymap_part(
        &mut self,
        changed: Change,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (errors, registry) = self.keymap.config.load(changed, &self.command_registry);
        if let Some(next) = registry {
            self.command_registry = next.into();
        }
        self.publish_keymap(window, cx);
        self.report_keymap_errors(errors, window, cx);
    }

    pub(in crate::grid::workspace) fn publish_keymap(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.flush_pending_text(window, cx);
        let was_vim = self.keymap.vim_enabled;
        self.keymap.generation = self.keymap.generation.wrapping_add(1);
        let mut errors = Vec::new();
        let removed = self.keymap.contributions.take_retired();
        // One package update can restore a declaration and withdraw another.
        self.keymap
            .config
            .unread_projects
            .forget_restored(&self.keymap.contributions);
        if !removed.is_empty() {
            self.keymap.config.record_removed_profiles(
                &removed,
                retirement::LocalScan::None,
                retirement::ProjectRead::Skipped,
                &mut errors,
            );
        }
        self.keymap
            .config
            .retire_profiles(&self.command_registry, &mut errors);
        self.report_keymap_errors(errors, window, cx);
        self.keymap.profile = self
            .keymap
            .config
            .selected_profile()
            .filter(|selected| self.keymap_profiles().any(|id| id == *selected))
            .unwrap_or("builtin")
            .into();
        let state = &mut self.keymap;
        let config = &state.config;
        let local = config.local();
        let (global, project) = config.commands.active_catalogs();
        let graph = transfer::Graph::new(&self.command_registry, global, project);
        state.pending_commands = graph.pending_commands();
        let selected = state.profile.as_ref();
        state.vim_enabled = local
            .and_then(|doc| doc.vim)
            .or(config.global.vim)
            .unwrap_or(true);
        state.project_enabled = local.is_some_and(|doc| doc.enabled != Some(false));
        let mut keys = defaults();
        keys.extend(self.activity.plugin_bindings());
        let mut overridden = BTreeSet::new();
        for (file, layer, legacy) in [
            (config.profiles.get(selected), Layer::Profile, false),
            (Some(&config.user), Layer::User, false),
            (Some(&config.legacy), Layer::User, true),
            (local, Layer::Project, false),
            (Some(&config.session), Layer::Session, false),
        ] {
            let Some(file) = file.filter(|f| f.enabled != Some(false) || layer == Layer::Project)
            else {
                continue;
            };
            let source = match layer {
                Layer::Profile => format!("keymaps/profiles/{selected}.toml"),
                Layer::User if legacy => "plugins/config/global.json".into(),
                Layer::User => "keymaps/user.toml".into(),
                Layer::Project => {
                    let (_, path) = config.active.as_ref().expect("project binding owner");
                    format!(
                        "keymaps/projects/{}",
                        path.file_name().unwrap().to_string_lossy()
                    )
                }
                Layer::Session => "session".into(),
                _ => unreachable!("defaults already carry their owner"),
            };
            for (index, entry) in file.bindings.iter().enumerate() {
                if legacy
                    && config
                        .user
                        .bindings
                        .iter()
                        .any(|row| row.command == entry.command)
                {
                    continue;
                }
                if entry.replace_default {
                    if entry.enabled != Some(false) {
                        overridden.extend(entry.command.iter());
                    }
                    if entry.unbind {
                        continue;
                    }
                }
                let mut key = entry.compile(layer).expect("validated binding");
                if entry.replace_default {
                    let id = entry.command.as_deref().expect("validated migrated key");
                    key.command_scope = Some(self.plugins.legacy_binding_scope(id, &key).into());
                    key.text.get_or_insert(false);
                }
                // A blocked import still reserves the key. Do not allow a lower
                // priority action to run when the user tries a pending binding.
                if graph.pending_binding(entry)
                    || entry
                        .command
                        .as_ref()
                        .is_some_and(|id| state.pending_commands.contains(id))
                {
                    key.command = None;
                    key.args = serde_json::json!({});
                    key.primary = false;
                }
                key.origin = Some(format!("{source}#{}", index + 1));
                match layer {
                    Layer::Profile => key.profile = Some(selected.into()),
                    Layer::Project => key.project = config.active.as_ref().map(|(id, _)| *id),
                    _ => {}
                }
                keys.push(key);
            }
        }
        keys.extend(
            state
                .contributions
                .bindings(selected)
                .filter(|key| {
                    key.layer != Layer::Plugin
                        || key
                            .command
                            .as_ref()
                            .is_none_or(|id| !overridden.contains(id))
                })
                .cloned(),
        );
        // Apply the provider guard to user overrides and imported profiles too.
        for key in &mut keys {
            Self::scope_picker_binding(key);
            if let Some(scope) = key
                .command
                .as_deref()
                .and_then(|id| self.plugins.preview_binding_scope(id))
            {
                key.command_scope = Some(scope.into());
                key.text = Some(false);
            }
        }
        if !self.keymap.vim_enabled {
            keys.retain(|key| {
                !key.command
                    .as_deref()
                    .is_some_and(|id| self.vim_command_disabled(id))
            });
        }
        if was_vim != self.keymap.vim_enabled {
            self.stop_macro(Failure::cancelled(), window, cx);
            self.finish_text_input(window, cx);
            self.mapping_timer = None;
            self.keymap.vim_prefix = None;
            if !self.keymap.vim_enabled {
                self.finish_editor_sleep(true, window, cx);
                self.command_window = None;
                if self
                    .vim_menu
                    .as_ref()
                    .is_some_and(|menu| menu.has_vim_entries())
                {
                    self.vim_menu = None;
                }
            }
        }
        if let Some(project) = self.projects.active_project_mut() {
            for editor in project.editors_mut() {
                editor.set_vim_enabled(self.keymap.vim_enabled);
            }
        }
        self.sync_auxiliary_editing();
        self.replace_keymap(Keymap::new(keys), cx);
        self.refresh_plugin_shortcut_labels();
        if was_vim != self.keymap.vim_enabled {
            self.sync_text_input(window, cx);
        }
        cx.notify();
    }
}

pub(in crate::grid::workspace) mod edit;
