//! Host-owned comparison layouts built from the existing native text-pane contract.

/// A newer selection replaced this capture. Retire its token without publishing an error.
/// Keep the wire value compatible with hosts predating this constant.
pub const CAPTURE_SUPERSEDED: &str = "比较请求已被新的文件选择替代";

mod capture;
#[cfg(not(target_arch = "wasm32"))]
mod frame;
pub use capture::{
    CaptureFile, CaptureInput, CaptureResult, ChangeRun, IF_VERSION_ENV, PREVIEW_EXTENSIONS_ENV,
    PreviewRequest, PreviewSeed, SPECULATIVE_ENV,
};
#[cfg(not(target_arch = "wasm32"))]
pub use frame::{TEXT_FRAME_ENV, split_frame};

use crate::panel::{
    Axis, ChangeKind, Content, GutterSide, KeyBinding, Layout, LayoutItem, LineMark, MenuItem,
    Pane, Size, TextDocument, TextPresentation,
};
use nanobug_comparison::{ChangeKind as DifferenceKind, DiffRow};

/// A comparison source or result, with identities and callbacks owned by its caller.
#[derive(Clone, Debug)]
pub struct ComparisonPane {
    /// Stable pane identity used by native focus, scrolling and actions.
    pub id: String,
    /// Window title supplied by the feature, including any version label.
    pub title: String,
    /// Exact text, revision, draft and callback declaration; builders own its presentation.
    pub document: TextDocument,
    /// Optional callback when this native pane gains focus.
    pub on_focus: Option<String>,
    /// Commands retained when composing the native text pane.
    pub bindings: Vec<KeyBinding>,
    /// Optional action row inside this pane's native window border.
    pub footer: Option<ComparisonFooter>,
}

impl ComparisonPane {
    /// Create a pane with `id`, `title` and caller-owned `document`, without actions or a footer.
    pub fn new(id: impl Into<String>, title: impl Into<String>, document: TextDocument) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            document,
            on_focus: None,
            bindings: Vec::new(),
            footer: None,
        }
    }
}

/// Actions composed through the existing native `PaneWithFooter` layout.
#[derive(Clone, Debug)]
pub struct ComparisonFooter {
    /// Stable buttons-pane identity, distinct from every text and footer pane in the panel.
    pub id: String,
    /// Caller-supplied commands; the host renders and invokes their mnemonic buttons.
    pub items: Vec<MenuItem>,
    /// Additional keyboard commands for the buttons pane.
    pub bindings: Vec<KeyBinding>,
    /// Interior footer height in grid rows; the native contract accepts 1–8.
    pub rows: usize,
}

/// A reusable native subtree; callers embed it into their existing panel and retain its state.
#[derive(Clone, Debug)]
pub struct ComparisonView {
    /// Equal-width horizontal text columns, optionally containing action footers.
    pub layout: Layout,
    /// Text and optional buttons referenced by the layout.
    pub panes: Vec<Pane>,
}

impl ComparisonView {
    /// Enable host-owned folding on read-only columns with `key` and `context` equal rows at each edge.
    /// All text columns in the scroll group must opt in; editable three-way results are excluded.
    /// New host views start folded, then retain the user's toggle preference across sources and sessions.
    pub fn with_unchanged_folding(mut self, key: &str, context: usize) -> Self {
        if self.panes.iter().any(|pane| matches!(&pane.content, Content::Text { document } if !document.read_only && document.binding.is_none())) {
            return self;
        }
        for pane in &mut self.panes {
            if let Content::Text { document } = &mut pane.content {
                // Retained sources inherit their previous presentation in the host.
                if !document.retain_content {
                    document.presentation.unchanged_folding =
                        Some(crate::panel::UnchangedFolding {
                            key: key.into(),
                            context,
                        });
                }
            }
        }
        self
    }

    /// Append this subtree's panes to `panes` and return its layout for parent composition.
    pub fn append_to(self, panes: &mut Vec<Pane>) -> Layout {
        panes.extend(self.panes);
        self.layout
    }
}

