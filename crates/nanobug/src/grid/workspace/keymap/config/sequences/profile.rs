//! Snapshot all local command and shortcut owners for a reviewed multi-file edit.
//! Inactive projects are indexed by their own profile file, never by an inferred root.
use super::super::{
    Document, Entry, Layer,
    batch::{self, FileEdit},
};
use super::*;
use sha2::{Digest, Sha256};
use std::{collections::BTreeSet, fs};

#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Owner {
    Global,
    Project(String),
    Profile(String),
    Session,
}

impl Owner {
    fn path(&self, data: &Path, folder: &str) -> PathBuf {
        let dir = data.join(folder);
        match self {
            Self::Global => dir.join("user.toml"),
            Self::Project(file) => dir.join("projects").join(file),
            Self::Profile(file) => dir.join("profiles").join(file),
            Self::Session => unreachable!(),
        }
    }

    pub(super) fn label(&self) -> String {
        match self {
            Self::Global => nanobug::i18n::text("diagnosis.user").into(),
            Self::Session => nanobug::i18n::text("diagnosis.session").into(),
            Self::Profile(file) => format!("{} · {file}", nanobug::i18n::text("diagnosis.profile")),
            Self::Project(file) => format!(
                "{} · {}",
                nanobug::i18n::text("diagnosis.project"),
                file.chars().take(10).collect::<String>()
            ),
        }
    }

    fn layer(&self) -> Layer {
        match self {
            Self::Global => Layer::User,
            Self::Project(_) => Layer::Project,
            Self::Profile(_) => Layer::Profile,
            Self::Session => Layer::Session,
        }
    }
}

#[derive(Clone)]
pub(in crate::grid::workspace) struct Profile {
    root: PathBuf,
    all_projects: bool,
    registry: Arc<HostRegistry>,
    generation: u64,
    pub(super) active: Option<Owner>,
    sources: BTreeMap<Owner, Source>,
    documents: BTreeMap<Owner, (Option<String>, Document)>,
    pub(super) commands: BTreeMap<Owner, Catalog>,
    pub(super) bindings: BTreeMap<Owner, Vec<Entry>>,
}

fn names(folder: &Path) -> CommandResult<Vec<String>> {
    let entries = match fs::read_dir(folder) {
        Ok(files) => files,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(vec![]),
        Err(_) => return Err(Failure::failed("keymap_read_failed")),
    };
    let mut output = vec![];
    for entry in entries {
        let path = entry
            .map_err(|_| Failure::failed("keymap_read_failed"))?
            .path();
        if path.extension().is_some_and(|ext| ext == "toml") {
            let name = path
                .file_name()
                .and_then(|s| s.to_str())
                .ok_or_else(|| Failure::failed("keymap_read_failed"))?;
            output.push(name.to_string());
        }
    }
    Ok(output)
}

fn stale() -> Failure {
    Failure::unavailable("stale_keymap")
}

