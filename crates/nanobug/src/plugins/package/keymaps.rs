//! Static, package-owned Leader declarations loaded before any plugin code runs.

use super::{CommandDecl, Manifest, Release, read_limited};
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
}

impl Default for Keymaps {
    fn default() -> Self {
        Self {
            version: 1,
            groups: Vec::new(),
            bindings: Vec::new(),
        }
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
            self.groups.len() <= 64 && self.bindings.len() <= 256,
            "Too many plugin keymaps"
        );
        ensure!(
            manifest.keymaps.is_some() || self.groups.is_empty() && self.bindings.is_empty(),
            "Cached keymaps have no declared package file"
        );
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
                    .any(|command| command.id == binding.command),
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
