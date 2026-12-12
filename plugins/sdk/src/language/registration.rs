//! Filetype metadata is data only. Paths always refer to verified package entries.
use serde::{Deserialize, Serialize};

/// The first extension supplies the filename for virtual documents (e.g. code fences).
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Language {
    pub filetype: String,
    pub extensions: Vec<String>,
    pub filenames: Vec<String>,
    pub aliases: Vec<String>,
    pub interpreters: Vec<String>,
    pub comment: Option<[String; 2]>,
    pub grammar: Option<String>,
    /// Provider-specific capture names mapped to a standard fallback capture or empty text.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub roles: std::collections::BTreeMap<String, String>,
    /// Optional Tree-sitter dynamic grammar, distinct from a guest module.
    pub parser: Option<Parser>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Parser {
    pub wasm: String,
    /// Entry suffix after tree_sitter_ in the grammar module.
    pub symbol: String,
    /// Optional capture query for previews without a separate guest query.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub highlights: String,
}

impl Language {
    pub fn valid(&self) -> bool {
        let token = |s: &str| {
            !s.is_empty()
                && s.len() <= 64
                && s.bytes()
                    .all(|c| c.is_ascii_alphanumeric() || b"._+-#".contains(&c))
        };
        token(&self.filetype)
            && !(self.extensions.is_empty()
                && self.filenames.is_empty()
                && self.interpreters.is_empty())
            && self
                .extensions
                .iter()
                .chain(&self.aliases)
                .chain(&self.interpreters)
                .all(|s| token(s))
            && self.filenames.iter().all(|s| {
                !s.is_empty()
                    && s.len() <= 255
                    && !s.contains(['/', '\\'])
                    && !s.contains(char::is_control)
            })
            && self.comment.as_ref().is_none_or(|[open, close]| {
                !open.trim().is_empty()
                    && [open, close]
                        .iter()
                        .all(|s| s.len() <= 64 && !s.contains(char::is_control))
            })
            && self.roles.len() <= 32
            && self.roles.iter().all(|(name, parent)| {
                super::SyntaxKind::valid_extension(name)
                    && (parent.is_empty() || super::SyntaxKind::from_capture(parent).is_some())
            })
            && self
                .grammar
                .as_ref()
                .is_none_or(|s| token(s) && s.len() <= 32)
            && self.parser.as_ref().is_none_or(|p| {
                self.grammar.is_some()
                    && !p.symbol.is_empty()
                    && p.symbol.len() <= 64
                    && p.symbol
                        .bytes()
                        .all(|c| c.is_ascii_alphanumeric() || c == b'_')
                    && p.highlights.len() <= 8192
                    && p.wasm.ends_with(".wasm")
            })
    }
}
