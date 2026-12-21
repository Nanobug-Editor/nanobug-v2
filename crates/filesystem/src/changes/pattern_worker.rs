//! Pattern repair has its own bounded lane, so scanning a language scope cannot stall open buffers.

use super::{PatternInterest, PatternObservation, patterns::Patterns};
use std::{
    collections::HashSet,
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver},
    },
    thread::{self, JoinHandle},
    time::Duration,
};

#[derive(Default)]
struct Pending {
    wanted: Vec<PatternInterest>,
    hints: HashSet<PathBuf>,
    repair: bool,
    force: bool,
    verify: bool,
    generation: u64,
}

struct Running {
    pending: Arc<Mutex<Pending>>,
    stopped: Arc<AtomicBool>,
    result: Receiver<(u64, Vec<PatternObservation>)>,
    thread: JoinHandle<()>,
}

#[derive(Default)]
pub(super) struct PatternWorker {
    running: Option<Running>,
    pub(super) excluded: Vec<PathBuf>,
}

impl PatternWorker {
    pub(super) fn set(&mut self, wanted: &[PatternInterest]) {
        let wanted: Vec<_> = wanted
            .iter()
            .map(|interest| {
                let mut interest = interest.clone();
                interest.base = crate::normalized_path(&interest.base);
                interest.project_root = crate::normalized_path(&interest.project_root);
                interest
            })
            .collect();
        if wanted.is_empty() {
            self.running.take();
            return;
        }
        if self.running.is_none() {
            self.running = Some(Running::new(self.excluded.clone()));
        }
        let running = self.running.as_ref().expect("active pattern worker");
        let mut pending = running.pending.lock().unwrap();
        if pending.wanted != wanted {
            pending.wanted = wanted;
            pending.generation += 1;
            pending.repair = true;
            pending.force = true;
        }
        running.thread.thread().unpark();
    }

    pub(super) fn verify_next(&self) {
        if let Some(running) = &self.running {
            running.pending.lock().unwrap().verify = true;
        }
    }

    /// Coalesce requests without blocking the observation coordinator; loss always schedules replay.
    pub(super) fn advance(
        &mut self,
        hints: &HashSet<PathBuf>,
        repair: bool,
        force: bool,
    ) -> Vec<PatternObservation> {
        let Some(running) = &self.running else {
            return Vec::new();
        };
        let (generation, wanted) = {
            let mut pending = running.pending.lock().unwrap();
            pending.repair |= repair;
            pending.force |= force;
            if force {
                pending.generation += 1;
            }
            if pending.hints.len() + hints.len() > 4096 {
                pending.hints.clear();
                pending.verify = true;
                pending.repair = true;
                pending.force = true;
            } else {
                pending.hints.extend(hints.iter().cloned());
            }
            (pending.generation, pending.wanted.clone())
        };
        if repair || force || !hints.is_empty() {
            running.thread.thread().unpark();
        }
        let mut result = Vec::new();
        while let Ok((epoch, batch)) = running.result.try_recv() {
            running.thread.thread().unpark();
            if epoch == generation {
                result.extend(
                    batch
                        .into_iter()
                        .filter(|item| wanted.contains(&item.interest)),
                );
            }
        }
        result
    }
}

impl Running {
    fn new(excluded: Vec<PathBuf>) -> Self {
        let pending = Arc::new(Mutex::new(Pending::default()));
        let work = pending.clone();
        let stopped = Arc::new(AtomicBool::new(false));
        let cancelled = stopped.clone();
        let (sender, result) = mpsc::sync_channel(1);
        let thread = thread::Builder::new()
            .name("nanobug-file-patterns".into())
            .spawn(move || {
                let mut patterns = Patterns::with_exclusions(excluded);
                let mut current = Vec::new();
                while !cancelled.load(Ordering::Acquire) {
                    let (wanted, hints, repair, force, verify, generation) = {
                        let mut pending = work.lock().unwrap();
                        (
                            pending.wanted.clone(),
                            std::mem::take(&mut pending.hints),
                            std::mem::take(&mut pending.repair),
                            std::mem::take(&mut pending.force),
                            std::mem::take(&mut pending.verify),
                            pending.generation,
                        )
                    };
                    if current != wanted {
                        patterns.set(&wanted);
                        current = wanted;
                    }
                    if verify {
                        patterns.verify_next();
                    }
                    let batch = patterns
                        .advance(&hints, repair, force, &|| cancelled.load(Ordering::Acquire));
                    // Block only the background producer. A slow consumer is not event loss:
                    // forcing a fresh replay here can keep large workspaces scanning forever.
                    if !batch.is_empty() && sender.send((generation, batch)).is_err() {
                        break;
                    }
                    if patterns.pending() {
                        thread::park_timeout(Duration::from_millis(20));
                    } else {
                        thread::park();
                    }
                }
            })
            .expect("pattern observation worker");
        Self {
            pending,
            stopped,
            result,
            thread,
        }
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        self.stopped.store(true, Ordering::Release);
        self.thread.thread().unpark();
        #[cfg(windows)]
        {
            use std::os::windows::io::AsRawHandle;
            unsafe {
                windows_sys::Win32::System::IO::CancelSynchronousIo(self.thread.as_raw_handle());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    #[test]
    fn file_sync_pattern_replay_converges_after_backpressure_and_reopening() -> anyhow::Result<()> {
        let root = tempfile::tempdir()?;
        for index in 0..600 {
            std::fs::write(root.path().join(format!("source-{index}.rs")), "first")?;
        }
        let interest = PatternInterest::new(root.path().canonicalize()?, "**/*.rs".into());
        let mut worker = PatternWorker::default();
        worker.set(std::slice::from_ref(&interest));
        // Deliberately hold the consumer while a one-slot mailbox faces several scan slices.
        let hold = Instant::now() + Duration::from_millis(150);
        while Instant::now() < hold {
            thread::sleep(Duration::from_millis(2));
        }
        let mut seen = HashSet::new();
        let deadline = Instant::now() + Duration::from_secs(6);
        while seen.len() < 600 {
            for observation in worker.advance(&HashSet::new(), false, false) {
                assert!(observation.error.is_none());
                for change in observation.changes {
                    assert!(seen.insert(change.path), "queue pressure replayed a file");
                }
            }
            anyhow::ensure!(
                Instant::now() < deadline,
                "backpressure lost registered files: {}",
                seen.len()
            );
            thread::sleep(Duration::from_millis(5));
        }
        worker.set(&[]);
        assert!(worker.running.is_none());
        let fresh = root.path().join("fresh.rs");
        std::fs::write(&fresh, "new")?;
        worker.set(&[interest]);
        let deadline = Instant::now() + Duration::from_secs(6);
        loop {
            if worker
                .advance(&HashSet::new(), false, false)
                .iter()
                .any(|observation| {
                    observation
                        .changes
                        .iter()
                        .any(|change| change.path.file_name() == fresh.file_name())
                })
            {
                break;
            }
            anyhow::ensure!(
                Instant::now() < deadline,
                "reopened subscription reused retired baseline"
            );
            thread::sleep(Duration::from_millis(5));
        }
        Ok(())
    }
}
