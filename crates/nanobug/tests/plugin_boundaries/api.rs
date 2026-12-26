//! Check the plugin-facing API separately from the editor's own use of the wire and UI model.
use super::fixture;
use std::{
    collections::BTreeSet,
    fs,
    path::{Path, PathBuf},
};
use syn::{
    Item, UseTree, Visibility,
    visit::{self, Visit},
};

const INTERNAL: &[&str] = &[
    "nanobug_plugin_wire",
    "nanobug_plugin_runtime",
    "document_wire",
    "DocumentDelta",
    "legacy_fields",
    "guest_fields",
    "ProjectValue",
    "WorkerTiming",
    "WIRE",
    "OwnerContext",
    "UiRuntime",
    "SceneStore",
    "SurfaceScene",
    "PublishedFrame",
    "FrameSnapshot",
    "PublicationTicket",
    "NativeResourceAdapter",
    "ListSnapshotCache",
    "PreparedResource",
    "SubmitError",
    "EntityIdentities",
    "RowOverlay",
    "RowStates",
];

struct Surface<'a> {
    sdk: bool,
    file: &'a Path,
    issues: Vec<String>,
}

fn exports(tree: &UseTree, prefix: &str, paths: &mut Vec<String>) {
    match tree {
        UseTree::Path(p) => exports(&p.tree, &format!("{prefix}{}::", p.ident), paths),
        UseTree::Group(g) => {
            for item in &g.items {
                exports(item, prefix, paths)
            }
        }
        UseTree::Glob(_) => paths.push(format!("{prefix}*")),
        UseTree::Name(n) => paths.push(format!("{prefix}{}", n.ident)),
        UseTree::Rename(n) => paths.push(format!("{prefix}{}", n.ident)),
    }
}

impl Surface<'_> {
    fn name(&mut self, ident: &str) {
        if INTERNAL.contains(&ident) || !self.sdk && ident == "nanobug_ui_model" {
            self.issues.push(ident.to_owned());
        }
    }

    fn tokens(&mut self, tokens: proc_macro2::TokenStream) {
        for token in tokens {
            match token {
                proc_macro2::TokenTree::Ident(id) => self.name(&id.to_string()),
                proc_macro2::TokenTree::Group(group) => self.tokens(group.stream()),
                _ => {}
            }
        }
    }

    fn macro_helper(&self, module: &syn::ItemMod) -> bool {
        module.ident == "guest"
            && matches!(self.file.to_str(), Some("lib.rs" | "preview.rs"))
            && module.attrs.iter().any(|a| {
                let Ok(meta) = a.parse_args::<syn::MetaNameValue>() else {
                    return false;
                };
                let syn::Expr::Lit(expr) = meta.value else {
                    return false;
                };
                a.path().is_ident("cfg")
                    && meta.path.is_ident("target_arch")
                    && matches!(expr.lit, syn::Lit::Str(s) if s.value() == "wasm32")
            })
    }

    fn hidden(&mut self, vis: &Visibility, attrs: &[syn::Attribute], name: &str) {
        if !self.sdk || !matches!(vis, Visibility::Public(_)) {
            return;
        }
        let hidden = attrs.iter().any(|a| {
            a.path().is_ident("doc") && a.parse_args::<syn::Ident>().is_ok_and(|id| id == "hidden")
        });
        if hidden {
            self.issues.push(format!("hidden public item {name}"))
        }
    }
}

