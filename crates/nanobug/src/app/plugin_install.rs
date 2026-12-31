//! Headless ZIP installation before native startup, with one machine-readable batch receipt.

use anyhow::{Context, Result, bail, ensure};
use nanobug::commands::{Call, Command, CommandResult, Failure, NoArgs, Origin, Source};
use nanobug::filesystem::display_path;
use nanobug::plugins::session::{Options, Session, ZipInstallResult};
use serde::Serialize;
use std::{
    ffi::{OsStr, OsString},
    fs::{File, OpenOptions},
    io::Write,
    path::{Path, PathBuf},
};

const INSTALL: Command<NoArgs, ()> = Command::new("plugins.install_zips");

/// An explicit installation invocation, independent of editor startup and session recovery.
struct Request {
    /// ZIP paths resolved against the process working directory, in requested order.
    archives: Vec<PathBuf>,
    /// Existing profile selection semantics, with guest activation disabled during installation.
    options: Options,
    /// Optional new JSON receipt file; an existing destination is never overwritten.
    report: Option<PathBuf>,
}

/// Stable JSON receipt for all requested archives, including unsuccessful entries.
#[derive(Serialize)]
struct Report {
    /// Per-archive results in the same order as the command line.
    results: Vec<ArchiveResult>,
    /// Number of successfully published installations.
    installed: usize,
    /// Number of archives that could not be installed.
    failed: usize,
}

/// A printable archive result; native path bytes are retained by the installer itself.
#[derive(Serialize)]
struct ArchiveResult {
    /// Display form of the original absolute input path.
    path: String,
    /// Either `installed` or `failed`.
    status: &'static str,
    /// Name from the validated manifest when installation succeeds.
    #[serde(skip_serializing_if = "Option::is_none")]
    name: Option<String>,
    /// Stable manifest ID when installation succeeds.
    #[serde(skip_serializing_if = "Option::is_none")]
    id: Option<String>,
    /// Installed semantic version when installation succeeds.
    #[serde(skip_serializing_if = "Option::is_none")]
    version: Option<String>,
    /// Complete installation failure, without discarding the remaining batch.
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<String>,
}

impl Report {
    /// Convert the supervisor's `results` into the command-line receipt.
    fn from_results(results: Vec<ZipInstallResult>) -> Self {
        let results: Vec<_> = results
            .into_iter()
            .map(|item| match item.result {
                Ok(installed) => {
                    let manifest = installed.release.manifest;
                    ArchiveResult {
                        path: item.path.to_string_lossy().into_owned(),
                        status: "installed",
                        name: Some(manifest.name),
                        id: Some(manifest.id),
                        version: Some(manifest.version.to_string()),
                        error: None,
                    }
                }
                Err(error) => ArchiveResult::failed(&item.path, error),
            })
            .collect();
        let installed = results.iter().filter(|item| item.error.is_none()).count();
        let failed = results.len() - installed;
        Self {
            results,
            installed,
            failed,
        }
    }

    /// Preserve every `archive` in the receipt if the session cannot accept the batch.
    fn unavailable(archives: &[PathBuf], error: String) -> Self {
        Self {
            results: archives
                .iter()
                .map(|path| ArchiveResult::failed(path, error.clone()))
                .collect(),
            installed: 0,
            failed: archives.len(),
        }
    }
}

impl ArchiveResult {
    /// Describe a rejected `path` using its installation `error`.
    fn failed(path: &Path, error: String) -> Self {
        Self {
            path: path.to_string_lossy().into_owned(),
            status: "failed",
            name: None,
            id: None,
            version: None,
            error: Some(error),
        }
    }
}

/// Run an explicit installation from `args`, resolving paths against `cwd`.
/// Ordinary startup returns `None`; installation returns exit code 0, 1 or 2 without a GUI.
pub(super) fn run_if_requested(args: &[OsString], cwd: &Path) -> Option<i32> {
    if !requested(args) {
        return None;
    }
    let request = match parse(args, cwd) {
        Ok(request) => request,
        Err(error) => {
            eprintln!("{error:#}");
            return Some(2);
        }
    };
    let call = Call::restricted(Origin::User(Source::Direct), [INSTALL.id]);
    Some(match install(request, call) {
        Ok(()) => 0,
        Err(error) if error.code == "install_report_unavailable" => 2,
        Err(_) => 1,
    })
}

