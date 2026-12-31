//! Compile a small expression language at configuration load. Evaluation only reads a snapshot.
use super::{Context, KeyError};
pub use nanobug_conditions::{Fact, When, WhenError};
use nanobug_conditions::{valid_path, valid_segment};
use std::{collections::BTreeMap, sync::Arc};

type Facts = BTreeMap<String, bool>;

/// Only the event publisher changes these snapshots. A plugin can only supply a local name.
/// The host supplies its trusted namespace and project scope, never a caller's arbitrary path.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Variables {
    plugins: Arc<BTreeMap<u64, Facts>>,
    host: Arc<Facts>,
}

impl Variables {
    pub fn set_plugin(
        &mut self,
        project: u64,
        namespace: &str,
        name: &str,
        value: bool,
    ) -> Result<(), KeyError> {
        if !valid_path(namespace) || !valid_segment(name) {
            return Err(KeyError("invalid_variable"));
        }
        Arc::make_mut(&mut self.plugins)
            .entry(project)
            .or_default()
            .insert(format!("{namespace}.{name}"), value);
        Ok(())
    }

    pub fn remove_plugin(&mut self, project: u64, namespace: &str) {
        if let Some(vars) = Arc::make_mut(&mut self.plugins).get_mut(&project) {
            vars.retain(|key, _| key.rsplit_once('.').is_none_or(|(ns, _)| ns != namespace));
        }
    }

    pub fn remove_project(&mut self, project: u64) {
        Arc::make_mut(&mut self.plugins).remove(&project);
    }

    /// Trusted host flags live under host.*, separate from plugin.<namespace>.*.
    pub fn set_host(&mut self, name: &str, value: bool) -> Result<(), KeyError> {
        if !valid_path(name) {
            return Err(KeyError("invalid_variable"));
        }
        Arc::make_mut(&mut self.host).insert(name.into(), value);
        Ok(())
    }

    /// An absent fact stays unknown even under negation, unlike a published false value.
    pub fn remove_host(&mut self, name: &str) {
        if self.host.contains_key(name) {
            Arc::make_mut(&mut self.host).remove(name);
        }
    }
}

impl Context {
    pub fn fact(&self, path: &str) -> Option<Fact<'_>> {
        use Fact::*;
        Some(match path {
            "focus" => Text(self.focus),
            "mode" => Text(self.mode),
            "modal" => Text(self.modal.unwrap_or("")),
            "profile" => Text(&self.profile),
            "text" => Bool(self.text),
            "results.active" => Bool(self.results),
            "vim.enabled" => Bool(self.vim),
            "vim.pending" => Bool(self.vim_pending),
            "vim.has_count" => Bool(self.vim_has_count),
            "vim.position" => Text(self.vim_position),
            "vim.operator" => Text(self.vim_operator),
            _ if path.starts_with("host.") => Bool(*self.variables.host.get(&path[5..])?),
            _ => Bool(
                *self
                    .variables
                    .plugins
                    .get(&self.project?)?
                    .get(path.strip_prefix("plugin.")?)?,
            ),
        })
    }
}

impl nanobug_conditions::Lookup for Context {
    fn fact(&self, path: &str) -> Option<Fact<'_>> {
        self.fact(path)
    }
}
