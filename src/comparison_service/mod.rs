//! Shared host comparison boundary. Call from background workers, never from paint or input.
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
    pub alignment: CompactComparison,
}

/// Host-owned documents captured from a native provider; grants, not paths, expose these to plugins.
pub struct Captured {
    /// New/left and old/right documents retain source bytes and line indices exactly once per version.
    pub documents: [Document; 2],
    /// Full validated comparison; a partial or truncated result is never represented here.
    pub prepared: Arc<Prepared>,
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
    let alignment = CompactComparison::compute(&sources[1].text, &sources[0].text);
    if cancel.cancelled() {
        return Err("比较已取消".into());
    }
    Ok(Arc::new(Prepared { sources, alignment }))
}

/// Adopt complete provider `texts` in new/old order and build the shared immutable result off the UI thread.
pub fn capture(texts: [String; 2], cancel: &Cancellation) -> Result<Arc<Captured>, String> {
    if texts.iter().any(|text| text.len() > MAX_SOURCE_BYTES) {
        return Err("文本超过宿主完整差异预算（64 MiB）".into());
    }
    // Reject pathological newline-only sources before allocating their document line indices.
    if texts.iter().any(|text| {
        text.bytes()
            .filter(|byte| *byte == b'\n')
            .take(MAX_SOURCE_LINES)
            .count()
            >= MAX_SOURCE_LINES
    }) {
        return Err("文本超过宿主完整差异预算（200 万行）；未使用截断内容".into());
    }
    if cancel.cancelled() {
        return Err("比较已取消".into());
    }
    let documents = texts.map(|text| Document::new(&text));
    let prepared = prepare(documents.each_ref().map(Document::content_snapshot), cancel)?;
    Ok(Arc::new(Captured {
        documents,
        prepared,
    }))
}