impl<'ast> Visit<'ast> for Surface<'_> {
    fn visit_item(&mut self, item: &'ast Item) {
        macro_rules! check {
            ($i:ident) => {{
                if fixture(&$i.attrs) {
                    return;
                }
                self.hidden(&$i.vis, &$i.attrs, &$i.ident.to_string());
            }};
        }
        match item {
            Item::Mod(i) if self.sdk && self.macro_helper(i) => {}
            Item::Mod(i) => check!(i),
            Item::Enum(i) => check!(i),
            Item::Struct(i) => {
                check!(i);
                if self.sdk && i.ident == "Input" && i.fields.iter().any(has_flatten) {
                    self.issues.push("unbounded fields in SDK Input".into());
                }
            }
            Item::ExternCrate(i) => {
                check!(i);
                if self.sdk && i.ident == "nanobug_ui_model" {
                    self.issues
                        .push("whole UI model imported as a crate".into());
                }
            }
            Item::Trait(i) => check!(i),
            Item::Const(i) => check!(i),
            Item::Type(i) => check!(i),
            Item::Static(i) => check!(i),
            Item::Fn(i) => {
                if fixture(&i.attrs) {
                    return;
                }
                self.hidden(&i.vis, &i.attrs, &i.sig.ident.to_string());
            }
            Item::Impl(i) if fixture(&i.attrs) => return,
            Item::Use(i) => {
                if fixture(&i.attrs) {
                    return;
                }
                self.hidden(&i.vis, &i.attrs, "use");
                if self.sdk {
                    let mut paths = Vec::new();
                    exports(&i.tree, "", &mut paths);
                    for path in paths {
                        // Importing a module/alias wholesale defeats an explicit allowlist,
                        // including through a second module's public re-export.
                        if (matches!(i.vis, Visibility::Public(_)) && path.ends_with('*'))
                            || matches!(
                                path.as_str(),
                                "nanobug_ui_model"
                                    | "nanobug_ui_model::self"
                                    | "nanobug_ui_model::panel"
                                    | "nanobug_ui_model::panel::self"
                                    | "nanobug_ui_model::menu"
                                    | "nanobug_ui_model::menu::self"
                                    | "nanobug_ui_model::reactive"
                                    | "nanobug_ui_model::reactive::self"
                            )
                            || path.starts_with("nanobug_ui_model::") && path.ends_with('*')
                        {
                            self.issues.push(path);
                        }
                    }
                }
            }
            _ => {}
        }
        visit::visit_item(self, item)
    }

    fn visit_field(&mut self, field: &'ast syn::Field) {
        self.hidden(&field.vis, &field.attrs, "field");
        visit::visit_field(self, field)
    }
    fn visit_impl_item_fn(&mut self, f: &'ast syn::ImplItemFn) {
        if !fixture(&f.attrs) {
            self.hidden(&f.vis, &f.attrs, &f.sig.ident.to_string());
            visit::visit_impl_item_fn(self, f);
        }
    }
    fn visit_ident(&mut self, id: &'ast syn::Ident) {
        self.name(&id.to_string())
    }
    fn visit_macro(&mut self, m: &'ast syn::Macro) {
        self.visit_path(&m.path);
        self.tokens(m.tokens.clone());
    }
}

fn has_flatten(field: &syn::Field) -> bool {
    type Options = syn::punctuated::Punctuated<syn::Meta, syn::Token![,]>;
    field.attrs.iter().any(|attr| {
        attr.path().is_ident("serde")
            && attr
                .parse_args_with(Options::parse_terminated)
                .is_ok_and(|items| items.iter().any(|m| m.path().is_ident("flatten")))
    })
}

fn source_issues(file: &Path, text: &str, sdk: bool) -> Vec<String> {
    let ast = syn::parse_file(text).unwrap_or_else(|e| panic!("{}: {e}", file.display()));
    let mut surface = Surface {
        sdk,
        file,
        issues: Vec::new(),
    };
    if !fixture(&ast.attrs) {
        surface.visit_file(&ast);
    }
    surface.issues
}

fn inspect_sources(root: &Path, dir: &Path, sdk: bool, issues: &mut Vec<String>) {
    for entry in fs::read_dir(dir).unwrap() {
        let file = entry.unwrap().path();
        let name = file.file_name().unwrap().to_string_lossy();
        if name == "tests"
            || name == "tests.rs"
            || name.ends_with("_tests.rs")
            || name.ends_with("_test.rs")
        {
            continue;
        }
        if file.is_dir() {
            inspect_sources(root, &file, sdk, issues)
        } else if file.extension().is_some_and(|e| e == "rs") {
            for issue in source_issues(
                file.strip_prefix(root).unwrap(),
                &fs::read_to_string(&file).unwrap(),
                sdk,
            ) {
                issues.push(format!("{}: {issue}", file.display()));
            }
        }
    }
}

/// Walk local production and build dependencies, including target-specific tables.
/// Host simulations in dev-dependencies are intentionally independent.
fn dependencies(root: &Path, seen: &mut BTreeSet<PathBuf>, issues: &mut Vec<String>) {
    let root = root.canonicalize().unwrap();
    if !seen.insert(root.clone()) {
        return;
    }
    let cargo: toml::Value =
        toml::from_str(&fs::read_to_string(root.join("Cargo.toml")).unwrap()).unwrap();
    let targets = cargo
        .get("target")
        .and_then(|v| v.as_table())
        .into_iter()
        .flat_map(|t| t.values());
    for table in std::iter::once(&cargo).chain(targets) {
        for key in ["dependencies", "build-dependencies"] {
            let Some(entries) = table.get(key).and_then(|v| v.as_table()) else {
                continue;
            };
            for (name, dep) in entries {
                let package = dep.get("package").and_then(|v| v.as_str()).unwrap_or(name);
                if matches!(
                    package,
                    "nanobug"
                        | "nanobug-plugin-wire"
                        | "nanobug-plugin-runtime"
                        | "nanobug-bundled-languages"
                ) || package == "nanobug-ui-model"
                    && cargo["package"]["name"].as_str() != Some("nanobug-plugin-sdk")
                {
                    issues.push(format!("{} depends on {package}", root.display()));
                }
                if let Some(path) = dep.get("path").and_then(|v| v.as_str()) {
                    dependencies(&root.join(path), seen, issues);
                }
            }
        }
    }
}

