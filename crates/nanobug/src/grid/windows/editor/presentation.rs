//! Keep provider results and fold state with their retained editor buffers.
use super::EditorWindow;
use nanobug::plugins::session::{DocumentDiagnostics, DocumentSyntax, State, View};
use std::{collections::BTreeMap, sync::Arc};

impl EditorWindow {
    /// Set only current preview foreground spans; file ownership, folds and diagnostics stay local.
    pub(in crate::grid) fn set_preview_syntax(
        &mut self,
        next: Option<Arc<DocumentSyntax>>,
    ) -> bool {
        let buffer = &mut self.buffers[self.active];
        let next = next.filter(|_| buffer.policy.allows(super::ViewCapability::SyntaxHighlight));
        if next
            .as_ref()
            .is_some_and(|data| data.version != (buffer.vim.doc.opening, buffer.vim.doc.revision))
        {
            return false;
        }
        let changed = replace_syntax(&mut buffer.preview_syntax, next);
        buffer.syntax_generation += u64::from(changed);
        changed
    }

    /// Apply syntax and the project's diagnostics grouped by shared buffer to this pane.
    pub(in crate::grid) fn sync_presentations(
        &mut self,
        scope: u64,
        view: &View,
        focused: bool,
        diagnostics: &BTreeMap<u64, Vec<Arc<DocumentDiagnostics>>>,
    ) -> bool {
        let mut changed = false;
        let active_buffer = self.active;
        for (index, buffer) in self.buffers.iter_mut().enumerate() {
            let active = index == active_buffer;
            let incoming = diagnostics
                .get(&buffer.vim.doc.buffer_number())
                .cloned()
                .unwrap_or_default();
            changed |= buffer.set_diagnostics(incoming) && active;
            let doc = &buffer.vim.doc;
            let filetype = buffer.vim.filetype_override();
            let matches = |data: &DocumentSyntax| {
                data.version == (doc.opening, doc.revision) && doc.path.as_ref() == Some(&data.path)
            };
            let grammar = nanobug::plugins::session::builtin_syntax_grammar(
                doc.path.as_deref(),
                filetype.as_deref(),
            );
            let native = view
                .builtin_syntax
                .get(&(scope, doc.opening))
                .filter(|data| data.grammar == grammar && matches(data))
                .cloned()
                .or_else(|| {
                    buffer.syntax_layers[0]
                        .as_ref()
                        .filter(|data| data.grammar == grammar && matches(data))
                        .cloned()
                });
            let updated = replace_syntax(&mut buffer.syntax_layers[0], native);
            buffer.syntax_generation += u64::from(updated);
            changed |= updated && active;
            if !focused {
                continue;
            }
            let provider = view
                .document_presentations
                .iter()
                .filter(|(key, data)| {
                    key.instance.project == scope
                        && data.version == (doc.opening, doc.revision)
                        && view.modules.get(*key) == Some(&State::Ready)
                })
                .min_by_key(|(key, _)| {
                    // An explicit match takes priority over an old package's path match.
                    !filetype.as_ref().is_some_and(|filetype| {
                        view.installed.iter().any(|record| {
                            let manifest = &record.release.manifest;
                            manifest.identity().namespace() == key.namespace
                                && manifest.modules.iter().any(|module| {
                                    module.id == key.instance.module
                                        && module.document_filetypes.contains(filetype)
                                })
                        })
                    })
                })
                .map(|(key, data)| (key.clone(), data.clone()));
            let keep_folds = provider.is_none()
                && buffer
                    .presentation_owner()
                    .is_some_and(|(key, generation)| {
                        view.modules.get(key) == Some(&State::Ready)
                            && view
                                .runtime_status
                                .get(&key.namespace)
                                .is_some_and(|status| status.generation == generation)
                            && view.installed.iter().any(|record| {
                                record.release.manifest.identity().namespace() == key.namespace
                                    && record.release.manifest.modules.iter().any(|module| {
                                        module.id == key.instance.module
                                            && module.accepts_filetype(
                                                doc.path.as_deref(),
                                                filetype.as_deref(),
                                            )
                                    })
                            })
                    });
            let semantic = view
                .semantic_syntax
                .iter()
                .find(|(key, data)| key.instance.project == scope && matches(data))
                .map(|(_, data)| data.clone());
            let updated = replace_syntax(&mut buffer.syntax_layers[1], semantic);
            buffer.syntax_generation += u64::from(updated);
            changed |= updated && active;
            if keep_folds {
                buffer.retain_highlights();
            } else {
                changed |= buffer.set_presentation(provider) && active;
            }
        }
        changed
    }
}

