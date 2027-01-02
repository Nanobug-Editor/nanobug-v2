//! Reverse check: a new physical input handler must not edit a document, apply a
//! viewport change or dispatch a raw business key behind the registry's back.
use super::{BTreeSet, Expr, ExprMethodCall, Path, Visit, visit, visit_sources};
use syn::{BinOp, FnArg, Signature, Type};

fn physical(sig: &Signature) -> bool {
    sig.inputs.iter().any(|arg| {
        let FnArg::Typed(arg) = arg else { return false };
        let ty = match &*arg.ty {
            Type::Reference(r) => &*r.elem,
            other => other,
        };
        matches!(ty, Type::Path(p) if p.path.segments.last().is_some_and(|s|
            matches!(s.ident.to_string().as_str(),
                "Keystroke" | "KeyDownEvent" | "KeyUpEvent" | "MouseDownEvent" |
                "MouseUpEvent" | "MouseMoveEvent" | "ScrollEvent" | "ScrollWheelEvent" | "ClickEvent")))
    })
}

fn callback(method: &str) -> bool {
    method.starts_with("on_mouse_")
        || method.starts_with("capture_mouse_")
        || matches!(
            method,
            "on_click"
                | "on_key_down"
                | "on_key_up"
                | "on_scroll_wheel"
                | "capture_any_mouse_down"
                | "capture_any_mouse_up"
                | "capture_key_down"
        )
}

// Targets, drag state, wheel fractions, timers, composition, PTY bytes and
// read-only hit testing may be local. Committed edits and selections may not.
#[derive(Default)]
struct Adapters {
    owner: String,
    active: bool,
    violations: BTreeSet<String>,
}

impl Adapters {
    fn enter(&mut self, sig: &Signature, block: &syn::Block) {
        let owner = std::mem::replace(&mut self.owner, sig.ident.to_string());
        let active = std::mem::replace(&mut self.active, physical(sig));
        self.visit_block(block);
        self.owner = owner;
        self.active = active;
    }

    fn write(&mut self, expr: &Expr) {
        if self.active
            && let Expr::Field(field) = expr
            && let syn::Member::Named(name) = &field.member
            && matches!(
                name.to_string().as_str(),
                "draft"
                    | "cursor"
                    | "anchor"
                    | "selection"
                    | "selected"
                    | "text"
                    | "file_history"
                    | "offset"
                    | "scroll_top"
                    | "scroll_left"
                    | "settings"
                    | "active_buffer"
                    | "active_tab"
                    | "mode"
                    | "revision"
            )
        {
            self.violations
                .insert(format!("{} writes {name}", self.owner));
        }
    }
}

impl<'ast> Visit<'ast> for Adapters {
    fn visit_item_mod(&mut self, item: &'ast syn::ItemMod) {
        if item.ident != "tests" && !item.ident.to_string().ends_with("_tests") {
            visit::visit_item_mod(self, item);
        }
    }

    fn visit_item_fn(&mut self, item: &'ast syn::ItemFn) {
        if !item.attrs.iter().any(|a| a.path().is_ident("test")) {
            self.enter(&item.sig, &item.block);
        }
    }

    fn visit_impl_item_fn(&mut self, item: &'ast syn::ImplItemFn) {
        self.enter(&item.sig, &item.block);
    }

    fn visit_expr_assign(&mut self, expr: &'ast syn::ExprAssign) {
        self.write(&expr.left);
        visit::visit_expr_assign(self, expr);
    }

    fn visit_expr_binary(&mut self, expr: &'ast syn::ExprBinary) {
        if matches!(
            expr.op,
            BinOp::AddAssign(_) | BinOp::SubAssign(_) | BinOp::BitXorAssign(_)
        ) {
            self.write(&expr.left);
        }
        visit::visit_expr_binary(self, expr);
    }

    fn visit_expr_method_call(&mut self, expr: &'ast ExprMethodCall) {
        let name = expr.method.to_string();
        if self.active
            && (matches!(name.as_str(),
            "edit" | "edit_buffer" | "execute_vim_command" | "apply_line_edit" |
            "step_history" | "save_document" | "save_file" | "replace_range" |
            "insert_text" | "paste_text" | "select_bytes" | "select_range" |
            "scroll_at" | "scroll_pane" | "activate_activity" | "edit_plugin_field" |
            "plugin_preview_key" | "activate_preview_action" | "invoke_plugin_command")
            || name == "key" && !expr.args.is_empty()
            // Clicking a different input owner and rejecting a malformed
            // nested sequence invalidate the old resolver state. Neither is
            // a request to operate the hint popup.
            || name == "dismiss_sequence_hint" &&
                !matches!(self.owner.as_str(), "mouse_down" | "resolve_control_key"))
        {
            self.violations
                .insert(format!("{} calls {name}", self.owner));
        }
        // The receiver may itself be another builder. Only the handler's
        // arguments (including nested cx.listener closures) are input code.
        self.visit_expr(&expr.receiver);
        let active = self.active;
        self.active |= callback(&name);
        for arg in &expr.args {
            self.visit_expr(arg);
        }
        self.active = active;
    }
}

#[test]
fn native_adapters_do_not_apply_business_mutations() {
    let mut invalid = BTreeSet::new();
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/grid/workspace");
    visit_sources(&root, &mut |path, source| {
        if !["Event", "Keystroke", ".on_", ".capture_"]
            .iter()
            .any(|tag| source.contains(tag))
        {
            return;
        }
        let mut check = Adapters::default();
        check.visit_file(
            &syn::parse_file(source).unwrap_or_else(|e| panic!("{}: {e}", path.display())),
        );
        for violation in check.violations {
            invalid.insert(format!(
                "{} {violation}",
                path.strip_prefix(&root).unwrap().display()
            ));
        }
    });
    assert!(invalid.is_empty(), "direct input mutations: {invalid:#?}");
}

#[test]
fn reverse_check_catches_inline_and_named_handlers_but_allows_sampling() {
    let source = syn::parse_file(
        r#"
        impl Workspace {
            fn press(&mut self, event: &gpui::KeyDownEvent) {
                self.editor.key(event.key());
                self.plugins.surface.draft = String::new();
                self.position = event.position;
                self.run_user_command("editor.save", args, call, win, cx);
            }
            fn render(&mut self) {
                ui.on_click(cx.listener(|ws, _, _, _| ws.editor.select_bytes(None, 5)))
                    .on_scroll_wheel(|e| { state.wheel += e.delta; panel.offset += 1; });
            }
            fn execute(&mut self) { self.editor.select_bytes(None, 5); }
        }
    "#,
    )
    .unwrap();
    let mut check = Adapters::default();
    check.visit_file(&source);
    assert_eq!(
        check.violations,
        BTreeSet::from([
            "press calls key".into(),
            "press writes draft".into(),
            "render calls select_bytes".into(),
            "render writes offset".into(),
        ])
    );
}
