//! Prepare against a snapshot. The caller can stage the TOML alongside other
//! import files, or commit this layer alone to the running workspace.
use super::{
    CommandResult, Context, Document, Entry, Failure, HostRegistry, Location, Window, Workspace,
    settings,
};
use std::{
    collections::{BTreeMap, VecDeque},
    path::{Path, PathBuf},
    sync::Arc,
};
use toml_edit::{ArrayOfTables, DocumentMut, Item};

pub(in crate::grid::workspace) struct PreparedKeymap {
    scope: Location,
    generation: u64,
    registry: Arc<HostRegistry>,
    path: Option<PathBuf>,
    original: Document,
    next: Document,
}

impl Workspace {
    pub(in crate::grid::workspace) fn keymap_bindings(
        &self,
        scope: Location,
    ) -> CommandResult<&[Entry]> {
        let config = &self.keymap.config;
        if scope != Location::Session && !config.writable(scope == Location::Project) {
            return Err(Failure::unavailable("keymap_scope_unavailable"));
        }
        Ok(match scope {
            Location::Global => &config.user.bindings,
            Location::Project => config.local().map_or(&[][..], |doc| &doc.bindings),
            Location::Session => &config.session.bindings,
        })
    }

    pub(in crate::grid::workspace) fn prepare_keymap_bindings(
        &self,
        scope: Location,
        bindings: Vec<Entry>,
    ) -> CommandResult<PreparedKeymap> {
        let previous = self.keymap_bindings(scope)?;
        for (index, entry) in bindings.iter().enumerate() {
            // Existing opaque plugin arguments may stay in the same file, but new
            // literals cannot be introduced before their schema is available.
            if let Err(error) = entry.validate(self.command_registry(), scope.layer(), false)
                && !(error.code == "unverified_arguments" && previous.contains(entry))
            {
                let field = error.field.as_deref().unwrap_or("args");
                let field = format!("bindings[{index}].{field}");
                return Err(error.field(&field));
            }
        }
        let config = &self.keymap.config;
        let (path, original) = match scope {
            Location::Global => (
                Some(config.data.as_ref().unwrap().join("keymaps/user.toml")),
                config.user.clone(),
            ),
            Location::Project => (
                Some(config.active.as_ref().unwrap().1.clone()),
                config.local().cloned().unwrap_or_default(),
            ),
            Location::Session => (None, config.session.clone()),
        };
        let next = Document {
            bindings,
            ..original.clone()
        };
        Ok(PreparedKeymap {
            scope,
            path,
            generation: self.keymap.generation,
            registry: self.command_registry.clone(),
            original,
            next,
        })
    }

    pub(in crate::grid::workspace) fn commit_keymap(
        &mut self,
        plan: PreparedKeymap,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> CommandResult<()> {
        plan.check_current(self)?;
        if let Some(path) = plan.path() {
            settings::update(path, |doc| Ok(plan.stage(self, doc)?))
                .map_err(|_| Failure::failed("keymap_write_failed"))?;
        }
        if plan.original == plan.next {
            return Ok(());
        }
        let config = &mut self.keymap.config;
        match plan.scope {
            Location::Global => config.user = plan.next,
            Location::Project => {
                config.projects.insert(plan.path.unwrap(), plan.next);
            }
            Location::Session => config.session = plan.next,
        }
        self.publish_keymap(window, cx);
        Ok(())
    }
}

impl PreparedKeymap {
    fn check_current(&self, ws: &Workspace) -> CommandResult<()> {
        if ws.keymap.generation != self.generation
            || !Arc::ptr_eq(&ws.command_registry, &self.registry)
        {
            return Err(Failure::unavailable("stale_keymap"));
        }
        Ok(())
    }

    pub(in crate::grid::workspace) fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    /// Stage in a private in-memory document only. Retain the spelling, order and
    /// comments of unchanged rows even when earlier rows were removed or reordered.
    pub(in crate::grid::workspace) fn stage(
        &self,
        ws: &Workspace,
        doc: &mut DocumentMut,
    ) -> CommandResult<bool> {
        self.check_current(ws)?;
        self.original
            .render_bindings(&self.next, doc)
            .map_err(|_| Failure::failed("keymap_write_failed"))
    }
}

impl Document {
    pub(super) fn render_bindings(
        &self,
        next: &Document,
        doc: &mut DocumentMut,
    ) -> anyhow::Result<bool> {
        let current: Document = toml::from_str(&doc.to_string())?;
        anyhow::ensure!(current == *self, "keymap changed");
        if current == *next {
            return Ok(false);
        }
        let old = doc
            .remove("bindings")
            .and_then(|v| v.into_array_of_tables().ok())
            .unwrap_or_default();
        let mut preserved = BTreeMap::<_, VecDeque<_>>::new();
        for (entry, table) in current.bindings.iter().zip(old) {
            preserved
                .entry(serde_json::to_vec(entry)?)
                .or_default()
                .push_back(table);
        }
        let mut entries = ArrayOfTables::new();
        for item in &next.bindings {
            let previous = preserved
                .get_mut(&serde_json::to_vec(item)?)
                .and_then(VecDeque::pop_front);
            if let Some(table) = previous {
                entries.push(table);
            } else {
                entries.push(toml_edit::ser::to_document(item)?.into_table());
            }
        }
        if !entries.is_empty() {
            doc.insert("bindings", Item::ArrayOfTables(entries));
        }
        let text = doc.to_string();
        anyhow::ensure!(
            text.len() as u64 <= super::super::storage::LIMIT,
            "keymap too large"
        );
        anyhow::ensure!(
            toml::from_str::<Document>(&text)? == *next,
            "invalid keymap"
        );
        Ok(true)
    }
}
