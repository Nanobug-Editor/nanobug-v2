//! Opt-in bounded test evidence from successful native swap-chain presents, excluding readback.
use std::{
    collections::VecDeque,
    sync::{
        Mutex, OnceLock,
        atomic::{AtomicBool, Ordering},
    },
    time::Instant,
};
static ENABLED: AtomicBool = AtomicBool::new(false);
static SAMPLES: OnceLock<Mutex<VecDeque<Sample>>> = OnceLock::new();

#[derive(Clone, Copy, Debug)]
pub struct Sample {
    pub window: usize,
    pub at: Instant,
}
pub struct Trace;

/// Tests own this guard; normal builds never record or allocate samples without explicit opt-in.
pub fn start() -> Trace {
    assert!(
        !ENABLED.swap(true, Ordering::AcqRel),
        "presentation trace already active"
    );
    SAMPLES
        .get_or_init(Default::default)
        .lock()
        .unwrap()
        .clear();
    Trace
}
impl Trace {
    pub fn samples(&self) -> Vec<Sample> {
        SAMPLES
            .get()
            .unwrap()
            .lock()
            .unwrap()
            .iter()
            .copied()
            .collect()
    }
}
impl Drop for Trace {
    fn drop(&mut self) {
        ENABLED.store(false, Ordering::Release);
    }
}

pub(crate) fn record(window: usize) {
    if !ENABLED.load(Ordering::Acquire) {
        return;
    }
    let mut samples = SAMPLES.get_or_init(Default::default).lock().unwrap();
    if samples.len() == 4096 {
        samples.pop_front();
    }
    samples.push_back(Sample {
        window,
        at: Instant::now(),
    });
}