/// Build read-only `new`/`old` columns from one already computed `rows` comparison.
/// `scroll_group` identifies synchronized display-row scrolling within the surrounding panel.
pub fn two_way(
    mut new: ComparisonPane,
    mut old: ComparisonPane,
    rows: &[DiffRow],
    scroll_group: &str,
) -> ComparisonView {
    if new.document.binding.is_none() {
        make_source_read_only(&mut new.document);
    }
    make_source_read_only(&mut old.document);
    // Retained documents already own their display map. Even building and then discarding it
    // spends work proportional to the full file on every focus/menu key in a WASM guest.
    let new_presentation = if new.document.retain_content {
        TextPresentation::default()
    } else {
        presentation(
            GutterSide::Right,
            rows.iter().map(|row| (row.new, row.kind)),
            scroll_group,
        )
    };
    let old_presentation = if old.document.retain_content {
        TextPresentation::default()
    } else {
        presentation(
            GutterSide::Left,
            rows.iter().map(|row| (row.old, row.kind)),
            scroll_group,
        )
    };
    compose(vec![(new, new_presentation), (old, old_presentation)])
}

/// Show both panes immediately; the host aligns the complete snapshots in the shared background service.
pub fn two_way_async(
    new: ComparisonPane,
    old: ComparisonPane,
    scroll_group: &str,
) -> ComparisonView {
    let mut view = two_way(new, old, &[], scroll_group);
    for pane in &mut view.panes {
        if let Content::Text { document } = &mut pane.content {
            document.presentation.host_compare = true;
        }
    }
    view
}

/// Reproject a live local document against an immutable version without copying either source.
pub fn two_way_presentations(new: &str, old: &str, group: &str) -> [TextPresentation; 2] {
    let (rows, _) = nanobug_comparison::align(old, new);
    two_way_row_presentations(&rows, group)
}

/// Compose a precomputed comparison without rerunning its line algorithm.
pub fn two_way_row_presentations(rows: &[DiffRow], group: &str) -> [TextPresentation; 2] {
    [
        presentation(
            GutterSide::Right,
            rows.iter().map(|row| (row.new, row.kind)),
            group,
        ),
        presentation(
            GutterSide::Left,
            rows.iter().map(|row| (row.old, row.kind)),
            group,
        ),
    ]
}

/// Build `ours`/`result`/`theirs` columns aligned around the exact current result text.
/// `scroll_group` names their shared display-row scroll; all three inputs must contain full text.
/// Initialize the result with `nanobug_comparison::merge(base, ours, theirs)` when starting a merge.
pub fn three_way(
    ours: ComparisonPane,
    result: ComparisonPane,
    theirs: ComparisonPane,
    scroll_group: &str,
) -> ComparisonView {
    let presentations = three_way_presentations(
        &ours.document.text,
        &result.document.text,
        &theirs.document.text,
        scroll_group,
    );
    three_way_with_presentations(ours, result, theirs, presentations)
}

/// Compose cached, exact-version three-way maps calculated on a worker with `three_way_presentations`.
/// Callers must change document identity/revision whenever text or its shared alignment changes.
pub fn three_way_with_presentations(
    mut ours: ComparisonPane,
    result: ComparisonPane,
    mut theirs: ComparisonPane,
    [ours_presentation, result_presentation, theirs_presentation]: [TextPresentation; 3],
) -> ComparisonView {
    make_source_read_only(&mut ours.document);
    make_source_read_only(&mut theirs.document);
    compose(vec![
        (ours, ours_presentation),
        (result, result_presentation),
        (theirs, theirs_presentation),
    ])
}

/// Align exact `current`, edited `result` and `incoming` text without rebuilding pane identities.
/// Returns source/result/source presentations sharing `scroll_group`, suitable for immediate native edits.
pub fn three_way_presentations(
    current: &str,
    result: &str,
    incoming: &str,
    scroll_group: &str,
) -> [TextPresentation; 3] {
    let aligned = nanobug_comparison::align_three(current, result, incoming);
    let ours_presentation = presentation(
        GutterSide::Right,
        aligned
            .rows
            .iter()
            .map(|row| (row.current, row.current_kind)),
        scroll_group,
    );
    let result_presentation = presentation(
        GutterSide::Left,
        aligned.rows.iter().map(|row| (row.result, row.result_kind)),
        scroll_group,
    );
    let theirs_presentation = presentation(
        GutterSide::Left,
        aligned
            .rows
            .iter()
            .map(|row| (row.incoming, row.incoming_kind)),
        scroll_group,
    );
    [ours_presentation, result_presentation, theirs_presentation]
}

/// Protect a source `document` from edits or draft binding without changing its identity.
fn make_source_read_only(document: &mut TextDocument) {
    document.read_only = true;
    document.draft = false;
    document.on_change = None;
}

