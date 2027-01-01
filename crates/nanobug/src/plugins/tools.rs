//! Prepare and own native tool processes without logging their arguments.

mod archive;
pub(super) mod background;
mod language;
pub(super) mod lsp;
mod receipt;

use super::package::{InstallStore, Installed, ToolDecl};
use anyhow::{Context, Result, ensure};
use nanobug_plugin_sdk::{DocumentSnapshot, MAX_DOCUMENT_BYTES};
use serde_json::{Value, json};
use std::{
    io::{Read, Write},
    path::{Path, PathBuf},
    process::{Child, ChildStdout, Command, ExitStatus, Stdio},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};

pub(super) use language::{FormatAdapter, format_language, validate_formatter};
pub(super) use receipt::review;
pub use receipt::{ToolOperation, ToolOperationState};

const OUTPUT_LIMIT: usize = 64 * 1024;

/// Keep the managed archive reserved for the entire lifetime of an executable use.
#[derive(Debug)]
pub(super) struct PreparedExecutable {
    path: PathBuf,
    _lease: Option<archive::Lease>,
}

impl PreparedExecutable {
    pub(super) fn path(&self) -> &Path {
        &self.path
    }
}

/// Package and configuration identity captured when the user authorizes a command.
#[derive(Clone)]
pub(super) struct Source {
    pub store: InstallStore,
    pub record: Arc<Installed>,
    pub declaration: ToolDecl,
    pub configured_path: Option<String>,
    pub project: PathBuf,
    pub closed: Arc<AtomicBool>,
}

impl Source {
    /// Resolve user-selected tools first, then a bundled or verified downloadable asset.
    pub(super) fn executable(&self) -> Result<PreparedExecutable> {
        ensure!(
            !self.closed.load(Ordering::Acquire),
            "Project closed before tool preparation"
        );
        if let Some(path) = &self.configured_path {
            let path = existing(&self.project, Path::new(path))?;
            let lease = archive::lease_existing(self.store.state_root(), &path, &self.closed)?;
            return Ok(PreparedExecutable {
                path,
                _lease: lease,
            });
        }
        if let Some(path) = &self.declaration.executable {
            let path = self.store.verified_asset(&self.record.release, path)?;
            return Ok(PreparedExecutable {
                path: existing(&self.project, &path)?,
                _lease: None,
            });
        }
        let download = self
            .declaration
            .downloads
            .get(&self.store.compatibility().platform)
            .context(
                "No native tool archive for this platform. Configure an existing tool path.",
            )?;
        ensure!(
            self.record
                .grants
                .contains(&nanobug_plugin_sdk::Permission::Network),
            "Native tool downloads require network permission"
        );
        archive::prepare(self.store.state_root(), download, &self.closed)
    }
}

/// Authority and input checked by the host before launching a native command once.
pub(super) struct Run {
    pub profile: PathBuf,
    pub namespace: String,
    pub tool: String,
    pub project: PathBuf,
    pub executable: PathBuf,
    pub args: Vec<String>,
    pub closed: Arc<AtomicBool>,
    pub timeout: Duration,
}

pub(super) fn check_args(args: &[String]) -> Result<()> {
    ensure!(
        args.len() <= 64
            && args.iter().map(String::len).sum::<usize>() <= 8192
            && args.iter().all(|arg| !arg.contains('\0')),
        "Native tool arguments exceed limits or contain NUL"
    );
    Ok(())
}

pub(super) fn execute(run: Run) -> Result<Value> {
    execute_input(run, None)
}

/// Execute one declared operation with a bounded UTF-8 request over stdin.
pub(super) fn execute_input(run: Run, input: Option<String>) -> Result<Value> {
    execute_input_bounded(run, input, 256 * 1024)
}

