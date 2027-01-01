//! Explicit project document grants are independent from syntax filenames and guest snapshots.
use super::*;
use crate::plugins::session::DocumentBinding;

impl Engine {
    /// A late annotation reply cannot attach to another opening, project, revision or provider.
    pub(super) fn set_document_annotations(
        &mut self,
        key: Key,
        generation: u64,
        token: u32,
        user: bool,
        annotations: nanobug_plugin_sdk::panel::DocumentAnnotations,
    ) {
        let value = (|| -> anyhow::Result<serde_json::Value> {
            anyhow::ensure!(
                user && self.lifecycle.wanted.contains_key(&key),
                "Annotations require an active user request"
            );
            let record = self
                .records
                .get(&key.namespace)
                .context("Plugin is not installed")?;
            anyhow::ensure!(
                record.grants.contains(&Permission::ReadDocument),
                "Annotations require ReadDocument"
            );
            let project = self
                .projects
                .get(&key.instance.project)
                .context("Project is closed")?;
            let doc = project
                .open_documents
                .iter()
                .chain(project.document.iter())
                .find(|doc| {
                    doc.opening == annotations.opening && doc.revision == annotations.revision
                })
                .context("Annotation source has changed")?;
            anyhow::ensure!(
                annotations.rows.len() <= doc.text.lines().count()
                    && annotations.rows.len() <= 50_000
                    && annotations
                        .rows
                        .iter()
                        .all(|row| row.len() <= 256 && !row.contains(['\n', '\r', '\0']))
                    && annotations.rows.iter().map(String::len).sum::<usize>() <= 4 * 1024 * 1024,
                "Annotations exceed bounds"
            );
            // One live source per provider makes repeated file changes bounded without retaining text.
            self.view
                .document_annotations
                .retain(|(owner, _), _| owner != &key);
            if !annotations.rows.is_empty() {
                self.view.document_annotations.insert(
                    (key.clone(), annotations.opening),
                    (generation, Arc::new(annotations)),
                );
            }
            self.changed = true;
            Ok(serde_json::Value::Null)
        })()
        .map_err(|error| format!("{error:#}"));
        *self
            .requests
            .service_pending
            .entry(key.namespace.clone())
            .or_default() += 1;
        let _ = self.finish.send(ResultEvent::Service(
            key,
            generation,
            ServiceResult { token, value },
        ));
    }
    pub(super) fn bind_project_document(
        &mut self,
        key: Key,
        generation: u64,
        token: u32,
        path: String,
    ) {
        let value = (|| -> anyhow::Result<serde_json::Value> {
            let record = self
                .records
                .get(&key.namespace)
                .context("Plugin is not installed")?;
            anyhow::ensure!(
                [
                    Permission::ReadProject,
                    Permission::ReadDocument,
                    Permission::EditDocument
                ]
                .iter()
                .all(|permission| record.grants.contains(permission)),
                "Shared documents require project, read and edit permissions"
            );
            anyhow::ensure!(
                self.lifecycle.wanted.contains_key(&key),
                "Module instance is no longer active"
            );
            anyhow::ensure!(path.len() <= 32768, "Document path exceeds bounds");
            let root = self
                .projects
                .get(&key.instance.project)
                .context("Project is closed")?
                .root
                .canonicalize()?;
            let relative = std::path::Path::new(&path);
            anyhow::ensure!(
                relative.is_absolute()
                    || relative
                        .components()
                        .all(|part| matches!(part, std::path::Component::Normal(_))),
                "Document must be project-relative"
            );
            let path = root.join(relative).canonicalize()?;
            anyhow::ensure!(
                path.starts_with(&root)
                    && path.is_file()
                    && !crate::filesystem::is_repository_metadata(path.strip_prefix(&root)?),
                "Document is outside the project or is repository metadata"
            );
            let existing = self
                .view
                .document_bindings
                .iter()
                .find(|(_, binding)| {
                    binding.owner == key && binding.generation == generation && binding.path == path
                })
                .map(|(&id, _)| id);
            let id = if let Some(id) = existing {
                id
            } else {
                anyhow::ensure!(
                    self.view.document_bindings.len() < 2048,
                    "Too many shared document grants"
                );
                let id = self.next();
                self.view.document_bindings.insert(
                    id,
                    DocumentBinding {
                        owner: key.clone(),
                        generation,
                        path,
                    },
                );
                self.changed = true;
                id
            };
            Ok(serde_json::json!({"handle":id}))
        })()
        .map_err(|error| format!("{error:#}"));
        *self
            .requests
            .service_pending
            .entry(key.namespace.clone())
            .or_default() += 1;
        let _ = self.finish.send(ResultEvent::Service(
            key,
            generation,
            ServiceResult { token, value },
        ));
    }
}
