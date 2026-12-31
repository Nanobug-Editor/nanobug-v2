use super::*;
use Distribution::{Installed, Portable};
use std::io::Write;

fn release(tag: &str) -> Release {
    Release {
        tag_name: tag.into(),
        prerelease: false,
        draft: false,
        assets: [Installed, Portable]
            .into_iter()
            .map(|kind| Asset {
                name: kind.package().into(),
                size: 3,
                digest: Some(format!("sha256:{:x}", Sha256::digest(b"zip"))),
            })
            .collect(),
    }
}

fn choose(r: Release, kind: Distribution) -> Result<Check> {
    select(r, kind, &Version::new(1, 2, 0), &FullPackage)
}

#[test]
fn release_selection_is_stable_typed_and_forward_only() -> Result<()> {
    let dir = tempfile::tempdir()?;
    assert_eq!(Distribution::detect(dir.path())?, Portable);
    fs::write(dir.path().join("nanobug.installed"), "")?;
    assert_eq!(Distribution::detect(dir.path())?, Installed);
    for kind in [Installed, Portable] {
        let Check::Available(offer) = choose(release("v1.10.0"), kind)? else {
            panic!()
        };
        assert!(offer.url.ends_with(kind.package()));
        assert_eq!(offer.version, Version::new(1, 10, 0));
        for tag in ["1.2.0", "1.2.0+new", "v1.1.9"] {
            assert!(matches!(choose(release(tag), kind)?, Check::Current));
        }
    }
    for tag in ["../1.5.0", "v1.5.0-beta.1", "HEAD"] {
        assert!(choose(release(tag), Portable).is_err());
    }
    for flag in [
        "draft",
        "prerelease",
        "missing",
        "digest",
        "size",
        "duplicate",
    ] {
        let mut r = release("v1.3.0");
        match flag {
            "draft" => r.draft = true,
            "prerelease" => r.prerelease = true,
            "missing" => {
                r.assets.pop();
            }
            "digest" => r.assets[1].digest = None,
            "size" => r.assets[1].size = MAX_PACKAGE + 1,
            _ => r.assets[0].name = Portable.package().into(),
        }
        assert!(choose(r, Portable).is_err(), "{flag}");
    }
    Ok(())
}

#[test]
fn failed_or_abandoned_downloads_never_touch_the_installation() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let editor = dir.path().join(EDITOR);
    fs::write(&editor, "original")?;
    for bytes in ["zi", "zip!", "bad", "zip"] {
        let Check::Available(offer) = choose(release("1.3.0"), Portable)? else {
            panic!()
        };
        let stage = tempfile::tempdir_in(dir.path())?;
        let path = stage.path().to_owned();
        let result = offer.stage(&mut bytes.as_bytes(), &editor, stage);
        assert_eq!(result.is_ok(), bytes == "zip");
        drop(result);
        assert!(!path.exists());
        assert_eq!(fs::read(&editor)?, b"original");
    }
    Ok(())
}

fn archive(dir: &Path, extra: &str) -> Result<File> {
    let mut file = tempfile::tempfile_in(dir)?;
    let mut zip = zip::ZipWriter::new(&mut file);
    for name in [EDITOR, RUNTIME, "THIRD-PARTY-NOTICES.md", extra] {
        zip.start_file(name, zip::write::SimpleFileOptions::default())?;
        zip.write_all(b"new")?;
    }
    zip.finish()?;
    std::io::Seek::rewind(&mut file)?;
    Ok(file)
}

#[test]
fn portable_package_has_a_strict_file_allowlist() -> Result<()> {
    for bad in [
        "../outside",
        "data/settings.toml",
        "plugins/x.dll",
        "nanobug.installed",
        "C:/other",
    ] {
        let dir = tempfile::tempdir()?;
        let stage = tempfile::tempdir_in(dir.path())?;
        assert!(portable::extract(&mut archive(dir.path(), bad)?, stage.path()).is_err());
        assert!(!dir.path().join("outside").exists());
    }
    Ok(())
}

