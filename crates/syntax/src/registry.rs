//! A window and its background preview jobs bind the same immutable contribution set.
use nanobug_plugin_sdk::language::registration::Language;
use serde::Deserialize;
use std::{
    cell::RefCell,
    collections::BTreeMap,
    path::Path,
    sync::{Arc, LazyLock},
};

type Names = BTreeMap<String, String>;
#[derive(Clone, Deserialize)]
pub struct Registry {
    extensions: Names,
    names: Names,
    interpreters: Names,
    aliases: Names,
    primary: Names,
    comments: BTreeMap<String, [String; 2]>,
    named_comments: BTreeMap<String, [String; 2]>,
    grammars: Names,
    early: Names,
    #[serde(default)]
    roles: Names,
}

static BUILTIN: LazyLock<Arc<Registry>> = LazyLock::new(|| {
    Arc::new(
        serde_json::from_str(include_str!(
            "../../../plugins/bundled/languages/filetypes.json"
        ))
        .expect("bundled file associations"),
    )
});
thread_local! {
    static ACTIVE: RefCell<Arc<Registry>> = RefCell::new(BUILTIN.clone());
}

/// Select this thread's immutable language registry for parsing and lookups.
pub fn bind(registry: Arc<Registry>) {
    ACTIVE.with(|active| *active.borrow_mut() = registry);
}

/// Share the current scope's registry with a worker before it starts parsing.
pub fn current() -> Arc<Registry> {
    ACTIVE.with(|active| active.borrow().clone())
}

impl Registry {
    /// Earlier providers win ties. Missing fields preserve the editor's offline defaults.
    pub fn build<'a>(languages: impl DoubleEndedIterator<Item = &'a Language>) -> Arc<Self> {
        LazyLock::force(&EXAMPLES);
        let mut merged = BUILTIN.clone();
        for lang in languages.rev() {
            let r = Arc::make_mut(&mut merged);
            r.roles.extend(lang.roles.clone());
            for ext in &lang.extensions {
                let ext = ext.to_ascii_lowercase();
                r.extensions.insert(ext.clone(), lang.filetype.clone());
                if let Some(style) = &lang.comment {
                    r.comments.insert(ext.clone(), style.clone());
                }
                if let Some(grammar) = &lang.grammar {
                    r.grammars.insert(ext, grammar.clone());
                }
            }
            for name in &lang.filenames {
                r.names.insert(name.clone(), lang.filetype.clone());
                if let Some(style) = &lang.comment {
                    r.named_comments
                        .insert(name.to_ascii_lowercase(), style.clone());
                }
            }
            for name in &lang.interpreters {
                r.interpreters.insert(name.clone(), lang.filetype.clone());
            }
            for name in &lang.aliases {
                r.aliases
                    .insert(name.to_ascii_lowercase(), lang.filetype.clone());
            }
            if let Some(ext) = lang.extensions.first() {
                r.primary.insert(lang.filetype.clone(), ext.clone());
            }
        }
        merged
    }
}

pub fn infer(path: Option<&Path>, interpreter: Option<&str>) -> Option<String> {
    let r = current();
    path.and_then(|path| r.names.get(path.file_name()?.to_str()?))
        .or_else(|| r.extensions.get(&extension(path?)))
        .or_else(|| r.interpreters.get(interpreter?))
        .cloned()
}

fn extension(path: &Path) -> String {
    path.extension()
        .and_then(|e| e.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase()
}

pub fn comment(path: &Path) -> Option<[String; 2]> {
    let r = current();
    r.named_comments
        .get(&path.file_name()?.to_str()?.to_ascii_lowercase())
        .or_else(|| r.comments.get(&extension(path)))
        .cloned()
}

pub fn selection_grammar(path: &Path) -> Option<String> {
    current().grammars.get(&extension(path)).cloned()
}

pub fn early(name: &str) -> Option<&'static str> {
    BUILTIN
        .early
        .get(&name.to_ascii_lowercase())
        .map(String::as_str)
}

pub(crate) fn fence(name: &str) -> String {
    let name = name.to_ascii_lowercase();
    current().aliases.get(&name).cloned().unwrap_or(name)
}

pub(crate) fn primary(name: &str) -> String {
    current()
        .primary
        .get(name)
        .cloned()
        .unwrap_or_else(|| name.to_owned())
}

#[test]
fn one_registration_controls_commands_fences_and_syntax_and_can_be_removed() {
    let lang: Language = serde_json::from_value(serde_json::json!({
        "filetype":"demo","extensions":["demo","example"],"grammar":"demo_lang",
        "aliases":["eg"],"comment":[":: ",""],"interpreters":["demo-cli"]
    }))
    .unwrap();
    assert!(lang.valid());
    let path = Path::new("file.EXAMPLE");
    bind(Registry::build([&lang].into_iter()));
    assert_eq!(infer(Some(path), None).as_deref(), Some("demo"));
    assert_eq!(infer(None, Some("demo-cli")).as_deref(), Some("demo"));
    assert_eq!(comment(path).unwrap()[0], ":: ");
    assert_eq!(selection_grammar(path).as_deref(), Some("demo_lang"));
    assert_eq!(primary(&fence("EG")), "demo");
    bind(BUILTIN.clone());
    assert_eq!(selection_grammar(path), None);
    assert_eq!(comment(path), None);
}

use nanobug_plugin_sdk::language::SyntaxKind;

/// Offline descriptors retain stable theme keys, examples and translations for old profiles.
#[derive(Deserialize)]
pub struct Example {
    pub key: &'static str,
    pub sample: &'static str,
    pub section: &'static str,
    fallback: Option<&'static str>,
}
static EXAMPLES: LazyLock<BTreeMap<&'static str, Example>> = LazyLock::new(|| {
    let data: BTreeMap<&str, Example> = serde_json::from_str(include_str!(
        "../../../plugins/bundled/languages/highlights.json"
    ))
    .expect("bundled role metadata");
    for &id in data.keys() {
        let _ = SyntaxKind::extension(id);
    }
    data
});

pub fn example(kind: SyntaxKind) -> Option<&'static Example> {
    EXAMPLES.get(&kind.capture_group()[1..])
}

pub fn fallback(kind: SyntaxKind) -> Option<SyntaxKind> {
    let r = current();
    let name = &kind.capture_group()[1..];
    r.roles
        .get(name)
        .map(String::as_str)
        .or_else(|| example(kind)?.fallback)
        .and_then(SyntaxKind::from_capture)
}

/// Only show contributed role names while their provider is installed and enabled.
pub fn roles() -> Vec<SyntaxKind> {
    let r = current();
    SyntaxKind::ALL
        .iter()
        .copied()
        .chain(
            EXAMPLES
                .keys()
                .copied()
                .chain(
                    r.roles
                        .keys()
                        .map(String::as_str)
                        .filter(|k| !EXAMPLES.contains_key(k)),
                )
                .filter_map(SyntaxKind::extension),
        )
        .collect()
}

/// Include inactive slots so retained colors and sparse per-document caches cannot shift.
pub fn indexed_roles() -> Vec<SyntaxKind> {
    LazyLock::force(&EXAMPLES);
    SyntaxKind::registered()
}
