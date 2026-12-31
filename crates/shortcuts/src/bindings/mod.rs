//! Runtime input resolution, independent of GPUI, Vim, storage or command execution.
mod key;
mod resolver;
mod when;
pub use key::{KeyError, Modifiers, Sequence, Stroke};
pub use resolver::{Decision, Resolver};
pub use when::{Fact, Variables, When, WhenError};

use serde_json::{Value, json};
use std::{collections::BTreeMap, sync::Arc};

/// Ascending precedence. Built-in defaults belong to Profile, unlike Host fallback keys.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum Layer {
    Host,
    Plugin,
    Profile,
    User,
    Project,
    Session,
}

/// A snapshot of the active input owner. Modal bindings must name their layer explicitly.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Context {
    pub project: Option<u64>,
    pub project_enabled: bool,
    pub page: usize,
    pub pane: usize,
    pub document: u64,
    pub surface: Option<Arc<str>>,
    pub profile: Arc<str>,
    pub text: bool,
    /// A mode projected by an overlay cannot opt its printable keys into the
    /// underlying text field. Such bindings must explicitly set `text = true`.
    pub require_explicit_text: bool,
    pub results: bool,
    pub vim: bool,
    pub vim_pending: bool,
    pub vim_has_count: bool,
    /// Opaque grammar facts supplied by the editor. The resolver never parses Vim syntax.
    pub vim_position: &'static str,
    pub vim_operator: &'static str,
    pub variables: Variables,
    pub focus: &'static str,
    pub mode: &'static str,
    pub modal: Option<&'static str>,
}

impl Context {
    /// Async feedback follows the original input target, independent of profile or mode changes.
    pub fn same_target(&self, other: &Self) -> bool {
        self.project == other.project
            && self.page == other.page
            && self.pane == other.pane
            && self.document == other.document
            && self.surface == other.surface
            && self.focus == other.focus
            && self.modal == other.modal
    }
}

/// A single assignment. Multiple assignments may refer to the same command.
#[derive(Clone)]
pub struct Binding {
    pub layer: Layer,
    pub keys: Sequence,
    /// None explicitly masks lower priority assignments, even when the key has no handler.
    pub command: Option<String>,
    pub args: Value,
    pub enabled: bool,
    pub primary: bool,
    pub immediate: bool,
    pub timeout: Option<std::time::Duration>,
    pub when: Option<When>,
    /// Compatibility constraints enforced independently of a user's editable predicate.
    pub command_scope: Option<Arc<When>>,
    pub profile: Option<String>,
    pub text: Option<bool>,
    pub origin: Option<String>,
    /// Precedence assigned on installation. A package cannot choose its priority.
    pub install_order: Option<u64>,
    pub project: Option<u64>,
    pub focus: Option<String>,
    pub mode: Option<String>,
    pub modal: Option<String>,
}

impl Binding {
    pub fn new(layer: Layer, keys: &str, command: &str) -> Result<Self, KeyError> {
        if command.is_empty() {
            return Err(KeyError("empty_command"));
        }
        Ok(Self {
            command: Some(command.into()),
            ..Self::unbind(layer, keys)?
        })
    }

    pub fn unbind(layer: Layer, keys: &str) -> Result<Self, KeyError> {
        Ok(Self {
            layer,
            keys: keys.parse()?,
            command: None,
            project: None,
            args: json!({}),
            enabled: true,
            primary: false,
            immediate: false,
            timeout: None,
            when: None,
            command_scope: None,
            profile: None,
            text: None,
            origin: None,
            install_order: None,
            focus: None,
            mode: None,
            modal: None,
        })
    }

    pub fn when(mut self, expression: &str) -> Result<Self, WhenError> {
        self.when = Some(expression.parse()?);
        Ok(self)
    }
    pub fn profile(mut self, name: &str) -> Self {
        self.profile = Some(name.into());
        self
    }
    pub fn project(mut self, scope: u64) -> Self {
        self.project = Some(scope);
        self
    }
    pub fn args(mut self, args: Value) -> Self {
        self.args = args;
        self
    }
    pub fn focus(mut self, focus: &str) -> Self {
        self.focus = Some(focus.into());
        self
    }
    pub fn mode(mut self, mode: &str) -> Self {
        self.mode = Some(mode.into());
        self
    }
    pub fn modal(mut self, modal: &str) -> Self {
        self.modal = Some(modal.into());
        self
    }