/// Capture a negotiated native panel result without changing stdin, stderr or process limits.
pub(super) fn execute_input_bounded(
    run: Run,
    input: Option<String>,
    output_limit: usize,
) -> Result<Value> {
    ensure!(
        output_limit <= 8 * 1024 * 1024,
        "Native tool output allowance exceeds 8 MiB"
    );
    execute_captured(run, input, output_limit, None, None, ReceiptPolicy::Record)
}

pub(super) struct ComparisonContext<'a> {
    pub extensions: &'a str,
    pub version: Option<&'a str>,
    pub speculative: bool,
}

/// Host-only capture budget. Source bodies must be removed before a reply enters the plugin runtime.
pub(super) fn execute_comparison(
    run: Run,
    input: String,
    cancel: &crate::comparison_service::Cancellation,
    context: ComparisonContext<'_>,
) -> Result<Value> {
    execute_captured(
        run,
        Some(input),
        256 * 1024 * 1024,
        Some(cancel),
        Some(context),
        ReceiptPolicy::Record,
    )
}

enum ReceiptPolicy {
    Record,
    Status,
}

/// Only the host's fixed status probe may omit an operation journal entry.
/// Guest-supplied requests, even with identical arguments, always take the recorded path.
pub(super) fn execute_status(mut run: Run, input: String) -> Result<Value> {
    run.args = vec![nanobug_plugin_sdk::files::STATUS_ARGUMENT.into()];
    execute_captured(
        run,
        Some(input),
        8 * 1024 * 1024,
        None,
        None,
        ReceiptPolicy::Status,
    )
}

