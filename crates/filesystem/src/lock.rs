use std::{
    fs::{File, TryLockError},
    io,
};

/// Hold an exclusive lock until its owner releases the guard.
/// Pass a freshly opened file, independent of any existing lock holder.
#[must_use = "dropping the guard releases the file lock"]
pub struct ExclusiveFileLock(File);

impl ExclusiveFileLock {
    /// Wait until the lock is available.
    pub fn lock(file: File) -> io::Result<Self> {
        file.lock()?;
        Ok(Self(file))
    }

    /// Fail immediately if another owner holds the lock.
    pub fn try_lock(file: File) -> Result<Self, TryLockError> {
        file.try_lock()?;
        Ok(Self(file))
    }

    /// Borrow the file without transferring ownership of its lock.
    pub fn as_file(&self) -> &File {
        &self.0
    }
}

impl Drop for ExclusiveFileLock {
    fn drop(&mut self) {
        // A child between fork and exec may still hold the same open file description.
        // Closing our handle alone would leave the next writer blocked until exec.
        let _ = self.0.unlock();
    }
}