fn install(request: Request, call: Call) -> CommandResult<()> {
    super::headless::package(INSTALL, "plugin_feedback.install_zips", call, move || {
        install_batch(&request)
    })
}

fn install_batch(request: &Request) -> CommandResult<()> {
    let mut report_file = reserve_report(request).map_err(|error| {
        eprintln!("{error:#}");
        Failure::failed("install_report_unavailable")
    })?;
    let (session, _notifications) = Session::start(request.options.clone());
    let results = session
        .install_zips(request.archives.clone())
        .and_then(|reply| {
            reply
                .recv_blocking()
                .context(nanobug::i18n::text("plugin_feedback.installer_stopped"))
        });
    let report = match results {
        Ok(results) => Report::from_results(results),
        Err(error) => {
            let message = session.view().message.clone();
            Report::unavailable(
                &request.archives,
                if message.is_empty() {
                    format!("{error:#}")
                } else {
                    format!("{error:#}: {message}")
                },
            )
        }
    };
    let mut bytes = serde_json::to_vec(&report).expect("installation receipt contains JSON values");
    bytes.push(b'\n');
    let mut code = i32::from(report.failed > 0);
    if let Some(file) = &mut report_file
        && let Err(error) = file.write_all(&bytes).and_then(|()| file.sync_all())
    {
        eprintln!(
            "{}",
            nanobug::i18n::format("plugin_feedback.report_write", &[("error", &error)])
        );
        code = 1;
    }
    let mut stdout = std::io::stdout().lock();
    if let Err(error) = stdout.write_all(&bytes).and_then(|()| stdout.flush()) {
        eprintln!(
            "{}",
            nanobug::i18n::format("plugin_feedback.results_write", &[("error", &error)])
        );
        if report_file.is_none() {
            code = 1;
        }
    }
    if code == 0 {
        Ok(())
    } else {
        Err(Failure::failed("plugin_install_failed"))
    }
}

/// Detect installer switches before `--`, without treating another option's value as a switch.
fn requested(args: &[OsString]) -> bool {
    let mut rest = args.iter();
    while let Some(arg) = rest.next() {
        match arg.to_str() {
            Some("--") => break,
            Some("--install-plugin" | "--install-report") => return true,
            Some("--plugin-profile" | "--plugin-dev-profile" | "--plugin-trace") => {
                rest.next();
            }
            _ => {}
        }
    }
    false
}

/// Parse the installation-only `args`; arguments after `--` are always literal ZIP paths.
fn parse(args: &[OsString], cwd: &Path) -> Result<Request> {
    let mut archives = Vec::new();
    let mut options = Vec::new();
    let mut report = None;
    let mut install = false;
    let mut rest = args.iter();
    while let Some(arg) = rest.next() {
        match arg.to_str() {
            Some("--") => {
                archives.extend(rest.map(|path| cwd.join(path)));
                break;
            }
            Some("--install-plugin") => install = true,
            Some("--install-report") => {
                ensure!(
                    report.is_none(),
                    nanobug::i18n::text("plugin_feedback.one_report")
                );
                report = Some(cwd.join(value(&mut rest, "--install-report")?));
            }
            Some("--plugin-profile" | "--plugin-dev-profile" | "--plugin-trace") => {
                options.push(arg.clone());
                options.push(value(&mut rest, &arg.to_string_lossy())?.to_owned());
            }
            Some("--no-plugins") => options.push(arg.clone()),
            Some(flag) if flag.starts_with('-') => bail!(nanobug::i18n::format(
                "plugin_feedback.unknown_option",
                &[("flag", &flag)]
            )),
            _ => archives.push(cwd.join(arg)),
        }
    }
    ensure!(
        install,
        nanobug::i18n::text("plugin_feedback.report_requires_install")
    );
    ensure!(
        !archives.is_empty(),
        nanobug::i18n::text("plugin_feedback.zip_required")
    );
    ensure!(
        archives.len() <= 256,
        nanobug::i18n::text("plugin_feedback.zip_limit")
    );
    let mut options = Options::take(&mut options, cwd)?;
    options.enabled = false;
    Ok(Request {
        archives,
        options,
        report,
    })
}

