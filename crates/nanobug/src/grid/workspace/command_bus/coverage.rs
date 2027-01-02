//! Cross-platform invariants for bindings and statically named host entry points.
use super::initial_registry;
mod adapters;
use crate::grid::workspace::keymap;
use nanobug::commands::Visibility;
use std::{collections::BTreeSet, fs, path::Path};
use syn::{
    Expr, ExprLit, ExprMethodCall, Lit,
    visit::{self, Visit},
};

#[test]
fn every_default_binding_resolves_to_a_registered_preset() {
    let registry = initial_registry();
    let mut invalid = BTreeSet::new();
    for binding in keymap::defaults() {
        let Some(id) = &binding.command else { continue };
        if registry
            .definition(id)
            .is_none_or(|d| d.visibility == Visibility::Internal)
            || registry.validate_preset(id, &binding.args).is_err()
        {
            invalid.insert(format!("{} -> {id}", binding.keys));
        }
    }
    assert!(
        invalid.is_empty(),
        "unknown, internal or invalid defaults: {invalid:?}"
    );
    for def in registry.definitions() {
        for alias in &def.aliases {
            assert_eq!(registry.definition(&alias.id).map(|d| &d.id), Some(&def.id));
            registry
                .validate_preset(&def.id, &alias.preset)
                .unwrap_or_else(|err| panic!("{}: {err}", alias.id));
        }
    }
}

// Test call sites rather than matching arbitrary strings in comments, translations
// and fixtures. Variable IDs and plugin contributions are checked at registration
// and exercised by the corresponding native input tests.
#[derive(Default)]
struct Calls(BTreeSet<String>);

impl<'ast> Visit<'ast> for Calls {
    fn visit_item_mod(&mut self, module: &'ast syn::ItemMod) {
        if module.ident != "tests" && !module.ident.to_string().ends_with("_tests") {
            visit::visit_item_mod(self, module);
        }
    }

    fn visit_item_fn(&mut self, item: &'ast syn::ItemFn) {
        if !item.attrs.iter().any(|a| a.path().is_ident("test")) {
            visit::visit_item_fn(self, item);
        }
    }

    fn visit_expr_method_call(&mut self, expr: &'ast ExprMethodCall) {
        if matches!(
            expr.method.to_string().as_str(),
            "run_user_command"
                | "execute_command"
                | "execute_recorded_command"
                | "execute_guarded_command"
                | "vim_destination"
                | "vim_window_action"
                | "route_editor_text"
                | "help_click"
        ) && let Some(Expr::Lit(ExprLit {
            lit: Lit::Str(id), ..
        })) = expr.args.first()
        {
            self.0.insert(id.value());
        }
        visit::visit_expr_method_call(self, expr);
    }
}

fn visit_sources(dir: &Path, check: &mut impl FnMut(&Path, &str)) {
    for entry in fs::read_dir(dir).unwrap() {
        let entry = entry.unwrap();
        let path = entry.path();
        let name = path.file_stem().unwrap().to_string_lossy();
        if name == "tests" || name.ends_with("_tests") || name.starts_with("native_test") {
            continue;
        }
        if entry.file_type().unwrap().is_dir() {
            visit_sources(&path, check);
            continue;
        }
        if !path.extension().is_some_and(|ext| ext == "rs") {
            continue;
        }
        let source = fs::read_to_string(&path).unwrap();
        check(&path, &source);
    }
}

#[test]
fn host_dispatch_literals_are_registered() {
    let mut unknown = BTreeSet::new();
    let registry = initial_registry();
    visit_sources(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("src/grid/workspace"),
        &mut |path, source| {
            if !source.contains("_command(")
                && !source.contains("vim_destination(")
                && !source.contains("vim_window_action(")
                && !source.contains("route_editor_text(")
                && !source.contains("help_click(")
            {
                return;
            }
            let mut calls = Calls::default();
            calls.visit_file(
                &syn::parse_file(source).unwrap_or_else(|err| panic!("{}: {err}", path.display())),
            );
            for id in calls.0 {
                if registry.definition(&id).is_none() {
                    unknown.insert(format!("{}: {id}", path.display()));
                }
            }
        },
    );
    assert!(unknown.is_empty(), "unregistered dispatches: {unknown:?}");
}
