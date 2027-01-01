//! Shared text is attached only by the workspace after checking an opaque host grant.
use super::*;

impl NativePanel {
    /// Observe the actual pane document in native integration tests, including host-owned snapshots.
    #[cfg(all(test, windows))]
    pub(in crate::grid) fn pane_text(&self, pane: &str) -> Option<&str> {
        self.panes
            .get(pane)?
            .editor
            .as_ref()
            .map(|editor| editor.vim().doc.text.as_str())
    }
    #[cfg(all(test, windows))]
    pub(in crate::grid) fn preview_state(&self, pane: &str) -> Option<&str> {
        let surface = self.panes.get(pane)?.surface.as_ref()?;
        surface.raster()?;
        Some(surface.preview_state())
    }

    #[cfg(all(test, windows))]
    pub(in crate::grid) fn preview_events(
        &self,
        pane: &str,
    ) -> &[nanobug_plugin_sdk::preview::Event] {
        self.panes[pane].surface.as_ref().unwrap().queued()
    }

    /// Only the workspace may resolve these generation-scoped grants against Session state.
    pub(in crate::grid) fn snapshot_bindings(
        &self,
    ) -> Vec<(String, nanobug_plugin_sdk::panel::ComparisonSnapshot)> {
        self.frame
            .panes
            .iter()
            .filter_map(|pane| match &pane.content {
                Content::Text { document } if document.binding.is_none() => document
                    .snapshot
                    .map(|snapshot| (pane.id.clone(), snapshot)),
                _ => None,
            })
            .collect()
    }
    pub(in crate::grid) fn has_snapshot(
        &self,
        pane: &str,
        snapshot: nanobug_plugin_sdk::panel::ComparisonSnapshot,
    ) -> bool {
        self.panes
            .get(pane)
            .is_some_and(|state| state.snapshot == Some(snapshot))
    }
    /// Attach complete host sources by shared view; no source body is copied or trusted from a guest.
    pub(in crate::grid) fn bind_snapshot(
        &mut self,
        pane: &str,
        snapshot: nanobug_plugin_sdk::panel::ComparisonSnapshot,
        data: &nanobug::comparison_service::Captured,
    ) {
        if snapshot.side > 1 || self.has_snapshot(pane, snapshot) {
            return;
        }
        let Some(state) = self.panes.get_mut(pane) else {
            return;
        };
        if data.files.iter().any(Option::is_some) {
            let side = snapshot.side as usize;
            state.snapshot = Some(snapshot);
            state.reveal_pending = false;
            state.surface = data.files[side].as_ref().map(|(extension, bytes)| {
                let mut surface = super::super::editor::file_surface::FileSurface::shared_snapshot(
                    bytes.clone(),
                    extension,
                );
                surface.set_context(state.context);
                surface
            });
            // A mixed file/text pair has no shared line projection or writable hunks.
            state.editor =
                (state.surface.is_none() && !data.documents[side].text.is_empty()).then(|| {
                    EditorWindow::for_view(data.documents[side].shared_view(), true, state.context)
                });
            if let Some(Content::Text { document }) = self
                .frame
                .panes
                .iter_mut()
                .find(|entry| entry.id == pane)
                .map(|entry| &mut entry.content)
            {
                if let Some(group) = document.presentation.scroll_group.take() {
                    self.hunks.remove(&group);
                    self.fold_groups.remove(&group);
                }
                document.presentation.marks.clear();
                document.presentation.unchanged_folding = None;
            }
            return;
        }
        state.editor = Some(EditorWindow::for_view(
            data.documents[snapshot.side as usize].shared_view(),
            true,
            state.context,
        ));
        state.snapshot = Some(snapshot);
        state.reveal_pending = true;
        let Some(Content::Text { document }) = self
            .frame
            .panes
            .iter_mut()
            .find(|entry| entry.id == pane)
            .map(|entry| &mut entry.content)
        else {
            return;
        };
        let Some(group) = document.presentation.scroll_group.clone() else {
            return;
        };
        let mut view =
            nanobug_plugin_sdk::comparison::compact_presentations(&data.prepared.alignment, &group)
                [snapshot.side as usize]
                .clone();
        view.gutter = document.presentation.gutter;
        view.unchanged_folding = document.presentation.unchanged_folding.clone();
        view.annotations = document.presentation.annotations.clone();
        document.presentation = view.clone();
        state.editor.as_mut().unwrap().set_native_presentation(view);
        if let Some(line) = document.reveal_line {
            let editor = state.editor.as_mut().unwrap();
            editor.jump_to(
                editor
                    .vim()
                    .doc
                    .starts
                    .get(line)
                    .copied()
                    .unwrap_or(editor.vim().doc.text.len()),
            );
        }
        state.reveal_revision = Some(document.reveal_revision);
        let columns = self
            .frame
            .panes
            .iter()
            .filter_map(|pane| match &pane.content {
                Content::Text { document }
                    if document.presentation.scroll_group.as_deref() == Some(&group) =>
                {
                    Some(pane.id.clone())
                }
                _ => None,
            })
            .collect::<Vec<_>>();
        if columns.len() == 2
            && columns.iter().all(|id| {
                self.panes[id]
                    .snapshot
                    .is_some_and(|source| source.handle == snapshot.handle)
            })
        {
            let columns: [String; 2] = columns.try_into().unwrap();
            let versions = columns.each_ref().map(|id| {
                let doc = &self.panes[id].editor.as_ref().unwrap().vim().doc;
                (doc.opening, doc.revision)
            });
            self.hunks.insert(
                group.clone(),
                super::hunks::Group {
                    columns,
                    versions,
                    changes: super::hunks::blocks(&data.prepared.alignment),
                },
            );
            self.fold_groups.remove(&group);
            self.refresh_comparison_folding();
        } else if columns
            .iter()
            .all(|id| self.panes[id].snapshot.is_some() || self.panes[id].bound_handle.is_some())
        {
            self.realign_comparison_group(&group);
        }
    }
    /// A read-only side, locked draft or menu cannot route a write to a covered editor.
    pub(in crate::grid) fn writable_binding(&self) -> Option<u64> {
        if self.context_open() || self.menu_open() || self.locked_panes.contains(&self.focus) {
            return None;
        }
        let handle = self.panes.get(&self.focus)?.bound_handle?;
        self.frame.panes.iter().any(|pane| pane.id == self.focus &&
            matches!(&pane.content,Content::Text{document} if document.binding==Some(handle) && !document.read_only)
        ).then_some(handle)
    }

