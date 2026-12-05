//! Allocation-free structural transaction fingerprints bound retransmission records in memory.

use sha2::{Digest, Sha256};
use std::hash::{Hash, Hasher};

/// Hashing typed fields avoids JSON encoding on the host's in-memory publication path.
pub(crate) fn transaction(value: &impl Hash) -> [u8; 32] {
    struct Sink(Sha256);
    impl Hasher for Sink {
        fn finish(&self) -> u64 {
            u64::from_le_bytes(self.0.clone().finalize()[..8].try_into().unwrap())
        }
        fn write(&mut self, bytes: &[u8]) {
            self.0.update(bytes);
        }
    }
    let mut sink = Sink(Sha256::new());
    value.hash(&mut sink);
    sink.0.finalize().into()
}
