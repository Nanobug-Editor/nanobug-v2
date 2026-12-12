//! Offline language pack. This owns native grammar bindings, default lexical policies,
//! and markup projections. Additional languages can ship their own WASM grammar.
use nanobug_plugin_sdk::language::policy::Rules;
use std::ops::Range;
use tree_sitter::{Language, Node};

pub mod colors;
mod policy;

pub const DEFAULTS: &str = include_str!("../../../languages/grammars.json");
pub const INJECTIONS: &str = include_str!("../../../languages/injections.json");

pub fn grammar(name: &str) -> Option<Language> {
    Some(match name {
        "html" | "vue" | "vue-template" => tree_sitter_html::LANGUAGE.into(),
        "css" => tree_sitter_css::LANGUAGE.into(),
        "c" => tree_sitter_c::LANGUAGE.into(),
        "cpp" => tree_sitter_cpp::LANGUAGE.into(),
        "javascript" | "jsx" => tree_sitter_javascript::LANGUAGE.into(),
        "json" => tree_sitter_json::LANGUAGE.into(),
        "rust" => tree_sitter_rust::LANGUAGE.into(),
        "typescript" => tree_sitter_typescript::LANGUAGE_TYPESCRIPT.into(),
        "tsx" => tree_sitter_typescript::LANGUAGE_TSX.into(),
        "astro" => tree_sitter_astro_next::LANGUAGE.into(),
        "csharp" => tree_sitter_c_sharp::LANGUAGE.into(),
        "go" => tree_sitter_go::LANGUAGE.into(),
        "java" => tree_sitter_java::LANGUAGE.into(),
        "kotlin" => tree_sitter_kotlin_ng::LANGUAGE.into(),
        "lua" => tree_sitter_lua::LANGUAGE.into(),
        "markdown" => tree_sitter_md::LANGUAGE.into(),
        "markdown_inline" => tree_sitter_md::INLINE_LANGUAGE.into(),
        "php" => tree_sitter_php::LANGUAGE_PHP.into(),
        "python" => tree_sitter_python::LANGUAGE.into(),
        "ruby" => tree_sitter_ruby::LANGUAGE.into(),
        "sql" => tree_sitter_sequel::LANGUAGE.into(),
        "svelte" => tree_sitter_svelte_ng::LANGUAGE.into(),
        "toml" => tree_sitter_toml_ng::LANGUAGE.into(),
        "yaml" => tree_sitter_yaml::LANGUAGE.into(),
        _ => return None,
    })
}

pub fn embedded_region<'a>(
    node: Node<'_>,
    text: &str,
    rules: &'a Rules,
    structure: bool,
) -> Option<(&'a str, Range<usize>)> {
    let region = rules.regions.get(node.kind())?;
    if region.structure_only && !structure {
        return None;
    }
    if !region.paired {
        let body = if let Some(kind) = &region.child {
            node.named_child(0).filter(|child| child.kind() == kind)?
        } else {
            node
        };
        return Some((&region.grammar, body.byte_range()));
    }
    let start = node
        .named_child(0)
        .filter(|tag| tag.kind() == "start_tag")?;
    let last = u32::try_from(node.named_child_count().checked_sub(1)?).ok()?;
    let end = node
        .named_child(last)
        .filter(|tag| tag.kind() == "end_tag" && !tag.is_missing())?;
    if attribute(start, text, "src").is_some() {
        return None;
    }
    if let Some(required) = &region.tag {
        let name = text.get(start.named_child(0)?.byte_range())?;
        if !name.eq_ignore_ascii_case(required) {
            return None;
        }
    }
    let lang = attribute(start, text, "lang")
        .unwrap_or_default()
        .to_ascii_lowercase();
    let mut grammar = &region.grammar;
    if !region.languages.is_empty() && !(region.prefer_language && lang.is_empty()) {
        grammar = region.languages.get(&lang)?;
    }
    if !region.types.is_empty() && !(region.prefer_language && !lang.is_empty()) {
        let mime = attribute(start, text, "type")
            .unwrap_or_default()
            .split(';')
            .next()?
            .trim()
            .to_ascii_lowercase();
        grammar = region.types.get(&mime)?;
    }
    (start.end_byte() <= end.start_byte()).then_some((grammar, start.end_byte()..end.start_byte()))
}

fn attribute<'text>(tag: Node<'_>, text: &'text str, name: &str) -> Option<&'text str> {
    let mut cursor = tag.walk();
    for node in tag
        .named_children(&mut cursor)
        .filter(|node| node.kind() == "attribute")
    {
        let key = node.named_child(0)?;
        if text.get(key.byte_range())?.eq_ignore_ascii_case(name) {
            let value = node
                .named_child(1)
                .and_then(|value| text.get(value.byte_range()));
            return Some(value.unwrap_or_default().trim_matches(['\'', '"']).trim());
        }
    }
    None
}
