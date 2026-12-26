//! Exclusive disk operations and identity checks. Each move has an explicit source and destination.
use super::*;
use nanobug::filesystem::{
    PathChange,
    changes::{record_changed, record_path_changes},
    move_exclusive,
};
use std::{fs, io::Write};

/// Reject redirected parent directories, including a junction introduced after preview.
pub(super) fn check_parents(path: &Path) -> Result<()> {
    for parent in path.ancestors().skip(1).take_while(|p| p.is_absolute()) {
        let metadata = match fs::symlink_metadata(parent) {
            Ok(meta) => meta,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => return Err(e.into()),
        };
        let linked = metadata.file_type().is_symlink();
        #[cfg(windows)]
        let linked =
            linked || std::os::windows::fs::MetadataExt::file_attributes(&metadata) & 0x400 != 0;
        ensure!(
            metadata.is_dir() && !linked,
            i18n::format(
                "manager.unsupported_link",
                &[("path", &display_path(parent))]
            )
        );
    }
    Ok(())
}

pub(super) fn vacant(path: &Path) -> Result<()> {
    check_parents(path)?;
    match fs::symlink_metadata(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e.into()),
        Ok(_) => anyhow::bail!(
            "{} · {}",
            i18n::text("file_history.restore_occupied"),
            display_path(path)
        ),
    }
}

/// Stage complete bytes beside the destination. Even an empty replacement file blocks publication.
pub(super) fn recreate(path: &Path, bytes: &[u8]) -> Result<()> {
    vacant(path)?;
    let parent = path
        .parent()
        .context(i18n::text("document.missing_save_directory"))?;
    fs::create_dir_all(parent)?;
    let mut staged = tempfile::NamedTempFile::new_in(parent)?;
    staged.write_all(bytes)?;
    staged.as_file().sync_all()?;
    staged.persist_noclobber(path)?;
    record_changed(path);
    Ok(())
}

pub(super) fn relocate(from: &Path, to: &Path, expected: &Disk) -> Result<()> {
    vacant(to)?;
    fs::create_dir_all(
        to.parent()
            .context(i18n::text("document.missing_save_directory"))?,
    )?;
    ensure!(
        Disk::read(from)? == *expected,
        i18n::text("file_history.stale")
    );
    move_exclusive(from, to)?;
    if !Disk::read(to).is_ok_and(|now| now.follows_rename(expected)) {
        move_exclusive(to, from).with_context(|| display_path(to).into_owned())?;
        anyhow::bail!(i18n::text("file_history.stale"));
    }
    record_path_changes(&[PathChange {
        from: from.to_owned(),
        to: Some(to.to_owned()),
    }]);
    Ok(())
}

/// Stage and verify the exact file before deleting it. If a writer replaces it mid-operation,
/// restore the displaced entry without clobbering a new arrival or deleting the staging area.
pub(super) fn remove_created(path: &Path, expected: &Disk) -> Result<()> {
    let parent = path
        .parent()
        .context(i18n::text("document.missing_save_directory"))?;
    let staging = tempfile::Builder::new()
        .prefix(".nanobug-restore-")
        .tempdir_in(parent)?
        .keep();
    let held = staging.join("original");
    let result = (|| -> Result<()> {
        ensure!(
            Disk::read(path)? == *expected,
            i18n::text("file_history.stale")
        );
        move_exclusive(path, &held)?;
        let remove = (|| -> Result<()> {
            ensure!(
                Disk::read(&held)?.follows_rename(expected),
                i18n::text("file_history.stale")
            );
            fs::remove_file(&held)?;
            Ok(())
        })();
        if let Err(error) = remove {
            move_exclusive(&held, path).with_context(|| display_path(&held).into_owned())?;
            return Err(error);
        }
        record_path_changes(&[PathChange {
            from: path.to_owned(),
            to: None,
        }]);
        Ok(())
    })();
    // Only remove an empty temporary directory, never an entry preserved on a failed rollback.
    let _ = fs::remove_dir(staging);
    result
}
