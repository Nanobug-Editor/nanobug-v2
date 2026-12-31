//! Validate opening bytes under the same sidecar locks as settings::update. Stage every
//! replacement and undo image beside its destination before publishing any of them.
use super::{CommandResult, Failure, Path, PathBuf};
use nanobug::app_data::{StagedFile, lock_data_file};
use std::{
    fs::{self, File},
    io::{ErrorKind, Read},
};

pub(super) fn lock(root: &Path) -> anyhow::Result<File> {
    lock_data_file(&root.join("keymaps/configuration.toml"))
}

pub(in crate::grid::workspace) fn read_text(path: &Path) -> CommandResult<Option<String>> {
    let file = match File::open(path) {
        Ok(file) => file,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err(Failure::failed("keymap_read_failed")),
    };
    let mut raw = String::new();
    let limit = super::super::storage::LIMIT;
    if file.take(limit + 1).read_to_string(&mut raw).is_err() || raw.len() as u64 > limit {
        return Err(Failure::failed("keymap_read_failed"));
    }
    Ok(Some(raw))
}

#[derive(Clone)]
pub(in crate::grid::workspace) struct FileEdit {
    pub path: PathBuf,
    pub original: Option<String>,
    pub next: Option<String>,
}

fn stage(path: &Path, text: Option<&str>) -> anyhow::Result<Option<StagedFile>> {
    let Some(text) = text else { return Ok(None) };
    anyhow::ensure!(text.len() as u64 <= super::super::storage::LIMIT);
    Ok(Some(StagedFile::new(path, text.as_bytes())?))
}

fn replace(path: &Path, file: Option<StagedFile>) -> std::io::Result<()> {
    if let Some(file) = file {
        file.replace()
    } else {
        fs::remove_file(path)
    }
}

pub(in crate::grid::workspace) fn commit(root: &Path, edits: &[FileEdit]) -> CommandResult<()> {
    let fail = |_: anyhow::Error| Failure::failed("keymap_write_failed");
    let _guard = lock(root).map_err(fail)?;
    let mut files: Vec<_> = edits.iter().collect();
    files.sort_by_key(|edit| &edit.path);
    let mut locks = Vec::new();
    let mut staged = Vec::new();
    for (i, edit) in files.iter().enumerate() {
        let Ok(relative) = edit.path.strip_prefix(root) else {
            return Err(Failure::denied("invalid_path"));
        };
        if relative
            .components()
            .any(|c| !matches!(c, std::path::Component::Normal(_)))
            || edit.path.extension().is_none_or(|v| v != "toml")
            || (i > 0 && files[i - 1].path == edit.path)
            || edit.path == root.join("keymaps/configuration.toml")
        {
            return Err(Failure::denied("invalid_path"));
        }
        locks.push(lock_data_file(&edit.path).map_err(fail)?);
        if read_text(&edit.path)? != edit.original {
            return Err(Failure::unavailable("stale_keymap"));
        }
        if edit.original != edit.next {
            staged.push((
                *edit,
                stage(&edit.path, edit.next.as_deref()).map_err(fail)?,
                stage(&edit.path, edit.original.as_deref()).map_err(fail)?,
            ));
        }
    }
    let mut applied: Vec<(&FileEdit, Option<StagedFile>)> = Vec::new();
    for (edit, next, backup) in staged {
        if read_text(&edit.path).as_ref() != Ok(&edit.original)
            || replace(&edit.path, next).is_err()
        {
            let mut conflict = false;
            for (published, backup) in applied.into_iter().rev() {
                if read_text(&published.path).as_ref() != Ok(&published.next)
                    || replace(&published.path, backup).is_err()
                {
                    conflict = true;
                }
            }
            return Err(Failure::failed(if conflict {
                "keymap_restore_failed"
            } else {
                "keymap_write_failed"
            }));
        }
        applied.push((edit, backup));
    }
    Ok(())
}
