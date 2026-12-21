//! A short-lived shortcut for background reconciliation only. File hints always read bytes.
use super::DiskVersion;
use std::{
    fs::Metadata,
    time::{Duration, Instant, SystemTime},
};

#[derive(Clone, Copy, PartialEq)]
pub(super) struct Stamp {
    length: u64,
    modified: SystemTime,
    created: Option<SystemTime>,
    #[cfg(unix)]
    inode: (u64, u64, i64, i64),
}

impl Stamp {
    pub(super) fn new(meta: &Metadata) -> Option<Self> {
        #[cfg(unix)]
        use std::os::unix::fs::MetadataExt;
        Some(Self {
            length: meta.len(),
            modified: meta.modified().ok()?,
            created: meta.created().ok(),
            #[cfg(unix)]
            inode: (meta.dev(), meta.ino(), meta.ctime(), meta.ctime_nsec()),
        })
    }
}

pub(super) struct Cached {
    pub version: DiskVersion,
    pub stamp: Option<Stamp>,
    pub verified: Instant,
}

impl Cached {
    pub fn fresh(&self, stamp: Option<Stamp>) -> bool {
        stamp.is_some() && self.stamp == stamp && self.verified.elapsed() < Duration::from_secs(900)
    }
}
