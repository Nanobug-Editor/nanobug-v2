//! Static, package-owned Leader declarations loaded before any plugin code runs.

use super::{CommandDecl, Manifest, Release, command_id, read_limited, valid_id};
use crate::shortcuts::bindings::{Binding, Layer};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

const MAX_KEYMAP_BYTES: u64 = 128 * 1024;

/// Cached declarations from the manifest's optional TOML mapping file.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Keymaps {
    /// Mapping-file schema version; only version one is currently supported.
    pub version: u32,
    /// Optional names for prefixes which contain one or more bound commands.
    #[serde(default)]
    pub groups: Vec<KeymapGroup>,
    /// Default Leader sequences targeting commands declared in the same manifest.
    #[serde(default)]
    pub bindings: Vec<KeymapBinding>,
    /// A profile may refer to public commands outside the package. Only the host can select it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub profiles: Vec<KeymapProfile>,
}

impl Default for Keymaps {
    fn default() -> Self {
        Self {
            version: 1,
            groups: Vec::new(),
            bindings: Vec::new(),
            profiles: Vec::new(),
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct KeymapProfile {
    pub name: String,
    pub bindings: Vec<ProfileBinding>,
}

/// A package cannot control the priority, project, profile owner or activation.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ProfileBinding {
    pub keys: String,
    pub command: String,
    pub when: Option<String>,
    pub focus: Option<String>,
    pub mode: Option<String>,
    pub text: Option<bool>,
    #[serde(default)]
    pub primary: bool,
    #[serde(default)]
    pub args: serde_json::Map<String, serde_json::Value>,
}

impl ProfileBinding {
    /// The registry rechecks ownership, public visibility and parameter types on each activation.
    pub fn compile(&self, namespace: &str) -> Result<Binding> {
        let id = if self.command.contains('.') {
            self.command.clone()
        } else {
            command_id(namespace, &self.command)
        };
        let mut binding = Binding::new(Layer::Profile, &self.keys, &id)?;
        if let Some(condition) = &self.when {
            binding = binding.when(condition)?;
        }
        binding.focus = self.focus.clone();
        binding.mode = self.mode.clone();
        binding.text = self.text;
        binding.primary = self.primary;
        binding.args = self.args.clone().into();
        Ok(binding)
    }
}

/// A named Leader prefix, independent of which pane currently enables its commands.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct KeymapGroup {
    /// Canonical sequence such as `<leader>g`.
    pub keys: String,
    /// Default display name when the current locale has no translation.
    pub title: String,
    /// Locale-specific group names, for example `zh-CN`.
    #[serde(default)]
    pub translations: BTreeMap<String, String>,
}

impl KeymapGroup {
    /// Resolve the group name without consulting or changing the global UI catalog.
    pub fn title(&self, language: &str) -> &str {
        localized(&self.translations, language).unwrap_or(&self.title)
    }
}

/// A default binding to an existing command; it grants no additional permissions.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct KeymapBinding {
    /// Canonical sequence such as `<leader>gg`.
    pub keys: String,
    /// Command ID from this package's manifest.
    pub command: String,
    /// Optional default caption; an empty value uses the command's title.
    #[serde(default)]
    pub title: String,
    /// Locale-specific command captions, for example `zh-CN`.
    #[serde(default)]
    pub translations: BTreeMap<String, String>,
}

impl KeymapBinding {
    /// Resolve the action caption, falling back to the command declaration when omitted.
    pub fn title<'a>(&'a self, language: &str, fallback: &'a str) -> &'a str {
        localized(&self.translations, language).unwrap_or(if self.title.is_empty() {
            fallback
        } else {
            &self.title
        })
    }
}

/// Parse canonical package sequences, preserving case and punctuation after the Leader token.
pub fn parse_leader_keys(value: &str) -> Option<String> {
    let suffix = value.strip_prefix("<leader>")?;
    (!suffix.is_empty()
        && suffix.len() <= 8
        && suffix
            .bytes()
            .all(|byte| byte.is_ascii_graphic() && !matches!(byte, b'<' | b'>')))
    .then(|| suffix.to_owned())
}

/// Old commands and local overrides accepted spaces, including between suffix keys.
/// Package files always use the strict parser above.
pub fn legacy_leader_keys(value: &str) -> Option<String> {
    let value = value.trim();
    let suffix: String = value
        .strip_prefix("leader ")
        .or_else(|| value.strip_prefix("<leader>"))?
        .split_whitespace()
        .collect();
    parse_leader_keys(&format!("<leader>{suffix}"))
}

pub(super) fn same_shortcut(left: &str, right: &str) -> bool {
    match (legacy_leader_keys(left), legacy_leader_keys(right)) {
        (Some(left), Some(right)) => left == right,
        (None, None) => left.trim().eq_ignore_ascii_case(right.trim()),
        _ => false,
    }
}

fn localized<'a>(translations: &'a BTreeMap<String, String>, language: &str) -> Option<&'a str> {
    translations
        .get(language)
        .map(String::as_str)
        .filter(|title| !title.trim().is_empty())
        .or_else(|| {
            translations
                .get("en")
                .map(String::as_str)
                .filter(|title| !title.trim().is_empty())
        })
}

