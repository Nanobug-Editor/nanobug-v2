//! Version-bound hunk arrows; all replacements edit the host document once, never its disk or index.
use super::*;

/// A hit or caret selection refers to one published alignment, never to a free-form range.
#[derive(Clone)]
pub(in crate::grid) struct Hunk {
    group: String,
    index: usize,
    versions: [(u64, u64); 2],
}

pub(super) struct Group {
    pub columns: [String; 2],
    pub versions: [(u64, u64); 2],
    pub changes: Vec<nanobug_comparison::ComparisonSpan>,
}

/// Selection IDs split pure additions and deletions into lines. Divider commands
/// operate on a whole contiguous span, without changing per-line staging IDs.
pub(super) fn blocks(
    alignment: &nanobug_comparison::CompactComparison,
) -> Vec<nanobug_comparison::ComparisonSpan> {
    alignment
        .spans()
        .iter()
        .filter(|span| span.change.is_some())
        .cloned()
        .collect()
}

/// One clipped, independently scrolling divider per editable comparison.
pub(super) struct Strip {
    area: Rect,
    fraction: f32,
    group: String,
    versions: [(u64, u64); 2],
    geometry: HitGeometry,
    fold_revision: u64,
    /// (row relative to the first partially visible row, change index).
    arrows: Vec<(usize, usize)>,
}

impl Strip {
    fn hit(&self, position: Point<Pixels>, metrics: Metrics) -> Option<usize> {
        let clip = self.area.pixels(metrics);
        if !clip.contains(&position) {
            return None;
        }
        let y = f32::from(position.y - clip.origin.y) / metrics.lh + self.fraction;
        let row = y.floor() as usize;
        self.arrows
            .iter()
            .find(|(r, _)| *r == row)
            .map(|&(_, index)| index)
    }
}

impl NativePanel {
    /// Drawing and applying share the same live host grant. A retained comparison can
    /// still carry valid alignment data while both columns are immutable snapshots.
    fn hunk_editors(&self, name: &str, group: &Group) -> Option<[&EditorWindow; 2]> {
        if self.locked_panes.contains(&group.columns[0]) || self.comparisons.has_group(name) {
            return None;
        }
        let [local, source] = group.columns.each_ref().map(|id| {
            let state = self.panes.get(id)?;
            let pane = self.frame.panes.iter().find(|pane| pane.id == *id)?;
            let Content::Text { document } = &pane.content else {
                return None;
            };
            if document.presentation.scroll_group.as_deref() != Some(name)
                || document.image.is_some()
                || state.surface.is_some()
                || document.binding != state.bound_handle
                || (document.binding.is_none() && document.snapshot != state.snapshot)
                || (id == &group.columns[0] && (document.read_only || document.binding.is_none()))
            {
                return None;
            }
            state.editor.as_ref()
        });
        let editors = [local?, source?];
        (!editors[0].vim().is_read_only()).then_some(editors)
    }

    #[cfg(test)]
    fn apply_hunk(&mut self, group: &str, index: usize, versions: [(u64, u64); 2]) -> bool {
        self.apply_hunk_variant(group, index, versions, false)
    }

    /// Append retains the local block and inserts source lines after it, as an explicit action.
    pub(in crate::grid) fn nearest_hunk(&self) -> Option<Hunk> {
        let (name, group) = self
            .hunks
            .iter()
            .find(|(_, group)| group.columns.contains(&self.focus))?;
        let editor = self
            .panes
            .get(&self.focus)
            .and_then(|state| state.editor.as_ref())?;
        let row = editor.vim().doc.location(editor.vim().doc.cursor).0;
        let local = group.columns[0] == self.focus;
        let index = group.changes.iter().position(|change| {
            let (start, end) = if local {
                (change.new.start, change.new.end)
            } else {
                (change.old.start, change.old.end)
            };
            row >= start && row < end.max(start + 1)
        })?;
        Some(Hunk {
            group: name.clone(),
            index,
            versions: group.versions,
        })
    }