/// Map `lines` to display rows and contiguous color ranges on `gutter` in `scroll_group`.
fn presentation(
    gutter: GutterSide,
    lines: impl Iterator<Item = (Option<usize>, DifferenceKind)>,
    scroll_group: &str,
) -> TextPresentation {
    let mut rows = Vec::new();
    let mut marks = Vec::<LineMark>::new();
    for (line, difference) in lines {
        rows.push(line);
        let (Some(line), Some(kind)) = (line, color_role(difference)) else {
            continue;
        };
        if let Some(last) = marks.last_mut().filter(|last| {
            last.end == line && std::mem::discriminant(&last.kind) == std::mem::discriminant(&kind)
        }) {
            last.end = line + 1;
        } else {
            marks.push(LineMark {
                start: line,
                end: line + 1,
                kind,
            });
        }
    }
    TextPresentation {
        row_spans: Vec::new(),
        host_compare: false,
        annotations: None,
        gutter,
        soft_wrap: false,
        rows,
        marks,
        scroll_group: Some(scroll_group.into()),
        unchanged_folding: None,
    }
}

/// Describe a complete global comparison using spans rather than one mapping item per source line.
pub fn compact_presentations(
    comparison: &nanobug_comparison::CompactComparison,
    group: &str,
) -> [TextPresentation; 2] {
    [true, false].map(|new| {
        let mut view = TextPresentation {
            host_compare: true,
            gutter: if new {
                GutterSide::Right
            } else {
                GutterSide::Left
            },
            scroll_group: Some(group.into()),
            ..Default::default()
        };
        for span in comparison.spans() {
            let source = if new { &span.new } else { &span.old };
            let kind = color_role(span.kind);
            if !source.is_empty() {
                view.row_spans.push(crate::panel::TextRowSpan {
                    len: source.len(),
                    start: Some(source.start),
                    kind,
                });
                if let Some(kind) = kind {
                    view.marks.push(LineMark {
                        start: source.start,
                        end: source.end,
                        kind,
                    });
                }
            }
            if source.len() < span.rows.len() {
                view.row_spans.push(crate::panel::TextRowSpan {
                    len: span.rows.len() - source.len(),
                    start: None,
                    kind,
                });
            }
        }
        view
    })
}

/// Translate a renderer-independent `difference` to the host theme, leaving equal lines plain.
fn color_role(difference: DifferenceKind) -> Option<ChangeKind> {
    match difference {
        DifferenceKind::Equal => None,
        DifferenceKind::Addition => Some(ChangeKind::Added),
        DifferenceKind::Deletion => Some(ChangeKind::Deleted),
        DifferenceKind::Modification => Some(ChangeKind::Modified),
    }
}

