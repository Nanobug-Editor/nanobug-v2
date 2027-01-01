//! Resolve module-provided stdin formatters after permission and project checks.
use super::{command, format_snapshot, lsp::servers};
use crate::plugins::query::resolve_prefix;
use anyhow::{Context, Result, ensure};
use nanobug_plugin_sdk::{DocumentSnapshot, profiles::Formatter};
use std::{
    env,
    path::{Path, PathBuf},
    process::Command,
    sync::atomic::AtomicBool,
    time::Instant,
};
mod resolver;
pub(in crate::plugins) use resolver::FormatAdapter;

pub(in crate::plugins) fn validate_formatter(spec: &Formatter) -> Result<()> {
    let valid = crate::plugins::package::valid_id;
    ensure!(
        valid(&spec.executable)
            && spec.script.as_ref().is_none_or(servers::valid_command)
            && spec.args.iter().all(|s| !s.contains('\0'))
            && spec
                .environment
                .iter()
                .all(|(k, v)| servers::valid_variable(k) && !v.contains('\0'))
            && spec.extension.as_deref().is_none_or(valid)
            && spec.resolver.as_ref().is_none_or(resolver::valid),
        "Invalid formatter declaration"
    );
    Ok(())
}

pub(in crate::plugins) fn format_language(
    spec: &Formatter,
    adapter: Option<FormatAdapter>,
    project: &Path,
    path: &Path,
    document: &DocumentSnapshot,
    deadline: Instant,
    closed: &AtomicBool,
) -> Result<String> {
    let process = formatter(spec, project, path, adapter, deadline, closed)?;
    format_snapshot(process, &spec.executable, document, deadline, closed)
}

fn formatter(
    spec: &Formatter,
    project: &Path,
    path: &Path,
    adapter: Option<FormatAdapter>,
    deadline: Instant,
    closed: &AtomicBool,
) -> Result<Command> {
    let root = project.canonicalize()?;
    let file = resolve_prefix(&root.join(path))?;
    ensure!(
        file.starts_with(&root),
        "The document is outside the project"
    );
    let file_name = file.file_name().context("The document has no filename")?;
    let directory = file
        .parent()
        .into_iter()
        .flat_map(Path::ancestors)
        .take_while(|path| path.starts_with(&root))
        .find(|path| path.is_dir())
        .context("The document has no existing project directory")?;

    let script = spec.script.as_ref().and_then(|s| {
        let mut interpreter = command(&executable(&s.executable)?, directory);
        for arg in &s.args {
            if let Some(entry) = arg
                .strip_prefix("{entry:")
                .and_then(|a| a.strip_suffix('}'))
            {
                let script = directory
                    .ancestors()
                    .take_while(|d| d.starts_with(&root))
                    .map(|d| d.join(entry))
                    .find(|p| p.is_file())
                    .or_else(|| npm_entry(entry))?;
                interpreter.arg(script);
            } else {
                interpreter.arg(arg);
            }
        }
        Some(interpreter)
    });
    let mut process = script
        .or_else(|| executable(&spec.executable).map(|path| command(&path, directory)))
        .with_context(|| format!("{} is unavailable on PATH", spec.executable))?;
    process.envs(&spec.environment);
    for arg in &spec.args {
        if let Some(prefix) = arg.strip_suffix("{filename}") {
            let mut name = std::ffi::OsString::from(prefix);
            name.push(file_name);
            process.arg(name);
        } else {
            process.arg(arg);
        }
    }
    if let Some(config) = &spec.resolver {
        let adapter = adapter.context("Missing formatter adapter")?;
        if let Some(arg) = adapter.resolve(config, &root, directory, deadline, closed)? {
            process.arg(arg);
        }
    }
    Ok(process)
}

/// Resolve an executable from absolute PATH entries without searching the project implicitly.
pub(super) fn executable(name: &str) -> Option<PathBuf> {
    let name = format!("{name}{}", env::consts::EXE_SUFFIX);
    let path = env::var_os("PATH")?;
    env::split_paths(&path)
        .filter(|entry| entry.is_absolute())
        .map(|entry| entry.join(&name))
        .find(|candidate| {
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                candidate
                    .metadata()
                    .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
            }
            #[cfg(not(unix))]
            {
                candidate.is_file()
            }
        })
}