impl Workspace {
    pub(in crate::grid::workspace) fn command_profile(
        &self,
        all_projects: bool,
    ) -> CommandResult<Profile> {
        let config = &self.keymap.config;
        let data = config
            .data
            .as_deref()
            .ok_or_else(|| Failure::unavailable("keymap_scope_unavailable"))?;
        let _guard = batch::lock(data).map_err(|_| Failure::failed("keymap_read_failed"))?;
        let active = config
            .commands
            .active
            .as_ref()
            .and_then(|p| p.file_name())
            .and_then(|file| file.to_str())
            .map(|file| Owner::Project(file.to_owned()));
        let mut owners = BTreeSet::from([Owner::Global, Owner::Session]);
        owners.extend(active.clone());
        if all_projects {
            for dir in ["commands/projects", "keymaps/projects"] {
                owners.extend(names(&data.join(dir))?.into_iter().map(Owner::Project));
            }
            owners.extend(
                names(&data.join("keymaps/profiles"))?
                    .into_iter()
                    .filter(|file| file != "builtin.toml" && !file.starts_with("plugin."))
                    .map(Owner::Profile),
            );
        }
        let mut sources = BTreeMap::new();
        let mut documents = BTreeMap::new();
        for owner in owners {
            if matches!(owner, Owner::Global | Owner::Project(_)) {
                let path = owner.path(data, "commands");
                let file =
                    Source::load(&path).map_err(|_| Failure::failed("keymap_read_failed"))?;
                let current = if owner == Owner::Global {
                    Some(&config.commands.global)
                } else if Some(&owner) == active.as_ref() {
                    config.commands.projects.get(&path)
                } else {
                    None
                };
                if current.is_some_and(|c| *c != file) {
                    return Err(stale());
                }
                sources.insert(owner.clone(), file);
            }
            if owner == Owner::Session {
                documents.insert(owner, (None, config.session.clone()));
                continue;
            }
            let path = owner.path(data, "keymaps");
            let raw = batch::read_text(&path)?;
            let doc: Document = toml::from_str(raw.as_deref().unwrap_or_default())
                .map_err(|_| Failure::failed("keymap_read_failed"))?;
            let changed = match &owner {
                Owner::Global => doc != config.user,
                Owner::Project(_) if Some(&owner) == active.as_ref() => {
                    doc != config.local().cloned().unwrap_or_default()
                }
                Owner::Profile(name) => {
                    config.profiles.get(name.trim_end_matches(".toml")) != Some(&doc)
                }
                _ => false,
            };
            if changed {
                return Err(stale());
            }
            documents.insert(owner, (raw, doc));
        }
        let commands = sources
            .iter()
            .map(|(owner, file)| (owner.clone(), file.catalog.clone()))
            .collect();
        let bindings = documents
            .iter()
            .map(|(owner, (_, doc))| (owner.clone(), doc.bindings.clone()))
            .collect();
        Ok(Profile {
            root: data.into(),
            all_projects,
            registry: self.command_registry.clone(),
            generation: self.keymap_generation(),
            active,
            sources,
            documents,
            commands,
            bindings,
        })
    }
}

/// Count both declarations and references. A retained key may be the only
/// user of a deleted command, and older files can lack a missing-step marker.
pub(in crate::grid::workspace::keymap::config) fn user_command_ids<'a>(
    commands: impl Iterator<Item = &'a Composite>,
    bindings: impl Iterator<Item = &'a Entry>,
) -> impl Iterator<Item = &'a String> {
    let ids = commands
        .flat_map(|c| std::iter::once(&c.id).chain(c.steps.iter().map(|step| &step.command)));
    ids.chain(bindings.filter_map(|b| b.command.as_ref()))
        .filter(|id| id.starts_with("user."))
}

impl Profile {
    /// A new global ID can collide with an override even in a project that
    /// wasn't part of the export. A retained missing ID is not free either.
    pub(in crate::grid::workspace::keymap::config) fn reserved_command_ids(
        &self,
    ) -> BTreeSet<String> {
        let commands = self.commands.values().flat_map(|catalog| &catalog.commands);
        user_command_ids(commands, self.bindings.values().flatten())
            .chain(self.commands.values().flat_map(|catalog| &catalog.missing))
            .cloned()
            .collect()
    }

    /// Mutate a private copy of both files for one scope. Session overrides have
    /// no command catalog and are deliberately excluded from profile transfer.
    pub(in crate::grid::workspace) fn layer_mut(
        &mut self,
        scope: Location,
    ) -> CommandResult<(&mut Catalog, &mut Vec<Entry>)> {
        let key = self.owner(scope)?;
        Ok((
            self.commands.get_mut(&key).ok_or_else(stale)?,
            self.bindings.get_mut(&key).ok_or_else(stale)?,
        ))
    }

    pub(super) fn owner(&self, scope: Location) -> CommandResult<Owner> {
        match scope {
            Location::Global => Ok(Owner::Global),
            Location::Project => self.active.clone().ok_or_else(stale),
            Location::Session => Ok(Owner::Session),
        }
    }

