//! Apply version-bound replacements and undo them as one checked buffer group.

use super::{EditResult, EditorWindow};
use nanobug::document::{Document, HistoryPosition};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
};

/// A prepared document replacement, before any buffer has been changed.
pub(in crate::grid) struct TextChange {
    /// Existing opening/revision or a verified document to retain in this window.
    pub target: TextTarget,
    /// Complete validated replacement text.
    pub text: String,
}

/// Identity checked immediately before applying a group of edits.
pub(in crate::grid) enum TextTarget {
    /// Match both values against the retained buffer.
    Open { opening: u64, revision: u64 },
    /// A disk snapshot prepared by the caller, still subject to Document's save checks.
    New(Box<Document>),
}

/// One shared buffer has one history even when it appears in multiple panes.
struct Member {
    current: HistoryPosition,
    previous: Option<HistoryPosition>,
}

/// Only changed documents participate. A no-op must never consume an older user edit.
#[derive(Default)]
pub(in crate::grid) struct EditReceipt {
    documents: BTreeMap<u64, Member>,
}

impl EditReceipt {
    pub(in crate::grid) fn record(&mut self, document: &Document) {
        self.documents.insert(
            document.buffer_number(),
            Member {
                current: document.history_position(),
                previous: document.previous_history_position(),
            },
        );
    }

    fn includes(&self, document: &Document) -> bool {
        self.documents
            .get(&document.buffer_number())
            .is_some_and(|member| member.current == document.history_position())
    }

    pub(in crate::grid) fn is_empty(&self) -> bool {
        self.documents.is_empty()
    }

    pub(in crate::grid) fn refresh_saved(&mut self, doc: &Document) {
        if let Some(member) = self.documents.get_mut(&doc.buffer_number()) {
            member.current = doc.history_position();
        }
    }

    /// Rebase only the exact preimage of a verified operation. A manual edit, even if
    /// subsequently undone to identical text, leaves a different revision and cannot qualify.
    pub(in crate::grid) fn follow(&mut self, applied: &Self, inverse: &Self) {
        for (number, past) in &applied.documents {
            if let Some(member) = self.documents.get_mut(number)
                && Some(member.current) == past.previous
                && let Some(next) = inverse.documents.get(number)
                && next.current.same_node(member.current)
            {
                member.current = next.current;
            }
        }
    }

    /// Resolve every participant and its next branch before yielding any mutable operation.
    pub(in crate::grid) fn ready<'a>(
        &self,
        editors: impl Iterator<Item = &'a EditorWindow>,
        redo: bool,
    ) -> bool {
        let mut found = BTreeSet::new();
        for buffer in editors.flat_map(EditorWindow::buffers) {
            let doc = &buffer.vim.doc;
            if self.includes(doc) && !buffer.vim.is_read_only() && doc.can_undo(redo) {
                found.insert(doc.buffer_number());
            }
        }
        !found.is_empty() && found.len() == self.documents.len()
    }

    /// No callbacks or file I/O between preflight and the last edit. Return the inverse receipt.
    pub(in crate::grid) fn reverse<'a>(
        &self,
        editors: impl Iterator<Item = &'a mut EditorWindow>,
        redo: bool,
    ) -> Option<(Self, Vec<EditResult>)> {
        let mut editors = editors.collect::<Vec<_>>();
        for editor in &mut editors {
            editor.refresh_shared_documents();
        }
        if !self.ready(editors.iter().map(|e| &**e), redo) {
            return None;
        }
        let mut inverse = Self::default();
        let mut edits = Vec::with_capacity(self.documents.len());
        for editor in editors {
            for index in 0..editor.buffers.len() {
                let vim = &editor.buffers[index].vim;
                if vim.is_read_only()
                    || !self.includes(&vim.doc)
                    || inverse.documents.contains_key(&vim.doc.buffer_number())
                {
                    continue;
                }
                edits.push(editor.edit_buffer(index, |vim, _| {
                    vim.step_history(redo, 1);
                    nanobug::vim::Action::None
                }));
                let doc = &editor.buffers[index].vim.doc;
                inverse.documents.insert(
                    doc.buffer_number(),
                    Member {
                        current: doc.history_position(),
                        previous: Some(self.documents[&doc.buffer_number()].current),
                    },
                );
            }
        }
        Some((inverse, edits))
    }
}

/// Exact-byte replacement for a loaded text document with an already captured backup.
pub(in crate::grid) struct HistoryChange<'a> {
    pub opening: u64,
    pub revision: u64,
    pub bytes: &'a [u8],
}