    pub(in crate::grid) fn hunk_target(
        &self,
        hit: &Hunk,
        append: bool,
    ) -> Option<(u64, &Document)> {
        if self.menu_open() {
            return None;
        }
        let group = self.hunks.get(&hit.group)?;
        if hit.versions != group.versions || append && group.changes.get(hit.index)?.old.is_empty()
        {
            return None;
        }
        let [local, source] = self.hunk_editors(&hit.group, group)?;
        if [local, source].map(|ed| (ed.vim().doc.opening, ed.vim().doc.revision)) != hit.versions {
            return None;
        }
        Some((
            self.panes.get(&group.columns[0])?.bound_handle?,
            &local.vim().doc,
        ))
    }

    pub(in crate::grid) fn apply_selected_hunk(&mut self, hit: Hunk, append: bool) -> bool {
        self.apply_hunk_variant(&hit.group, hit.index, hit.versions, append)
    }

    fn apply_hunk_variant(
        &mut self,
        name: &str,
        index: usize,
        versions: [(u64, u64); 2],
        append: bool,
    ) -> bool {
        let Some(group) = self.hunks.get(name) else {
            return false;
        };
        for id in &group.columns {
            if let Some(editor) = self
                .panes
                .get_mut(id)
                .and_then(|state| state.editor.as_mut())
            {
                editor.refresh_shared_documents();
            }
        }
        let Some(editors) = self.hunk_editors(name, group) else {
            return false;
        };
        if editors.map(|e| (e.vim().doc.opening, e.vim().doc.revision)) != versions
            || versions != group.versions
        {
            self.error = Some("差异块已变化，请等待重新计算后再应用。".into());
            return false;
        }
        let Some(change) = group.changes.get(index) else {
            return false;
        };
        let source = &editors[1].vim().doc;
        let boundary =
            |doc: &Document, line: usize| doc.starts.get(line).copied().unwrap_or(doc.text.len());
        if append && change.old.is_empty() {
            return false;
        }
        let mut replacement = source.text
            [boundary(source, change.old.start)..boundary(source, change.old.end)]
            .to_string();
        let target = self
            .panes
            .get_mut(&group.columns[0])
            .unwrap()
            .editor
            .as_mut()
            .unwrap();
        let doc = &target.vim().doc;
        let end = boundary(doc, change.new.end);
        let start = if append {
            end
        } else {
            boundary(doc, change.new.start)
        };
        if append && start > 0 && !doc.text[..start].ends_with('\n') && !replacement.is_empty() {
            replacement.insert(0, '\n');
        }
        let range = start..end;
        target.edit(|vim, _| {
            vim.doc.replace(range, &replacement, true);
            nanobug::vim::Action::None
        });
        self.focus = group.columns[0].clone();
        self.local_focus = Some(self.focus.clone());
        self.refresh_edited_projection();
        true
    }

    /// Reject stale presses even when a new alignment puts a different block at the same pixel.
    pub(in crate::grid) fn hunk_at(
        &self,
        position: Point<Pixels>,
        metrics: Metrics,
    ) -> Option<Result<Hunk, ()>> {
        if self.menu_open() {
            return None;
        }
        let (strip, index) = self
            .hunk_hits
            .iter()
            .find_map(|strip| strip.hit(position, metrics).map(|index| (strip, index)))?;
        Some(
            (strip.geometry == self.hit_geometry()
                && strip.fold_revision == self.comparison_view_revision())
            .then(|| Hunk {
                group: strip.group.clone(),
                index,
                versions: strip.versions,
            })
            .ok_or(()),
        )
    }