/// Replace a lexical or semantic layer only when its published allocation changes.
fn replace_syntax(
    slot: &mut Option<Arc<DocumentSyntax>>,
    next: Option<Arc<DocumentSyntax>>,
) -> bool {
    if matches!((&*slot, &next), (None, None))
        || slot
            .as_ref()
            .zip(next.as_ref())
            .is_some_and(|(a, b)| Arc::ptr_eq(a, b))
    {
        return false;
    }
    *slot = next;
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use nanobug::document::Document;
    use nanobug_plugin_sdk::language::{ByteRange, Highlight, SyntaxKind};

    #[test]
    fn visible_editor_publication_tracks_offscreen_edits_and_late_syntax() {
        use crate::{
            grid::{render::Rect, windows::WindowFrame},
            ui::text::TextSpacing,
        };
        let mut editor = EditorWindow::new(Document::new(&"first 中文🙂\n".repeat(50_000)));
        let spacing = TextSpacing::new(
            Arc::new(gpui::NoopTextSystem::new()),
            gpui::FontId(0),
            16.,
            8.,
        );
        let context = WindowFrame {
            area: Rect {
                w: 80,
                h: 30,
                ..Default::default()
            },
            selected: true,
            modal_open: false,
            controls_hovered: false,
            spacing: &spacing,
        };
        let render = |editor: &EditorWindow| {
            editor
                .frames(context, 80, editor.register.input_mappings())
                .text
        };
        let before = render(&editor);
        let old = Arc::new(DocumentSyntax {
            grammar: None,
            path: "preview.rs".into(),
            version: (editor.vim().doc.opening, editor.vim().doc.revision),
            highlights: vec![],
        });
        let len = editor.vim().doc.text.len();
        editor.buffers[0].vim.doc.replace(len..len, "tail", true);
        editor.buffers[0].vim.doc.cursor = 0;
        let after = render(&editor);
        assert!(
            before != after,
            "an offscreen edit must advance the bound document resource"
        );
        assert!(!editor.set_preview_syntax(Some(old)));
        assert!(
            after == render(&editor),
            "late syntax must leave the accepted projection alone"
        );
        assert_eq!(editor.vim().doc.text.lines().count(), 50_001);
    }

    /// Preview colors must not take ownership of native folding, diagnostics or a backing file.
    #[test]
    fn native_preview_syntax_changes_only_foreground_data() {
        let mut editor = EditorWindow::new(Document::new("fn main() {\n    body();\n}\n"));
        let doc = &mut editor.buffers[0].vim.doc;
        doc.set_provider_folds(std::iter::once(0..3).collect(), false);
        assert!(doc.toggle_fold(0));
        assert!(doc.folded_at(0));
        let result = Arc::new(DocumentSyntax {
            grammar: None,
            path: "src/main.rs".into(),
            version: (doc.opening, doc.revision),
            highlights: vec![Highlight {
                range: ByteRange { start: 0, end: 2 },
                kind: SyntaxKind::Keyword,
                modifiers: Default::default(),
            }],
        });
        assert!(editor.set_preview_syntax(Some(result.clone())));
        assert_eq!(editor.buffers[0].highlights(), result.highlights);
        assert!(editor.vim().doc.folded_at(0));
        assert!(editor.vim().doc.path.is_none());
        assert!(editor.buffer().symbols().is_empty());
        assert!(editor.set_preview_syntax(None));
        assert!(editor.buffers[0].highlights().is_empty());
        assert!(
            editor.vim().doc.folded_at(0),
            "clearing colors does not clear existing folds"
        );
    }
}