fn execute_captured(
    run: Run,
    input: Option<String>,
    output_limit: usize,
    cancel: Option<&crate::comparison_service::Cancellation>,
    context: Option<ComparisonContext<'_>>,
    policy: ReceiptPolicy,
) -> Result<Value> {
    check_run(&run)?;
    ensure!(
        !cancel.is_some_and(|c| c.cancelled()),
        "Comparison capture cancelled"
    );
    ensure!(
        input.as_ref().is_none_or(|text| text.len() <= 256 * 1024),
        "Native tool input exceeds 256 KiB"
    );
    let operation = match policy {
        ReceiptPolicy::Record => Some(receipt::Operation::start(
            &run.profile,
            &run.namespace,
            &run.tool,
        )?),
        ReceiptPolicy::Status => None,
    };
    let mut command = command(&run.executable, &run.project);
    let comparison = context.is_some();
    if let Some(context) = context {
        use nanobug_plugin_sdk::comparison::{
            IF_VERSION_ENV, PREVIEW_EXTENSIONS_ENV, SPECULATIVE_ENV, TEXT_FRAME_ENV,
        };
        command.env(TEXT_FRAME_ENV, "1");
        command.env(PREVIEW_EXTENSIONS_ENV, context.extensions);
        command
            .env_remove(IF_VERSION_ENV)
            .env_remove(SPECULATIVE_ENV);
        if let Some(version) = context.version {
            command.env(IF_VERSION_ENV, version);
        }
        if context.speculative {
            command.env(SPECULATIVE_ENV, "1");
        }
    }
    command
        .args(&run.args)
        .stdin(if input.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stderr(Stdio::piped());
    let mut child = if run.closed.load(Ordering::Acquire) {
        if let Some(op) = &operation {
            op.not_started()?;
        }
        anyhow::bail!("Project closed before tool start");
    } else {
        match command.spawn() {
            Ok(child) => child,
            Err(error) => {
                if let Some(op) = &operation {
                    op.not_started()?;
                }
                return Err(error).context("Could not start declared native tool");
            }
        }
    };
    // Drain stderr concurrently: an error-heavy child must never wait on a full pipe.
    let errors = read_format_pipe(
        child
            .stderr
            .take()
            .context("Native tool stderr is unavailable")?,
        OUTPUT_LIMIT,
    );
    let limit = if input.is_some() {
        output_limit
    } else {
        OUTPUT_LIMIT
    };
    let written = if let Some(text) = input {
        let mut stdin = child
            .stdin
            .take()
            .context("Native tool stdin is unavailable")?;
        let (send, receive) = mpsc::sync_channel(1);
        std::thread::spawn(move || {
            let result = stdin.write_all(text.as_bytes());
            drop(stdin);
            let _ = send.send(result);
        });
        Some(receive)
    } else {
        None
    };
    let pending = || match &operation {
        Some(op) => format!("Tool operation {}; result pending", op.id()),
        None => "File status query interrupted".to_owned(),
    };
    let (status, output) = collect(
        Process::own(child).with_context(pending)?,
        &run,
        cancel,
        move |stdout| Ok(capture(stdout, limit)?),
        |status| {
            // Publish the exit before output collection or delivery to the requesting runtime.
            operation
                .as_ref()
                .map_or(Ok(()), |op| op.exited(status.code()))
        },
    )
    .with_context(pending)?;
    if status.success()
        && let Some(written) = written
    {
        written
            .recv_timeout(Duration::from_secs(1))
            .context("Native tool did not consume its input")??;
    }
    let errors = errors
        .recv_timeout(Duration::from_secs(1))
        .ok()
        .and_then(Result::ok);
    let errors_truncated = errors.as_ref().is_none_or(|data| data.len() > OUTPUT_LIMIT);
    let truncated = output.as_ref().is_none_or(|data| data.truncated) || errors_truncated;
    // Adopt large UTF-8 captures directly. Serializing them through json! duplicates both sides.
    let stdout = match output.map(|data| String::from_utf8(data.bytes)) {
        Some(Ok(text)) => text,
        Some(Err(error)) if comparison => {
            return Err(error).context("Comparison output is not UTF-8");
        }
        Some(Err(error)) => String::from_utf8_lossy(error.as_bytes()).into_owned(),
        None => String::new(),
    };
    let mut reply = json!({
        "operation": operation.as_ref().map(receipt::Operation::id), "state": "exited", "code": status.code(),
        "stderr": errors.as_ref().map(|data| String::from_utf8_lossy(&data[..data.len().min(OUTPUT_LIMIT)])).unwrap_or_default(),
        "truncated": truncated,
    });
    reply["stdout"] = Value::String(stdout);
    Ok(reply)
}

fn check_run(run: &Run) -> Result<()> {
    ensure!(
        !run.closed.load(Ordering::Acquire),
        "Project closed before tool start"
    );
    check_args(&run.args)?;
    ensure!(
        run.executable.is_absolute() && run.executable.is_file(),
        "Native tool executable is unavailable"
    );
    Ok(())
}

/// A known executable with no shell, no visible console, and an owned process group.
fn command(executable: &Path, directory: &Path) -> Command {
    let mut command = Command::new(executable);
    command
        .current_dir(directory)
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000);
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    command
}

