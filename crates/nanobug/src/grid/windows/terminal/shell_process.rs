//! Own the root shell of a Windows terminal independently of the PTY reader.

use alacritty_terminal::tty::Pty;
use std::os::windows::io::{AsRawHandle, BorrowedHandle, FromRawHandle, OwnedHandle};
use windows_sys::Win32::{
    Foundation::WAIT_TIMEOUT,
    System::{
        JobObjects::{
            AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
            JOB_OBJECT_LIMIT_SILENT_BREAKAWAY_OK, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
            JobObjectExtendedLimitInformation, SetInformationJobObject,
        },
        Threading::{TerminateProcess, WaitForSingleObject},
    },
};

/// ConPTY can miss a close request while the shell is still attaching to its console.
/// Keep the process identity stable even if the reader goes away or its PID is reused.
pub(super) struct ShellProcess {
    process: OwnedHandle,
    job: Option<OwnedHandle>,
}

impl ShellProcess {
    pub(super) fn watch(pty: &Pty) -> Option<Self> {
        // SAFETY: The PTY still owns its child watcher and has not moved to the reader.
        let handle = unsafe { BorrowedHandle::borrow_raw(pty.child_watcher().raw_handle()) };
        let process = handle.try_clone_to_owned().ok()?;
        let job = shell_job(&process);
        Some(Self { process, job })
    }

    /// Give normal console shutdown priority without waiting on the UI thread.
    pub(super) fn finish(self) {
        // SAFETY: This is our own duplicate of the shell process handle.
        if unsafe { WaitForSingleObject(self.process.as_raw_handle(), 0) } != WAIT_TIMEOUT {
            return;
        }
        let _ = std::thread::Builder::new()
            .name("terminal shutdown".into())
            .spawn(move || self.wait_for_exit());
    }

    fn wait_for_exit(self) {
        // The last job handle closes on return, or automatically if the editor exits first.
        // Restricted hosts may disallow a nested job. In that case use the same process handle.
        // SAFETY: The process and job stay owned throughout the wait.
        unsafe {
            if WaitForSingleObject(self.process.as_raw_handle(), 2_000) == WAIT_TIMEOUT
                && self.job.is_none()
            {
                TerminateProcess(self.process.as_raw_handle(), 1);
            }
        }
    }
}

/// Only the shell belongs to this job. Apps it launches have their own lifetimes.
fn shell_job(process: &OwnedHandle) -> Option<OwnedHandle> {
    // SAFETY: Null attributes create an unnamed, non-inheritable job with one owned handle.
    let raw = unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) };
    if raw.is_null() {
        return None;
    }
    // SAFETY: CreateJobObjectW returned a fresh handle, owned exactly once here.
    let job = unsafe { OwnedHandle::from_raw_handle(raw) };
    let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
    limits.BasicLimitInformation.LimitFlags =
        JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE | JOB_OBJECT_LIMIT_SILENT_BREAKAWAY_OK;
    // SAFETY: Both handles and the correctly sized limits buffer are live for these calls.
    let attached = unsafe {
        SetInformationJobObject(
            raw,
            JobObjectExtendedLimitInformation,
            std::ptr::from_ref(&limits).cast(),
            std::mem::size_of_val(&limits) as u32,
        ) != 0
            && AssignProcessToJobObject(raw, process.as_raw_handle()) != 0
    };
    attached.then_some(job)
}

#[cfg(test)]
mod tests {
    use crate::grid::windows::terminal::Terminal;
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::{
        Foundation::{WAIT_OBJECT_0, WAIT_TIMEOUT},
        System::Threading::{WaitForMultipleObjects, WaitForSingleObject},
    };

    /// Closing during ConPTY startup must release a shell even before it prints a prompt.
    #[test]
    fn closing_new_terminals_releases_each_shell_after_the_last_view() -> anyhow::Result<()> {
        let temp = tempfile::tempdir()?;
        let mut children = Vec::new();
        for _ in 0..5 {
            let (terminal, _events) = Terminal::start(
                temp.path().to_owned(),
                Some("set /p NANOBUG_STARTING_SHELL=".into()),
                80,
                10,
            )?;
            let process = terminal
                .session
                .shell
                .as_ref()
                .unwrap()
                .process
                .try_clone()?;
            let other = terminal.shared_view();
            drop(terminal);
            // SAFETY: The test retains this specific shell's handle while waiting.
            assert_eq!(
                unsafe { WaitForSingleObject(process.as_raw_handle(), 0) },
                WAIT_TIMEOUT
            );
            drop(other);
            children.push(process);
        }
        let handles: Vec<_> = children.iter().map(AsRawHandle::as_raw_handle).collect();
        // SAFETY: All five distinct process handles remain owned through the wait.
        let status =
            unsafe { WaitForMultipleObjects(handles.len() as u32, handles.as_ptr(), 1, 5_000) };
        assert_eq!(
            status, WAIT_OBJECT_0,
            "a shell outlived its last terminal view"
        );
        Ok(())
    }
}
