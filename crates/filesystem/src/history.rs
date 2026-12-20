//! Record the visible effects of a reversible transfer without depending on a history store.

use anyhow::Result;
use std::path::PathBuf;

/// A visible operation, declared before filesystem mutation so destructive inputs can be protected.
#[derive(Clone, Debug)]
pub enum HistoryOperation {
    /// Capture the resulting file or directory tree at this path, without moving an existing identity.
    Create(PathBuf),
    /// Preserve the source identity at the destination, including all regular descendants.
    Move { from: PathBuf, to: PathBuf },
    /// Retain the exact pre-removal bytes after the path disappears.
    Delete(PathBuf),
}

/// Prepare the whole batch before moving any paths. A failed preparation cancels
/// the operation. Only a successful transfer is committed to durable history.
pub trait TransferHistory: Clone {
    type Prepared;

    fn prepare_transfer(
        &self,
        operations: &[HistoryOperation],
        label: &str,
    ) -> Result<Self::Prepared>;

    /// An error here is a warning: the caller must still reconcile the disk changes.
    fn finish_transfer(prepared: Self::Prepared) -> Result<()>;
}

/// Standalone transfers only keep the in-memory undo stack.
impl TransferHistory for () {
    type Prepared = ();

    fn prepare_transfer(&self, _: &[HistoryOperation], _: &str) -> Result<()> {
        Ok(())
    }

    fn finish_transfer(_: ()) -> Result<()> {
        Ok(())
    }
}
