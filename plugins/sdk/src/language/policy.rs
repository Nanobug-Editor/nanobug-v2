//! Optional, data-only refinements carried by a bounded Tree-sitter query.
//! Metadata uses comments so older workers can still run the rest of a query.
use super::SyntaxKind;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub const RULES: &str = "; nanobug:rules ";
pub const INJECTIONS: &str = "; nanobug:injections ";

/// Contextual roles and embedded ranges selected by a provider for one grammar.
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Rules {
    pub captures: BTreeMap<String, SyntaxKind>,
    pub nodes: BTreeMap<String, SyntaxKind>,
    pub roles: Vec<Role>,
    /// Paths from a method name's parent up through its enclosing body.
    pub members: Vec<Vec<String>>,
    pub constructors: Vec<String>,
    pub component_prefixes: Vec<String>,
    pub root_only: bool,
    pub outline: bool,
    pub regions: BTreeMap<String, Region>,
}

/// First matching rule wins. Empty filters match all nodes.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Role {
    pub role: SyntaxKind,
    #[serde(default)]
    pub node: Option<String>,
    #[serde(default)]
    pub parents: Vec<String>,
    #[serde(default)]
    pub field: Option<String>,
    #[serde(default)]
    pub prefixes: Vec<String>,
    #[serde(default)]
    pub anonymous: bool,
}

/// Select an entire node, a named child, or the body between paired tags.
/// A nonempty language/type map is also an allowlist. The empty key is the default.
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Region {
    pub grammar: String,
    pub child: Option<String>,
    pub tag: Option<String>,
    pub paired: bool,
    pub structure_only: bool,
    pub languages: BTreeMap<String, String>,
    pub types: BTreeMap<String, String>,
    pub prefer_language: bool,
}

/// Reuse query fragments across several embedded grammars in one provider.
#[derive(Debug, Default, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Injections {
    pub fragments: Vec<String>,
    pub queries: BTreeMap<String, Vec<usize>>,
    pub rules: BTreeMap<String, Rules>,
}
