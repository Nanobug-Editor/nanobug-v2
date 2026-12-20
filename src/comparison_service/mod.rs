//! Shared host comparison boundary. Call from background workers, never from paint or input.
mod cache;
pub use cache::{MAX_PRELOAD, PreviewCache};

#[cfg(test)]
mod tests;

use crate::{
    comparison::CompactComparison,
    document::{Document, DocumentContent},
};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

/// Full-source budget, independent from plugin control-message and syntax-provider limits.
pub const MAX_SOURCE_BYTES: usize = 64 * 1024 * 1024;
/// Bound token/index memory even for pathological one-byte lines.
pub const MAX_SOURCE_LINES: usize = 2_000_000;

/// Cancellation is shared with the owner; obsolete results must never publish or enable writes.
#[derive(Clone, Default)]
pub struct Cancellation(Arc<AtomicBool>);
impl Cancellation {
    /// Mark queued or running work obsolete. Running algorithm allocations are released on return.
    pub fn cancel(&self) {
        self.0.store(true, Ordering::Release);
    }
    /// Whether the caller still wants this exact snapshot pair.
    pub fn cancelled(&self) -> bool {
        self.0.load(Ordering::Acquire)
    }
}

/// A complete alignment tied to pinned immutable editor snapshots, independent of any UI.
pub struct Prepared {
    /// New/left then old/right source snapshots; sharing does not copy their full text.
    pub sources: [Arc<DocumentContent>; 2],
    /// Compressed full-file alignment with bounded viewport row queries.
    pub alignment: Arc<CompactComparison>,
}

/// Host-owned documents captured from a native provider; grants, not paths, expose these to plugins.
pub struct Captured {
    /// Exact non-text versions supplied to a preview provider, never opened from disk.
    pub files: [Option<(String, Arc<Vec<u8>>)>; 2],
    /// New/left and old/right documents retain source bytes and line indices exactly once per version.
    pub documents: [Document; 2],
    /// Full validated comparison; a partial or truncated result is never represented here.
    pub prepared: Arc<Prepared>,
}

impl Captured {
    /// Budget the live text, saved baseline, row starts, binary previews and compact diff indices.
    pub fn retained_bytes(&self) -> usize {
        let documents = self
            .prepared
            .sources
            .iter()
            .map(|source| source.text_storage_bytes())
            .sum::<usize>();
        documents
            + self
                .files
                .iter()
                .flatten()
                .map(|(ext, bytes)| ext.capacity() + bytes.capacity())
                .sum::<usize>()
            + self.prepared.alignment.retained_bytes()
    }
}

/// Compare the complete `sources` in new/old order. Cancellation and budgets fail without a partial result.
pub fn prepare(
    sources: [Arc<DocumentContent>; 2],
    cancel: &Cancellation,
) -> Result<Arc<Prepared>, String> {
    if cancel.cancelled() {
        return Err("比较已取消".into());
    }
    for source in &sources {
        if source.text.len() > MAX_SOURCE_BYTES || source.starts.len() > MAX_SOURCE_LINES {
            return Err("完整差异超过 64 MiB / 200 万行预算；未使用截断内容".into());
        }
    }
    let alignment = aligned(&sources[0].text, &sources[1].text, cancel)?;
    if cancel.cancelled() {
        return Err("比较已取消".into());
    }
    Ok(Arc::new(Prepared { sources, alignment }))
}

/// Only numeric ranges are shared across documents. Paths, undo and the live binding always
/// belong to this request, including after a same-length edit or reopening another project.
fn aligned(new: &str, old: &str, cancel: &Cancellation) -> Result<Arc<CompactComparison>, String> {
    use sha2::{Digest, Sha256};
    use std::sync::LazyLock;
    type Alignments = PreviewCache<[[u8; 32]; 2], CompactComparison>;
    static ALIGNMENTS: LazyLock<Alignments> =
        LazyLock::new(|| PreviewCache::new(32, 32 * 1024 * 1024));
    let digest = |text: &str| -> [u8; 32] { Sha256::digest(text.as_bytes()).into() };
    let key = if new.len().min(old.len()) >= 1024 * 1024 {
        std::thread::scope(|scope| {
            let left = scope.spawn(|| digest(new));
            let right = digest(old);
            [left.join().expect("comparison digest"), right]
        })
    } else {
        [digest(new), digest(old)]
    };
    if cancel.cancelled() {
        return Err("比较已取消".into());
    }
    if let Some(alignment) = ALIGNMENTS.get(&key) {
        return Ok(alignment);
    }
    let result = Arc::new(CompactComparison::compute(old, new));
    let bytes = result.retained_bytes();
    if !cancel.cancelled() {
        ALIGNMENTS.insert(key, Arc::clone(&result), bytes);
    }
    Ok(result)
}

/// Prepare an adjacent pair from a worker without constructing editor views or changing focus.
/// A later ordinary comparison reuses its alignment only when both full texts still match.
pub fn warm_alignment(new: &str, old: &str, cancel: &Cancellation) {
    if !cancel.cancelled() && [new, old].into_iter().all(within_budget) {
        let _ = aligned(new, old, cancel);
    }
}

fn within_budget(text: &str) -> bool {
    text.len() <= MAX_SOURCE_BYTES && text.match_indices('\n').nth(MAX_SOURCE_LINES - 1).is_none()
}

/// Adopt complete provider `texts` in new/old order and build the shared immutable result off the UI thread.
pub fn capture(texts: [String; 2], cancel: &Cancellation) -> Result<Arc<Captured>, String> {
    capture_with_files(texts, [None, None], cancel)
}

/// File sides have no text representation and cannot participate in line edits.
pub(crate) fn capture_with_files(
    texts: [String; 2],
    files: [Option<(String, Arc<Vec<u8>>)>; 2],
    cancel: &Cancellation,
) -> Result<Arc<Captured>, String> {
    if texts.iter().any(|text| text.len() > MAX_SOURCE_BYTES) {
        return Err("文本超过宿主完整差异预算（64 MiB）".into());
    }
    // Reject pathological newline-only sources before allocating their document line indices.
    if texts.iter().any(|text| !within_budget(text)) {
        return Err("文本超过宿主完整差异预算（200 万行）；未使用截断内容".into());
    }
    if cancel.cancelled() {
        return Err("比较已取消".into());
    }
    let documents = texts.map(Document::from_owned_text);
    let prepared = prepare(documents.each_ref().map(Document::content_snapshot), cancel)?;
    Ok(Arc::new(Captured {
        files,
        documents,
        prepared,
    }))
}