/// Format a snapshot over pipes. Only the caller can apply the returned text to the buffer.
fn format_snapshot(
    mut launch: Command,
    tool: &str,
    document: &DocumentSnapshot,
    deadline: Instant,
    closed: &AtomicBool,
) -> Result<String> {
    let check = || {
        ensure!(
            !closed.load(Ordering::Acquire),
            "Project execution was stopped"
        );
        ensure!(Instant::now() < deadline, "{tool} timed out");
        Ok(())
    };
    check()?;
    launch.stdin(Stdio::piped()).stderr(Stdio::piped());
    check()?;
    let mut process = Process::own(
        launch
            .spawn()
            .with_context(|| format!("Could not start {tool}"))?,
    )?;
    let mut stdin = process
        .child
        .stdin
        .take()
        .context("Formatter stdin is unavailable")?;
    let stdout = process
        .child
        .stdout
        .take()
        .context("Formatter stdout is unavailable")?;
    let stderr = process
        .child
        .stderr
        .take()
        .context("Formatter stderr is unavailable")?;
    let source = document.text.clone();
    let (writer, written) = mpsc::sync_channel(1);
    // Drain both streams while supplying stdin so large snapshots cannot block the child.
    std::thread::spawn(move || {
        let result = stdin.write_all(source.as_bytes());
        drop(stdin);
        let _ = writer.send(result);
    });
    let output = read_format_pipe(stdout, MAX_DOCUMENT_BYTES);
    let errors = read_format_pipe(stderr, OUTPUT_LIMIT);
    let status = loop {
        check()?;
        if let Some(status) = process.child.try_wait()? {
            process.group.take();
            break status;
        }
        std::thread::sleep(Duration::from_millis(5));
    };
    let remaining = || deadline.saturating_duration_since(Instant::now());
    if !status.success() {
        let stderr = errors.recv_timeout(remaining()).ok().and_then(Result::ok);
        let details = stderr.as_deref().map(String::from_utf8_lossy);
        let summary: String = details
            .as_deref()
            .and_then(|text| text.lines().find(|line| !line.trim().is_empty()))
            .unwrap_or("Check the document syntax and installed formatter")
            .chars()
            .filter(|c| !c.is_control())
            .take(240)
            .collect();
        anyhow::bail!("{tool} failed: {summary}");
    }
    written
        .recv_timeout(remaining())
        .context("Formatter did not finish reading its input")??;
    let bytes = output
        .recv_timeout(remaining())
        .context("Formatter did not finish writing its output")??;
    check()?;
    ensure!(
        bytes.len() <= MAX_DOCUMENT_BYTES,
        "Formatter output exceeds the plugin document size limit"
    );
    ensure!(
        !bytes.is_empty() || document.text.trim().is_empty(),
        "Formatter returned no text"
    );
    let text = String::from_utf8(bytes).context("Formatter output is not UTF-8")?;
    Ok(if text.contains("\r\n") {
        text.replace("\r\n", "\n")
    } else {
        text
    })
}

/// Keep a bounded prefix while draining the pipe to EOF so the process can exit normally.
fn read_format_pipe(
    mut pipe: impl Read + Send + 'static,
    limit: usize,
) -> mpsc::Receiver<std::io::Result<Vec<u8>>> {
    let (send, receive) = mpsc::sync_channel(1);
    std::thread::spawn(move || {
        let mut bytes = Vec::new();
        let result = (|| {
            pipe.by_ref()
                .take(limit as u64 + 1)
                .read_to_end(&mut bytes)?;
            std::io::copy(&mut pipe, &mut std::io::sink())?;
            Ok(bytes)
        })();
        let _ = send.send(result);
    });
    receive
}

struct Captured {
    bytes: Vec<u8>,
    truncated: bool,
}

fn capture(mut source: impl Read, limit: usize) -> std::io::Result<Captured> {
    let mut bytes = Vec::new();
    let mut truncated = false;
    let mut block = vec![0; 64 * 1024];
    loop {
        let count = source.read(&mut block)?;
        if count == 0 {
            return Ok(Captured { bytes, truncated });
        }
        let kept = count.min(limit - bytes.len());
        bytes.extend_from_slice(&block[..kept]);
        truncated |= kept != count;
    }
}

