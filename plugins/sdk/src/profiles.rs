//! Declarative language module selection and stdio language server adapters.
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

/// A module selected by an explicit profile or a dedicated extension.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Choice {
    pub name: String,
    #[serde(default)]
    pub extensions: BTreeSet<String>,
}

/// One package's profile contribution. Choice IDs are also module IDs.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Profiles {
    pub extension: String,
    pub command: String,
    pub reset: String,
    pub default: String,
    pub shared: BTreeSet<String>,
    pub directory_key: String,
    pub choices: BTreeMap<String, Choice>,
    pub messages: BTreeMap<String, Messages>,
}

/// Localizable status and feedback supplied by the package.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Messages {
    pub usage: String,
    pub file: String,
    pub buffer_set: String,
    pub project_set: String,
    pub save_error: String,
    pub status_default: String,
    pub status_choice: String,
    pub source_extension: String,
    pub source_buffer: String,
    pub source_project: String,
    pub source_directory: String,
}

/// How the document's profile was selected.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Source {
    Buffer,
    Extension,
    Directory,
    Project,
    Default,
}

impl Profiles {
    /// Look up the shared extension without accepting dedicated suffixes.
    pub fn shared_path(&self, path: &Path) -> bool {
        path.extension()
            .and_then(|s| s.to_str())
            .is_some_and(|ext| ext.eq_ignore_ascii_case(&self.extension))
    }

    /// Dedicated suffixes always win over the temporary and saved defaults.
    pub fn select<'a>(
        &'a self,
        path: &Path,
        buffer: Option<&str>,
        directory: Option<&str>,
        project: Option<&str>,
    ) -> Option<(&'a str, Source)> {
        if !self.shared_path(path) {
            let ext = path.extension()?.to_str()?.to_ascii_lowercase();
            return self
                .choices
                .iter()
                .find(|(_, c)| c.extensions.contains(&ext))
                .map(|(id, _)| (id.as_str(), Source::Extension));
        }
        for (value, source) in [
            (buffer, Source::Buffer),
            (directory, Source::Directory),
            (project, Source::Project),
        ] {
            if let Some((id, _)) = value.and_then(|id| self.choices.get_key_value(id)) {
                return Some((id, source));
            }
        }
        Some((&self.default, Source::Default))
    }

    /// Messages for an application locale, with the required English fallback.
    pub fn localized(&self, locale: &str) -> &Messages {
        self.messages
            .get(locale)
            .unwrap_or_else(|| &self.messages["en"])
    }

    /// Render this package's status label from a resolved profile.
    pub fn label(&self, locale: &str, id: &str, source: Source) -> String {
        let text = self.localized(locale);
        let Some(choice) = self.choices.get(id) else {
            return text.status_default.clone();
        };
        let origin = match source {
            Source::Buffer => &text.source_buffer,
            Source::Directory => &text.source_directory,
            Source::Project => &text.source_project,
            Source::Extension => &text.source_extension,
            Source::Default => return text.status_default.clone(),
        };
        text.status_choice
            .replace("{name}", &choice.name)
            .replace("{source}", origin)
    }
}

/// A plugin's stdio server, started only with native tool permission and project trust.
/// Arguments are passed directly. Optional dependencies and project files are resolved
/// by the host before launch, without invoking a shell.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct LanguageServer {
    pub executable: String,
    pub language: String,
    pub extensions: BTreeSet<String>,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub environment: BTreeMap<String, String>,
    #[serde(default)]
    pub active_only: bool,
    #[serde(default)]
    pub guest_completion: bool,
    #[serde(default)]
    pub snapshot_extension: Option<String>,
    #[serde(default)]
    pub scalar_positions: bool,
    #[serde(default)]
    pub settings_id: Option<String>,
    /// Additional launch and protocol behavior for this particular server.
    #[serde(default, skip_serializing_if = "ClientOptions::is_default")]
    pub client: ClientOptions,
}

/// Optional protocol capabilities declared by the owning module.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(default, deny_unknown_fields)]
pub struct ClientOptions {
    pub label: Option<String>,
    pub languages: BTreeMap<String, String>,
    pub aliases: BTreeMap<String, String>,
    pub overlays: BTreeSet<String>,
    /// Fallback commands evaluated in declaration order after the main executable.
    pub alternatives: Vec<CommandSpec>,
    pub windows: Option<SearchPath>,
    pub initialization: serde_json::Value,
    pub configuration: BTreeMap<String, serde_json::Value>,
    pub exclusions: Vec<ExclusionMapping>,
    pub fallback_configuration: serde_json::Value,
    pub plain_completion: bool,
    pub full_sync: bool,
    pub indexed_navigation: bool,
    pub status_method: Option<String>,
    /// Boolean readiness projection, or opt into the status hook for complex messages.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ready_pointer: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub experimental: Option<BTreeMap<String, serde_json::Value>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub diagnostic_refresh: Option<bool>,
    pub saved_sources: BTreeSet<String>,
    pub progress_prefix: Option<String>,
    pub extra_types: Vec<String>,
    pub extra_modifiers: Vec<String>,
    pub suppress_overlap: BTreeSet<String>,
    /// Enable optional hooks in the module's isolated nb_adapt export.
    pub hooks: BTreeSet<crate::language::adapter::Hook>,
    /// Optional name field to project for top-level declaration diagnostics.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub declaration_field: Option<String>,
    pub methods: BTreeSet<String>,
    pub companion: Option<Companion>,
}
impl ClientOptions {
    fn is_default(&self) -> bool {
        self == &Self::default()
    }
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(default, deny_unknown_fields)]
pub struct CommandSpec {
    pub executable: String,
    pub args: Vec<String>,
    pub homes: Vec<String>,
    pub distribution: Option<String>,
    pub cache: Option<String>,
}

/// Additional directories and environment inherited from the desktop user profile.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(default, deny_unknown_fields)]
pub struct SearchPath {
    pub variables: Vec<String>,
    pub directories: BTreeMap<String, String>,
    pub home_fallback: Option<String>,
}

/// Convert validated literal directories into settings for the native server.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(default, deny_unknown_fields)]
pub struct ExclusionMapping {
    pub initialization: Vec<String>,
    pub configuration: Vec<String>,
    pub defaults: Vec<String>,
    pub patterns: Vec<String>,
    pub unless_arg: Option<String>,
    pub literal_globs: bool,
    pub absolute: bool,
    pub skip_wildcards: bool,
}

/// A second LSP endpoint with explicit, read-only relay methods.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Companion {
    pub executable: String,
    pub entry: String,
    /// Ancestors above the entry directory used for the companion package placeholder.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub package_levels: Option<u8>,
    pub args: Vec<String>,
    pub request: String,
    pub response: String,
    pub primary_method: String,
    pub language: String,
    pub completion_fallback: bool,
}

/// A command that reads a snapshot on stdin. Only available to a matching format provider.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Formatter {
    pub executable: String,
    pub args: Vec<String>,
    #[serde(default)]
    pub environment: BTreeMap<String, String>,
    #[serde(default)]
    pub script: Option<CommandSpec>,
    #[serde(default)]
    pub extension: Option<String>,
    /// Optional, plugin-owned configuration lookup through the module's nb_adapt export.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resolver: Option<FormatterResolver>,
}

/// The adapter may request only this basename inside the project and select at
/// most one predeclared argument. File content is never expanded into a command.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct FormatterResolver {
    pub filename: String,
    pub choices: BTreeMap<String, String>,
}

/// Adapter output for a status notification. Missing readiness leaves the last state unchanged.
#[derive(Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ServerStatus {
    pub ready: Option<bool>,
}