    pub(in crate::grid) fn bound_document(&self, pane: &str, handle: u64) -> bool {
        self.panes
            .get(pane)
            .is_some_and(|state| state.bound_handle == Some(handle))
    }
    pub(in crate::grid) fn refresh_bound_document(&mut self, pane: &str) {
        let changed = self
            .panes
            .get_mut(pane)
            .and_then(|state| state.editor.as_mut())
            .is_some_and(|editor| {
                let revision = editor.vim().doc.revision;
                editor.refresh_shared_documents();
                revision != editor.vim().doc.revision
            });
        if changed
            && let Some(Content::Text { document }) = self
                .frame
                .panes
                .iter()
                .find(|entry| entry.id == pane)
                .map(|entry| &entry.content)
            && let Some(group) = document.presentation.scroll_group.clone()
        {
            self.realign_comparison_group(&group);
        }
    }
    pub(in crate::grid) fn document_bindings(&self) -> Vec<(String, u64)> {
        self.frame
            .panes
            .iter()
            .filter_map(|pane| match &pane.content {
                Content::Text { document } => {
                    document.binding.map(|handle| (pane.id.clone(), handle))
                }
                _ => None,
            })
            .collect()
    }

    /// A guest-provided text revision never replaces this shared document's text or undo tree.
    pub(in crate::grid) fn bind_document(
        &mut self,
        pane: &str,
        handle: u64,
        doc: Option<Document>,
    ) {
        let Some(Content::Text { document }) = self
            .frame
            .panes
            .iter()
            .find(|entry| entry.id == pane)
            .map(|entry| &entry.content)
        else {
            return;
        };
        let presentation = &document.presentation;
        let Some(state) = self.panes.get_mut(pane) else {
            return;
        };
        let mut changed = false;
        match doc {
            Some(doc) => {
                if state.bound_handle != Some(handle) {
                    let position = state.editor.as_ref().map(|editor| {
                        (
                            editor.vim().doc.location(editor.vim().doc.cursor),
                            editor.buffer().scroll.y().target(),
                            editor.buffer().scroll.x().target(),
                        )
                    });
                    let mut editor = EditorWindow::for_view(doc, document.read_only, state.context);
                    // Keep the comparison layout while the host computes rows for the new document.
                    // Never reuse alignment or marks from the previous binding.
                    if presentation.scroll_group.is_some() {
                        editor.set_native_presentation(
                            nanobug_plugin_sdk::panel::TextPresentation {
                                scroll_group: presentation.scroll_group.clone(),
                                gutter: presentation.gutter,
                                ..Default::default()
                            },
                        );
                    }
                    if let Some((caret, top, left)) = position {
                        editor.restore_native_view(caret, top, left, 0);
                    }
                    state.editor = Some(editor);
                    state.bound_handle = Some(handle);
                    changed = true;
                } else if let Some(editor) = state.editor.as_mut() {
                    let revision = editor.vim().doc.revision;
                    editor.refresh_shared_documents();
                    changed = editor.vim().doc.revision != revision;
                }
            }
            None => {
                if state.bound_handle.take().is_some() {
                    state.editor = Some(EditorWindow::for_view(
                        Document::new(""),
                        true,
                        state.context,
                    ));
                }
                self.error = Some("共享文档授权已失效，请重新打开比较。".into());
            }
        }
        if changed && let Some(group) = presentation.scroll_group.clone() {
            self.realign_comparison_group(&group);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    /// Native attachment, folding and retained publications must share the complete captured body.
    #[test]
    fn captured_large_comparison_survives_publications_and_fold_toggles() {
        use nanobug_plugin_sdk::{
            comparison::{ComparisonPane, two_way_async},
            panel::{ComparisonSnapshot, TextDocument},
        };
        let before = (0..200_000)
            .map(|n| format!("const LINE_{n}: usize = {n}; // 完整原文\n"))
            .collect::<String>();
        let after = before.replace("LINE_199999: usize = 199999", "LINE_199999: usize = 200000");
        let captured =
            nanobug::comparison_service::capture([after.clone(), before], &Default::default())
                .unwrap();
        let comparison = two_way_async(
            ComparisonPane::new(
                "new",
                "Current",
                TextDocument {
                    id: "new".into(),
                    read_only: true,
                    snapshot: Some(ComparisonSnapshot { handle: 7, side: 0 }),
                    ..Default::default()
                },
            ),
            ComparisonPane::new(
                "old",
                "Parent",
                TextDocument {
                    id: "old".into(),
                    read_only: true,
                    snapshot: Some(ComparisonSnapshot { handle: 7, side: 1 }),
                    ..Default::default()
                },
            ),
            "diff",
        )
        .with_unchanged_folding("Alt+z", 3);
        let mut frame = Panel {
            id: "captured".into(),
            focus: Some("new".into()),
            panes: comparison.panes,
            layout: comparison.layout,
            ..Default::default()
        };
        if let Content::Text { document } = &mut frame.panes[0].content {
            document.presentation.gutter = nanobug_plugin_sdk::panel::GutterSide::Left;
        }
        frame.validate().unwrap();
        let mut panel = NativePanel::new(&frame, 1, "");
        panel.layout(Rect {
            w: 140,
            h: 45,
            ..Default::default()
        });
        for side in 0..2 {
            panel.bind_snapshot(
                if side == 0 { "new" } else { "old" },
                ComparisonSnapshot { handle: 7, side },
                &captured,
            );
        }
        assert_eq!(panel.editor().unwrap().vim().doc.text, after);
        assert!(
            matches!(&panel.frame.panes[0].content, Content::Text { document }
            if document.presentation.gutter == nanobug_plugin_sdk::panel::GutterSide::Left)
        );
        // Metadata-only updates must still work while the host owns the source/projection.
        if let Content::Text { document } = &mut frame.panes[0].content {
            document.reveal_line = Some(199999);
            document.reveal_revision = 99;
            document.presentation.annotations = Some(vec!["origin".into()].into());
        }
        frame.revision += 1;
        panel.sync(&frame, 1, "");
        assert_eq!(
            panel
                .editor()
                .unwrap()
                .vim()
                .doc
                .location(panel.editor().unwrap().vim().doc.cursor)
                .0,
            199999
        );
        assert_eq!(
            panel.hunks["diff"].changes.last().unwrap().new.start,
            199999
        );
        assert!(!panel.editor().unwrap().vim().doc.hidden_rows().is_empty());
        assert!(
            !panel.comparisons.busy(),
            "attachment must reuse completed diff"
        );
        for revision in 1..6 {
            frame.revision = revision;
            panel.sync(&frame, 1, "");
            assert_eq!(panel.editor().unwrap().vim().doc.text, after);
            assert!(
                !panel.comparisons.busy(),
                "unrelated publication should not recompute comparison"
            );
        }
        let spacing = TextSpacing::new(
            std::sync::Arc::new(gpui::NoopTextSystem::new()),
            gpui::FontId(0),
            16.,
            9.,
        );
        panel.key(
            &Keystroke::parse("alt-z").unwrap(),
            &spacing,
            Path::new("."),
            0.,
        );
        assert!(panel.editor().unwrap().vim().doc.hidden_rows().is_empty());
        assert_eq!(panel.editor().unwrap().vim().doc.text, after);
    }
    #[test]
    fn bound_comparison_joins_text_undo_and_leaves_writes_to_host() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("shared.rs");
        std::fs::write(&path, "fn original() {}\n").unwrap();
        let mut peer = Document::open(&path).unwrap();
        let frame:Panel=serde_json::from_value(json!({"id":"test","focus":"local","layout":{"type":"pane","id":"local"},"panes":[{"id":"local","title":"Local","content":{"type":"text","document":{"id":"shared","binding":7}}}]})).unwrap();
        frame.validate().unwrap();
        let mut native = NativePanel::new(&frame, 1, "");
        native.layout(Rect {
            w: 80,
            h: 20,
            ..Default::default()
        });
        native.bind_document("local", 7, Some(peer.shared_view()));
        let spacing = TextSpacing::new(
            std::sync::Arc::new(gpui::NoopTextSystem::new()),
            gpui::FontId(0),
            16.,
            9.,
        );
        native.key(
            &Keystroke::parse("i").unwrap(),
            &spacing,
            directory.path(),
            0.,
        );
        native.text("// 中文\n");
        native.key(
            &Keystroke::parse("escape").unwrap(),
            &spacing,
            directory.path(),
            0.,
        );
        peer.refresh_shared();
        assert!(peer.text.starts_with("// 中文\n"));
        assert!(peer.modified());
        native.key(
            &Keystroke::parse("u").unwrap(),
            &spacing,
            directory.path(),
            0.,
        );
        peer.refresh_shared();
        assert_eq!(peer.text, "fn original() {}\n");
        peer.replace(0..0, "// external view\n", true);
        native.refresh_bound_document("local");
        assert_eq!(native.editor().unwrap().vim().doc.text, peer.text);
        native.key(
            &Keystroke::parse("ctrl-s").unwrap(),
            &spacing,
            directory.path(),
            0.,
        );
        assert_eq!(std::fs::read_to_string(path).unwrap(), "fn original() {}\n");
        let mut invalid = frame.clone();
        if let Content::Text { document } = &mut invalid.panes[0].content {
            document.text = "guest overwrite".into();
        }
        assert!(invalid.validate().is_err());
        native.bind_document("local", 7, None);
        native.key(
            &Keystroke::parse("i").unwrap(),
            &spacing,
            directory.path(),
            0.,
        );
        assert!(!native.accepts_text());
    }
}
