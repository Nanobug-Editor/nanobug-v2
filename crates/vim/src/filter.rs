//! Execute a user-entered editor filter against a snapshot of selected lines.

use anyhow::{Context, Result, ensure};
use std::{
    io::{Read, Seek, SeekFrom, Write},
    path::Path,
    process::{Command, Stdio},
};

/// Maximum text returned by a filter, matching the document's file size limit.
const LIMIT: u64 = 16 * 1024 * 1024;

/// Run `command` in `directory` with `input` on stdin and return UTF-8 stdout.
pub fn run_filter(directory: &Path, command: &str, input: &str) -> Result<String> {
    run_shell_checked(directory, command, Some(input), || false)
}

/// Run an explicit Ex shell command without sending the buffer to stdin.
pub fn run_ex_shell(directory: &Path, command: &str) -> Result<String> {
    run_shell_checked(directory, command, None, || false)
}

/// A range filter supplies stdin. A standalone command displays stderr as well.
pub fn run_shell_checked(
    directory: &Path,
    command: &str,
    input: Option<&str>,
    cancelled: impl Fn() -> bool,
) -> Result<String> {
    ensure!(!cancelled(), "cancelled");
    let Some(input) = input else {
        return run_shell(directory, command, Stdio::null(), true, cancelled);
    };
    let mut stdin = tempfile::tempfile()?;
    stdin.write_all(input.as_bytes())?;
    if !input.ends_with('\n') {
        stdin.write_all(b"\n")?;
    }
    stdin.rewind()?;
    let output = run_shell(directory, command, Stdio::from(stdin), false, cancelled)?;
    ensure!(
        !output.contains('\0'),
        nanobug_i18n::text("document.binary_file")
    );
    Ok(output)
}

/// Run a shell command at `directory`, retaining stderr when `display` is requested.
fn run_shell(
    directory: &Path,
    command: &str,
    stdin: Stdio,
    display: bool,
    cancelled: impl Fn() -> bool,
) -> Result<String> {
    // A blocking pipe read would prevent interrupting a silent process.
    let mut stdout = tempfile::tempfile()?;
    let mut stderr = tempfile::tempfile()?;
    #[cfg(windows)]
    let mut process = {
        use std::os::windows::process::CommandExt;
        let mut process = Command::new("cmd.exe");
        process
            .args(["/D", "/C"])
            .raw_arg(command)
            .creation_flags(0x0800_0000);
        process
    };
    #[cfg(not(windows))]
    let mut process = {
        let mut process = Command::new("sh");
        process.args(["-c", command]);
        process
    };
    let mut child = process
        .current_dir(directory)
        .stdin(stdin)
        .stdout(Stdio::from(stdout.try_clone()?))
        .stderr(Stdio::from(stderr.try_clone()?))
        .spawn()
        .context("start editor filter")?;
    let status = loop {
        let stop = cancelled();
        if stop || stdout.metadata()?.len() > LIMIT || stderr.metadata()?.len() > LIMIT {
            let _ = child.kill();
            let _ = child.wait();
            ensure!(!stop, "cancelled");
            anyhow::bail!(nanobug_i18n::text("document.file_too_large"));
        }
        if let Some(status) = child.try_wait()? {
            break status;
        }
        std::thread::sleep(std::time::Duration::from_millis(8));
    };
    let mut output = Vec::new();
    stdout.rewind()?;
    stdout.take(LIMIT + 1).read_to_end(&mut output)?;
    ensure!(
        output.len() as u64 <= LIMIT,
        nanobug_i18n::text("document.file_too_large")
    );
    if !status.success() || display {
        stderr.seek(SeekFrom::Start(0))?;
        let mut detail = Vec::new();
        stderr
            .take(if display { LIMIT } else { 4096 })
            .read_to_end(&mut detail)?;
        if !status.success() {
            anyhow::bail!(
                "{status}\n{}{}",
                String::from_utf8_lossy(&output),
                String::from_utf8_lossy(&detail)
            );
        }
        if !detail.is_empty() {
            if !output.is_empty() && !output.ends_with(b"\n") {
                output.push(b'\n');
            }
            output.extend(detail);
        }
    }
    let text = if display {
        String::from_utf8_lossy(&output).replace('\0', "^@")
    } else {
        String::from_utf8(output).context(nanobug_i18n::text("document.requires_utf8"))?
    };
    Ok(text.replace("\r\n", "\n"))
}
