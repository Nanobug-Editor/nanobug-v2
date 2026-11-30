//! Bounded project-local SQL directory rules and their validation feedback.

use crate::plugins::{project_path, project_settings};
use anyhow::{Context, Result, ensure};
use nanobug_plugin_sdk::sql;
use std::{
    path::{Component, Path, PathBuf},
    sync::Arc,
};

/// Parsed SQL directory selections with the first configuration error, if any.
#[derive(Default)]
pub(super) struct DirectoryRules {
    /// Canonical project root used by editor paths after opening a file.
    canonical_root: PathBuf,
    /// Resolved relative directories, ordered from deepest to shallowest.
    rules: Vec<(PathBuf, &'static str)>,
    /// Feedback for a broken file or skipped rule while valid rules keep working.
    pub(super) warning: Option<Arc<str>>,
}

impl DirectoryRules {
    /// Load the current directory selections from `root`, retaining valid entries.
    pub(super) fn read(root: &Path) -> Self {
        Self::load(root).unwrap_or_else(|error| Self {
            warning: Some(error.to_string().into()),
            ..Self::default()
        })
    }

    /// Read and validate project-local TOML without following paths outside `root`.
    fn load(root: &Path) -> Result<Self> {
        let settings = project_settings::path(root, sql::PACKAGE_ID)?;
        let Some(document) = project_settings::read(&settings)? else {
            return Ok(Self::default());
        };
        let Some(section) = document.get("dialectByDirectory") else {
            return Ok(Self::default());
        };
        let table = section
            .as_table_like()
            .context("dialectByDirectory must be a table")?;
        let mut choices = Self {
            canonical_root: root.canonicalize()?,
            ..Self::default()
        };
        for (name, id) in table.iter() {
            match rule(&choices.canonical_root, name, id.as_str()) {
                Ok(rule) => choices.rules.push(rule),
                Err(error) => {
                    choices
                        .warning
                        .get_or_insert_with(|| error.to_string().into());
                }
            }
        }
        choices
            .rules
            .sort_by_cached_key(|(path, _)| std::cmp::Reverse(path.components().count()));
        Ok(choices)
    }

    /// Find the longest matching project-relative directory for `path` in `root`.
    pub(super) fn select(&self, root: &Path, path: &Path) -> Option<&'static str> {
        let relative = path
            .strip_prefix(&self.canonical_root)
            .or_else(|_| path.strip_prefix(root))
            .ok()?
            .parent()?;
        self.rules
            .iter()
            .find_map(|(directory, id)| relative.starts_with(directory).then_some(*id))
    }
}

/// Accept a relative directory `name` and a known dialect `id` for `root`.
fn rule(root: &Path, name: &str, id: Option<&str>) -> Result<(PathBuf, &'static str)> {
    let path = Path::new(name);
    ensure!(
        !name.contains('\0')
            && path.components().next().is_some()
            && path
                .components()
                .all(|part| matches!(part, Component::Normal(_))),
        "Invalid SQL directory: {name}"
    );
    let target =
        project_path(root, name).with_context(|| format!("Invalid SQL directory: {name}"))?;
    ensure!(!target.is_file(), "Expected a SQL directory: {name}");
    let dialect = id
        .and_then(sql::dialect)
        .with_context(|| format!("Unknown SQL dialect in directory {name}"))?;
    Ok((target.strip_prefix(root)?.to_owned(), dialect.id))
}
