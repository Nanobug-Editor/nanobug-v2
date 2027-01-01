//! The portable root also holds the user's projects, settings, plugins and history.
//! Only the release manifest below participates in a swap; never unpack into the root.
use super::{EDITOR, MAX_PACKAGE, RUNTIME};
use anyhow::{Context, Result, ensure};
use nanobug::filesystem::display_path;
use std::{
    fs::{self, File},
    io::{self, Read},
    path::Path,
};

const FILES: [&str; 4] = [
    RUNTIME,
    "启动 Nanobug.cmd",
    "THIRD-PARTY-NOTICES.md",
    EDITOR,
];

pub(super) fn extract(package: &mut File, staging: &Path) -> Result<()> {
    let mut archive = zip::ZipArchive::new(package)?;
    ensure!(archive.len() == FILES.len(), "Unexpected ZIP contents");
    let mut remaining = MAX_PACKAGE;
    for n in 0..archive.len() {
        let entry = archive.by_index(n)?;
        ensure!(
            entry.is_file() && !entry.is_symlink() && FILES.contains(&entry.name()),
            "Unexpected ZIP entry"
        );
        let size = entry.size();
        ensure!(size > 0 && size <= remaining, "Invalid unpacked size");
        let mut out = File::create_new(staging.join(entry.name()))?;
        ensure!(
            io::copy(&mut entry.take(size + 1), &mut out)? == size,
            "Invalid ZIP size"
        );
        out.sync_all()?;
        remaining -= size;
    }
    ensure!(
        FILES.iter().all(|name| staging.join(name).is_file()),
        "Incomplete release"
    );
    Ok(())
}

/// Backups live on the same volume as the destination. A failed restore always
/// leaves a recoverable copy, including when another process has locked a file.
pub(super) fn install(root: &Path, stage: &Path, start: impl FnOnce() -> Result<()>) -> Result<()> {
    let backup = tempfile::Builder::new()
        .prefix(".nanobug-backup-")
        .tempdir_in(root)?;
    let mut replaced = Vec::new();
    let result = (|| {
        for name in FILES {
            let target = root.join(name);
            let existed = target.try_exists()?;
            if existed {
                ensure!(
                    target.symlink_metadata()?.is_file(),
                    "Invalid destination: {name}"
                );
                fs::copy(&target, backup.path().join(name))?;
            }
            fs::rename(stage.join(name), target)
                .with_context(|| format!("Cannot replace {name}"))?;
            replaced.push((name, existed));
        }
        start()
    })();
    if let Err(error) = result {
        let mut failed = false;
        for (name, existed) in replaced.into_iter().rev() {
            let target = root.join(name);
            let restored = if existed {
                fs::rename(backup.path().join(name), target)
            } else {
                fs::remove_file(target)
            };
            failed |= restored.is_err();
        }
        if failed {
            let path = backup.keep();
            return Err(error.context(format!(
                "Restore incomplete. Backup: {}",
                display_path(&path)
            )));
        }
        return Err(error);
    }
    Ok(())
}
