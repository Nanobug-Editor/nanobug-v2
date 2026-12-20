//! Update only after the old editor has released its executable. The private
//! helper runs a copy of the current editor, never code supplied by the archive.
use super::*;
use std::{
    ffi::OsString,
    io::{ErrorKind, Seek},
    os::windows::fs::OpenOptionsExt,
    process::Command,
    thread,
};
use windows_sys::Win32::{
    Storage::FileSystem::FILE_SHARE_READ,
    UI::WindowsAndMessaging::{MB_ICONERROR, MessageBoxW},
};

const APPLY: &str = "--nanobug-apply-update";
const HANDOFF: &str = "handoff";
const STAGE: &str = "NANOBUG_UPDATE_STAGE";

pub(crate) fn report(error: &anyhow::Error) {
    let message = nanobug::i18n::format("updates.failed", &[("error", &format!("{error:#}"))]);
    let body: Vec<_> = message.encode_utf16().chain([0]).collect();
    // SAFETY: both strings are NUL terminated and live until the modal call returns.
    unsafe {
        MessageBoxW(
            std::ptr::null_mut(),
            body.as_ptr(),
            windows_sys::core::w!("Nanobug"),
            MB_ICONERROR,
        );
    }
}

impl Prepared {
    pub(crate) fn launch(self, restart: &Command) -> Result<()> {
        let path = self.dir.path();
        let handoff = File::create_new(path.join(HANDOFF))?;
        handoff.lock()?;
        Command::new(path.join(HELPER))
            .arg(APPLY)
            .arg(restart.get_program())
            .arg(self.sha256)
            .args(restart.get_args())
            .spawn()?;
        // Hand ownership to the helper. Only process exit releases this lock,
        // including when the native event loop needs time to drain.
        std::mem::forget(handoff);
        let _ = self.dir.keep();
        Ok(())
    }
}

fn valid_stage(path: &Path, root: &Path, kind: Distribution) -> bool {
    path.parent() == Some(kind.staging_parent(root).as_path())
        && path
            .file_name()
            .and_then(|n| n.to_str())
            .and_then(|n| n.strip_prefix(PREFIX))
            .is_some_and(|id| id.len() == 16 && id.bytes().all(|b| b.is_ascii_alphanumeric()))
        && path.symlink_metadata().is_ok_and(|m| m.is_dir())
}

/// Only a staged helper accepts the internal handoff. Never treat a normal
/// invocation of the installed executable as permission to replace files.
pub(crate) fn run_helper(args: &[OsString]) -> bool {
    if args.first().is_none_or(|arg| arg != APPLY) {
        return false;
    }
    if let Err(error) = run(args) {
        report(&error);
    }
    true
}

fn run(args: &[OsString]) -> Result<()> {
    let me = std::env::current_exe()?;
    ensure!(
        me.file_name().is_some_and(|n| n == HELPER),
        "Not an update helper"
    );
    let dir = me.parent().context("Missing staging directory")?;
    let editor = Path::new(args.get(1).context("Missing program")?);
    let hash = args
        .get(2)
        .and_then(|s| s.to_str())
        .context("Missing digest")?;
    let root = editor.parent().context("Missing program directory")?;
    let kind = Distribution::detect(root)?;
    ensure!(
        editor.is_absolute()
            && editor
                .file_name()
                .is_some_and(|n| n.eq_ignore_ascii_case(EDITOR))
            && valid_stage(dir, root, kind)
            && args
                .get(3)
                .is_some_and(|s| s == "--nanobug-restart-command"),
        "Invalid update location"
    );
    let lock = File::open(dir.join(HANDOFF))?;
    lock.lock()?;
    let mut restart = Command::new(editor);
    restart.args(&args[3..]).env(STAGE, dir);
    let package = dir.join(kind.package());
    let result = apply(kind, root, dir, editor, &package, hash, &mut restart);
    let _ = fs::remove_file(&package);
    if let Err(error) = result {
        report(&error);
        restart.spawn()?;
    }
    Ok(())
}

