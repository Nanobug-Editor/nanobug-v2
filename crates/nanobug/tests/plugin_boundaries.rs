//! Prevent application-specific protocols from reappearing in shared production code.
//! Run with cargo test --test plugin_boundaries. Test fixtures and package data are separate.
use std::path::Path;
use syn::visit::{self, Visit};
#[path = "plugin_boundaries/api.rs"]
mod api;

const PRIVATE_FIELDS: &[&str] = &[
    "rust_analyzer",
    "rust-analyzer",
    "rustfmt",
    "quiescent",
    "experimental/serverStatus",
    "serverStatusNotification",
    "tsserver/request",
    "tsserver/response",
    "projectSqlDialect",
    "document_sql_dialect",
    "sqldialect",
    "sqlformat",
    "change_runs",
    "git-helper",
    "sql_column",
    "sql_table",
    "css_selector",
    "css_property",
];
const PRIVATE_TYPES: &[&str] = &[
    "RustAnalyzer",
    "Rustfmt",
    "SqlDialect",
    "SqlColumn",
    "SqlTable",
    "CssProperty",
    "CssSelector",
    "GitHelper",
    "FileDiff",
    "ImagePreview",
];

#[derive(Default)]
struct Check(Vec<String>);

fn fixture(attrs: &[syn::Attribute]) -> bool {
    attrs.iter().any(|attr| {
        attr.path().is_ident("test")
            || attr.path().is_ident("cfg")
                && attr
                    .parse_args::<syn::Ident>()
                    .is_ok_and(|name| name == "test")
    })
}

impl<'ast> Visit<'ast> for Check {
    fn visit_item(&mut self, node: &'ast syn::Item) {
        use syn::Item::*;
        let attrs = match node {
            Mod(i) => &i.attrs,
            Fn(i) => &i.attrs,
            Impl(i) => &i.attrs,
            Use(i) => &i.attrs,
            Const(i) => &i.attrs,
            Static(i) => &i.attrs,
            Struct(i) => &i.attrs,
            Enum(i) => &i.attrs,
            _ => return visit::visit_item(self, node),
        };
        if !fixture(attrs) {
            visit::visit_item(self, node);
        }
    }
    fn visit_impl_item_fn(&mut self, f: &'ast syn::ImplItemFn) {
        if !fixture(&f.attrs) {
            visit::visit_impl_item_fn(self, f);
        }
    }
    fn visit_lit_str(&mut self, lit: &'ast syn::LitStr) {
        let value = lit.value();
        if PRIVATE_FIELDS.contains(&value.as_str()) {
            self.0.push(value);
        }
    }
    fn visit_ident(&mut self, name: &'ast syn::Ident) {
        if PRIVATE_TYPES.iter().any(|s| name == s) {
            self.0.push(name.to_string());
        }
    }
    fn visit_macro(&mut self, mac: &'ast syn::Macro) {
        self.tokens(mac.tokens.clone());
    }
    fn visit_meta_list(&mut self, meta: &'ast syn::MetaList) {
        self.tokens(meta.tokens.clone());
    }
}

impl Check {
    fn tokens(&mut self, stream: proc_macro2::TokenStream) {
        for token in stream {
            match token {
                proc_macro2::TokenTree::Group(g) => self.tokens(g.stream()),
                proc_macro2::TokenTree::Literal(l) => {
                    if let Ok(lit) = syn::parse_str::<syn::LitStr>(&l.to_string()) {
                        self.visit_lit_str(&lit);
                    }
                }
                proc_macro2::TokenTree::Ident(i) => self.visit_ident(&i),
                _ => {}
            }
        }
    }
}

fn inspect(dir: &Path, violations: &mut Vec<String>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let file = entry.unwrap().path();
        let name = file.file_name().unwrap().to_str().unwrap();
        if file.is_dir() {
            if name != "tests" {
                inspect(&file, violations);
            }
        } else if name.ends_with(".rs")
            && name != "tests.rs"
            && !name.ends_with("_test.rs")
            && !name.ends_with("_tests.rs")
        {
            let source = std::fs::read_to_string(&file).unwrap();
            let ast =
                syn::parse_file(&source).unwrap_or_else(|err| panic!("{}: {err}", file.display()));
            let mut check = Check::default();
            check.visit_file(&ast);
            if !check.0.is_empty() {
                violations.push(format!("{}: {:?}", file.display(), check.0));
            }
        }
    }
}

#[test]
fn application_protocols_belong_to_their_providers() {
    let editor = Path::new(env!("CARGO_MANIFEST_DIR"));
    let workspace = Path::new(env!("NANOBUG_WORKSPACE_DIR"));
    let mut violations = Vec::new();
    for path in [
        editor.join("src/plugins"),
        editor.join("src/grid/workspace/plugins"),
        editor.join("src/grid/windows/plugin_surface"),
        workspace.join("plugins/sdk/src"),
        workspace.join("plugins/runtime/src"),
        workspace.join("plugins/wire/src"),
    ] {
        inspect(&path, &mut violations);
    }
    assert!(violations.is_empty(), "{}", violations.join("\n"));
}

#[test]
fn guard_sees_nested_protocol_literals_and_serde_renames_but_ignores_test_fixtures() {
    let mut check = Check::default();
    check.visit_file(&syn::parse_quote! {
        #[cfg(test)] mod fixtures { struct RustAnalyzer; }
        #[derive(Deserialize)] struct Field { #[serde(rename = "rust_analyzer")] flag:bool }
        fn parse() { let _ = json!({"change_runs": [1]}); }
    });
    assert_eq!(check.0, ["rust_analyzer", "change_runs"]);
}

#[test]
fn public_sdk_is_independent_of_the_worker_and_language_bundles() {
    let manifest: toml::Value = toml::from_str(include_str!(concat!(
        env!("NANOBUG_WORKSPACE_DIR"),
        "/plugins/sdk/Cargo.toml"
    )))
    .unwrap();
    for (name, dependency) in manifest["dependencies"].as_table().unwrap() {
        let package = dependency
            .get("package")
            .and_then(toml::Value::as_str)
            .unwrap_or(name);
        assert!(
            !package.starts_with("tree-sitter")
                && !package.starts_with("nanobug-plugin-")
                && package != "nanobug",
            "{package}"
        );
    }
    let root = include_str!(concat!(
        env!("NANOBUG_WORKSPACE_DIR"),
        "/plugins/sdk/src/lib.rs"
    ));
    for forbidden in [
        "nanobug_plugin_wire",
        "pub enum Request ",
        "pub enum Reply ",
        "pub const WIRE:",
        "pub struct WorkerTiming ",
    ] {
        assert!(!root.contains(forbidden), "{forbidden}");
    }
}
