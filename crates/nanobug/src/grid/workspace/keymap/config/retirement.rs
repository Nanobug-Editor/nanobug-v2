//! A confirmed removal invalidates saved choices, including unopened projects.
use super::{
    BTreeMap, BTreeSet, Catalog, Configuration, Deserialize, Document, HostRegistry, Layer, Path,
    PathBuf, Problem, Settings, fs, read, sequences, settings,
};
use std::io;

fn regular_entry(path: &Path) -> io::Result<fs::Metadata> {
    let metadata = fs::symlink_metadata(path)?;
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        use windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;
        if metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return Err(io::ErrorKind::InvalidInput.into());
        }
    }
    if metadata.is_file() || metadata.is_dir() {
        Ok(metadata)
    } else {
        Err(io::ErrorKind::InvalidInput.into())
    }
}

// The project directory can itself be redirected, even when its entries are regular.
fn check_projects(data: &Path) -> io::Result<()> {
    for directory in [data, &data.join("keymaps"), &data.join("keymaps/projects")] {
        if !regular_entry(directory)?.is_dir() {
            return Err(io::ErrorKind::NotADirectory.into());
        }
    }
    Ok(())
}

// A cached choice can outlive the file, its directory or the lock sidecar.
fn update_selection(
    data: &Path,
    path: &Path,
    project: bool,
    edit: impl FnOnce(&mut toml_edit::DocumentMut) -> anyhow::Result<bool>,
) -> anyhow::Result<()> {
    if project {
        check_projects(data)?;
    } else {
        regular_entry(data)?;
    }
    match regular_entry(path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        other => anyhow::ensure!(other?.is_file()),
    }
    match regular_entry(&path.with_extension("lock")) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        other => anyhow::ensure!(other?.is_file()),
    }
    settings::update(path, edit)
}

#[derive(Deserialize)]
struct Selection {
    profile: Option<String>,
}

#[derive(Clone, Default, PartialEq)]
pub(super) struct UnreadProjects {
    directory: ProfileScope,
    files: BTreeMap<PathBuf, ProfileScope>,
}

// Only the initial scan can retire arbitrary missing local profiles. Later
// withdrawals apply to specific names, including confirmed plugin removals.
#[derive(Clone, Default, PartialEq)]
struct ProfileScope {
    all_local: bool,
    removed: BTreeSet<String>,
}

impl ProfileScope {
    fn includes(&self, id: &str) -> bool {
        self.removed.contains(id) || (self.all_local && !id.starts_with("plugin."))
    }

    fn extend(&mut self, all_local: bool, removed: &BTreeSet<String>) {
        self.all_local |= all_local;
        self.removed.extend(removed.iter().cloned());
    }

    fn is_empty(&self) -> bool {
        !self.all_local && self.removed.is_empty()
    }
}

impl UnreadProjects {
    // A project switch reads just this file. Consume its outstanding check
    // before a returning declaration can discard evidence of the old choice.
    fn finish_read(&mut self, path: &Path, doc: Option<&Document>) -> Option<String> {
        let previous = self.files.remove(path);
        let id = doc?.profile.as_ref()?;
        // Cached local choices are checked against the latest complete listing.
        (id.starts_with("plugin.")
            && (self.directory.includes(id) || previous.is_some_and(|scope| scope.includes(id))))
        .then(|| id.clone())
    }

    // A choice we have never been able to read may be a fresh selection.
    // Only a known old selection may remain blocked after restoration.
    pub(super) fn forget_restored(&mut self, plugins: &nanobug::plugins::keymaps::Contributions) {
        let retain = |check: &mut ProfileScope| {
            check.removed.retain(|id| !plugins.declares_profile(id));
            !check.is_empty()
        };
        retain(&mut self.directory);
        self.files.retain(|_, check| retain(check));
    }