fn apply(
    kind: Distribution,
    root: &Path,
    dir: &Path,
    editor: &Path,
    package: &Path,
    hash: &str,
    restart: &mut Command,
) -> Result<()> {
    let mut download = File::options()
        .read(true)
        .share_mode(FILE_SHARE_READ)
        .open(package)?;
    verify(&mut download, hash)?;
    download.rewind()?;
    let stage = tempfile::tempdir_in(dir)?;
    FullPackage.prepare(kind, root, &mut download, stage.path())?;
    // A different editor instance may have installed another release in the meantime.
    let mut original = File::open(editor)?;
    original.try_lock()?;
    let mut current = Sha256::new();
    io::copy(&mut original, &mut current)?;
    verify(
        &mut File::open(std::env::current_exe()?)?,
        &format!("{:x}", current.finalize()),
    )?;
    drop(original);
    match kind {
        Distribution::Portable => portable::install(root, stage.path(), || start(restart, dir)),
        Distribution::Installed => {
            let result = installer(package, root).status()?;
            ensure!(result.success(), "Setup: {result}");
            start(restart, dir)
        }
    }
}

/// Keep the original destination, including custom paths with spaces. Let Inno
/// handle its own elevation and never request forced shutdown of other programs.
fn installer(package: &Path, root: &Path) -> Command {
    let mut destination = OsString::from("/DIR=");
    destination.push(root);
    let mut setup = Command::new(package);
    setup
        .args([
            "/SILENT",
            "/NORESTART",
            "/NOCLOSEAPPLICATIONS",
            "/NORESTARTAPPLICATIONS",
        ])
        .arg(destination);
    setup
}

#[test]
fn installed_update_uses_one_destination_argument_and_keeps_restart_control() {
    let setup = installer(Path::new("setup.exe"), Path::new(r"C:\My Apps\编辑器"));
    let args: Vec<_> = setup.get_args().collect();
    assert_eq!(
        args.last().unwrap().to_str(),
        Some(r"/DIR=C:\My Apps\编辑器")
    );
    assert!(args.iter().any(|arg| *arg == "/NORESTART"));
    assert!(args.iter().any(|arg| *arg == "/NOCLOSEAPPLICATIONS"));
}

fn start(restart: &mut Command, dir: &Path) -> Result<()> {
    let mut child = restart.spawn()?;
    // A slow, still-running editor must never be killed or started twice.
    for _ in 0..300 {
        if dir.join("ready").exists() {
            return Ok(());
        }
        if let Some(status) = child.try_wait()? {
            anyhow::bail!("Nanobug exited during startup: {status}");
        }
        thread::sleep(Duration::from_millis(100));
    }
    Ok(())
}

/// Signal the first open window, then remove only known files after the helper exits.
pub(crate) fn ready() {
    let Some(dir) = std::env::var_os(STAGE).map(PathBuf::from) else {
        return;
    };
    let Ok(editor) = std::env::current_exe() else {
        return;
    };
    let Some(root) = editor.parent() else { return };
    let Ok(kind) = Distribution::detect(root) else {
        return;
    };
    if !valid_stage(&dir, root, kind) || !dir.join(HELPER).is_file() || !dir.join(HANDOFF).is_file()
    {
        return;
    }
    if File::create_new(dir.join("ready")).is_err() {
        return;
    }
    thread::spawn(move || {
        for _ in 0..200 {
            match fs::remove_file(dir.join(HELPER)) {
                Ok(()) => break,
                Err(e) if e.kind() == ErrorKind::NotFound => break,
                Err(_) => thread::sleep(Duration::from_millis(100)),
            }
        }
        for name in ["ready", HANDOFF] {
            let _ = fs::remove_file(dir.join(name));
        }
        let _ = fs::remove_dir(dir);
    });
}