#[test]
fn portable_swap_preserves_user_data_and_reverts_partial_or_failed_updates() -> Result<()> {
    for case in ["success", "missing", "failed-start"] {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        let stage = tempfile::tempdir_in(root)?;
        for name in [EDITOR, RUNTIME] {
            fs::write(root.join(name), "old")?;
        }
        for name in ["data", "plugins"] {
            fs::create_dir(root.join(name))?;
            fs::write(root.join(name).join("settings.toml"), "user")?;
        }
        FullPackage.prepare(
            Portable,
            root,
            &mut archive(root, "启动 Nanobug.cmd")?,
            stage.path(),
        )?;
        if case == "missing" {
            fs::remove_file(stage.path().join(EDITOR))?;
        }
        let result = portable::install(root, stage.path(), || {
            assert_ne!(case, "missing");
            assert_eq!(fs::read(root.join(RUNTIME))?, b"new");
            ensure!(case != "failed-start", "launch failed");
            Ok(())
        });
        assert_eq!(result.is_ok(), case == "success");
        for name in [EDITOR, RUNTIME] {
            assert_eq!(
                fs::read(root.join(name))?,
                if result.is_ok() { b"new" } else { b"old" }
            );
        }
        assert_eq!(root.join("启动 Nanobug.cmd").exists(), result.is_ok());
        for name in ["data", "plugins"] {
            assert_eq!(fs::read(root.join(name).join("settings.toml"))?, b"user");
        }
    }
    Ok(())
}

#[cfg(windows)]
#[test]
fn portable_locked_editor_rolls_back_the_runtime() -> Result<()> {
    use std::os::windows::fs::OpenOptionsExt;
    use windows_sys::Win32::Storage::FileSystem::FILE_SHARE_READ;
    let root = tempfile::tempdir()?;
    let stage = tempfile::tempdir_in(root.path())?;
    for name in [EDITOR, RUNTIME] {
        fs::write(root.path().join(name), "old")?;
    }
    let _busy = File::options()
        .read(true)
        .share_mode(FILE_SHARE_READ)
        .open(root.path().join(EDITOR))?;
    portable::extract(&mut archive(root.path(), "启动 Nanobug.cmd")?, stage.path())?;
    let result = portable::install(root.path(), stage.path(), || panic!("busy editor"));
    assert!(result.is_err());
    assert_eq!(fs::read(root.path().join(RUNTIME))?, b"old");
    assert_eq!(fs::read(root.path().join(EDITOR))?, b"old");
    Ok(())
}

#[test]
#[ignore = "reads the public GitHub release feed, never downloads or installs a package"]
fn check_public_release_feed() -> Result<()> {
    match check()? {
        Check::Current => println!("Current"),
        Check::NoRelease => println!("No stable releases"),
        Check::Available(offer) => println!("Release {}", offer.version),
    }
    Ok(())
}

/// Feed local release metadata through the same selector as the distribution client.
/// The test binary cannot pass the installation check, so download stops before transport.
#[cfg(all(windows, target_arch = "x86_64"))]
pub(crate) fn unpackaged_offer() -> Result<Offer> {
    let current = std::env::current_exe()?;
    ensure!(
        !current
            .file_name()
            .unwrap()
            .to_string_lossy()
            .eq_ignore_ascii_case(EDITOR)
    );
    let Check::Available(offer) = choose(release("v1.10.0"), Portable)? else {
        anyhow::bail!("expected a newer release")
    };
    Ok(offer)
}

#[cfg(all(windows, target_arch = "x86_64"))]
pub(crate) fn staged_offer() -> Result<Prepared> {
    let root = tempfile::tempdir()?;
    let editor = root.path().join(EDITOR);
    fs::write(&editor, b"test-only editor")?;
    unpackaged_offer()?.stage(&mut &b"zip"[..], &editor, tempfile::tempdir()?)
}