    fn hunk_strips(&self) -> Vec<Strip> {
        if self.menu_open() || self.context_open() {
            return Vec::new();
        }
        self.hunks
            .iter()
            .filter_map(|(name, group)| {
                if group.changes.is_empty() {
                    return None;
                }
                let editors = self.hunk_editors(name, group)?;
                if editors.map(|e| (e.vim().doc.opening, e.vim().doc.revision)) != group.versions {
                    return None;
                }
                let [local, source] = editors;
                let [left, right] = group.columns.each_ref().map(|id| self.pane_area(id));
                let (left, right) = (left?, right?);
                let body = local.text_area(self.editor_area(&group.columns[0])?);
                let area = Rect {
                    x: left.x + left.w,
                    w: 1,
                    ..body
                };
                if body.w == 0 || body.h == 0 || right.w == 0 || right.x != area.x + 1 {
                    return None;
                }

                // An empty range points *past* its hatched padding. Anchor on the side
                // with real lines, through the same folded row map as the editor.
                let anchor = |change: &nanobug_comparison::ComparisonSpan| {
                    if change.new.is_empty() {
                        source.comparison_line_row(change.old.start)
                    } else {
                        local.comparison_line_row(change.new.start)
                    }
                };
                let scroll = local.buffer().scroll.y();
                let top = scroll.first_cell();
                let first = group.changes.partition_point(|change| anchor(change) < top);
                let mut arrows = Vec::new();
                for (index, change) in group.changes.iter().enumerate().skip(first) {
                    let row = anchor(change) - top;
                    if row > area.h || (row == area.h && scroll.fraction() == 0.) {
                        break;
                    }
                    arrows.push((row, index));
                }
                (!arrows.is_empty()).then(|| Strip {
                    area,
                    fraction: scroll.fraction(),
                    group: name.clone(),
                    versions: group.versions,
                    geometry: self.hit_geometry(),
                    fold_revision: self.comparison_view_revision(),
                    arrows,
                })
            })
            .collect()
    }