    fn scan(
        &mut self,
        data: &Path,
        active: Option<(&Path, ProjectRead)>,
        errors: &mut Vec<Problem>,
        mut found: impl FnMut(&Path, String),
    ) {
        if self.directory.is_empty() && self.files.is_empty() {
            return;
        }
        let projects = data.join("keymaps/projects");
        if let Err(error) = check_projects(data) {
            if error.kind() == io::ErrorKind::NotFound {
                *self = Self::default();
            } else {
                errors.push(Problem::read(&projects));
            }
            return;
        }
        let entries = if self.directory.is_empty() {
            None
        } else {
            match fs::read_dir(&projects) {
                Ok(entries) => Some(entries),
                Err(_) => return errors.push(Problem::read(&projects)),
            }
        };
        let mut pending = std::mem::take(&mut self.files);
        let mut inspect = |path: &Path, mut previous: ProfileScope, errors: &mut Vec<Problem>| {
            if let Some((current, read)) = active
                && current == path
            {
                // The active project's last good cache does not imply this read succeeded.
                if matches!(read, ProjectRead::Failed) {
                    previous.extend(self.directory.all_local, &self.directory.removed);
                    self.files.insert(path.to_owned(), previous);
                }
                return;
            }
            match read_selection(path) {
                Ok(Some(Selection { profile: Some(id) }))
                    if self.directory.includes(&id) || previous.includes(&id) =>
                {
                    found(path, id);
                }
                Err(error) => {
                    previous.extend(self.directory.all_local, &self.directory.removed);
                    self.files.insert(path.to_owned(), previous);
                    errors.push(error);
                }
                _ => {}
            }
        };
        // A new withdrawal and a failed older read can affect the same file.
        // Read it once, preserving both reasons if it is still unavailable.
        let mut complete = true;
        if let Some(entries) = entries {
            for entry in entries {
                let Ok(entry) = entry else {
                    complete = false;
                    errors.push(Problem::read(&projects));
                    continue;
                };
                let path = entry.path();
                inspect(&path, pending.remove(&path).unwrap_or_default(), errors);
            }
        }
        for (path, previous) in pending {
            inspect(&path, previous, errors);
        }
        if complete {
            self.directory = ProfileScope::default();
        }
    }
}

fn read_selection(path: &Path) -> Result<Option<Selection>, Problem> {
    if path.extension().is_none_or(|ext| ext != "toml")
        || !path
            .file_stem()
            .and_then(|s| s.to_str())
            .is_some_and(|name| name.len() == 64 && name.bytes().all(|b| b.is_ascii_hexdigit()))
    {
        return Ok(None);
    }
    // Do not validate an unopened project's commands against the active project.
    match regular_entry(path) {
        Ok(meta) if meta.is_file() => read(path, |_, _| Ok(())),
        Ok(_) => Ok(None),
        Err(error)
            if matches!(
                error.kind(),
                io::ErrorKind::NotFound | io::ErrorKind::InvalidInput
            ) =>
        {
            Ok(None)
        }
        Err(_) => Err(Problem::read(path)),
    }
}

pub(super) enum LocalScan {
    Initial,
    Refresh,
    None,
}

#[derive(Clone, Copy)]
pub(super) enum ProjectRead {
    Skipped,
    Complete,
    Failed,
}

impl Configuration {
    /// A successful local listing can also confirm a choice went missing while closed.
    /// Plugin startup and a damaged profile must never be interpreted as removal.
    pub(super) fn record_removed_profiles(
        &mut self,
        removed: &BTreeSet<String>,
        scan: LocalScan,
        project_read: ProjectRead,
        errors: &mut Vec<Problem>,
    ) {
        let Some(data) = &self.data else { return };
        let active = self
            .active
            .as_ref()
            .filter(|_| !matches!(project_read, ProjectRead::Skipped))
            .map(|(_, path)| (path.as_path(), project_read));
        if let Some((path, ProjectRead::Complete)) = active
            && let Some(id) = self
                .unread_projects
                .finish_read(path, self.projects.get(path))
        {
            self.retired.insert(path.to_owned(), id);
        }
        let retired = |id: &str| {
            removed.contains(id)
                || (self.profile_scan_complete
                    && id != "builtin"
                    && !id.starts_with("plugin.")
                    && self
                        .profiles
                        .get(id)
                        .is_none_or(|doc| doc.enabled == Some(false))
                    && !self.broken_profiles.contains(id))
        };
        if let Some(id) = &self.global.profile
            && retired(id)
        {
            self.retired.insert(data.join("settings.toml"), id.clone());
        }
        for (path, doc) in &self.projects {
            if let Some(id) = &doc.profile
                && retired(id)
            {
                self.retired.insert(path.clone(), id.clone());
            }
        }
        if matches!(scan, LocalScan::None) && removed.is_empty() {
            return;
        }
        self.unread_projects
            .directory
            .extend(matches!(scan, LocalScan::Initial), removed);
        self.unread_projects.scan(data, active, errors, |path, id| {
            // Only explicitly withdrawn plugin ids are included in the scan.
            // Re-evaluate local ids against the latest complete profile list.
            if id.starts_with("plugin.") || retired(&id) {
                self.retired.insert(path.to_owned(), id);
            }
        });
    }

