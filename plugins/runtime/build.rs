//! Package frozen offline adapters for guests predating language profile declarations.
use std::{env, fs, path::PathBuf};

fn main() -> std::io::Result<()> {
    let root = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").unwrap()).join("../languages");
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    for kind in ["formatters", "queries", "adapters"] {
        let folder = root.join(kind);
        println!("cargo:rerun-if-changed={}", folder.display());
        let mut entries = Vec::new();
        for item in fs::read_dir(folder)? {
            let item = item?;
            let path = item.path();
            let name = path.file_stem().unwrap().to_str().unwrap();
            match kind {
                "formatters" | "adapters"
                    if item.file_type()?.is_file()
                        && path.extension().is_some_and(|ext| ext == "wasm") =>
                {
                    entries.push(format!("({name:?}, include_bytes!({path:?})),"));
                }
                "queries" if item.file_type()?.is_dir() => {
                    let original = path.join("original.scm");
                    let replacement = path.join("replacement.scm");
                    entries.push(format!(
                        "({name:?}, include_str!({original:?}), include_str!({replacement:?})),"
                    ));
                }
                _ => {}
            }
        }
        entries.sort();
        fs::write(
            out.join(format!("{kind}.rs")),
            format!("&[{}]", entries.join("\n")),
        )?;
    }
    Ok(())
}