/// Resolve a script entry relative to an absolute PATH directory.
pub(super) fn npm_entry(entry: &str) -> Option<PathBuf> {
    let path = env::var_os("PATH")?;
    env::split_paths(&path)
        .filter(|entry| entry.is_absolute())
        .map(|dir| dir.join(entry))
        .find(|entry| entry.is_file())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, time::Duration};

    /// Format transient snapshots via the production adapter and an absolute project path.
    fn format(tool: &str, project: &Path, path: &Path, source: &str) -> Result<String> {
        let document = DocumentSnapshot {
            path: Some(path.into()),
            opening: 1,
            revision: 1,
            text: source.into(),
        };
        let profile = tempfile::tempdir()?;
        let store = crate::plugins::package::InstallStore::new(profile.path().into());
        let (spec, adapter) = if let Some(archives) = std::env::var_os("NANOBUG_TEST_PROVIDER_ZIPS")
        {
            let id = match tool {
                "prettier" => "typescript",
                "gofmt" => "go",
                "ruff" => "python",
                "google-java-format" => "java",
                "ktlint" => "kotlin",
                "rustfmt" => "rust",
                "rubyfmt" => "ruby",
                "phpcbf" => "php",
                "csharpier" => "csharp",
                _ => anyhow::bail!("Unknown formatter fixture"),
            };
            let zip = PathBuf::from(archives).join(format!("nanobug-{id}-plugin.zip"));
            let package = store.prepare(&zip)?;
            let grants = package.release.manifest.permissions.clone();
            let release = std::sync::Arc::new(store.install(package, &grants)?.release);
            let (spec, wasm) = release
                .manifest
                .modules
                .iter()
                .find_map(|module| Some((module.formatter.clone()?, module.wasm.clone()?)))
                .context("Missing contributed formatter")?;
            assert_eq!(spec.executable, tool);
            let adapter = spec.resolver.as_ref().map(|_| FormatAdapter::Installed {
                store,
                release,
                wasm,
            });
            (spec, adapter)
        } else {
            let spec = crate::plugins::profiles::PREVIOUS.formatters[tool].clone();
            let adapter = spec.resolver.as_ref().map(|_| FormatAdapter::Archived {
                store,
                name: "rust",
            });
            (spec, adapter)
        };
        format_language(
            &spec,
            adapter,
            project,
            path,
            &document,
            Instant::now() + Duration::from_secs(10),
            &AtomicBool::new(false),
        )
    }

    /// Check the actual adapter's stdin/stdout, file isolation and native tool resolution.
    #[test]
    #[ignore = "requires the supported native formatter commands on PATH"]
    fn native_formatter_adapters_keep_disk_files_unchanged() -> Result<()> {
        let fixtures = [
            ("rustfmt", "main.rs", "fn main(){let x=1;}\n", "let x = 1;"),
            (
                "prettier",
                "item.ts",
                "let x={a:\"中文\"}\n",
                "let x = { a: \"中文\" };",
            ),
            (
                "ruff",
                "item.py",
                "x={ 'a':'中文'}\n",
                "x = {\"a\": \"中文\"}",
            ),
            (
                "gofmt",
                "item.go",
                "package main\nfunc item()int{return 1}\n",
                "func item() int { return 1 }",
            ),
            (
                "google-java-format",
                "Item.java",
                "class Item{int x=1;}\n",
                "int x = 1;",
            ),
            (
                "csharpier",
                "Item.cs",
                "public class Item{int Foo()=>42;}\n",
                "int Foo() => 42;",
            ),
            ("ktlint", "Item.kt", "val hello=1\n", "val hello = 1"),
            ("rubyfmt", "item.rb", "def thing(x);x+1;end\n", "x + 1"),
            (
                "phpcbf",
                "verify file.php",
                "<?php function f(){return 1;}\n",
                "return 1;",
            ),
        ];
        let output = Path::new(env!("NANOBUG_WORKSPACE_DIR")).join("test-output");
        fs::create_dir_all(&output)?;
        let project = tempfile::Builder::new()
            .prefix("format-language-")
            .tempdir_in(output)?;
        for (tool, filename, snapshot, expected) in fixtures {
            let path = project.path().join(filename);
            let saved = "Existing disk text";
            fs::write(&path, saved)?;
            let result = format(tool, project.path(), &path, snapshot)
                .with_context(|| format!("{tool} fixture"))?;
            assert!(result.contains(expected), "{tool}: {result:?}");
            assert_eq!(fs::read_to_string(&path)?, saved, "{tool} wrote to disk");
        }
        Ok(())
    }
}