    fn reject(&self, cx: &Context) -> Option<Reason> {
        if !self.enabled {
            return Some(Reason::Disabled);
        }
        if self.modal.as_deref() != cx.modal {
            return Some(Reason::Modal);
        }
        if self.focus.as_deref().is_some_and(|f| f != cx.focus) {
            return Some(Reason::Focus);
        }
        if self.mode.as_deref().is_some_and(|m| m != cx.mode) {
            return Some(Reason::Mode);
        }
        // Printable prefixes are only meaningful in a text field if explicitly scoped to it.
        if self.text.is_some_and(|t| t != cx.text)
            || cx.text
                && self.text.is_none()
                && (self.mode.is_none() || cx.require_explicit_text)
                && (self.keys.0[0].printable() || self.keys.0[0].as_str() == "<Leader>")
        {
            return Some(Reason::Text);
        }
        if self.layer == Layer::Project && (!cx.project_enabled || self.project.is_none())
            || self.project.is_some_and(|p| Some(p) != cx.project)
        {
            return Some(Reason::Project);
        }
        if self.profile.as_deref().is_some_and(|s| s != &*cx.profile) {
            return Some(Reason::Profile);
        }
        for when in self.command_scope.as_deref().into_iter().chain(&self.when) {
            match when.evaluate(cx) {
                None => return Some(Reason::UnknownVariable),
                Some(false) => return Some(Reason::Condition),
                Some(true) => {}
            }
        }
        None
    }

    /// An explicit higher layer keeps its reserved path even when its provider is missing.
    fn displaces_plugin(&self, other: &Self, cx: &Context) -> Option<Reason> {
        if self.layer < Layer::Plugin || self.reject(cx).is_some() {
            return None;
        }
        if self.layer > Layer::Plugin {
            return Some(Reason::LowerPriority);
        }
        ((self.install_order?, &self.command) < (other.install_order?, &other.command))
            .then_some(Reason::Conflict)
    }

    fn rank(&self) -> (Layer, bool) {
        (self.layer, self.profile.is_some())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reason {
    Selected,
    Unbound,
    Disabled,
    Modal,
    Focus,
    Mode,
    Text,
    Project,
    Profile,
    LowerPriority,
    Generic,
    Conflict,
    Condition,
    UnknownVariable,
    ImmediatePrefix,
}

/// Diagnostics deliberately exclude arguments and context values.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Diagnostic<'a> {
    pub layer: Layer,
    pub keys: &'a Sequence,
    pub command: Option<&'a str>,
    pub origin: Option<&'a str>,
    pub reason: Reason,
}

#[derive(Default)]
pub struct Keymap {
    groups: BTreeMap<Sequence, Vec<Binding>>,
    starting: std::collections::HashSet<Stroke>,
}

impl Keymap {
    pub fn new(bindings: impl IntoIterator<Item = Binding>) -> Self {
        Self::with_leader(bindings, "Space".parse().expect("default leader"))
    }

    pub fn with_leader(bindings: impl IntoIterator<Item = Binding>, leader: Stroke) -> Self {
        let mut map = Self::default();
        for binding in bindings {
            let mut keys = binding.keys.clone();
            for stroke in &mut keys.0 {
                if stroke.as_str() == "<Leader>" {
                    *stroke = leader.clone();
                }
            }
            map.starting.insert(keys.0[0].clone());
            map.groups.entry(keys).or_default().push(binding);
        }
        for group in map.groups.values_mut() {
            // Stable order preserves the incumbent for equal-rank collisions.
            group.sort_by_key(|b| (std::cmp::Reverse(b.rank()), b.install_order));
        }
        map
    }

    pub fn resolve(&self, keys: &Sequence, cx: &Context) -> Option<&Binding> {
        if self.masked_by_prefix(keys, cx) {
            return None;
        }
        self.groups
            .get(keys)?
            .iter()
            .find(|b| self.rejection(keys, b, cx).is_none())
    }