#[test]
fn sdk_and_local_plugins_keep_worker_and_scene_implementation_private() {
    let repo = Path::new(env!("NANOBUG_WORKSPACE_DIR"));
    let mut issues = Vec::new();
    let mut seen = BTreeSet::new();
    let sdk = repo.join("plugins/sdk");
    dependencies(&sdk, &mut seen, &mut issues);
    let src = sdk.join("src");
    inspect_sources(&src, &src, true, &mut issues);
    for entry in fs::read_dir(repo.parent().unwrap()).unwrap() {
        let dir = entry.unwrap().path();
        let name = dir.file_name().unwrap().to_string_lossy();
        if !(name.starts_with("nanobug-") && name.ends_with("-plugin"))
            && name != "nanobug-language-plugins"
        {
            continue;
        }
        let dir = if name == "nanobug-language-plugins" {
            dir.join("support")
        } else {
            dir
        };
        if !dir.join("Cargo.toml").is_file() {
            continue;
        }
        dependencies(&dir, &mut seen, &mut issues);
        let src = dir.join("src");
        if src.is_dir() {
            inspect_sources(&src, &src, false, &mut issues);
        }
    }
    assert!(issues.is_empty(), "{}", issues.join("\n"));
}

#[test]
fn regressions_including_hidden_and_indirect_exports_are_detected() {
    for source in [
        "#[doc(hidden)] pub mod document_wire;",
        "#[doc(hidden)] pub struct Internal;",
        r#"#[cfg(target_arch="wasm32")] #[doc(hidden)] pub fn guest() {}"#,
        "pub struct Input { #[serde(flatten)] pub legacy_fields: Map }",
        "pub struct Input { #[serde(default, flatten)] pub extra: Map }",
        "pub mod inner {pub use nanobug_ui_model::*;} pub use inner as ui;",
        "pub extern crate nanobug_ui_model as ui;",
        "use nanobug_ui_model as m; pub use m::panel as view;",
        "pub use nanobug_ui_model::{panel::{NativeResourceAdapter as Adapter}, UiRuntime as Agent};",
        "mod internal { pub use nanobug_plugin_wire::DocumentDelta as Delta; } pub use internal::Delta;",
    ] {
        assert!(
            !source_issues(Path::new("lib.rs"), source, true).is_empty(),
            "{source}"
        );
    }
    for source in [
        "use nanobug_plugin_sdk::document_wire::MAX_DOCUMENT_BYTES;",
        "fn run(i: Input) { inspect!(i.legacy_fields); }",
        "use nanobug_plugin_wire as transport;",
    ] {
        assert!(
            !source_issues(Path::new("plugin.rs"), source, false).is_empty(),
            "{source}"
        );
    }
    assert!(
        source_issues(
            Path::new("lib.rs"),
            "#[cfg(test)] mod fixtures { use nanobug_ui_model::SceneStore; }",
            false
        )
        .is_empty()
    );
}

#[test]
fn detects_target_specific_renamed_transitive_protocol_dependencies() {
    let temp = tempfile::tempdir().unwrap();
    fs::create_dir(temp.path().join("helper")).unwrap();
    fs::write(temp.path().join("Cargo.toml"),"[package]\nname='example'\n[dependencies]\nhelper={path='helper'}\n[dev-dependencies]\nnanobug-ui-model='1'").unwrap();
    fs::write(temp.path().join("helper/Cargo.toml"),"[package]\nname='helper'\n[target.'cfg(windows)'.dependencies]\nprivate={package='nanobug-plugin-wire',version='1'}").unwrap();
    let mut issues = vec![];
    dependencies(temp.path(), &mut BTreeSet::new(), &mut issues);
    assert_eq!(issues.len(), 1);
    assert!(issues[0].contains("nanobug-plugin-wire"));
}

#[test]
fn ordinary_provider_contracts_remain_public() {
    use nanobug_plugin_sdk::{self as sdk, language::adapter::DiagnosticResponse};
    let _ = sdk::FilePreview::Surface {
        version: sdk::preview::VERSION,
    };
    let _ = std::mem::size_of::<sdk::comparison::CaptureInput>();
    let _ = DiagnosticResponse::default();
    let _ = sdk::ui::UiPublisher::new([]);
    const { assert!(sdk::MAX_DOCUMENT_BYTES > 0) }
    sdk::export_plugin!(handle);
    sdk::export_preview!(preview);
    sdk::export_language_adapter!(adapt);
}