    pub(super) fn hunk_layers(
        &mut self,
        metrics: Metrics,
        spacing: &TextSpacing,
        cx: &mut App,
    ) -> Vec<GridLayer> {
        self.hunk_hits = self.hunk_strips();
        let mut layers = Vec::with_capacity(self.hunk_hits.len());
        for (slot, strip) in self.hunk_hits.iter().enumerate() {
            let mut frame = Frame::new(1, strip.area.h + 1);
            for &(row, _) in &strip.arrows {
                frame.styled_label(row, 0..1, "←", GOLD, spacing, LabelStyle::Text);
            }
            if slot == self.hunk_panels.len() {
                self.hunk_panels.push(cx.new(|_| RenderPanel::new(metrics)));
            }
            let panel = &self.hunk_panels[slot];
            panel.update(cx, |panel, cx| panel.set(frame, cx));
            layers.push(GridLayer::scrolled(
                panel,
                strip.area,
                strip.fraction,
                metrics,
            ));
        }
        layers
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nanobug_plugin_sdk::{
        comparison::{ComparisonPane, two_way},
        panel::TextDocument,
    };

    fn panel(local: &str, source: &str) -> (NativePanel, Document) {
        let document = Document::new(local);
        let diff = nanobug_comparison::compare(source, local);
        let view = two_way(
            ComparisonPane::new(
                "local",
                "Local",
                TextDocument {
                    id: "shared".into(),
                    binding: Some(7),
                    ..Default::default()
                },
            ),
            ComparisonPane::new(
                "source",
                "Snapshot",
                TextDocument {
                    id: "snapshot".into(),
                    text: source.into(),
                    read_only: true,
                    ..Default::default()
                },
            ),
            &diff.rows,
            "diff",
        )
        .with_unchanged_folding("Alt+z", 3);
        let frame = Panel {
            id: "test".into(),
            focus: Some("local".into()),
            layout: view.layout,
            panes: view.panes,
            ..Default::default()
        };
        frame.validate().unwrap();
        let mut panel = NativePanel::new(&frame, 1, "");
        panel.layout(Rect {
            w: 100,
            h: 25,
            ..Default::default()
        });
        panel.bind_document("local", 7, Some(document.shared_view()));
        panel.finish_comparisons();
        (panel, document)
    }

    fn metrics() -> Metrics {
        Metrics {
            origin: gpui::point(gpui::px(7.), gpui::px(11.)),
            cw: 9.,
            lh: 20.,
            font_size: 16.,
        }
    }

    #[test]
    fn arrows_apply_one_shared_undo_for_insert_delete_unicode_and_eof() {
        let spacing = TextSpacing::new(
            std::sync::Arc::new(gpui::NoopTextSystem::new()),
            gpui::FontId(0),
            16.,
            9.,
        );
        for (local, source) in [
            ("a\nold\nz", "a\n\t中文\nz"),
            ("a\nz", "a\nb\nz"),
            ("a\nz", "a\n1\n2\n3\nz"),
            ("a\n1\n2\n3\nz", "a\nz"),
            ("a\nb\nz", "a\nz"),
            ("", "中"),
            ("中", ""),
            ("same\n", "same"),
            ("same", "same\n"),
        ] {
            let (mut panel, mut peer) = panel(local, source);
            assert_eq!(
                panel.hunks["diff"].changes.len(),
                1,
                "{local:?} -> {source:?}"
            );
            panel.hunk_hits = panel.hunk_strips();
            let strip = &panel.hunk_hits[0];
            let position = metrics().at(
                strip.area.x as f32 + 0.5,
                (strip.area.y + strip.arrows[0].0) as f32 + 0.5,
            );
            let hit = panel.hunk_at(position, metrics()).unwrap().unwrap();
            assert!(panel.apply_selected_hunk(hit, false));
            assert!(panel.hunk_strips().is_empty());
            peer.refresh_shared();
            assert_eq!(peer.text, source);
            panel.key(
                &Keystroke::parse("u").unwrap(),
                &spacing,
                Path::new("."),
                0.,
            );
            peer.refresh_shared();
            assert_eq!(peer.text, local, "one undo restores complete original");
        }
    }

    #[test]
    fn change_starts_use_real_lines_for_both_kinds_of_padding_and_eof() {
        for (local, source, expected) in [
            ("a\n1\n2\n3\nz", "a\nz", 1),
            ("a\nz", "a\n1\n2\n3\nz", 1),
            ("a\nnew\nz", "a\nold\nz", 1),
            ("a\nb\nc\n", "a\n", 1),
            ("a\n", "a\nb\nc\n", 1),
        ] {
            let (panel, _) = panel(local, source);
            let strip = &panel.hunk_strips()[0];
            assert_eq!(strip.arrows, [(expected, 0)], "{local:?} vs {source:?}");
            let point = |row| metrics().at(strip.area.x as f32 + 0.5, strip.area.y as f32 + row);
            assert_eq!(strip.hit(point(expected as f32 + 0.5), metrics()), Some(0));
            assert_eq!(strip.hit(point(expected as f32 + 1.5), metrics()), None);
        }
    }

    #[test]
    fn immutable_or_detached_comparisons_have_no_arrows() {
        let view = nanobug_plugin_sdk::comparison::two_way_async(
            ComparisonPane::new(
                "left",
                "Left",
                TextDocument {
                    id: "left".into(),
                    text: "new".into(),
                    read_only: true,
                    ..Default::default()
                },
            ),
            ComparisonPane::new(
                "right",
                "Right",
                TextDocument {
                    id: "right".into(),
                    text: "old".into(),
                    read_only: true,
                    ..Default::default()
                },
            ),
            "diff",
        );
        let frame = Panel {
            id: "test".into(),
            layout: view.layout,
            panes: view.panes,
            ..Default::default()
        };
        let mut snapshots = NativePanel::new(&frame, 1, "");
        snapshots.layout(Rect {
            w: 100,
            h: 25,
            ..Default::default()
        });
        snapshots.finish_comparisons();
        assert_eq!(snapshots.hunks["diff"].changes.len(), 1);
        assert!(snapshots.hunk_strips().is_empty());
        let (mut panel, mut peer) = panel("local", "source");
        panel.hunk_hits = panel.hunk_strips();
        let strip = &panel.hunk_hits[0];
        let point = metrics().at(strip.area.x as f32 + 0.5, strip.area.y as f32 + 0.5);
        panel.bind_document("local", 7, None);
        assert!(panel.hunk_strips().is_empty());
        let hit = panel.hunk_at(point, metrics()).unwrap().unwrap();
        assert!(!panel.apply_selected_hunk(hit, false));
        peer.refresh_shared();
        assert_eq!(peer.text, "local");
    }

    #[test]
    fn folded_insert_tracks_fractional_scroll_and_clipped_hits_on_reversal() {
        let spacing = TextSpacing::new(
            std::sync::Arc::new(gpui::NoopTextSystem::new()),
            gpui::FontId(0),
            16.,
            9.,
        );
        let prefix = "same\n".repeat(100);
        let local = format!("{prefix}{}tail", "inserted\n".repeat(90));
        let (mut panel, _) = panel(&local, &format!("{prefix}tail"));
        let input = ScrollInput::Advance;
        panel.advance(&spacing, input, input, 0.);
        let row = panel.panes["local"]
            .editor
            .as_ref()
            .unwrap()
            .comparison_line_row(100);
        assert!(row < 10);
        assert_eq!(panel.hunk_strips()[0].arrows, [(row, 0)]);
        let mut partial = 0;
        let mut offscreen = false;
        for tick in 1..110 {
            let now = tick as f64 / 120.;
            if matches!(tick, 1 | 12 | 18 | 26) {
                let down = matches!(tick, 1 | 18);
                let area = panel
                    .content_area(if down { "local" } else { "source" })
                    .unwrap();
                panel.scroll_at(
                    metrics().at(area.x as f32 + 2., area.y as f32 + 2.),
                    metrics(),
                    &spacing,
                    ScrollInput::Wheel(if down { 12 } else { -12 }),
                    input,
                    now,
                );
            } else {
                panel.advance(&spacing, input, input, now);
            }
            let top = panel.panes["local"]
                .editor
                .as_ref()
                .unwrap()
                .buffer()
                .scroll
                .y()
                .position();
            let strips = panel.hunk_strips();
            let screen = row as f32 - top;
            if screen <= -1. {
                assert!(strips.is_empty());
                offscreen = true;
                continue;
            }
            let strip = &strips[0];
            assert!((strip.arrows[0].0 as f32 - strip.fraction - screen).abs() < 0.0001);
            if strip.fraction > 0. {
                partial += 1;
            }
            let point = |y| metrics().at(strip.area.x as f32 + 0.5, strip.area.y as f32 + y);
            assert_eq!(
                strip.hit(point((screen.max(0.) + screen + 1.) / 2.), metrics()),
                Some(0)
            );
            assert_eq!(strip.hit(point(screen + 1.01), metrics()), None);
            assert_eq!(strip.hit(point(-0.01), metrics()), None);
        }
        assert!(partial > 1 && offscreen);
        assert_eq!(panel.fold_shortcut(), Some("Alt+z"));
        assert!(panel.toggle_comparison_fold(&spacing, 1.));
        let local = panel.panes["local"].editor.as_ref().unwrap();
        assert_eq!(local.comparison_line_row(100), 100);
        // Expanding can also reveal the caret and move the entire viewport.
        let top = local.buffer().scroll.y().first_cell();
        let height = local.text_area(panel.editor_area("local").unwrap()).h;
        let strips = panel.hunk_strips();
        if (top..top + height).contains(&100) {
            assert_eq!(strips[0].arrows, [(100 - top, 0)]);
        } else {
            assert!(strips.is_empty());
        }
    }

    #[test]
    fn locked_target_rejects_replace_and_append_until_unlocked() {
        let (mut panel, mut peer) = panel("local\n", "source\n");
        let versions = panel.hunks["diff"].versions;
        panel.locked_panes.insert("local".into());
        assert!(panel.hunk_strips().is_empty());
        assert!(!panel.apply_hunk_variant("diff", 0, versions, false));
        assert!(!panel.apply_hunk_variant("diff", 0, versions, true));
        peer.refresh_shared();
        assert_eq!(peer.text, "local\n");
        panel.locked_panes.clear();
        assert_eq!(panel.hunk_strips().len(), 1);
        assert!(panel.apply_hunk_variant("diff", 0, versions, false));
        peer.refresh_shared();
        assert_eq!(peer.text, "source\n");
    }

    #[test]
    fn old_arrow_cannot_apply_after_another_view_changes_document() {
        let (mut panel, mut peer) = panel("local\n", "source\n");
        let versions = panel.hunks["diff"].versions;
        peer.replace(0..0, "new first line\n", true);
        assert!(!panel.apply_hunk("diff", 0, versions));
        peer.refresh_shared();
        assert_eq!(peer.text, "new first line\nlocal\n");
        panel.realign_comparison_group("diff");
        panel.finish_comparisons();
        let versions = panel.hunks["diff"].versions;
        assert!(panel.apply_hunk("diff", 0, versions));
        peer.refresh_shared();
        assert_eq!(peer.text, "source\n");
    }
}