fn collect<T: Send + 'static>(
    mut process: Process,
    run: &Run,
    cancel: Option<&crate::comparison_service::Cancellation>,
    read_output: impl FnOnce(ChildStdout) -> Result<T> + Send + 'static,
    on_exit: impl FnOnce(ExitStatus) -> Result<()>,
) -> Result<(ExitStatus, Option<T>)> {
    let stdout = process
        .child
        .stdout
        .take()
        .context("Native tool output is unavailable")?;
    let (send, receive) = mpsc::sync_channel(1);
    std::thread::spawn(move || {
        let _ = send.send(read_output(stdout));
    });
    let deadline = Instant::now() + run.timeout;
    loop {
        if let Some(status) = process.child.try_wait()? {
            process.group.take();
            on_exit(status)?;
            return Ok((
                status,
                receive
                    .recv_timeout(Duration::from_secs(1))
                    .ok()
                    .and_then(Result::ok),
            ));
        }
        if cancel.is_some_and(|c| c.cancelled()) {
            // A superseded preview has a known end. Close its child group and finalize
            // the receipt instead of leaving a pending operation in the user profile.
            process.group.take();
            let _ = process.child.kill();
            on_exit(process.child.wait()?)?;
            anyhow::bail!("Comparison capture cancelled");
        }
        if Instant::now() >= deadline || run.closed.load(Ordering::Acquire) {
            anyhow::bail!(
                "Native tool did not finish before the project closed or deadline expired"
            );
        }
        // Cancellable foreground previews should not pay another full supervisor tick at exit.
        std::thread::sleep(Duration::from_millis(if cancel.is_some() { 4 } else { 20 }));
    }
}

/// Development builds are repeatable. They do not need a one-time tool operation journal.
pub(super) fn build<T: Send + 'static>(
    run: Run,
    read_output: impl FnOnce(ChildStdout) -> Result<T> + Send + 'static,
) -> Result<(Option<i32>, Option<T>)> {
    check_run(&run)?;
    let mut launch = command(&run.executable, &run.project);
    let process = Process::own(launch.args(&run.args).stdin(Stdio::null()).spawn()?)?;
    let (status, output) = collect(process, &run, None, read_output, |_| Ok(()))?;
    Ok((status.code(), output))
}

/// A process that is stopped and reaped even on an early return.
struct Process {
    child: Child,
    group: Option<ProcessGroup>,
}