fn validate_caption(title: &str, translations: &BTreeMap<String, String>) -> Result<()> {
    let valid_text = |text: &str| text.len() <= 512 && !text.chars().any(char::is_control);
    ensure!(
        valid_text(title) && translations.len() <= 16,
        "Invalid keymap title"
    );
    ensure!(
        translations.iter().all(|(language, title)| {
            !language.is_empty()
                && language.len() <= 32
                && language
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
                && valid_text(title)
        }),
        "Invalid keymap translation"
    );
    Ok(())
}

impl Keymaps {
    /// Read only the bounded, already staged file and cross-check its declared commands.
    pub(super) fn load(root: &Path, manifest: &Manifest) -> Result<Self> {
        let Some(path) = &manifest.keymaps else {
            return Ok(Self::default());
        };
        let bytes = read_limited(&root.join(path), MAX_KEYMAP_BYTES)?;
        let keymaps: Self =
            toml::from_str(std::str::from_utf8(&bytes)?).context("Invalid plugin keymap file")?;
        keymaps.validate(manifest)?;
        Ok(keymaps)
    }

    /// Revalidate cached declarations when an installed index is restored on a later startup.
    pub(super) fn validate(&self, manifest: &Manifest) -> Result<()> {
        ensure!(self.version == 1, "Unsupported plugin keymap version");
        ensure!(
            self.groups.len() <= 64
                && self.bindings.len() <= 256
                && self.profiles.len() <= 16
                && self
                    .profiles
                    .iter()
                    .map(|profile| profile.bindings.len())
                    .sum::<usize>()
                    <= 512,
            "Too many plugin keymaps"
        );
        ensure!(
            manifest.keymaps.is_some()
                || self.groups.is_empty() && self.bindings.is_empty() && self.profiles.is_empty(),
            "Cached keymaps have no declared package file"
        );
        let namespace = manifest.identity().namespace();
        let mut profiles = BTreeSet::new();
        for profile in &self.profiles {
            ensure!(
                valid_id(&profile.name)
                    && profile.name.len() <= 64
                    && profiles.insert(&profile.name)
                    && !profile.bindings.is_empty(),
                "Invalid keymap profile"
            );
            for row in &profile.bindings {
                ensure!(
                    row.command.len() <= 256
                        && row.command.split('.').all(|part| !part.is_empty()
                            && part
                                .bytes()
                                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))),
                    "Invalid profile command"
                );
                if !row.command.contains('.') {
                    ensure!(
                        manifest
                            .commands
                            .iter()
                            .any(|command| (command.id == row.command
                                || command.aliases().any(|alias| alias == &row.command))
                                && manifest.command_access(command)
                                    != nanobug_plugin_sdk::commands::Access::Internal),
                        "Unknown local profile command"
                    );
                }
                row.compile(&namespace)?;
            }
        }
        let mut sequences = BTreeSet::new();
        let mut commands = BTreeSet::new();
        for binding in &self.bindings {
            let sequence = parse_leader_keys(&binding.keys).context("Invalid Leader binding")?;
            ensure!(
                sequences.insert(sequence) && commands.insert(&binding.command),
                "Duplicate plugin keymap sequence or command"
            );
            ensure!(
                manifest
                    .commands
                    .iter()
                    .any(|command| command.id == binding.command
                        && command.preview.is_none()
                        && manifest.command_access(command)
                            != nanobug_plugin_sdk::commands::Access::Internal),
                "Keymap references an unknown command: {}",
                binding.command
            );
            validate_caption(&binding.title, &binding.translations)?;
        }
        for sequence in &sequences {
            ensure!(
                !sequences
                    .iter()
                    .any(|other| other != sequence && other.starts_with(sequence)),
                "A Leader binding cannot also be a command prefix"
            );
        }
        let mut groups = BTreeSet::new();
        for group in &self.groups {
            let sequence = parse_leader_keys(&group.keys).context("Invalid Leader group")?;
            ensure!(
                groups.insert(sequence.clone()) && !group.title.is_empty(),
                "Duplicate or unnamed Leader group"
            );
            ensure!(
                !sequences.contains(&sequence)
                    && sequences
                        .iter()
                        .any(|binding| binding.starts_with(&sequence)),
                "Leader group must contain a longer command binding"
            );
            validate_caption(&group.title, &group.translations)?;
        }
        Ok(())
    }
}

impl Release {
    /// Return this command's mapping-file metadata, if it declares a default Leader binding.
    pub fn command_mapping(&self, command: &str) -> Option<&KeymapBinding> {
        self.keymaps
            .bindings
            .iter()
            .find(|binding| binding.command == command)
    }

    /// Resolve one default key for both keyboard dispatch and stable installation precedence.
    pub fn command_key<'a>(&'a self, command: &'a CommandDecl) -> Option<&'a str> {
        self.command_mapping(&command.id)
            .map(|binding| binding.keys.as_str())
            .or(command.key.as_deref())
    }
}
