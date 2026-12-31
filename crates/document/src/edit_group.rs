//! A token spans one invocation. Only its synchronous writes enter the group.

use std::{
    cell::Cell,
    sync::atomic::{AtomicU64, Ordering},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EditGroup(u64);

thread_local! {
    static ACTIVE: Cell<Option<EditGroup>> = const { Cell::new(None) };
}

impl Default for EditGroup {
    fn default() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        Self(NEXT.fetch_add(1, Ordering::Relaxed))
    }
}

impl EditGroup {
    /// A nested operation normally inherits its caller's checkpoint.
    pub fn current() -> Option<Self> {
        ACTIVE.get()
    }

    /// End the caller's segment before an independent nested operation. Continuing
    /// the caller then starts a fresh checkpoint even in documents the child skips.
    pub fn split() -> Option<Self> {
        let finished = Self::current()?;
        ACTIVE.set(Some(Self::default()));
        Some(finished)
    }

    /// Run one synchronous write segment. Keep the token, never the scope, across a wait.
    pub fn run<T>(self, operation: impl FnOnce() -> T) -> T {
        struct Restore(Option<EditGroup>);

        impl Drop for Restore {
            fn drop(&mut self) {
                ACTIVE.set(self.0);
            }
        }

        let _restore = Restore(ACTIVE.replace(Some(self)));
        operation()
    }
}
