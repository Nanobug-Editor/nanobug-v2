//! Build the local Nanobug plugins and check their bilingual overviews before publication.
//! Run from the editor checkout with cargo run --locked --example package_plugins [-- rust sql].
use anyhow::{Context, Result, ensure};
use nanobug::plugins::package::{Manifest, Readmes, pack_plugin};
use std::{env, fs, io, path::Path, process::Command};

fn cargo(root: &Path, target: &Path, args: &[&str]) -> Result<()> {
    let result = Command::new(env!("CARGO"))
        .current_dir(root)
        .args(args)
        .arg("--locked")
        .arg("--target-dir")
        .arg(target)
        .status()?;
    ensure!(result.success(), "Cargo failed in {}", root.display());
    Ok(())
}

/// Git and Image have additional assets that only their own packaging examples enumerate.
fn build(root: &Path, target: &Path, id: &str, zip: &Path) -> Result<()> {
    cargo(
        root,
        target,
        &[
            "build",
            "--lib",
            "--release",
            "--target",
            "wasm32-unknown-unknown",
        ],
    )?;
    if id == "git" {
        cargo(
            root,
            target,
            &[
                "build",
                "--release",
                "--target",
                "x86_64-pc-windows-msvc",
                "--config",
                r#"target.x86_64-pc-windows-msvc.rustflags=["-C","target-feature=+crt-static"]"#,
                "--bin",
                "nanobug-git-helper",
            ],
        )?;
    }
    if matches!(id, "git" | "image") {
        cargo(root, target, &["run", "--example", "package"])?;
        fs::copy(root.join(format!("dist/nanobug-{id}-plugin.zip")), zip)?;
    } else {
        pack_plugin(
            root,
            Some(&target.join("wasm32-unknown-unknown/release")),
            zip,
        )?;
    }
    Ok(())
}

/// Exercise the editor's actual preview and locale fallback rather than checking filenames alone.
fn check(root: &Path, id: &str, zip: &Path) -> Result<()> {
    let manifest: Manifest =
        toml::from_str(&fs::read_to_string(root.join("nanobug-plugin.toml"))?)?;
    ensure!(
        manifest.id == id,
        "Unexpected manifest ID in {}",
        root.display()
    );
    let docs = Readmes::preview(zip, &manifest.identity(), &manifest.version)
        .with_context(|| format!("Cannot preview {}", zip.display()))?;
    for (locale, name) in [("en", "README"), ("zh-CN", "README_zh")] {
        let source = root.join(name);
        ensure!(
            source.symlink_metadata()?.is_file(),
            "Expected a regular file at {}",
            source.display()
        );
        let markdown = fs::read_to_string(source)?;
        ensure!(
            docs.select(locale).is_some_and(|doc| doc.filename == name
                && doc.markdown.as_ref() == markdown.trim_start_matches('\u{feff}').trim()),
            "{id} has a missing or outdated {name}"
        );
    }
    Ok(())
}

fn publish(zip: &Path, folder: &Path) -> Result<()> {
    fs::create_dir_all(folder)?;
    let mut file = tempfile::NamedTempFile::new_in(folder)?;
    io::copy(&mut fs::File::open(zip)?, &mut file)?;
    file.as_file().sync_all()?;
    file.persist(folder.join(zip.file_name().context("Missing package filename")?))?;
    Ok(())
}

fn main() -> Result<()> {
    let repo = Path::new(env!("NANOBUG_WORKSPACE_DIR"));
    let parent = repo.parent().context("Missing plugin parent directory")?;
    let languages = fs::read_to_string(parent.join("nanobug-language-plugins/packages.txt"))?;
    let ids: Vec<_> = languages
        .lines()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .chain(["rust", "git", "image"])
        .collect();
    let selected: Vec<_> = env::args().skip(1).collect();
    for id in &selected {
        ensure!(ids.contains(&id.as_str()), "Unknown plugin {id}");
    }
    let dist = repo.join("dist");
    let stage = tempfile::tempdir()?;
    let mut bundles = Vec::new();
    for id in ids {
        if !selected.is_empty() && !selected.iter().any(|s| s == id) {
            continue;
        }
        ensure!(
            id.bytes()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-'),
            "Invalid plugin ID"
        );
        let root = parent.join(format!("nanobug-{id}-plugin"));
        let dedicated = matches!(id, "rust" | "git" | "image");
        let target = if dedicated {
            root.join("target")
        } else {
            repo.join("target")
        };
        let zip = stage.path().join(format!("nanobug-{id}-plugin.zip"));
        build(&root, &target, id, &zip)?;
        check(&root, id, &zip)?;
        bundles.push((id, root, zip));
    }
    for (id, root, zip) in bundles {
        if !matches!(id, "image" | "git") {
            publish(&zip, &root.join("dist"))?;
        }
        match id {
            "image" => publish(&zip, &dist.join("image-plugins"))?,
            "git" | "rust" => {}
            _ => publish(&zip, &dist.join("language-plugins"))?,
        }
        publish(&zip, &dist.join("plugin-zips"))?;
        println!("Published {id} with English and Chinese overviews");
    }
    Ok(())
}
