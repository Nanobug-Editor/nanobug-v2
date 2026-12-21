//! Worker-local diagnostics. No path logging, allocation per counter, or disk writes.
use super::{DiskSnapshot, DiskVersion, FileObservation};
use std::{
    path::Path,
    time::{Duration, Instant},
};

#[derive(Default)]
pub(super) struct ScanStats {
    pub scans: u64,
    pub directories: u64,
    pub hits: u64,
    pub reads: u64,
    pub bytes: u64,
    pub errors: u64,
    last: Option<Instant>,
    reported: u64,
}

impl ScanStats {
    pub fn read(
        &mut self,
        path: &Path,
        cancel: &impl Fn() -> bool,
    ) -> Result<DiskSnapshot, String> {
        let result = FileObservation::read_cancellable(path.to_owned(), 0, cancel).result;
        self.record(&result);
        result
    }

    pub fn record(&mut self, result: &Result<DiskSnapshot, String>) {
        match result {
            Ok(DiskSnapshot {
                version: DiskVersion::Saved { length, .. },
                ..
            }) => {
                self.reads += 1;
                self.bytes += length;
            }
            Err(_) => self.errors += 1,
            _ => {}
        }
    }

    /// Cumulative per-worker counts. No timer or wakeup is needed for reporting.
    pub fn report_if_due(&mut self, finished: bool) {
        use std::sync::OnceLock;
        static ENABLED: OnceLock<bool> = OnceLock::new();
        if !*ENABLED.get_or_init(|| std::env::var_os("NANOBUG_IO_STATS").is_some_and(|v| v == "1"))
        {
            return;
        }
        let activity = self.scans + self.directories + self.hits + self.reads + self.errors;
        if activity == self.reported {
            return;
        }
        let now = Instant::now();
        if !finished
            && self
                .last
                .is_some_and(|last| now.duration_since(last) < Duration::from_secs(10))
        {
            return;
        }
        self.last = Some(now);
        self.reported = activity;
        use std::io::Write;
        let _ = writeln!(
            std::io::stderr(),
            "[{}] scans={} directories={} cache_hits={} reads={} bytes={} errors={}",
            std::thread::current()
                .name()
                .unwrap_or("nanobug-file-monitor"),
            self.scans,
            self.directories,
            self.hits,
            self.reads,
            self.bytes,
            self.errors
        );
    }
}

impl Drop for ScanStats {
    fn drop(&mut self) {
        self.report_if_due(true);
    }
}
