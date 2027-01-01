//! Resolve compact references to immutable text already owned by the native pane.

use super::*;
use std::borrow::Cow;

impl NativePanel {
    /// Check the local document guard before committing any of a prepared multi-pane update.
    /// Draft acknowledgements use guest revisions; manual editable buffers use host revisions.
    pub(in crate::grid) fn validate_publication(
        &self,
        next: &Panel,
        generation: u64,
    ) -> Result<(), String> {
        if self.generation != generation || self.frame.id != next.id {
            return Ok(());
        }
        for pane in &next.panes {
            let Content::Text { document } = &pane.content else {
                continue;
            };
            let Some(state) = self.panes.get(&pane.id) else {
                continue;
            };
            let Some((id, revision)) = &state.document else {
                continue;
            };
            if *id != document.id {
                continue;
            }
            if document.revision < *revision {
                return Err("忽略已过期的文档更新，保留当前内容".into());
            }
            if !document.read_only
                && !document.draft
                && *revision != document.revision
                && state.editor.as_ref().is_some_and(|editor| {
                    document.expected_revision != Some(editor.vim().doc.revision)
                        && editor.vim().doc.text != document.text
                })
            {
                return Err("文本已更新，未覆盖新的手动修改；请刷新后重试".into());
            }
        }
        Ok(())
    }

    /// Preserve immutable list allocations when a publication changes only selection or chrome.
    pub(super) fn accept_resolved(&mut self, next: Cow<'_, Panel>) -> Panel {
        let Cow::Borrowed(next) = next else {
            return next.into_owned();
        };
        let panes = next
            .panes
            .iter()
            .map(|pane| {
                let previous = next
                    .list_snapshots
                    .get(&pane.id)
                    .filter(|snapshot| {
                        self.frame
                            .list_snapshots
                            .get(&pane.id)
                            .is_some_and(|previous| previous.revision == snapshot.revision)
                    })
                    .and_then(|_| {
                        self.frame
                            .panes
                            .iter_mut()
                            .find(|previous| previous.id == pane.id)
                    });
                if let (
                    Content::List {
                        header,
                        selected,
                        on_select,
                        on_activate,
                        on_reach_end,
                        ..
                    },
                    Some(nanobug_plugin_sdk::panel::Pane {
                        content: Content::List { rows, .. },
                        ..
                    }),
                ) = (&pane.content, previous)
                {
                    nanobug_plugin_sdk::panel::Pane {
                        id: pane.id.clone(),
                        title: pane.title.clone(),
                        on_focus: pane.on_focus.clone(),
                        bindings: pane.bindings.clone(),
                        content: Content::List {
                            rows: std::mem::take(rows),
                            header: header.clone(),
                            selected: selected.clone(),
                            on_select: on_select.clone(),
                            on_activate: on_activate.clone(),
                            on_reach_end: on_reach_end.clone(),
                        },
                    }
                } else {
                    pane.clone()
                }
            })
            .collect();
        Panel {
            id: next.id.clone(),
            revision: next.revision,
            closed: next.closed,
            layout: next.layout.clone(),
            panes,
            list_snapshots: next.list_snapshots.clone(),
            svg_icons: next.svg_icons.clone(),
            focus: next.focus.clone(),
            focus_revision: next.focus_revision,
            hints: next.hints.clone(),
            notice: next.notice.clone(),
            menu: next.menu.clone(),
            retained_selections: next.retained_selections.clone(),
            dim_column_styles: next.dim_column_styles,
            frame_toolbars: next.frame_toolbars.clone(),
            activity_command: next.activity_command.clone(),
            on_escape: next.on_escape.clone(),
            open_file: next.open_file.clone(),
            action_locks: next.action_locks.clone(),
            metadata_actions: next.metadata_actions.clone(),
            context_menu: next.context_menu.clone(),
            selection_groups: next.selection_groups.clone(),
            locked_panes: next.locked_panes.clone(),
            row_overlays: next.row_overlays.clone(),
            row_appends: next.row_appends.clone(),
        }
    }

