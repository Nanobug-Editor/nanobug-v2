//! Stateless language-server transformations. No host imports, tool or filesystem access.
use super::*;
use serde_json::{Value, json};

const LEGACY: &[(&str, &[u8])] = include!(concat!(env!("OUT_DIR"), "/adapters.rs"));

pub(crate) fn serve(mut input: impl BufRead, output: Output, engine: Engine) -> Result<()> {
    let mut guest = None;
    while let Some(request) = receive(&mut input)? {
        let Request::Adapt {
            id,
            wasm,
            previous,
            mut value,
        } = request
        else {
            anyhow::bail!("Invalid adapter request")
        };
        let result = (|| -> Result<Value> {
            if guest.is_none() {
                let module = if let Some(path) = wasm {
                    compile(&engine, &path)?
                } else {
                    let (_, bytes) = LEGACY
                        .iter()
                        .find(|(name, _)| Some(*name) == previous.as_deref())
                        .context("Missing previous language adapter")?;
                    validate(Module::new(&engine, *bytes)?)?
                };
                let mut g = Guest::new(&engine, &module, BUSINESS_FUEL, MEMORY)?;
                g.run = g.instance.get_typed_func(&mut g.store, "nb_adapt")?;
                guest = Some(g);
            }
            // Supply bounded root declarations only on an explicitly requested grammar.
            if let Some(name) = value.get("grammar").and_then(Value::as_str) {
                let field = value["name_field"]
                    .as_str()
                    .context("Missing declaration projection")?
                    .to_owned();
                let language =
                    crate::syntax::grammar(name).context("Unsupported adapter grammar")?;
                let mut parser = tree_sitter::Parser::new();
                parser.set_language(&language)?;
                for key in ["text", "saved"] {
                    if let Some(text) = value[key].as_str() {
                        ensure!(
                            text.len() <= MAX_DOCUMENT_BYTES,
                            "Document exceeds parser limit"
                        );
                        let tree = parser.parse(text, None).context("Invalid source")?;
                        let root = tree.root_node();
                        let nodes: Vec<_> = root
                            .named_children(&mut root.walk())
                            .take(16385)
                            .map(|n| {
                                let name = n
                                    .child_by_field_name(&field)
                                    .map(|i| [i.start_byte(), i.end_byte()]);
                                json!([n.kind(), n.start_byte(), n.end_byte(), name])
                            })
                            .collect();
                        value[format!("{key}_nodes")] = if nodes.len() > 16384 || root.has_error() {
                            Value::Null
                        } else {
                            Value::Array(nodes)
                        };
                    }
                }
            }
            let bytes = serde_json::to_vec(&value)?;
            ensure!(bytes.len() <= MAX_MESSAGE, "Adapter input too large");
            let response = guest.as_mut().unwrap().invoke(
                &bytes,
                (bytes.len() as u64 * 1024).clamp(BUSINESS_FUEL, MAX_DATA_FUEL),
            )?;
            ensure!(response.len() <= MAX_MESSAGE, "Adapter response too large");
            Ok(serde_json::from_slice(&response)?)
        })();
        match result {
            Ok(value) => output.send(Reply::Parsed { id, value })?,
            Err(error) => {
                output.error(id, ErrorKind::Computation, error)?;
                break;
            }
        }
    }
    Ok(())
}