impl EditorWindow {
    /// Resolve every participant and validate its text before modifying any of them.
    pub(in crate::grid) fn apply_history_changes(
        &mut self,
        changes: &[HistoryChange<'_>],
    ) -> anyhow::Result<EditReceipt> {
        self.refresh_shared_documents();
        let stale = nanobug::i18n::text("file_history.stale");
        let mut documents = BTreeSet::new();
        let mut validated = Vec::new();
        for change in changes {
            let index = self
                .buffer_version(change.opening, change.revision)
                .ok_or_else(|| anyhow::anyhow!(stale))?;
            let buffer = &self.buffers[index];
            anyhow::ensure!(
                documents.insert(buffer.vim.doc.buffer_number())
                    && !buffer.vim.is_read_only()
                    && buffer.supports_shared_view()
                    && buffer.vim.doc.can_restore_history(),
                stale
            );
            Document::validate_history_bytes(change.bytes)?;
            if buffer.vim.doc.file_bytes() != change.bytes {
                validated.push((index, change.bytes));
            }
        }
        let mut receipt = EditReceipt::default();
        for (index, bytes) in validated {
            let doc = &mut self.buffers[index].vim.doc;
            doc.restore_history_bytes(bytes)?;
            receipt.record(doc);
        }
        Ok(receipt)
    }

    /// Check every `change` before applying any replacement or retaining a new document.
    /// Return the undo receipt and paths whose filesystem history needs invalidating.
    pub(in crate::grid) fn apply_text_changes(
        &mut self,
        changes: Vec<TextChange>,
    ) -> anyhow::Result<(EditReceipt, Vec<PathBuf>)> {
        self.refresh_shared_documents();
        let mut targets = Vec::with_capacity(changes.len());
        let mut documents = BTreeSet::new();
        for change in &changes {
            let (index, doc, read_only) = match change.target {
                TextTarget::Open { opening, revision } => {
                    let index = self.buffer_version(opening, revision).ok_or_else(|| {
                        anyhow::anyhow!("A document changed after preview. No changes applied.")
                    })?;
                    let vim = &self.buffers[index].vim;
                    (Some(index), &vim.doc, vim.is_read_only())
                }
                TextTarget::New(ref document) => (None, document.as_ref(), false),
            };
            anyhow::ensure!(
                !read_only && !doc.is_file_surface(),
                nanobug::i18n::text("editor.read_only_preview")
            );
            anyhow::ensure!(
                doc.is_current_snapshot() && documents.insert(doc.buffer_number()),
                "Stale or repeated document in the edit group. No changes applied."
            );
            targets.push(index);
        }
        let mut receipt = EditReceipt::default();
        let mut paths = Vec::new();
        let mut preimages = Vec::new();
        for (index, change) in targets.into_iter().zip(changes) {
            let index = match (index, change.target) {
                (Some(index), _) => index,
                (None, TextTarget::New(doc)) => self.retain_document(*doc),
                _ => unreachable!("validated replacement target"),
            };
            let doc = &mut self.buffers[index].vim.doc;
            if doc.text == change.text {
                continue;
            }
            if doc.path.is_some() {
                preimages.push((index, doc.file_bytes()));
            }
            nanobug::plugins::edits::apply(doc, &change.text);
            receipt.record(doc);
            paths.extend(doc.path.clone());
        }
        Document::checkpoint_batch(
            preimages
                .into_iter()
                .map(|(i, bytes)| (&self.buffers[i].vim.doc, bytes)),
        );
        Ok((receipt, paths))
    }

    /// Find a retained opening at the required revision without changing the active buffer.
    fn buffer_version(&self, opening: u64, revision: u64) -> Option<usize> {
        self.buffers.iter().position(|buffer| {
            (buffer.vim.doc.opening, buffer.vim.doc.revision) == (opening, revision)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nanobug::vim::Action;

    #[test]
    fn repeated_target_is_rejected_before_either_replacement() {
        let mut editor = EditorWindow::new(Document::new("unchanged"));
        let doc = &editor.vim().doc;
        let changes = ["first", "second"].map(|text| TextChange {
            target: TextTarget::Open {
                opening: doc.opening,
                revision: doc.revision,
            },
            text: text.to_owned(),
        });
        assert!(editor.apply_text_changes(changes.into()).is_err());
        assert_eq!(editor.vim().doc.text, "unchanged");
        assert!(!editor.vim().doc.can_undo(false));
    }

    /// An image participant rejects the entire edit group before any text or buffer is changed.
    #[test]
    fn image_participant_rejects_text_edit_transaction() -> anyhow::Result<()> {
        let directory = tempfile::tempdir()?;
        let image = directory.path().join("image.webp");
        std::fs::write(&image, b"RIFF\0\xffWEBP")?;
        let mut editor = EditorWindow::new(Document::new("original"));
        let text_version = (editor.vim().doc.opening, editor.vim().doc.revision);
        editor.open(image.clone(), 0.)?;
        let doc = &editor.vim().doc;
        let changes = vec![
            TextChange {
                target: TextTarget::Open {
                    opening: text_version.0,
                    revision: text_version.1,
                },
                text: "changed".into(),
            },
            TextChange {
                target: TextTarget::Open {
                    opening: doc.opening,
                    revision: doc.revision,
                },
                text: "image overwritten".into(),
            },
        ];
        assert!(editor.apply_text_changes(changes).is_err());
        assert_eq!(editor.buffers()[0].vim.doc.text, "original");
        assert!(editor.vim().doc.text.is_empty());
        let before = editor.buffers().len();
        assert!(
            editor
                .apply_text_changes(vec![TextChange {
                    target: TextTarget::New(Box::new(Document::open(&image)?)),
                    text: "new image overwritten".into(),
                }])
                .is_err()
        );
        assert_eq!(editor.buffers().len(), before);
        assert_eq!(std::fs::read(image)?, b"RIFF\0\xffWEBP");
        Ok(())
    }

    /// A late stale participant prevents both earlier replacements and newly retained buffers.
    #[test]
    fn stale_group_neither_edits_nor_retains_documents() {
        let mut editor = EditorWindow::new(Document::new("original"));
        let opening = editor.vim().doc.opening;
        let revision = editor.vim().doc.revision;
        let changes = vec![
            TextChange {
                target: TextTarget::New(Box::new(Document::new("disk"))),
                text: "new".into(),
            },
            TextChange {
                target: TextTarget::Open {
                    opening,
                    revision: revision + 1,
                },
                text: "stale".into(),
            },
        ];
        assert!(editor.apply_text_changes(changes).is_err());
        assert_eq!(editor.buffers().len(), 1);
        assert_eq!(editor.active_index(), 0);
        assert_eq!(editor.vim().doc.text, "original");
    }

    #[test]
    fn bulk_replacement_compares_against_the_unsaved_preimage() -> anyhow::Result<()> {
        use nanobug::file_history::{HistorySource, HistoryStore};
        use std::sync::Arc;
        let tmp = tempfile::tempdir()?;
        let file = tmp.path().join("first.rs");
        let second = tmp.path().join("second.rs");
        std::fs::write(&file, "old\r\n")?;
        std::fs::write(&second, "two\n")?;
        let root = tmp.path().join("store");
        let store = Arc::new(HistoryStore::open(&root)?);
        let mut first = Document::open(&file)?;
        first.attach_history(store.clone(), tmp.path().to_owned());
        first.replace(0..0, "new_fn()\n", true);
        let mut other = Document::open(&second)?;
        other.attach_history(store.clone(), tmp.path().to_owned());
        let target = TextTarget::Open {
            opening: first.opening,
            revision: first.revision,
        };
        let mut editor = EditorWindow::new(first);
        editor.apply_text_changes(vec![
            TextChange {
                target,
                text: "new_fn()\nchanged\n".into(),
            },
            TextChange {
                target: TextTarget::New(Box::new(other)),
                text: "second\n".into(),
            },
        ])?;
        editor.edit(|vim, _| {
            vim.doc.replace(0..0, "later", true);
            Action::None
        });
        let reopened = HistoryStore::open(&root)?;
        let entries = reopened.list_scope(tmp.path(), None)?;
        let changes: Vec<_> = entries
            .iter()
            .filter(|entry| entry.source == HistorySource::Checkpoint)
            .collect();
        assert_eq!(changes.len(), 2);
        assert_eq!(changes[0].change_set, changes[1].change_set);
        let item = changes
            .iter()
            .find(|e| e.path.ends_with("first.rs"))
            .unwrap();
        assert_eq!(reopened.read_before(item)?.unwrap(), b"new_fn()\r\nold\r\n");
        assert_eq!(reopened.read(item)?, b"new_fn()\r\nchanged\r\n");
        assert_eq!(std::fs::read(file)?, b"old\r\n");
        Ok(())
    }

    /// The editor rejects group undo when another operation has changed an inactive participant.
    #[test]
    fn grouped_undo_checks_all_participants_before_mutating() -> anyhow::Result<()> {
        let mut editor = EditorWindow::new(Document::new("first"));
        let doc = &editor.vim().doc;
        let changes = vec![
            TextChange {
                target: TextTarget::Open {
                    opening: doc.opening,
                    revision: doc.revision,
                },
                text: "first changed".into(),
            },
            TextChange {
                target: TextTarget::New(Box::new(Document::new("second"))),
                text: "second changed".into(),
            },
        ];
        let (receipt, _) = editor.apply_text_changes(changes)?;
        assert_eq!(editor.active_index(), 0);
        editor.edit_buffer(1, |vim, _| {
            vim.doc.replace(0..0, "user ", true);
            Action::None
        });
        assert!(
            receipt
                .reverse(std::iter::once(&mut editor), false)
                .is_none()
        );
        assert_eq!(editor.buffers()[0].vim.doc.text, "first changed");
        assert_eq!(editor.buffers()[1].vim.doc.text, "user second changed");
        Ok(())
    }
}