    /// Validate every reference before accepting any part of the next publication.
    /// The previous document supplies syntax, alignment and text as one immutable version.
    pub(super) fn resolve_retained<'a>(&self, next: &'a Panel) -> Result<Cow<'a, Panel>, String> {
        let mut retained = Vec::new();
        for pane in &next.panes {
            let Content::Text { document } = &pane.content else {
                continue;
            };
            if !document.retain_content {
                continue;
            }
            let previous = self
                .frame
                .panes
                .iter()
                .find_map(|previous| (previous.id == pane.id).then_some(&previous.content))
                .and_then(|content| match content {
                    Content::Text { document } => Some(document),
                    _ => None,
                });
            let state = self.panes.get(&pane.id);
            let valid = previous.is_some_and(|previous| {
                previous.read_only
                    && !previous.draft
                    && previous.id == document.id
                    && previous.revision == document.revision
            }) && state.is_some_and(|state| {
                state.editor.is_some()
                    && state.document.as_ref().is_some_and(|(id, revision)| {
                        id == &document.id && *revision == document.revision
                    })
            }) && document.read_only
                && !document.draft;
            if !valid {
                return Err("差异内容引用已失效，请重新打开文件".into());
            }
            retained.push((pane.id.as_str(), previous.unwrap(), document));
        }
        if retained.is_empty() {
            return Ok(Cow::Borrowed(next));
        }
        let mut resolved = next.clone();
        for (id, previous, request) in retained {
            let pane = resolved
                .panes
                .iter_mut()
                .find(|pane| pane.id == id)
                .unwrap();
            let mut document = previous.clone();
            document.reveal_line = request.reveal_line;
            document.reveal_revision = request.reveal_revision;
            if request.presentation.annotations.is_some() {
                document.presentation.annotations = request.presentation.annotations.clone();
            }
            document.retain_content = false;
            pane.content = Content::Text { document };
        }
        Ok(Cow::Owned(resolved))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Exercise real host state and Vim navigation after a two-sided multi-megabyte publication.
    #[test]
    fn large_immutable_references_keep_document_allocations_and_navigation() {
        for (lines, text) in [
            (
                10_000,
                format!("use std::path::Path; // {}\n", "x".repeat(380)).repeat(10_000),
            ),
            (50_000, "let value = 1;\n".repeat(50_000)),
        ] {
            let rows: Vec<_> = (0..lines).map(Some).collect();
            let make = |id: &str, gutter: &str| {
                json!({"id":id,"title":id,"content":{"type":"text","document":{
                    "id":id,"revision":1,"read_only":true,"text":text,"path":"large.rs",
                    "presentation":{"gutter":gutter,"rows":rows,"scroll_group":"diff"}
                }}})
            };
            let frame: Panel = serde_json::from_value(json!({
                "id":"large","revision":1,"focus":"current",
                "layout":{"type":"split","axis":"horizontal","children":[
                    {"size":{"type":"flex","value":1},"node":{"type":"pane","id":"current"}},
                    {"size":{"type":"flex","value":1},"node":{"type":"pane","id":"previous"}}
                ]}, "panes":[make("current","right"),make("previous","left")]
            }))
            .unwrap();
            frame.validate().unwrap();
            let started = std::time::Instant::now();
            let mut native = NativePanel::new(&frame, 1, "");
            native.layout(Rect {
                x: 2,
                y: 2,
                w: 100,
                h: 30,
            });
            let initial = started.elapsed();
            let allocation = native.editor().unwrap().vim().doc.text.as_ptr();
            let opening = native.editor().unwrap().vim().doc.opening;
            assert_eq!(
                native.syntax_stamps().len(),
                2,
                "large comparison sources now participate in the bounded syntax channel"
            );
            if text.len() <= nanobug_plugin_sdk::syntax::MAX_TEXT_BYTES {
                assert_eq!(
                    native.syntax_document("current").unwrap().text.len(),
                    text.len()
                );
            } else {
                assert!(
                    native.syntax_document("current").is_none(),
                    "oversized snapshots must not be copied"
                );
            }
            let mut compact = frame.clone();
            for pane in &mut compact.panes {
                let Content::Text { document } = &mut pane.content else {
                    panic!()
                };
                document.retain_content = true;
                document.text.clear();
                document.presentation = Default::default();
            }
            compact.validate().unwrap();
            assert!(serde_json::to_vec(&compact).unwrap().len() < 4096);
            let spacing = TextSpacing::new(
                std::sync::Arc::new(gpui::NoopTextSystem::new()),
                gpui::FontId(0),
                16.,
                9.,
            );
            let key = Keystroke::parse("j").unwrap();
            let started = std::time::Instant::now();
            for index in 0..100 {
                compact.revision += 1;
                native.sync(&compact, 1, "");
                native.key(&key, &spacing, Path::new("."), index as f64);
            }
            let updates = started.elapsed();
            let document = &native.editor().unwrap().vim().doc;
            assert_eq!(document.text.as_ptr(), allocation);
            assert_eq!(document.opening, opening);
            assert_eq!(document.cursor, document.starts[100]);
            assert_eq!(document.text, text);
            assert!(native.take_notice().is_none());
            eprintln!(
                "two-sided diff: {} bytes/side, {lines} lines; initial={initial:?}, 100 retained updates+Vim moves={updates:?}",
                text.len()
            );
            let Content::Text { document } = &mut compact.panes[0].content else {
                panic!()
            };
            document.retain_content = false;
            document.revision += 1;
            document.text = "use std::path::Path;".into();
            compact.revision += 1;
            native.sync(&compact, 1, "");
            assert_eq!(
                native.syntax_stamps().len(),
                2,
                "size-only stamps remain available for both success and oversize feedback"
            );
            assert_eq!(
                native.syntax_document("current").unwrap().text,
                "use std::path::Path;"
            );
        }
    }

    /// A small publication must keep the original preview, alignment, syntax identity and cursor.
    #[test]
    fn immutable_content_references_preserve_native_state_and_reject_stale_versions() {
        let full: Panel = serde_json::from_value(json!({
            "id":"diff","revision":1,"focus":"current",
            "layout":{"type":"pane","id":"current"},
            "panes":[{"id":"current","title":"Current","content":{"type":"text","document":{
                "id":"blob-1","revision":7,"read_only":true,"path":"src/file.rs",
                "text":"use std::path::Path;\nfn main() {}",
                "presentation":{"gutter":"right","rows":[0,null,1],
                    "marks":[{"start":1,"end":2,"kind":"added"}],"scroll_group":"diff"}
            }}}]
        }))
        .unwrap();
        let mut native = NativePanel::new(&full, 1, "");
        native.editor_mut().unwrap().jump_to(5);
        let opening = native.editor().unwrap().vim().doc.opening;
        let stamp = native.syntax_stamps();
        let mut reference: Panel = serde_json::from_value(json!({
            "id":"diff","revision":2,"focus":"current",
            "layout":{"type":"pane","id":"current"},
            "panes":[{"id":"current","title":"Current","content":{"type":"text","document":{
                "id":"blob-1","revision":7,"read_only":true,"retain_content":true
            }}}]
        }))
        .unwrap();
        for revision in [2, 3] {
            reference.revision = revision;
            native.sync(&reference, 1, "");
            assert!(native.take_notice().is_none());
            let document = &native.editor().unwrap().vim().doc;
            assert_eq!(document.opening, opening);
            assert_eq!(document.cursor, 5);
            assert_eq!(document.text, "use std::path::Path;\nfn main() {}");
            assert_eq!(native.syntax_stamps(), stamp);
            let Content::Text { document } = &native.frame().panes[0].content else {
                panic!()
            };
            assert_eq!(document.presentation.rows, [Some(0), None, Some(1)]);
            assert_eq!(document.presentation.marks.len(), 1);
            assert_eq!(document.presentation.scroll_group.as_deref(), Some("diff"));
        }
        reference.revision = 4;
        let Content::Text { document } = &mut reference.panes[0].content else {
            panic!()
        };
        document.revision += 1;
        native.sync(&reference, 1, "");
        assert!(native.take_notice().unwrap().contains("引用已失效"));
        assert_eq!(
            native.frame().revision,
            3,
            "reject the entire stale publication"
        );
        assert_eq!(native.editor().unwrap().vim().doc.opening, opening);

        let mut fresh = NativePanel::new(&reference, 2, "");
        assert!(
            fresh.editor().is_none(),
            "a new generation cannot inherit another one's content"
        );
        assert!(fresh.take_notice().unwrap().contains("引用已失效"));
    }
}