    pub(in crate::grid::workspace::keymap::config) fn fingerprint(&self) -> [u8; 32] {
        let mut hash = Sha256::new();
        for (owner, file) in &self.sources {
            let path = owner.path(&self.root, "commands");
            hash.update(path.as_os_str().as_encoded_bytes());
            hash.update([0]);
            hash.update([u8::from(file.text.is_some())]);
            hash.update(file.text.as_deref().unwrap_or_default());
            hash.update([0]);
        }
        for (owner, (raw, _)) in &self.documents {
            if owner != &Owner::Session {
                hash.update(
                    owner
                        .path(&self.root, "keymaps")
                        .as_os_str()
                        .as_encoded_bytes(),
                );
                hash.update([0]);
                hash.update([u8::from(raw.is_some())]);
                hash.update(raw.as_deref().unwrap_or_default());
                hash.update([0]);
            }
        }
        hash.finalize().into()
    }

    pub(in crate::grid::workspace::keymap::config) fn validate(&self) -> CommandResult<()> {
        let global = &self.commands[&Owner::Global];
        let global_registry = Workspace::registry_with_composites(
            &self.registry,
            &published_catalog(&self.registry, global),
        )?;
        let validate = |owner: &Owner, registry: &HostRegistry| -> CommandResult<()> {
            let old = &self.documents[owner].1.bindings;
            for (index, entry) in self.bindings[owner].iter().enumerate() {
                entry
                    .validate(registry, owner.layer(), old.contains(entry))
                    .map_err(|e| {
                        let field = e.field.as_deref().unwrap_or("args");
                        let path = format!("{} · bindings[{index}].{field}", owner.label());
                        e.field(&path)
                    })?;
            }
            Ok(())
        };
        for owner in self.bindings.keys() {
            match owner {
                Owner::Project(_) => {
                    let registry = compile(&self.registry, global, &self.commands[owner])?;
                    validate(owner, &registry)?;
                    if self.active.as_ref() == Some(owner) {
                        validate(&Owner::Session, &registry)?;
                    }
                }
                Owner::Session if self.active.is_some() => {}
                _ => validate(owner, &global_registry)?,
            }
        }
        Ok(())
    }

    pub(in crate::grid::workspace) fn prepare(&self) -> CommandResult<Vec<FileEdit>> {
        self.validate()?;
        let mut edits = Vec::new();
        for (owner, catalog) in &self.commands {
            let edit = self.sources[owner].stage(owner.path(&self.root, "commands"), catalog)?;
            if edit.next != edit.original {
                edits.push(edit);
            }
        }
        for (owner, bindings) in &self.bindings {
            let (original, current) = &self.documents[owner];
            if owner == &Owner::Session || *bindings == current.bindings {
                continue;
            }
            let mut doc = original
                .as_deref()
                .unwrap_or_default()
                .parse::<toml_edit::DocumentMut>()
                .map_err(|_| stale())?;
            let next = Document {
                bindings: bindings.clone(),
                ..current.clone()
            };
            current
                .render_bindings(&next, &mut doc)
                .map_err(|_| Failure::failed("keymap_write_failed"))?;
            edits.push(FileEdit {
                path: owner.path(&self.root, "keymaps"),
                original: original.clone(),
                next: Some(doc.to_string()),
            });
        }
        Ok(edits)
    }

    pub(in crate::grid::workspace) fn commit(
        self,
        ws: &mut Workspace,
        window: &mut Window,
        cx: &mut Context<Workspace>,
    ) -> CommandResult<()> {
        let edits = self.prepare()?;
        self.commit_prepared(ws, window, cx, &edits)
    }

    pub(in crate::grid::workspace::keymap::config) fn commit_prepared(
        self,
        ws: &mut Workspace,
        window: &mut Window,
        cx: &mut Context<Workspace>,
        edits: &[FileEdit],
    ) -> CommandResult<()> {
        if self.generation != ws.keymap_generation()
            || !Arc::ptr_eq(&ws.command_registry, &self.registry)
        {
            return Err(stale());
        }
        // The preview may have waited for user input. Recheck files it only
        // read (also newly created owners) before locking the write set.
        if ws.command_profile(self.all_projects)?.fingerprint() != self.fingerprint() {
            return Err(stale());
        }
        batch::commit(&self.root, edits)?;
        ws.keymap.config.session.bindings = self.bindings[&Owner::Session].clone();
        ws.refresh_keymap(window, cx);
        Ok(())
    }
}
