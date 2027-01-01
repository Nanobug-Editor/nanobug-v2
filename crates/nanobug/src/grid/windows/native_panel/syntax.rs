//! Snapshot identity and presentation for plugin-owned text without file or server attachment.

use super::*;
use nanobug::plugins::session::DocumentSyntax;
use nanobug_plugin_sdk::DocumentSnapshot;
use std::{path::PathBuf, sync::Arc};

/// Small per-pane identity lets the workspace avoid copying unchanged preview text each frame.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::grid) struct NativeSyntaxStamp {
    pub(in crate::grid) context: ViewContext,
    pub(in crate::grid) pane: String,
    pub(in crate::grid) path: PathBuf,
    pub(in crate::grid) version: (u64, u64),
    pub(in crate::grid) filetype: Option<String>,
    pub(in crate::grid) bytes: usize,
    /// Large-source viewport buckets; small providers retain their existing whole-document contract.
    pub(in crate::grid) ranges: Vec<std::ops::Range<usize>>,
}

impl NativePanel {
    /// List only current text panes that opt into language recognition by supplying a filename.
    pub(in crate::grid) fn syntax_stamps(&self) -> Vec<NativeSyntaxStamp> {
        self.frame
            .panes
            .iter()
            .filter_map(|pane| {
                let path = syntax_path(&self.frame, &pane.id)?;
                let editor = self.panes.get(&pane.id)?.editor.as_ref()?;
                let policy = editor.view_policy();
                if !policy.allows(nanobug::view::ViewCapability::SyntaxHighlight) {
                    return None;
                }
                let doc = &editor.vim().doc;
                // Identity/length are cheap; the scheduler rejects oversized sources before copying.
                Some(NativeSyntaxStamp {
                    context: policy.0,
                    pane: pane.id.clone(),
                    path: path.into(),
                    version: (doc.opening, doc.revision),
                    filetype: syntax_filetype(&self.frame, &pane.id),
                    bytes: doc.text.len(),
                    ranges: if doc.text.len() > nanobug_plugin_sdk::syntax::MAX_TEXT_BYTES {
                        editor.comparison_syntax_ranges()
                    } else {
                        Vec::new()
                    },
                })
            })
            .collect()
    }

    /// Pin native source bytes in O(1) for background syntax; no UI-thread full text clone.
    pub(in crate::grid) fn syntax_snapshot(
        &self,
        stamp: &NativeSyntaxStamp,
    ) -> Option<nanobug::plugins::session::SnapshotSyntax> {
        let doc = &self.panes.get(&stamp.pane)?.editor.as_ref()?.vim().doc;
        ((doc.opening, doc.revision) == stamp.version).then(|| {
            nanobug::plugins::session::SnapshotSyntax {
                source: doc.content_snapshot(),
                path: Some(stamp.path.clone()),
                opening: doc.opening,
                filetype: stamp.filetype.clone(),
                ranges: stamp.ranges.clone(),
            }
        })
    }

    /// Capture the live local editor only when the caller needs a new syntax request.
    pub(in crate::grid) fn syntax_document(&self, pane: &str) -> Option<Arc<DocumentSnapshot>> {
        let path = syntax_path(&self.frame, pane)?;
        let doc = &self.panes.get(pane)?.editor.as_ref()?.vim().doc;
        if doc.text.len() > nanobug_plugin_sdk::syntax::MAX_TEXT_BYTES {
            return None;
        }
        Some(Arc::new(DocumentSnapshot {
            path: Some(path.into()),
            opening: doc.opening,
            revision: doc.revision,
            text: doc.text.clone(),
        }))
    }

    /// Apply a matching reply without attaching the preview to a file, diagnostics or folding.
    pub(in crate::grid) fn apply_syntax(
        &mut self,
        pane: &str,
        data: Option<Arc<DocumentSyntax>>,
    ) -> bool {
        if data
            .as_ref()
            .is_some_and(|data| syntax_path(&self.frame, pane) != Some(data.path.as_path()))
        {
            return false;
        }
        self.panes
            .get_mut(pane)
            .and_then(|state| state.editor.as_mut())
            .is_some_and(|editor| editor.set_preview_syntax(data))
    }

    /// A filename change can reuse local text; remove its old colors before the next request.
    pub(super) fn reconcile_syntax_paths(&mut self, next: &Panel) {
        for (id, state) in &mut self.panes {
            let next_path = syntax_path(next, id);
            if (next_path.is_none()
                || next_path != syntax_path(&self.frame, id)
                || syntax_filetype(next, id) != syntax_filetype(&self.frame, id))
                && let Some(editor) = &mut state.editor
            {
                editor.set_preview_syntax(None);
            }
        }
    }
}

/// Return a source filename only from a text pane in the currently published frame.
fn syntax_path<'a>(frame: &'a Panel, pane: &str) -> Option<&'a Path> {
    let Content::Text { document } = &frame.panes.iter().find(|item| item.id == pane)?.content
    else {
        return None;
    };
    document
        .path
        .as_deref()
        .filter(|path| !path.is_empty())
        .map(Path::new)
        .or_else(|| document.filetype.as_ref().map(|_| Path::new("")))
}

/// Native callers may identify a language without creating a filename on disk.
fn syntax_filetype(frame: &Panel, pane: &str) -> Option<String> {
    let Content::Text { document } = &frame.panes.iter().find(|p| p.id == pane)?.content else {
        return None;
    };
    document.filetype.clone()
}