    /// A plugin leaf reserves its path only when no higher-priority command
    /// intersects it. A losing ancestor cannot suppress an independent sibling.
    fn rejection(&self, keys: &Sequence, binding: &Binding, cx: &Context) -> Option<Reason> {
        if let Some(reason) = binding.reject(cx) {
            return Some(reason);
        }
        if binding.layer != Layer::Plugin || binding.keys.0[0].as_str() != "<Leader>" {
            return None;
        }
        binding.install_order?;
        for length in 1..keys.0.len() {
            let Some((prefix, group)) = self.groups.get_key_value(&keys.0[..length]) else {
                continue;
            };
            for other in group {
                if let Some(reason) = other.displaces_plugin(binding, cx)
                    && (reason != Reason::Conflict
                        || self.competing_descendant(prefix, other, cx).is_none())
                {
                    return Some(reason);
                }
            }
        }
        self.competing_descendant(keys, binding, cx)
    }

    fn competing_descendant(
        &self,
        prefix: &Sequence,
        binding: &Binding,
        cx: &Context,
    ) -> Option<Reason> {
        self.groups
            .range::<Sequence, _>(prefix..)
            .take_while(|(keys, _)| keys.0.starts_with(&prefix.0))
            .filter_map(|(keys, group)| (keys != prefix).then_some(group))
            .flatten()
            .find_map(|other| other.displaces_plugin(binding, cx))
    }

    fn masked_by_prefix(&self, keys: &Sequence, cx: &Context) -> bool {
        (1..keys.0.len()).any(|length| {
            self.groups
                .get(&keys.0[..length])
                .and_then(|group| group.iter().find(|b| b.reject(cx).is_none()))
                .is_some_and(|b| b.immediate)
        })
    }

    pub fn bindings(&self) -> impl Iterator<Item = &Binding> {
        self.groups.values().flatten()
    }

    pub fn effective<'a>(
        &'a self,
        cx: &Context,
    ) -> impl Iterator<Item = (&'a Sequence, &'a Binding)> {
        self.groups.iter().filter_map(move |(keys, group)| {
            if self.masked_by_prefix(keys, cx) {
                return None;
            }
            let winner = group
                .iter()
                .find(|b| self.rejection(keys, b, cx).is_none())?;
            winner.command.as_ref().map(|_| (keys, winner))
        })
    }

    pub fn primary<'a>(&'a self, id: &str, cx: &Context) -> Option<&'a Sequence> {
        self.effective(cx)
            .filter(|(_, b)| b.command.as_deref() == Some(id))
            .max_by_key(|(_, b)| (b.primary, b.rank()))
            .map(|(keys, _)| keys)
    }

    /// Evaluate a diagnostic input without mutating any resolver state or invoking a command.
    pub fn explain_prefix(&self, prefix: &Sequence, cx: &Context) -> Vec<Diagnostic<'_>> {
        self.groups
            .range::<Sequence, _>(prefix..)
            .take_while(|(keys, _)| keys.0.starts_with(&prefix.0))
            .flat_map(|(keys, _)| self.explain(keys, cx))
            .collect()
    }

    pub fn explain(&self, keys: &Sequence, cx: &Context) -> Vec<Diagnostic<'_>> {
        let mut selected: Option<&Binding> = None;
        let masked = self.masked_by_prefix(keys, cx);
        self.groups
            .get(keys)
            .into_iter()
            .flatten()
            .map(|b| {
                let reason = self
                    .rejection(keys, b, cx)
                    .unwrap_or_else(|| match selected {
                        _ if masked => Reason::ImmediatePrefix,
                        Some(winner) if winner.layer != b.layer => Reason::LowerPriority,
                        Some(winner) if winner.rank() != b.rank() => Reason::Generic,
                        Some(_) => Reason::Conflict,
                        None => {
                            selected = Some(b);
                            if b.command.is_some() {
                                Reason::Selected
                            } else {
                                Reason::Unbound
                            }
                        }
                    });
                Diagnostic {
                    layer: b.layer,
                    keys: &b.keys,
                    command: b.command.as_deref(),
                    origin: b.origin.as_deref(),
                    reason,
                }
            })
            .collect()
    }
}
