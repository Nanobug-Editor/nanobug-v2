//! Locate writable editor and plugin data for portable and installed releases.

use nanobug_ui_model::display_path;
mod history;
pub mod numbered_marks;
pub mod settings;
mod staged;
use anyhow::{Context, Result, ensure};
pub use staged::StagedFile;

use std::{
    env,
    fs::{self, File},
    io::{self, ErrorKind},
    path::{Path, PathBuf},
};

/// Resolve a data path for dependencies that pass names directly to native file APIs.
/// Keep the caller's original spelling for configuration, identity and display.
pub fn native_path(path: &Path) -> io::Result<PathBuf> {
    // Resolve relative names and '..' before adding any Windows verbatim prefix.
    // A destination may not exist yet or may be a link that must itself be replaced.
    let path = std::path::absolute(path)?;
    #[cfg(windows)]
    {
        use std::{
            ffi::OsString,
            os::windows::ffi::{OsStrExt, OsStringExt},
            path::{Component, Prefix},
        };
        let Some(Component::Prefix(prefix)) = path.components().next() else {
            return Ok(path);
        };
        let (prefix, skip) = match prefix.kind() {
            Prefix::Disk(_) => (r"\\?\", 0),
            Prefix::UNC(..) => (r"\\?\UNC\", 2),
            _ => return Ok(path),
        };
        let wide: Vec<_> = prefix
            .encode_utf16()
            .chain(path.as_os_str().encode_wide().skip(skip))
            .collect();
        Ok(OsString::from_wide(&wide).into())
    }
    #[cfg(not(windows))]
    Ok(path)
}

/// Windows Setup ships a marker so all accounts use their own writable profile.
/// A portable or source build keeps its profile beside the executable.
pub fn storage_root_for(editor: &Path) -> Result<PathBuf> {
    let directory = editor
        .parent()
        .context("Editor installation directory is unavailable")?;
    #[cfg(windows)]
    if directory.join("nanobug.installed").try_exists()? {
        return dirs::data_local_dir()
            .map(|root| root.join("Nanobug"))
            .context("Windows local application data directory is unavailable");
    }
    Ok(directory.to_owned())
}

/// Locate the editor settings and state in the active profile.
pub fn directory_for(editor: &Path) -> Result<PathBuf> {
    Ok(storage_root_for(editor)?.join("data"))
}

/// Locate the local project snapshots for the running editor.
pub fn project_sessions_directory() -> Result<PathBuf> {
    Ok(directory_for(&env::current_exe()?)?.join("project-sessions"))
}

/// Locate local revisions beside the executable, including installed Windows releases.
pub fn file_history_directory() -> Result<PathBuf> {
    history::directory_for(&env::current_exe()?)
}

/// Open this profile's history, importing legacy history on first use.
pub fn recent_projects_file() -> Result<PathBuf> {
    let legacy = legacy_history_file();
    import_history(&env::current_exe()?, legacy.as_deref())
}

/// Return the history path for `editor`, seeding it from `legacy` on first use.
fn import_history(editor: &Path, legacy: Option<&Path>) -> Result<PathBuf> {
    let path = directory_for(editor)?.join("recent-projects.json");
    import_history_snapshot(legacy, &path)
        .with_context(|| format!("Import recent projects into {}", display_path(&path)))?;
    Ok(path)
}

/// Seed `path` once from `legacy`, coordinating with normal history writers.
fn import_history_snapshot(legacy: Option<&Path>, path: &Path) -> Result<()> {
    let imported = path.with_extension("imported");
    if imported.try_exists()? {
        return Ok(());
    }
    let _lock = lock_recent_projects(path)?;
    if imported.try_exists()? {
        return Ok(());
    }
    if let Some(legacy) = legacy {
        copy_missing_file(legacy, path)?;
    }
    fs::File::create_new(imported)?;
    Ok(())
}

/// Lock recent-project updates at `path` across the snapshot's atomic replacements.
pub fn lock_recent_projects(path: &Path) -> Result<File> {
    lock_data_file(path)
}

/// Lock the sidecar of `path` across atomic replacements of the data file.
pub fn lock_data_file(path: &Path) -> Result<File> {
    let dir = path.parent().context("Data file has no parent")?;
    fs::create_dir_all(dir)?;
    let lock = fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .open(path.with_extension("lock"))?;
    lock.lock()?;
    Ok(lock)
}

/// Locate the history written by older builds to the per-user directory.
fn legacy_history_file() -> Option<PathBuf> {
    let base = if cfg!(windows) {
        env::var_os("LOCALAPPDATA").map(PathBuf::from)
    } else if cfg!(target_os = "macos") {
        env::var_os("HOME").map(|home| PathBuf::from(home).join("Library/Application Support"))
    } else {
        env::var_os("XDG_STATE_HOME")
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
            .or_else(|| env::var_os("HOME").map(|home| PathBuf::from(home).join(".local/state")))
    };
    base.map(|base| base.join("Nanobug").join("recent-projects.json"))
}

/// Copy a saved `source` to `destination` atomically when the destination is absent.
/// A missing source or a destination published by another editor needs no import.
pub fn copy_missing_file(source: &Path, destination: &Path) -> Result<()> {
    if destination.try_exists()? {
        return Ok(());
    }
    let mut input = match File::open(source) {
        Ok(file) => file,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error.into()),
    };
    ensure!(
        input.metadata()?.is_file(),
        "{} is not a file",
        display_path(source)
    );
    let parent = destination.parent().context("Data file has no parent")?;
    fs::create_dir_all(parent)?;
    let mut staged = tempfile::NamedTempFile::new_in(parent)?;
    io::copy(&mut input, staged.as_file_mut())?;
    staged.as_file().sync_all()?;
    match staged.persist_noclobber(destination) {
        Ok(_) => Ok(()),
        Err(error) if error.error.kind() == ErrorKind::AlreadyExists => Ok(()),
        Err(error) => Err(error.into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(windows)]
    #[test]
    fn native_data_paths_preserve_shares_and_verbatim_names() -> Result<()> {
        let share = Path::new(r"\\server\共享\profiles\..\keys.json");
        let extended = Path::new(r"\\?\UNC\server\共享\keys.json");
        assert_eq!(native_path(share)?, extended);
        assert_eq!(native_path(extended)?, extended);
        let verbatim = Path::new(r"\\?\C:\profile.\keys.json");
        assert_eq!(native_path(verbatim)?, verbatim);
        Ok(())
    }

    #[cfg(windows)]
    #[test]
    fn setup_marker_selects_per_user_storage() -> Result<()> {
        let installation = tempfile::tempdir()?;
        let editor = installation.path().join("Nanobug.exe");
        assert_eq!(directory_for(&editor)?, installation.path().join("data"));

        fs::write(installation.path().join("nanobug.installed"), b"")?;
        let local = dirs::data_local_dir().context("Missing LocalAppData")?;
        assert_eq!(directory_for(&editor)?, local.join("Nanobug/data"));
        Ok(())
    }

    /// Import the exact project order and keep subsequent edits to the portable history.
    #[test]
    fn recent_history_keeps_the_portable_snapshot_after_import() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let legacy = temp.path().join("recent-projects.json");
        let editor = temp.path().join("release/Nanobug.exe");
        let saved = br#"["most-recent", "older"]"#;
        fs::write(&legacy, saved)?;
        let path = import_history(&editor, Some(&legacy))?;
        assert_eq!(path, temp.path().join("release/data/recent-projects.json"));
        assert_eq!(fs::read(&path)?, saved);

        fs::write(&path, b"[]")?;
        import_history(&editor, Some(&legacy))?;
        assert_eq!(fs::read(&path)?, b"[]");
        fs::remove_file(&path)?;
        import_history(&editor, Some(&legacy))?;
        assert!(!path.exists());
        assert_eq!(fs::read(&legacy)?, saved);
        Ok(())
    }
}