/// Compose ordered `columns` into equally sized native windows without taking over parent state.
fn compose(columns: Vec<(ComparisonPane, TextPresentation)>) -> ComparisonView {
    let mut panes = Vec::with_capacity(columns.len());
    let mut children = Vec::with_capacity(columns.len());
    for (mut column, presentation) in columns {
        if column.document.retain_content {
            // A retained native document reuses its exact previous text and presentation together.
            column.document.text.clear();
            column.document.presentation = TextPresentation::default();
        } else {
            column.document.presentation = presentation;
        }
        let node = if let Some(footer) = column.footer {
            let node = Layout::PaneWithFooter {
                id: column.id.clone(),
                footer: footer.id.clone(),
                rows: footer.rows,
            };
            panes.push(Pane {
                id: footer.id,
                title: String::new(),
                content: Content::Buttons {
                    items: footer.items,
                },
                on_focus: None,
                bindings: footer.bindings,
            });
            node
        } else {
            Layout::Pane {
                id: column.id.clone(),
            }
        };
        children.push(LayoutItem {
            size: Size::Flex(1),
            node,
        });
        panes.push(Pane {
            id: column.id,
            title: column.title,
            content: Content::Text {
                document: column.document.into(),
            },
            on_focus: column.on_focus,
            bindings: column.bindings,
        });
    }
    ComparisonView {
        layout: Layout::Split {
            axis: Axis::Horizontal,
            children,
        },
        panes,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::panel::{Content, Panel};

    /// Folding is explicit, read-only and versioned; it never changes the comparison's source rows.
    #[test]
    fn unchanged_folding_declaration_is_bounded_and_preserves_sources() {
        let source = "a\nb\nc\nd\ne\nf\ng\nh\ni";
        let diff = nanobug_comparison::compare(source, source);
        let pane = |id: &str| {
            ComparisonPane::new(
                id,
                id,
                TextDocument {
                    id: id.into(),
                    text: source.into(),
                    ..Default::default()
                },
            )
        };
        let view = two_way(pane("new"), pane("old"), &diff.rows, "diff")
            .with_unchanged_folding("Alt+z", 3);
        let mut panel = Panel {
            id: "folding".into(),
            layout: view.layout,
            panes: view.panes,
            ..Default::default()
        };
        panel.validate().unwrap();
        for pane in &panel.panes {
            let Content::Text { document } = &pane.content else {
                unreachable!()
            };
            assert_eq!(document.text, source);
            assert_eq!(document.presentation.rows.len(), diff.rows.len());
            assert_eq!(
                document
                    .presentation
                    .unchanged_folding
                    .as_ref()
                    .unwrap()
                    .key,
                "Alt+z"
            );
        }
        let Content::Text { document } = &mut panel.panes[0].content else {
            unreachable!()
        };
        document.read_only = false;
        assert!(panel.validate().is_err());
        assert!(!crate::panel::accepts_contract(
            crate::panel::NORMAL_NAVIGATION_CONTRACT,
            crate::panel::CONTRACT
        ));
        assert!(crate::panel::accepts_contract(
            crate::panel::CONTRACT,
            crate::panel::NORMAL_NAVIGATION_CONTRACT
        ));
        assert!(
            serde_json::to_value(TextPresentation::default())
                .unwrap()
                .get("unchanged_folding")
                .is_none()
        );
    }

    /// The public builder keeps real text and identities while aligning an inserted source line.
    #[test]
    fn two_way_keeps_source_lines_ids_and_actions_in_a_valid_native_panel() {
        let old = "first\nlast";
        let new = "first\ninserted\nlast";
        let diff = nanobug_comparison::compare(old, new);
        let mut new_pane = ComparisonPane::new(
            "new-pane",
            "Current",
            TextDocument {
                id: "new-doc".into(),
                revision: 7,
                text: new.into(),
                path: Some("src/main.rs".into()),
                ..Default::default()
            },
        );
        new_pane.bindings.push(KeyBinding {
            key: "s".into(),
            action: "select-change".into(),
            argument: serde_json::json!({"change": 0}),
        });
        let old_pane = ComparisonPane::new(
            "old-pane",
            "Previous",
            TextDocument {
                id: "old-doc".into(),
                revision: 3,
                text: old.into(),
                ..Default::default()
            },
        );
        let view = two_way(new_pane, old_pane, &diff.rows, "file-history");
        let panel = Panel {
            id: "comparison".into(),
            layout: view.layout,
            panes: view.panes,
            ..Default::default()
        };
        panel.validate().unwrap();
        let value = serde_json::to_value(&panel).unwrap();
        assert_eq!(value["layout"]["axis"], "horizontal");
        assert_eq!(value["layout"]["children"][0]["node"]["id"], "new-pane");
        assert_eq!(value["layout"]["children"][1]["node"]["id"], "old-pane");
        let Content::Text { document: new_doc } = &panel.panes[0].content else {
            panic!("new text pane")
        };
        let Content::Text { document: old_doc } = &panel.panes[1].content else {
            panic!("old text pane")
        };
        assert_eq!(
            (&new_doc.id, new_doc.revision, new_doc.text.as_str()),
            (&"new-doc".to_owned(), 7, new)
        );
        assert_eq!(
            (&old_doc.id, old_doc.revision, old_doc.text.as_str()),
            (&"old-doc".to_owned(), 3, old)
        );
        assert!(new_doc.read_only && old_doc.read_only);
        assert_eq!(new_doc.presentation.rows, vec![Some(0), Some(1), Some(2)]);
        assert_eq!(old_doc.presentation.rows, vec![Some(0), None, Some(1)]);
        assert_eq!(
            value["panes"][0]["content"]["document"]["presentation"]["gutter"],
            "right"
        );
        assert_eq!(
            value["panes"][1]["content"]["document"]["presentation"]["gutter"],
            "left"
        );
        assert_eq!(
            value["panes"][0]["content"]["document"]["presentation"]["marks"],
            serde_json::json!([{"start":1,"end":2,"kind":"added"}])
        );
        assert!(old_doc.presentation.marks.is_empty());
        assert_eq!(
            new_doc.presentation.scroll_group.as_deref(),
            Some("file-history")
        );
        assert_eq!(
            old_doc.presentation.scroll_group.as_deref(),
            Some("file-history")
        );
        assert!(panel.validated_action("new-pane", "select-change"));
    }

    /// Existing immutable documents stay references while their in-window actions remain live.
    #[test]
    fn retained_source_and_footer_publish_a_valid_small_update() {
        let comparison = nanobug_comparison::compare("before", "after");
        let mut new = ComparisonPane::new(
            "new",
            "Current",
            TextDocument {
                id: "new:version-2".into(),
                revision: 5,
                retain_content: true,
                ..Default::default()
            },
        );
        new.footer = Some(ComparisonFooter {
            id: "new-actions".into(),
            rows: 2,
            bindings: Vec::new(),
            items: vec![MenuItem {
                label: "Select(&S)".into(),
                action: "select".into(),
                argument: serde_json::json!({"change":0}),
                disabled: false,
            }],
        });
        let old = ComparisonPane::new(
            "old",
            "Previous",
            TextDocument {
                id: "old:version-1".into(),
                revision: 1,
                retain_content: true,
                ..Default::default()
            },
        );
        let mut panel = Panel {
            id: "comparison".into(),
            ..Default::default()
        };
        panel.layout = two_way(new, old, &comparison.rows, "compare").append_to(&mut panel.panes);
        panel.validate().unwrap();
        assert!(panel.validated_action("new-actions", "select"));
        assert!(matches!(&panel.layout, Layout::Split { children, .. }
            if matches!(&children[0].node, Layout::PaneWithFooter { id, footer, rows: 2 }
                if id == "new" && footer == "new-actions")));
        for pane in &panel.panes {
            if let Content::Text { document } = &pane.content {
                assert!(document.retain_content && document.text.is_empty());
                assert!(
                    document.presentation.rows.is_empty() && document.presentation.marks.is_empty()
                );
            }
        }
    }

    /// Independent changes merge through a common base while the center retains native edit guards.
    #[test]
    fn three_way_keeps_an_editable_guarded_result_and_aligns_all_sources() {
        let base = "head\nkeep\ntail";
        let ours = "head\nours\nkeep\ntail";
        let theirs = "head\nkeep\ntheirs\ntail";
        let merged = nanobug_comparison::merge(base, ours, theirs);
        assert!(merged.conflicts.is_empty());
        assert_eq!(merged.result, "head\nours\nkeep\ntheirs\ntail");
        let current = ComparisonPane::new(
            "ours",
            "Current",
            TextDocument {
                id: "ours-doc".into(),
                text: ours.into(),
                ..Default::default()
            },
        );
        let result = ComparisonPane::new(
            "result",
            "Result",
            TextDocument {
                id: "result-doc".into(),
                text: merged.result,
                revision: 8,
                expected_revision: Some(12),
                draft: true,
                on_change: Some("result-changed".into()),
                reveal_line: Some(3),
                reveal_revision: 4,
                ..Default::default()
            },
        );
        let incoming = ComparisonPane::new(
            "theirs",
            "Incoming",
            TextDocument {
                id: "theirs-doc".into(),
                text: theirs.into(),
                ..Default::default()
            },
        );
        let view = three_way(current, result, incoming, "merge");
        let panel = Panel {
            id: "merge-panel".into(),
            layout: view.layout,
            panes: view.panes,
            ..Default::default()
        };
        panel.validate().unwrap();
        let docs: Vec<_> = panel
            .panes
            .iter()
            .filter_map(|pane| match &pane.content {
                Content::Text { document } => Some(document),
                _ => None,
            })
            .collect();
        assert_eq!(
            docs[0].presentation.rows,
            vec![Some(0), Some(1), Some(2), None, Some(3)]
        );
        assert_eq!(
            docs[1].presentation.rows,
            vec![Some(0), Some(1), Some(2), Some(3), Some(4)]
        );
        assert_eq!(
            docs[2].presentation.rows,
            vec![Some(0), None, Some(1), Some(2), Some(3)]
        );
        assert!(docs[0].read_only && docs[2].read_only && !docs[1].read_only && docs[1].draft);
        assert_eq!(
            (
                docs[1].revision,
                docs[1].expected_revision,
                docs[1].reveal_line,
                docs[1].reveal_revision
            ),
            (8, Some(12), Some(3), 4)
        );
        assert!(panel.validated_action("result", "result-changed"));
        assert!(
            docs.iter()
                .all(|document| document.presentation.scroll_group.as_deref() == Some("merge"))
        );
        assert!(!docs[1].presentation.marks.is_empty());
    }
}
