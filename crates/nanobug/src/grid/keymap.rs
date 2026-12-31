//! Data shared by shortcut settings, the local TOML store and command arguments.
pub(in crate::grid) mod transfer;
use nanobug::shortcuts::bindings::{Layer, Sequence};
use serde::{Deserialize, Serialize};

#[derive(Clone, Default, Deserialize, Serialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub(in crate::grid) struct Entry {
    pub keys: String,
    /// Imported items are checked against local host semantics at publication.
    /// The digest records an item review only, never run-time permission.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub import_review: Option<String>,
    pub command: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub unbind: bool,
    /// An old plugin override replaces that command's packaged default across upgrades.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub replace_default: bool,
    pub when: Option<String>,
    pub profile: Option<String>,
    pub enabled: Option<bool>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub primary: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub immediate: bool,
    pub timeout_ms: Option<u32>,
    pub focus: Option<String>,
    pub mode: Option<String>,
    pub modal: Option<String>,
    pub text: Option<bool>,
    #[serde(default, skip_serializing_if = "serde_json::Map::is_empty")]
    pub args: serde_json::Map<String, serde_json::Value>,
}

#[derive(Clone, Copy, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub(in crate::grid) enum Location {
    Global,
    Project,
    Session,
}

impl Location {
    pub(in crate::grid) fn layer(self) -> Layer {
        match self {
            Self::Global => Layer::User,
            Self::Project => Layer::Project,
            Self::Session => Layer::Session,
        }
    }
}

pub(in crate::grid) fn layer_name(layer: Layer) -> &'static str {
    nanobug::i18n::text(match layer {
        Layer::Host => "diagnosis.host",
        Layer::Plugin => "diagnosis.plugin",
        Layer::Profile => "diagnosis.profile",
        Layer::User => "diagnosis.user",
        Layer::Project => "diagnosis.project",
        Layer::Session => "diagnosis.session",
    })
}

/// Keep case-sensitive Vim characters intact. A modified letter is conventionally
/// written in capitals even though the resolver stores its canonical lowercase form.
pub(in crate::grid) fn key_label(sequence: &Sequence) -> String {
    sequence
        .strokes()
        .iter()
        .map(|stroke| {
            let mut text = stroke.to_string();
            if let Some((_, letter)) = text.rsplit_once('+')
                && letter.len() == 1
            {
                let at = text.len() - 1;
                text[at..].make_ascii_uppercase();
            }
            text
        })
        .collect::<Vec<_>>()
        .join(" ")
}

pub(in crate::grid) fn display_keys(keys: &str) -> String {
    keys.parse::<Sequence>()
        .map(|s| key_label(&s))
        .unwrap_or_else(|_| keys.to_owned())
}

pub(in crate::grid) enum Resolution {
    Keep,
    Unbind,
    Replace(String),
}

/// A user-reviewed dependency list. Contains no command arguments or credentials.
#[derive(Clone)]
pub(in crate::grid) struct Removal {
    pub id: String,
    pub generation: u64,
    pub fingerprint: [u8; 32],
    pub restores_global: bool,
    pub references: Vec<(String, String)>,
    /// Changes resolution in this project, but the owning files stay untouched.
    pub inherited: Vec<(String, String)>,
    pub replacements: Vec<(String, String)>,
}