/// Read one required option value from `rest`, diagnosing a missing value for `flag`.
fn value<'a>(rest: &mut impl Iterator<Item = &'a OsString>, flag: &str) -> Result<&'a OsStr> {
    let value = rest.next().with_context(|| {
        nanobug::i18n::format("plugin_feedback.path_required", &[("flag", &flag)])
    })?;
    ensure!(
        !value.is_empty() && !value.to_string_lossy().starts_with("--"),
        nanobug::i18n::format("plugin_feedback.path_required", &[("flag", &flag)])
    );
    Ok(value)
}

/// Reserve a new report before installation, keeping receipts outside package and state storage.
fn reserve_report(request: &Request) -> Result<Option<File>> {
    let Some(path) = &request.report else {
        return Ok(None);
    };
    let parent = path
        .parent()
        .context(nanobug::i18n::text("plugin_feedback.report_parent"))?
        .canonicalize()
        .context(nanobug::i18n::text("plugin_feedback.report_directory"))?;
    let filename = path
        .file_name()
        .context(nanobug::i18n::text("plugin_feedback.report_filename"))?;
    // A missing input must remain missing, rather than becoming the reserved JSON report.
    for archive in &request.archives {
        let same_name = archive.file_name().is_some_and(|name| {
            #[cfg(windows)]
            {
                name.as_encoded_bytes()
                    .eq_ignore_ascii_case(filename.as_encoded_bytes())
            }
            #[cfg(not(windows))]
            {
                name == filename
            }
        });
        let same_parent = archive
            .parent()
            .and_then(|path| path.canonicalize().ok())
            .is_some_and(|path| path == parent);
        ensure!(
            !(same_name && same_parent),
            nanobug::i18n::text("plugin_feedback.report_input")
        );
    }
    let store = request.options.clone().store()?;
    for protected in [store.root(), store.state_root()] {
        ensure!(
            !parent.starts_with(protected.canonicalize()?),
            nanobug::i18n::text("plugin_feedback.report_storage")
        );
    }
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .with_context(|| {
            nanobug::i18n::format(
                "plugin_feedback.report_create",
                &[("path", &display_path(path))],
            )
        })
        .map(Some)
}

#[cfg(test)]
mod tests {
    use super::*;
    use nanobug::commands::Status;

    #[test]
    fn headless_install_denies_unapproved_batches_before_reserving_a_report() -> Result<()> {
        let root = tempfile::tempdir()?;
        let grant = ["plugins.install_zips"];
        let direct = Origin::User(Source::Direct);
        let cancelled = Call::restricted(direct.clone(), grant);
        cancelled.cancellation().cancel();
        for (call, expected) in [
            (
                Call::restricted(direct, ["plugins.choose_zip"]),
                Status::Denied,
            ),
            (
                Call::restricted(Origin::User(Source::Menu), grant),
                Status::Denied,
            ),
            (Call::restricted(Origin::Background, grant), Status::Denied),
            (cancelled, Status::Cancelled),
        ] {
            let request = parse(
                &[
                    "--plugin-profile".into(),
                    "profile".into(),
                    "--install-plugin".into(),
                    "missing.zip".into(),
                    "--install-report".into(),
                    "receipt.json".into(),
                ],
                root.path(),
            )?;
            let failure = install(request, call).unwrap_err();
            assert!(!root.path().join("receipt.json").exists(), "{failure:?}");
            assert_eq!(failure.status, expected);
        }
        Ok(())
    }
}
