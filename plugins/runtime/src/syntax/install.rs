//! Dynamic grammars execute only inside the supervised syntax process.
use super::*;
use tree_sitter::{WasmStore, wasmtime};

impl Syntax {
    pub(super) fn install(
        &mut self,
        viewports: &mut viewport::Viewports,
        name: String,
        symbol: &str,
        bytes: &[u8],
        highlights: &str,
    ) -> anyhow::Result<Value> {
        anyhow::ensure!(
            !name.is_empty()
                && name.len() <= 32
                && grammar(&name).is_none()
                && !self.dynamic.contains_key(&name)
                && self.dynamic.len() < 32,
            "Duplicate or invalid grammar"
        );
        anyhow::ensure!(
            !symbol.is_empty()
                && symbol.len() <= 64
                && symbol
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || c == b'_')
                && bytes.starts_with(b"\0asm")
                && bytes.len() <= 6 * 1024 * 1024
                && highlights.len() <= 8192,
            "Invalid grammar asset"
        );
        let mut store = match self.parser.take_wasm_store() {
            Some(store) => store,
            None => WasmStore::new(&wasmtime::Engine::default())?,
        };
        let grammar = store.load_language(symbol, bytes);
        self.parser.set_wasm_store(store)?;
        let grammar = grammar?;
        self.parser.set_language(&grammar)?;
        if !highlights.is_empty() {
            self.highlights.install(&name, &grammar, highlights)?;
            viewports.colors.install(&name, &grammar, highlights)?;
        }
        viewports.dynamic.insert(name.clone(), grammar.clone());
        self.dynamic.insert(name, grammar);
        Ok(Value::Null)
    }
}

#[test]
fn parser_never_shadows_bundled_grammar_or_accepts_arbitrary_code() {
    let mut syntax = Syntax::default();
    let mut viewports = viewport::Viewports::default();
    assert!(
        syntax
            .install(&mut viewports, "json".into(), "x", b"\0asm", "")
            .is_err()
    );
    assert!(
        syntax
            .install(&mut viewports, "custom".into(), "x", b"bad", "")
            .is_err()
    );
    assert!(syntax.dynamic.is_empty());
}
