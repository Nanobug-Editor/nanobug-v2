//! Fixed background I/O workers. One slow file cannot hold every demanded observation behind it.

use super::{DirectoryInterest, DirectoryObservation, FileObservation};
use std::{
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, SyncSender},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

pub(super) const READERS: usize = 4;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(super) enum Target {
    File(PathBuf),
    Directory(DirectoryInterest),
}

pub(super) enum Observation {
    File(FileObservation),
    Directory(DirectoryObservation),
}

/// Capture epoch belongs to the UI owner before I/O, not to the later completion poll.
pub(super) struct Request {
    pub target: Target,
    pub epoch: u64,
    pub bytes: usize,
    pub force: bool,
}

pub(super) struct Completed {
    pub slot: usize,
    pub request: Request,
    pub observation: Observation,
}

struct Worker {
    sender: Option<SyncSender<Request>>,
    thread: Option<JoinHandle<()>>,
    busy: Option<(Target, u64)>,
    stopped: Arc<AtomicBool>,
}

pub(super) struct Readers {
    workers: Vec<Worker>,
    incoming: Receiver<Completed>,
}

impl Readers {
    pub(super) fn new() -> Self {
        let (_, incoming) = mpsc::sync_channel(0);
        Self {
            workers: Vec::new(),
            incoming,
        }
    }

    /// No remaining targets retain idle I/O threads or an abandoned blocked read.
    pub(super) fn release(&mut self) {
        if !self.workers.is_empty() {
            *self = Self::new();
        }
    }

    fn with_read(
        read: impl Fn(&Request, &AtomicBool) -> Observation + Send + Sync + 'static,
    ) -> Self {
        let read = Arc::new(read);
        let (outgoing, incoming) = mpsc::sync_channel(READERS);
        let workers = (0..READERS)
            .map(|slot| {
                let (sender, requests) = mpsc::sync_channel::<Request>(1);
                let outgoing = outgoing.clone();
                let read = read.clone();
                let stopped = Arc::new(AtomicBool::new(false));
                let cancelled = stopped.clone();
                let thread = thread::Builder::new()
                    .name(format!("nanobug-file-read-{slot}"))
                    .spawn(move || {
                        let mut stats = super::stats::ScanStats::default();
                        while let Ok(request) = requests.recv() {
                            if cancelled.load(Ordering::Acquire) {
                                break;
                            }
                            let observation = read(&request, &cancelled);
                            match &observation {
                                Observation::File(file) => stats.record(&file.result),
                                Observation::Directory(dir) => {
                                    stats.directories += 1;
                                    stats.errors += u64::from(dir.result.is_err());
                                }
                            }
                            stats.report_if_due(false);
                            if cancelled.load(Ordering::Acquire)
                                || outgoing
                                    .send(Completed {
                                        slot,
                                        request,
                                        observation,
                                    })
                                    .is_err()
                            {
                                break;
                            }
                        }
                    })
                    .expect("file observation worker");
                Worker {
                    sender: Some(sender),
                    thread: Some(thread),
                    busy: None,
                    stopped,
                }
            })
            .collect();
        Self { workers, incoming }
    }

    pub(super) fn contains(&self, target: &Target) -> bool {
        self.workers.iter().any(|worker| {
            worker
                .busy
                .as_ref()
                .is_some_and(|(current, _)| current == target)
        })
    }
    pub(super) fn available(&self) -> bool {
        self.workers.is_empty() || self.workers.iter().any(|worker| worker.busy.is_none())
    }
    pub(super) fn epochs(&self) -> impl Iterator<Item = u64> + '_ {
        self.workers
            .iter()
            .filter_map(|worker| worker.busy.as_ref().map(|(_, epoch)| *epoch))
    }

    pub(super) fn submit(&mut self, request: Request) {
        if self.workers.is_empty() {
            *self = Self::with_read(read);
        }
        let worker = self
            .workers
            .iter_mut()
            .find(|worker| worker.busy.is_none())
            .expect("available reader");
        worker.busy = Some((request.target.clone(), request.epoch));
        if worker
            .sender
            .as_ref()
            .expect("live sender")
            .try_send(request)
            .is_err()
        {
            worker.busy = None;
        }
    }

    pub(super) fn take(&mut self) -> Option<Completed> {
        let completed = self.incoming.try_recv().ok()?;
        self.workers[completed.slot].busy = None;
        Some(completed)
    }
}

fn read(request: &Request, stopped: &AtomicBool) -> Observation {
    match &request.target {
        Target::File(path) => {
            let deadline = Instant::now() + Duration::from_secs(30);
            Observation::File(FileObservation::read_cancellable(
                path.clone(),
                request.bytes,
                || stopped.load(Ordering::Acquire) || Instant::now() >= deadline,
            ))
        }
        Target::Directory(interest) => {
            Observation::Directory(DirectoryObservation::read(interest.clone()))
        }
    }
}

impl Drop for Readers {
    fn drop(&mut self) {
        for worker in &mut self.workers {
            worker.stopped.store(true, Ordering::Release);
            worker.sender.take();
            #[cfg(windows)]
            if let Some(thread) = &worker.thread {
                use std::os::windows::io::AsRawHandle;
                // Cancels an outstanding synchronous filesystem operation, without terminating a thread.
                unsafe {
                    windows_sys::Win32::System::IO::CancelSynchronousIo(thread.as_raw_handle());
                }
            }
            // Never join a slow filesystem operation on an owner-release path.
            worker.thread.take();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_sync_blocked_reader_does_not_hold_a_different_file() -> anyhow::Result<()> {
        let root = tempfile::tempdir()?;
        let slow = root.path().join("slow");
        let fast = root.path().join("fast");
        std::fs::write(&slow, "slow")?;
        std::fs::write(&fast, "fast")?;
        let release = Arc::new(AtomicBool::new(false));
        let wait = release.clone();
        let delayed = Target::File(slow.clone());
        let mut readers = Readers::with_read(move |request, cancelled| {
            if request.target == delayed {
                while !wait.load(Ordering::Acquire) && !cancelled.load(Ordering::Acquire) {
                    thread::sleep(Duration::from_millis(1));
                }
            }
            read(request, cancelled)
        });
        readers.submit(Request {
            target: Target::File(slow),
            epoch: 1,
            bytes: 32,
            force: false,
        });
        readers.submit(Request {
            target: Target::File(fast.clone()),
            epoch: 2,
            bytes: 32,
            force: false,
        });
        let deadline = Instant::now() + Duration::from_secs(2);
        loop {
            if let Some(completed) = readers.take() {
                assert_eq!(completed.request.epoch, 2);
                assert_eq!(completed.request.target, Target::File(fast));
                break;
            }
            anyhow::ensure!(
                Instant::now() < deadline,
                "an unrelated read waited for a blocked target"
            );
            thread::sleep(Duration::from_millis(1));
        }
        release.store(true, Ordering::Release);
        Ok(())
    }
}