    pub(super) fn selected_profile(&self) -> Option<&str> {
        let local = self.local().and_then(|doc| doc.profile.as_deref());
        let selected = local.or(self.global.profile.as_deref())?;
        if self.retired.is_empty() {
            return Some(selected);
        }
        let pending = if local.is_some() {
            self.retired.get(&self.active.as_ref()?.1)
        } else {
            self.retired.get(&self.data.as_ref()?.join("settings.toml"))
        };
        pending.is_none_or(|id| id != selected).then_some(selected)
    }

    /// Recheck the choice under the settings lock. A missed write only blocks
    /// that file's old selection, never a fresh choice in another project.
    pub(super) fn retire_profiles(&mut self, registry: &HostRegistry, errors: &mut Vec<Problem>) {
        if self.retired.is_empty() {
            return;
        }
        let Some(data) = &self.data else { return };
        let global = data.join("settings.toml");
        for (path, previous) in std::mem::take(&mut self.retired) {
            let project = path != global;
            let write = update_selection(data, &path, project, |doc| {
                let entry = if project {
                    doc.get_mut("profile")
                } else {
                    doc.get_mut("keymap")
                        .and_then(|table| table.get_mut("profile"))
                };
                let Some(value) = entry
                    .and_then(toml_edit::Item::as_value_mut)
                    .filter(|v| v.as_str() == Some(&previous))
                else {
                    return Ok(false);
                };
                let decor = value.decor().clone();
                *value = "builtin".into();
                *value.decor_mut() = decor;
                if project {
                    let current: Document = toml::from_str(&doc.to_string())?;
                    self.validate_project(data, &path, &current, registry)?;
                } else {
                    toml::from_str::<Settings>(&doc.to_string())?;
                }
                Ok(true)
            });
            if write.is_err() {
                errors.push(Problem::write(&path));
                self.retired.insert(path, previous);
                continue;
            }
            let cached = if project {
                self.projects.get_mut(&path).map(|doc| &mut doc.profile)
            } else {
                Some(&mut self.global.profile)
            };
            if let Some(choice) = cached.filter(|choice| choice.as_ref() == Some(&previous)) {
                *choice = Some("builtin".into());
            }
        }
    }

    fn validate_project(
        &self,
        data: &Path,
        path: &Path,
        doc: &Document,
        registry: &HostRegistry,
    ) -> anyhow::Result<()> {
        // Local composites may shadow a global command with a different schema.
        let scoped;
        let registry = if self
            .active
            .as_ref()
            .is_none_or(|(_, active)| active != path)
            && doc.bindings.iter().any(|entry| {
                entry
                    .command
                    .as_deref()
                    .is_some_and(|id| id.starts_with("user."))
            }) {
            let file = path
                .file_name()
                .ok_or_else(|| anyhow::anyhow!("missing project file name"))?;
            let commands = data.join("commands/projects").join(file);
            let local = read::<Catalog>(&commands, |_, _| Ok(()))
                .map_err(|_| anyhow::anyhow!("invalid project commands"))?
                .unwrap_or_default();
            scoped = sequences::compile(registry, self.commands.active_catalogs().0, &local)?;
            &scoped
        } else {
            registry
        };
        for entry in &doc.bindings {
            entry.validate(registry, Layer::Project, true)?;
        }
        Ok(())
    }
}