impl Process {
    fn own(mut child: Child) -> Result<Self> {
        match ProcessGroup::attach(&child) {
            Ok(group) => Ok(Self {
                child,
                group: Some(group),
            }),
            Err(error) => {
                let _ = child.kill();
                let _ = child.wait();
                Err(error)
            }
        }
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        self.group.take();
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[cfg(windows)]
struct ProcessGroup(windows_sys::Win32::Foundation::HANDLE);

// SAFETY: A Windows job handle is process-wide. This unique owner can move across threads.
#[cfg(windows)]
unsafe impl Send for ProcessGroup {}

#[cfg(windows)]
impl ProcessGroup {
    fn attach(child: &Child) -> Result<Self> {
        use std::os::windows::io::AsRawHandle;
        use windows_sys::Win32::System::JobObjects::*;
        let job = unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) };
        ensure!(!job.is_null(), "Could not create tool process group");
        let group = Self(job);
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        let configured = unsafe {
            SetInformationJobObject(
                job,
                JobObjectExtendedLimitInformation,
                (&limits as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
                std::mem::size_of_val(&limits) as u32,
            )
        };
        ensure!(configured != 0, "Could not configure tool process group");
        ensure!(
            unsafe { AssignProcessToJobObject(job, child.as_raw_handle()) } != 0,
            "Could not own tool process"
        );
        Ok(group)
    }
}

#[cfg(windows)]
impl Drop for ProcessGroup {
    fn drop(&mut self) {
        unsafe { windows_sys::Win32::Foundation::CloseHandle(self.0) };
    }
}

#[cfg(unix)]
struct ProcessGroup(rustix::process::Pid);

#[cfg(unix)]
impl ProcessGroup {
    fn attach(child: &Child) -> Result<Self> {
        Ok(Self(
            rustix::process::Pid::from_raw(child.id() as i32).context("Invalid tool process ID")?,
        ))
    }
}

#[cfg(unix)]
impl Drop for ProcessGroup {
    fn drop(&mut self) {
        let _ = rustix::process::kill_process_group(self.0, rustix::process::Signal::KILL);
    }
}

/// Resolve a user-selected existing executable, including paths relative to a project.
pub(super) fn existing(root: &Path, path: &Path) -> Result<PathBuf> {
    let path = root.join(path).canonicalize()?;
    ensure!(path.is_file(), "Native tool path is not a file");
    #[cfg(windows)]
    ensure!(
        path.extension()
            .and_then(|value| value.to_str())
            .is_some_and(|ext| ext.eq_ignore_ascii_case("exe")),
        "Windows native tools must be executable files"
    );
    Ok(path)
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn only_host_status_queries_skip_persistent_receipts() -> Result<()> {
        let folder = tempfile::tempdir()?;
        let namespace = "3".repeat(64);
        let run = || Run {
            profile: folder.path().join("profile"),
            namespace: namespace.clone(),
            tool: "fixture".into(),
            project: folder.path().to_owned(),
            executable: std::env::current_exe().unwrap(),
            args: vec![nanobug_plugin_sdk::files::STATUS_ARGUMENT.into()],
            closed: Arc::new(AtomicBool::new(false)),
            timeout: Duration::from_secs(5),
        };
        // The test harness rejects this option. Even a failed probe must not write a receipt.
        let profile = run().profile;
        let status = execute_status(run(), String::new())?;
        assert!(status["operation"].is_null());
        assert!(!profile.exists());
        let guest = execute_input(run(), Some(String::new()))?;
        assert_eq!(review(&profile, &namespace)?[0].id, guest["operation"]);
        Ok(())
    }

    /// Child fixture emits enough data to exercise both pipe drains without a shell or script.
    #[test]
    #[ignore = "subprocess fixture for negotiated_native_output_keeps_other_pipe_bounds"]
    fn bounded_output_fixture() {
        let mut request = String::new();
        std::io::stdin().read_to_string(&mut request).unwrap();
        if request == "stderr" {
            std::io::stderr()
                .write_all(&vec![b'e'; 100 * 1024])
                .unwrap();
        }
        std::io::stdout()
            .write_all(&vec![b'x'; 300 * 1024])
            .unwrap();
    }

    /// Only negotiated stdin-tool stdout grows; legacy stdout, stderr and request caps remain fixed.
    #[test]
    fn negotiated_native_output_keeps_other_pipe_bounds() -> Result<()> {
        let folder = tempfile::tempdir()?;
        let run = || Run {
            profile: folder.path().join("profile"),
            namespace: "4".repeat(64),
            tool: "fixture".into(),
            project: folder.path().to_path_buf(),
            executable: std::env::current_exe().unwrap(),
            args: vec![
                "--exact".into(),
                "plugins::tools::tests::bounded_output_fixture".into(),
                "--ignored".into(),
                "--nocapture".into(),
            ],
            closed: Arc::new(AtomicBool::new(false)),
            timeout: Duration::from_secs(5),
        };
        let ordinary = execute_input(run(), Some(String::new()))?;
        assert_eq!(ordinary["code"], 0);
        assert_eq!(ordinary["stdout"].as_str().unwrap().len(), 256 * 1024);
        assert_eq!(ordinary["truncated"], true);
        let negotiated = execute_input_bounded(run(), Some(String::new()), 8 * 1024 * 1024)?;
        assert_eq!(negotiated["code"], 0);
        assert!(negotiated["stdout"].as_str().unwrap().len() >= 300 * 1024);
        assert_eq!(negotiated["truncated"], false);
        let without_stdin = execute_input_bounded(run(), None, 8 * 1024 * 1024)?;
        assert_eq!(
            without_stdin["stdout"].as_str().unwrap().len(),
            OUTPUT_LIMIT
        );
        assert_eq!(without_stdin["truncated"], true);
        let stderr = execute_input_bounded(run(), Some("stderr".into()), 8 * 1024 * 1024)?;
        assert_eq!(stderr["code"], 0);
        assert!(stderr["stdout"].as_str().unwrap().len() >= 300 * 1024);
        assert_eq!(stderr["stderr"].as_str().unwrap().len(), OUTPUT_LIMIT);
        assert_eq!(stderr["truncated"], true);
        assert!(
            execute_input_bounded(run(), Some("x".repeat(256 * 1024 + 1)), 8 * 1024 * 1024)
                .unwrap_err()
                .to_string()
                .contains("input exceeds")
        );
        assert!(
            execute_input_bounded(run(), Some(String::new()), 8 * 1024 * 1024 + 1)
                .unwrap_err()
                .to_string()
                .contains("allowance exceeds")
        );
        Ok(())
    }

    /// Input is passed verbatim through a pipe, never interpolated into a shell command.
    #[test]
    fn git_tool_accepts_multiline_unicode_stdin() -> Result<()> {
        let folder = tempfile::tempdir()?;
        let executable = std::env::split_paths(&std::env::var_os("PATH").context("PATH")?)
            .map(|directory| directory.join("git.exe"))
            .find(|path| path.is_file())
            .context("Install Git to run the Git plugin tests")?;
        let result = execute_input(
            Run {
                profile: folder.path().join("profile"),
                namespace: "3".repeat(64),
                tool: "git".into(),
                project: folder.path().to_path_buf(),
                executable,
                args: vec!["hash-object".into(), "--stdin".into()],
                closed: Arc::new(AtomicBool::new(false)),
                timeout: Duration::from_secs(3),
            },
            Some("提交说明\n第二行\n".into()),
        )?;
        assert_eq!(result["code"], 0);
        assert_eq!(result["stdout"].as_str().unwrap().trim().len(), 40);
        assert_eq!(result["truncated"], false);
        assert_eq!(result["stderr"], "");
        Ok(())
    }

    /// Real Git failures keep the diagnostic stream beside their nonzero exit code.
    #[test]
    fn git_failure_keeps_stderr_and_exit_status() -> Result<()> {
        let folder = tempfile::tempdir()?;
        let executable = std::env::split_paths(&std::env::var_os("PATH").context("PATH")?)
            .map(|directory| directory.join("git.exe"))
            .find(|path| path.is_file())
            .context("Install Git to run the Git plugin tests")?;
        let result = execute(Run {
            profile: folder.path().join("profile"),
            namespace: "2".repeat(64),
            tool: "git".into(),
            project: folder.path().to_path_buf(),
            executable,
            args: vec!["not-a-git-command".into()],
            closed: Arc::new(AtomicBool::new(false)),
            timeout: Duration::from_secs(3),
        })?;
        assert_ne!(result["code"], 0);
        assert!(
            result["stderr"]
                .as_str()
                .is_some_and(|text| text.contains("not-a-git-command"))
        );
        assert_eq!(result["truncated"], false);
        Ok(())
    }

    #[test]
    fn existing_tool_runs_in_the_project_and_records_one_outcome() -> Result<()> {
        let folder = tempfile::tempdir()?;
        fs::write(
            folder.path().join("sample.txt"),
            "synthetic tool fixture\r\n",
        )?;
        let executable = PathBuf::from(std::env::var_os("SystemRoot").context("Windows path")?)
            .join("System32/findstr.exe");
        let profile = folder.path().join("profile");
        let result = execute(Run {
            profile: profile.clone(),
            namespace: "1".repeat(64),
            tool: "find".into(),
            project: folder.path().to_path_buf(),
            executable,
            args: vec!["synthetic".into(), "sample.txt".into()],
            closed: Arc::new(AtomicBool::new(false)),
            timeout: Duration::from_secs(3),
        })?;
        assert_eq!(result["state"], "exited");
        assert_eq!(result["code"], 0);
        assert!(
            result["stdout"]
                .as_str()
                .is_some_and(|text| text.contains("synthetic tool fixture"))
        );
        let receipts = review(&profile, &"1".repeat(64))?;
        assert_eq!(receipts.len(), 1);
        assert_eq!(receipts[0].id, result["operation"]);
        assert_eq!(receipts[0].state, ToolOperationState::Exited);
        assert_eq!(receipts[0].code, Some(0));
        Ok(())
    }
}
