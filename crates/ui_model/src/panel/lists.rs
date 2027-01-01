//! Bounded immutable list baselines for compact publications and coalesced host snapshots.

use super::{Content, Panel, Row};
use serde::Serialize;
use std::{
    collections::{BTreeMap, BTreeSet},
    io,
    mem::size_of,
    sync::Arc,
};

/// Keep hidden baselines within the same maximum as one complete native panel.
const CACHE_LIMIT: usize = 16 * 1024 * 1024;

/// Immutable rows belonging to one pane version; cloning a tentative cache shares these allocations.
#[derive(Clone)]
struct Baseline {
    /// Guest's monotonically increasing row version.
    revision: u64,
    /// Complete rows, independent of the visible Session frame and its selection metadata.
    rows: Arc<Vec<Row>>,
    /// Row offsets sorted by identity support binary search without retaining a second OID string.
    ids: Arc<Vec<usize>>,
    /// Referenced icons must remain present when live pane metadata changes.
    svg_keys: Arc<BTreeSet<String>>,
    /// Explorer rows forbid fixed table headings even when their row body is retained.
    plain_header: bool,
    /// Cached owned-allocation estimate avoids per-key full traversal for resource accounting.
    memory: usize,
    /// Encoded array length includes brackets and allows bounded retained expansion without serde.
    wire: usize,
}

impl Baseline {
    /// Retain validated `rows` under `revision`, accounting indexes and serialized size once.
    fn new(revision: u64, rows: Vec<Row>) -> Result<Self, String> {
        let mut ids: Vec<_> = (0..rows.len()).collect();
        ids.sort_unstable_by(|left, right| rows[*left].id.cmp(&rows[*right].id));
        let svg_keys: BTreeSet<_> = rows.iter().filter_map(|row| row.svg_icon.clone()).collect();
        let index_bytes = |set: &BTreeSet<String>| set.iter().map(index_key_bytes).sum::<usize>();
        let memory =
            rows_bytes(&rows) + ids.capacity() * size_of::<usize>() + index_bytes(&svg_keys);
        let wire = wire_size(&rows)?;
        let plain_header = rows.iter().any(|row| {
            row.file.is_some()
                || row.icon.is_some()
                || row.svg_icon.is_some()
                || row.checkbox.is_some()
        });
        Ok(Self {
            revision,
            rows: Arc::new(rows),
            ids: Arc::new(ids),
            svg_keys: Arc::new(svg_keys),
            plain_header,
            memory,
            wire,
        })
    }

    /// Extend this validated baseline by `suffix`, encoding and accounting only newly supplied rows.
    fn appended(&self, revision: u64, suffix: Vec<Row>) -> Result<Self, String> {
        if self.rows.len().saturating_add(suffix.len()) > 100_000 {
            return Err("Native list append exceeds the row bound".into());
        }
        let mut incoming: Vec<_> = (0..suffix.len()).collect();
        incoming.sort_unstable_by(|left, right| suffix[*left].id.cmp(&suffix[*right].id));
        if incoming
            .windows(2)
            .any(|pair| suffix[pair[0]].id == suffix[pair[1]].id)
            || suffix.iter().any(|row| self.contains_id(&row.id))
        {
            return Err("Native list append repeats a row identity".into());
        }
        let mut svg_keys = self.svg_keys.as_ref().clone();
        for row in &suffix {
            if let Some(key) = &row.svg_icon
                && !svg_keys.contains(key)
            {
                let key = key.clone();
                svg_keys.insert(key);
            }
        }
        let wire = self.wire + wire_size(&suffix)? - 2
            + usize::from(!self.rows.is_empty() && !suffix.is_empty());
        let plain_header = self.plain_header
            || suffix.iter().any(|row| {
                row.file.is_some()
                    || row.icon.is_some()
                    || row.svg_icon.is_some()
                    || row.checkbox.is_some()
            });
        let mut rows = self.rows.as_ref().clone();
        // Fixed-size pages must not double retained row capacity near the memory ceiling.
        rows.reserve_exact(suffix.len());
        rows.extend(suffix);
        let mut ids = Vec::with_capacity(rows.len());
        let (mut old, mut new) = (0, 0);
        while old < self.ids.len() && new < incoming.len() {
            let added = self.rows.len() + incoming[new];
            if rows[self.ids[old]].id < rows[added].id {
                ids.push(self.ids[old]);
                old += 1;
            } else {
                ids.push(added);
                new += 1;
            }
        }
        ids.extend_from_slice(&self.ids[old..]);
        ids.extend(incoming[new..].iter().map(|index| self.rows.len() + index));
        // Cloning owned strings/vectors can shrink capacity. Account the actual new allocations
        // instead of carrying earlier unused capacity into every subsequent append's estimate.
        let memory = rows_bytes(&rows)
            + ids.capacity() * size_of::<usize>()
            + svg_keys.iter().map(index_key_bytes).sum::<usize>();
        Ok(Self {
            revision,
            rows: Arc::new(rows),
            ids: Arc::new(ids),
            svg_keys: Arc::new(svg_keys),
            plain_header,
            memory,
            wire,
        })
    }

    /// Search an immutable row identity without allocating a duplicate key or scanning row data.
    fn contains_id(&self, id: &str) -> bool {
        self.ids
            .binary_search_by(|index| self.rows[*index].id.as_str().cmp(id))
            .is_ok()
    }

    /// Recheck live selection and icon/header context without revalidating immutable row geometry.
    fn validate_context(
        &self,
        selected: Option<&str>,
        header_empty: bool,
        icons: &BTreeMap<String, String>,
    ) -> Result<(), String> {
        if selected.is_some_and(|id| !self.contains_id(id)) {
            return Err("Native list selection is not a row".into());
        }
        if self.plain_header && !header_empty {
            return Err("Native file rows cannot use fixed headers".into());
        }
        if self.svg_keys.iter().any(|key| !icons.contains_key(key)) {
            return Err("Native list retains an undeclared SVG icon".into());
        }
        Ok(())
    }
}

/// Include the owned key and a conservative share of B-tree node storage in the retained budget.
fn index_key_bytes(key: &String) -> usize {
    size_of::<String>() + 6 * size_of::<usize>() + key.capacity()
}

/// Expanded summary/footer rows have cross-pane length and edge invariants beyond normal lists.
fn is_expanded_boundary(layout: &super::Layout, id: &str) -> bool {
    use super::Layout;
    match layout {
        Layout::ExpandedRow { row, next, child } => {
            row == id || next.as_deref() == Some(id) || is_expanded_boundary(child, id)
        }
        Layout::Frame { child, .. } => is_expanded_boundary(child, id),
        Layout::Split { children, .. } => children
            .iter()
            .any(|item| is_expanded_boundary(&item.node, id)),
        _ => false,
    }
}

/// Resolve list references before publishing a complete native panel; callers own instance scoping.
/// Hidden pane baselines survive until closure, replacement, `clear`, or a different panel identity.
#[derive(Clone, Default)]
pub struct ListSnapshotCache {
    /// Panel identity shared by all retained panes.
    panel: String,
    /// Latest immutable row version for every declared list, including temporarily hidden panes.
    panes: BTreeMap<String, Baseline>,
}

impl ListSnapshotCache {
    /// Release every baseline when its plugin instance closes or changes generation.
    pub fn clear(&mut self) {
        self.panel.clear();
        self.panes.clear();
    }

    /// Return retained model bytes, including row and graph vector capacity, for host accounting.
    pub fn memory_bytes(&self) -> usize {
        size_of::<Self>()
            + self.panel.capacity()
            + self
                .panes
                .iter()
                .map(|(id, baseline)| {
                    size_of::<(String, Baseline)>()
                        + id.capacity()
                        + size_of::<Vec<Row>>()
                        + size_of::<usize>() * 2
                        + baseline.memory
                })
                .sum::<usize>()
    }

    /// Replace references in `panel` with complete rows, preserving current headers/actions/selection.
    /// Success clears `retain_rows`/`append_from`; failure changes neither the panel nor this cache.
    /// Row versions may increase, but the same version must always identify exactly the same rows.
    /// This is a one-way guest-packet boundary: consume each raw publication once, then render/store
    /// the returned self-contained frame without feeding it back as a new guest baseline.
    pub fn resolve(&mut self, panel: &mut Panel) -> Result<(), String> {
        panel.validate()?;
        // Raw publications validate metadata and new rows. Reusing a checked baseline only adds
        // its cached encoded length; immutable rows need not be serialized again on every key.
        let mut expanded_wire = wire_size(panel)?;
        let mut staged = if self.panel == panel.id {
            self.clone()
        } else {
            Self {
                panel: panel.id.clone(),
                panes: BTreeMap::new(),
            }
        };
        let mut resolved = panel.clone();
        let mut projected = Vec::new();
        let mut validate_expanded = false;
        for pane in &mut resolved.panes {
            let Some(snapshot) = resolved.list_snapshots.get_mut(&pane.id) else {
                // A visible pane without an immutable version opts out; absent panes stay cached.
                staged.panes.remove(&pane.id);
                continue;
            };
            let Content::List {
                rows,
                selected,
                header,
                ..
            } = &mut pane.content
            else {
                return Err("Native list snapshot refers to a non-list pane".into());
            };
            if snapshot.retain_rows {
                let previous = staged
                    .panes
                    .get(&pane.id)
                    .filter(|previous| previous.revision == snapshot.revision)
                    .ok_or_else(|| {
                        "Native list row reference is stale; reopen the panel or reload the plugin"
                            .to_owned()
                    })?;
                previous.validate_context(
                    selected.as_deref(),
                    header.is_empty(),
                    &resolved.svg_icons,
                )?;
                expanded_wire = expanded_wire.saturating_add(previous.wire + 64);
                *rows = previous.rows.clone().into();
                snapshot.retain_rows = false;
            } else if let Some(base) = snapshot.append_from.take() {
                let previous = staged
                    .panes
                    .get(&pane.id)
                    .filter(|previous| previous.revision == base)
                    .ok_or_else(|| {
                        "Native list append baseline is stale; reload the list".to_owned()
                    })?;
                expanded_wire = expanded_wire.saturating_add(previous.wire + 64);
                let baseline =
                    previous.appended(snapshot.revision, std::mem::take(rows).into_inner())?;
                baseline.validate_context(
                    selected.as_deref(),
                    header.is_empty(),
                    &resolved.svg_icons,
                )?;
                validate_expanded |=
                    baseline.plain_header || is_expanded_boundary(&resolved.layout, &pane.id);
                *rows = baseline.rows.clone().into();
                staged.panes.insert(pane.id.clone(), baseline);
            } else if let Some(previous) = staged.panes.get(&pane.id)
                && snapshot.revision <= previous.revision
            {
                if snapshot.revision != previous.revision || !rows.iter().eq(previous.rows.iter()) {
                    return Err("Native list row revision was reused for different content or moved backwards".into());
                }
            } else {
                staged.panes.insert(
                    pane.id.clone(),
                    Baseline::new(snapshot.revision, rows.to_vec())?,
                );
            }
            if !snapshot.row_states.is_empty() {
                for (index, state) in &snapshot.row_states {
                    let row = rows
                        .get_mut(*index)
                        .ok_or("Native row state does not identify a baseline row")?;
                    row.current = state.current;
                    if let Some(checkbox) = state.checkbox {
                        if row.checkbox.is_none() {
                            return Err("Native checkbox state requires a baseline checkbox".into());
                        }
                        row.checkbox = Some(checkbox);
                    }
                    if let Some(decoration) = &state.decoration {
                        let file = row
                            .file
                            .as_mut()
                            .ok_or("Native row decorations require a file row")?;
                        if decoration.len() > 256 {
                            return Err(
                                "Native file annotations need at most 256 bytes without controls"
                                    .into(),
                            );
                        }
                        file.decoration.clone_from(decoration);
                    }
                }
            }
            if !snapshot.collapsed.is_empty() {
                project_tree(rows, &snapshot.collapsed)?;
                validate_expanded = true;
            }
            if !snapshot.collapsed.is_empty() || !snapshot.row_states.is_empty() {
                projected.push(pane.id.clone());
                // Checkbox/decoration overrides cannot change validated row geometry or identities.
                // Raw override bytes plus cached baseline bytes bound their expanded wire size.
                validate_expanded |= is_expanded_boundary(&resolved.layout, &pane.id);
            }
        }
        // Projected states/subsets must not claim the immutable identity of their source rows.
        for id in projected {
            resolved.list_snapshots.remove(&id);
        }
        if staged.panes.len() > 64 || staged.memory_bytes() > CACHE_LIMIT {
            return Err("Native list snapshot cache exceeds 64 panes or 16 MiB".into());
        }
        // Selection and total payload validation must happen after all referenced rows are restored.
        if validate_expanded {
            resolved.validate()?;
            wire_size(&resolved)?;
        } else if expanded_wire > CACHE_LIMIT {
            return Err("Expanded native panel exceeds 16 MiB".into());
        }
        if resolved.closed {
            staged.clear();
        }
        *panel = resolved;
        *self = staged;
        Ok(())
    }
}

/// Apply directory folds to a full preorder tree; invalid IDs and hidden selections remain errors.
pub(super) fn project_tree(rows: &mut super::Rows, collapsed: &[String]) -> Result<(), String> {
    if collapsed.is_empty() {
        return Ok(());
    }
    super::validate_file_rows(rows, &[])?;
    let folders: BTreeSet<_> = rows
        .iter()
        .filter(|row| row.expanded.is_some())
        .map(|row| row.id.as_str())
        .collect();
    if collapsed.iter().any(|id| !folders.contains(id.as_str())) {
        return Err("Native tree fold does not identify a directory in its row baseline".into());
    }
    let collapsed: BTreeSet<_> = collapsed.iter().map(String::as_str).collect();
    let mut hidden_depth = None;
    rows.retain_mut(|row| {
        if hidden_depth.is_some_and(|depth| row.depth > depth) {
            return false;
        }
        hidden_depth = None;
        if collapsed.contains(row.id.as_str()) {
            row.expanded = Some(false);
            hidden_depth = Some(row.depth);
        }
        true
    });
    Ok(())
}

/// Account the complete owned allocations behind `rows`, including topology and independent columns.
fn rows_bytes(rows: &Vec<Row>) -> usize {
    rows.capacity() * size_of::<Row>()
        + rows
            .iter()
            .map(|row| {
                row.id.capacity()
                    + row.text.capacity()
                    + row.svg_icon.as_ref().map_or(0, String::capacity)
                    + row.columns.capacity() * size_of::<super::ListColumn>()
                    + row.dimmed_columns.capacity() * size_of::<usize>()
                    + row
                        .columns
                        .iter()
                        .map(|column| column.text.capacity())
                        .sum::<usize>()
                    + row
                        .file
                        .as_ref()
                        .map_or(0, |file| file.path.capacity() + file.decoration.capacity())
                    + row.graph.as_ref().map_or(0, |graph| {
                        (graph.incoming.capacity()
                            + graph.outgoing.capacity()
                            + graph.cuts.capacity())
                            * size_of::<super::GraphEdge>()
                    })
            })
            .sum::<usize>()
}

/// Validate the expanded wire size without creating another encoded copy of the whole panel.
fn wire_size(value: &impl Serialize) -> Result<usize, String> {
    struct Limited(usize);
    impl io::Write for Limited {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            self.0 = self.0.saturating_add(bytes.len());
            if self.0 > CACHE_LIMIT {
                return Err(io::Error::other("Expanded native panel exceeds 16 MiB"));
            }
            Ok(bytes.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    let mut writer = Limited(0);
    serde_json::to_writer(&mut writer, value).map_err(|error| error.to_string())?;
    Ok(writer.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::panel::{Layout, ListSnapshot, Pane};

    /// One compact suffix preserves the previous selection until the caller explicitly moves it.
    fn append(base: u64, revision: u64, id: &str) -> Panel {
        let mut value = panel(revision, false);
        value.list_snapshots.get_mut("history").unwrap().append_from = Some(base);
        let Content::List { rows, .. } = &mut value.panes[0].content else {
            panic!()
        };
        rows[0].id = id.into();
        value
    }

    /// Stale/replayed bases, conflicting IDs and bad selections must not mutate either argument.
    #[test]
    fn appended_rows_validate_base_ids_selection_and_publish_complete_frames_atomically() {
        let mut cache = ListSnapshotCache::default();
        cache.resolve(&mut panel(1, false)).unwrap();
        for mut invalid in [
            append(0, 2, "two"),
            append(1, 1, "two"),
            append(1, 2, "one"),
        ] {
            let original = serde_json::to_value(&invalid).unwrap();
            assert!(cache.resolve(&mut invalid).is_err());
            assert_eq!(serde_json::to_value(&invalid).unwrap(), original);
        }
        let mut invalid = append(1, 2, "two");
        invalid
            .list_snapshots
            .get_mut("history")
            .unwrap()
            .retain_rows = true;
        assert!(cache.resolve(&mut invalid).is_err());
        let mut invalid = append(1, 2, "two");
        let Content::List { selected, .. } = &mut invalid.panes[0].content else {
            panic!()
        };
        *selected = Some("missing".into());
        assert!(cache.resolve(&mut invalid).is_err());
        let mut added = append(1, 2, "two");
        cache.resolve(&mut added).unwrap();
        added.validate().unwrap();
        let Content::List { rows, selected, .. } = &added.panes[0].content else {
            panic!()
        };
        assert_eq!(
            rows.iter().map(|row| row.id.as_str()).collect::<Vec<_>>(),
            ["one", "two"]
        );
        assert_eq!(selected.as_deref(), Some("one"));
        assert!(added.list_snapshots["history"].append_from.is_none());
        assert!(cache.resolve(&mut append(1, 3, "three")).is_err());
        let mut retained = panel(2, true);
        cache.resolve(&mut retained).unwrap();
        let Content::List { rows, .. } = &retained.panes[0].content else {
            panic!()
        };
        assert_eq!(rows.len(), 2);
    }

    /// Incremental byte accounting includes escaped text and the separator between nonempty arrays.
    #[test]
    fn append_size_accounting_matches_encoded_arrays() {
        for (left, right) in [(0, 0), (0, 2), (2, 0), (2, 3)] {
            let make = |start: usize, count: usize| {
                (start..start + count)
                    .map(|index| Row {
                        id: index.to_string(),
                        text: "\"quoted\"\\path\n中文".into(),
                        ..Default::default()
                    })
                    .collect::<Vec<_>>()
            };
            let base = Baseline::new(1, make(0, left)).unwrap();
            let appended = base.appended(2, make(left, right)).unwrap();
            assert_eq!(appended.wire, wire_size(appended.rows.as_ref()).unwrap());
            assert!(appended.memory >= rows_bytes(appended.rows.as_ref()));
        }
    }

    /// Hash order is unrelated to history order; merged indexes must keep every physical offset intact.
    #[test]
    fn row_identity_indexes_merge_unsorted_pages_and_reject_duplicates() {
        let rows = |ids: &[&str]| {
            ids.iter()
                .map(|id| Row {
                    id: (*id).into(),
                    ..Default::default()
                })
                .collect()
        };
        let base = Baseline::new(1, rows(&["z", "b", "m"])).unwrap();
        let extended = base.appended(2, rows(&["a", "zz", "c"])).unwrap();
        assert_eq!(
            extended
                .rows
                .iter()
                .map(|row| row.id.as_str())
                .collect::<Vec<_>>(),
            ["z", "b", "m", "a", "zz", "c"]
        );
        assert_eq!(
            extended
                .ids
                .iter()
                .map(|index| extended.rows[*index].id.as_str())
                .collect::<Vec<_>>(),
            ["a", "b", "c", "m", "z", "zz"]
        );
        for id in ["z", "b", "m", "a", "zz", "c"] {
            assert!(extended.contains_id(id));
        }
        assert!(!extended.contains_id("missing"));
        assert!(extended.appended(3, rows(&["m"])).is_err());
        assert!(extended.appended(3, rows(&["x", "x"])).is_err());
    }

    /// Append accounting follows clone-shrunk allocations instead of accumulating historical slack.
    #[test]
    fn appended_memory_counts_actual_row_and_index_capacities() {
        let mut id = String::with_capacity(4096);
        id.push_str("one");
        let mut text = String::with_capacity(8192);
        text.push_str("text");
        let base = Baseline::new(
            1,
            vec![Row {
                id,
                text,
                ..Default::default()
            }],
        )
        .unwrap();
        let extended = base
            .appended(
                2,
                vec![Row {
                    id: "two".into(),
                    ..Default::default()
                }],
            )
            .unwrap();
        assert!(extended.memory < base.memory);
        assert_eq!(extended.rows.capacity(), 2);
        assert_eq!(extended.ids.capacity(), 2);
        assert_eq!(
            extended.memory,
            rows_bytes(extended.rows.as_ref()) + extended.ids.capacity() * size_of::<usize>()
        );
    }

    /// A valid single-row suffix cannot turn an expanded summary into a two-row boundary.
    #[test]
    fn append_revalidates_expanded_layout_boundaries() {
        let mut initial = panel(1, false);
        initial.panes.push(Pane {
            id: "detail".into(),
            title: String::new(),
            bindings: vec![],
            on_focus: None,
            content: Content::Label {
                text: String::new(),
            },
        });
        initial.layout = Layout::ExpandedRow {
            row: "history".into(),
            next: None,
            child: Box::new(Layout::Pane {
                id: "detail".into(),
            }),
        };
        let mut cache = ListSnapshotCache::default();
        cache.resolve(&mut initial).unwrap();
        let mut addition = append(1, 2, "two");
        addition.layout = initial.layout.clone();
        addition.panes.push(initial.panes[1].clone());
        addition.validate().unwrap();
        assert!(cache.resolve(&mut addition).is_err());
        cache.resolve(&mut panel(1, true)).unwrap();
    }

    /// Changed pane metadata cannot bypass restrictions attached to already validated tree rows.
    #[test]
    fn retained_tree_rows_reject_new_headers_without_rescanning_the_baseline() {
        let mut cache = ListSnapshotCache::default();
        let mut initial = tree(false, &[]);
        let Content::List { rows, .. } = &mut initial.panes[0].content else {
            panic!()
        };
        rows[0].icon = Some(super::super::HostIcon::Folder);
        cache.resolve(&mut initial).unwrap();
        let mut changed = tree(true, &[]);
        let Content::List { header, .. } = &mut changed.panes[0].content else {
            panic!()
        };
        header.push(super::super::ListColumn {
            text: "Invalid tree heading".into(),
            weight: 1,
        });
        assert!(cache.resolve(&mut changed).is_err());
        cache.resolve(&mut tree(true, &[])).unwrap();
    }

    /// Removing an icon declaration must invalidate retained rows that still reference that icon.
    #[test]
    fn retained_rows_revalidate_icon_context_after_metadata_changes() {
        let mut initial = panel(1, false);
        initial.svg_icons.insert(
            "tag".into(),
            r#"<svg xmlns="http://www.w3.org/2000/svg"><path d="M0 0L8 8"/></svg>"#.into(),
        );
        let Content::List { rows, .. } = &mut initial.panes[0].content else {
            panic!()
        };
        rows[0].svg_icon = Some("tag".into());
        let mut cache = ListSnapshotCache::default();
        cache.resolve(&mut initial).unwrap();
        let mut missing = panel(1, true);
        assert!(cache.resolve(&mut missing).is_err());
        missing.svg_icons = initial.svg_icons;
        cache.resolve(&mut missing).unwrap();
        missing.validate().unwrap();
    }

    /// Retained large lists reuse validation indexes and encoded-size accounting on every key.
    #[test]
    fn ten_thousand_retained_rows_keep_selection_checks_and_report_materialization_cost() {
        let mut initial = panel(1, false);
        let Content::List { rows, selected, .. } = &mut initial.panes[0].content else {
            panic!()
        };
        *rows = (0..10_000)
            .map(|index| Row {
                id: index.to_string(),
                columns: vec![super::super::ListColumn {
                    text: format!("Commit {index}"),
                    weight: 5,
                }],
                ..Default::default()
            })
            .collect();
        *selected = Some("9999".into());
        let mut cache = ListSnapshotCache::default();
        cache.resolve(&mut initial).unwrap();
        let started = std::time::Instant::now();
        for index in 9_900..10_000 {
            let mut retained = panel(1, true);
            let Content::List { selected, .. } = &mut retained.panes[0].content else {
                panic!()
            };
            *selected = Some(index.to_string());
            cache.resolve(&mut retained).unwrap();
            let Content::List { rows, selected, .. } = &retained.panes[0].content else {
                panic!()
            };
            assert_eq!(rows.len(), 10_000);
            assert_eq!(selected.as_deref(), Some(index.to_string().as_str()));
        }
        eprintln!(
            "10,000 retained rows, 100 host resolutions: {:?}",
            started.elapsed()
        );
    }

    /// A realistic five-column merge history must fit the existing cache without copying OID keys.
    #[test]
    fn large_topology_history_keeps_ids_in_compact_row_index() {
        use super::super::{GraphEdge, GraphRow, ListColumn};
        let mut initial = panel(1, false);
        let Content::List { rows, selected, .. } = &mut initial.panes[0].content else {
            panic!()
        };
        *rows = (0..16_534)
            .map(|index| Row {
                id: format!("{index:040x}"),
                columns: [
                    "12345678".into(),
                    "s".repeat(180),
                    "t".repeat(60),
                    "a".repeat(32),
                    "2026-12-03 12:00:00".into(),
                ]
                .into_iter()
                .map(|text| ListColumn { text, weight: 1 })
                .collect(),
                graph: Some(GraphRow {
                    cuts: vec![],
                    reserved_lanes: 0,
                    omitted: false,
                    shallow: false,
                    lanes: 4,
                    node: 0,
                    color: 0,
                    incoming: (0..4)
                        .map(|lane| GraphEdge {
                            from: lane,
                            to: lane,
                            color: lane as u8,
                        })
                        .collect(),
                    outgoing: (0..4)
                        .map(|lane| GraphEdge {
                            from: lane,
                            to: lane,
                            color: lane as u8,
                        })
                        .collect(),
                }),
                ..Default::default()
            })
            .collect();
        *selected = Some(format!("{:040x}", 16_533));
        let mut cache = ListSnapshotCache::default();
        cache.resolve(&mut initial).unwrap();
        eprintln!(
            "16,534 five-column merge rows: cached={}B",
            cache.memory_bytes()
        );
        assert!(cache.memory_bytes() <= CACHE_LIMIT);
        let mut retained = panel(1, true);
        let Content::List { selected, .. } = &mut retained.panes[0].content else {
            panic!()
        };
        *selected = Some(format!("{:040x}", 16_533));
        cache.resolve(&mut retained).unwrap();
    }

    /// A complete preorder tree has both nested descendants and an unrelated root sibling.
    fn tree(retained: bool, collapsed: &[&str]) -> Panel {
        let mut value = panel(1, retained);
        value.list_snapshots.get_mut("history").unwrap().collapsed =
            collapsed.iter().map(|id| (*id).into()).collect();
        let Content::List { rows, selected, .. } = &mut value.panes[0].content else {
            panic!()
        };
        *selected = Some("folder".into());
        if !retained {
            *rows = vec![
                Row {
                    id: "folder".into(),
                    expanded: Some(true),
                    ..Default::default()
                },
                Row {
                    id: "nested".into(),
                    depth: 1,
                    expanded: Some(true),
                    ..Default::default()
                },
                Row {
                    id: "leaf".into(),
                    depth: 2,
                    ..Default::default()
                },
                Row {
                    id: "sibling".into(),
                    ..Default::default()
                },
            ]
            .into();
        }
        value
    }

    /// Folds reuse a full baseline and publish a self-contained subset without corrupting expansion.
    #[test]
    fn tree_projection_retains_full_baseline_and_nested_folds() {
        let mut cache = ListSnapshotCache::default();
        cache.resolve(&mut tree(false, &[])).unwrap();
        let mut folded = tree(true, &["folder", "nested"]);
        cache.resolve(&mut folded).unwrap();
        let Content::List { rows, .. } = &folded.panes[0].content else {
            panic!()
        };
        assert_eq!(
            rows.iter().map(|row| row.id.as_str()).collect::<Vec<_>>(),
            ["folder", "sibling"]
        );
        assert_eq!(rows[0].expanded, Some(false));
        assert!(!folded.list_snapshots.contains_key("history"));
        let wire = serde_json::to_vec(&folded).unwrap();
        serde_json::from_slice::<Panel>(&wire)
            .unwrap()
            .validate()
            .unwrap();
        let mut independent = ListSnapshotCache::default();
        independent.resolve(&mut folded).unwrap();
        assert!(
            independent.resolve(&mut tree(true, &[])).is_err(),
            "rendered subset must never seed a full-tree baseline"
        );
        let mut nested = tree(true, &["nested"]);
        cache.resolve(&mut nested).unwrap();
        let Content::List { rows, .. } = &nested.panes[0].content else {
            panic!()
        };
        assert_eq!(rows.len(), 3);
        let mut expanded = tree(true, &[]);
        cache.resolve(&mut expanded).unwrap();
        let Content::List { rows, .. } = &expanded.panes[0].content else {
            panic!()
        };
        assert_eq!(rows.len(), 4);
        assert_eq!(rows[1].expanded, Some(true));
    }

    /// Invalid fold targets and now-hidden selections fail atomically against the complete baseline.
    #[test]
    fn tree_projection_rejects_invalid_ids_selection_and_preorder() {
        let mut cache = ListSnapshotCache::default();
        cache.resolve(&mut tree(false, &[])).unwrap();
        for ids in [vec!["missing"], vec!["leaf"], vec!["folder", "folder"]] {
            assert!(cache.resolve(&mut tree(true, &ids)).is_err());
        }
        let mut hidden = tree(true, &["folder"]);
        let Content::List { selected, .. } = &mut hidden.panes[0].content else {
            panic!()
        };
        *selected = Some("leaf".into());
        assert!(cache.resolve(&mut hidden).is_err());
        assert!(
            hidden.list_snapshots["history"].retain_rows,
            "failed publication stays untouched"
        );
        let mut expanded = tree(true, &[]);
        cache.resolve(&mut expanded).unwrap();
        let mut invalid = tree(false, &["folder"]);
        let Content::List { rows, .. } = &mut invalid.panes[0].content else {
            panic!()
        };
        rows[0].depth = 1;
        assert!(ListSnapshotCache::default().resolve(&mut invalid).is_err());
    }

    /// Older declarations remain wire-compatible; only the new contract permits projected guests.
    #[test]
    fn tree_projection_contract_preserves_previous_guest_compatibility() {
        use crate::panel::{
            CONTRACT, SVG_ICONS_CONTRACT, accepts_contract, supports_large_documents,
        };
        assert!(accepts_contract(CONTRACT, SVG_ICONS_CONTRACT));
        assert!(!accepts_contract(SVG_ICONS_CONTRACT, CONTRACT));
        assert!(supports_large_documents(SVG_ICONS_CONTRACT));
        let old: ListSnapshot =
            serde_json::from_str(r#"{"revision":1,"retain_rows":true}"#).unwrap();
        assert!(old.collapsed.is_empty());
        assert!(!serde_json::to_string(&old).unwrap().contains("collapsed"));
    }

    /// Create one immutable baseline or compact reference with ordinary live selection metadata.
    fn panel(revision: u64, retained: bool) -> Panel {
        Panel {
            id: "test".into(),
            layout: Layout::Pane {
                id: "history".into(),
            },
            list_snapshots: BTreeMap::from([(
                "history".into(),
                ListSnapshot {
                    revision,
                    retain_rows: retained,
                    ..Default::default()
                },
            )]),
            panes: vec![Pane {
                id: "history".into(),
                title: String::new(),
                bindings: vec![],
                on_focus: None,
                content: Content::List {
                    rows: if retained {
                        vec![].into()
                    } else {
                        vec![Row {
                            id: "one".into(),
                            text: "message".into(),
                            ..Default::default()
                        }]
                        .into()
                    },
                    header: vec![],
                    selected: Some("one".into()),
                    on_select: Some("select".into()),
                    on_activate: None,
                    on_reach_end: None,
                },
            }],
            ..Default::default()
        }
    }

    #[test]
    fn retained_rows_survive_hidden_panes_and_publish_self_contained_frames() {
        let mut cache = ListSnapshotCache::default();
        cache.resolve(&mut panel(1, false)).unwrap();
        let bytes = cache.memory_bytes();
        let mut hidden = panel(1, false);
        hidden.panes[0].id = "details".into();
        hidden.layout = Layout::Pane {
            id: "details".into(),
        };
        hidden.list_snapshots.clear();
        cache.resolve(&mut hidden).unwrap();
        assert_eq!(cache.memory_bytes(), bytes);
        let mut reference = panel(1, true);
        cache.resolve(&mut reference).unwrap();
        let Content::List { rows, selected, .. } = &reference.panes[0].content else {
            panic!()
        };
        assert_eq!(rows[0].text, "message");
        assert_eq!(selected.as_deref(), Some("one"));
        assert!(!reference.list_snapshots["history"].retain_rows);
        reference.validate().unwrap();
    }

    #[test]
    fn stale_revisions_missing_baselines_and_changed_equal_versions_are_atomic() {
        let mut cache = ListSnapshotCache::default();
        assert!(cache.resolve(&mut panel(1, true)).is_err());
        cache.resolve(&mut panel(2, false)).unwrap();
        assert!(cache.resolve(&mut panel(1, false)).is_err());
        assert!(cache.resolve(&mut panel(1, true)).is_err());
        let mut modified = panel(2, false);
        let Content::List { rows, .. } = &mut modified.panes[0].content else {
            panic!()
        };
        rows[0].text = "changed".into();
        assert!(cache.resolve(&mut modified).is_err());
        let mut reference = panel(2, true);
        cache.resolve(&mut reference).unwrap();
        let Content::List { rows, .. } = &reference.panes[0].content else {
            panic!()
        };
        assert_eq!(rows[0].text, "message");
        let mut wrong_panel = panel(2, true);
        wrong_panel.id = "different".into();
        assert!(cache.resolve(&mut wrong_panel).is_err());
        let mut bad_selection = panel(2, true);
        let Content::List { selected, .. } = &mut bad_selection.panes[0].content else {
            panic!()
        };
        *selected = Some("missing".into());
        bad_selection.validate().unwrap();
        assert!(cache.resolve(&mut bad_selection).is_err());
        assert!(bad_selection.list_snapshots["history"].retain_rows);
        let mut closing = panel(2, true);
        closing.closed = true;
        cache.resolve(&mut closing).unwrap();
        assert!(cache.resolve(&mut panel(2, true)).is_err());
    }

    /// Clearing a live mark restores immutable state; malformed updates leave the cache intact.
    #[test]
    fn compact_row_states_project_and_clear_without_replacing_baselines() {
        let mut cache = ListSnapshotCache::default();
        let mut base = panel(1, false);
        let Content::List { rows, .. } = &mut base.panes[0].content else {
            panic!()
        };
        rows[0].file = Some(super::super::FileRow {
            path: "file.rs".into(),
            decoration: "M".into(),
        });
        rows[0].checkbox = Some(super::super::CheckState::Unchecked);
        cache.resolve(&mut base).unwrap();
        let memory = cache.memory_bytes();
        let mut marked = panel(1, true);
        marked
            .list_snapshots
            .get_mut("history")
            .unwrap()
            .row_states
            .insert(
                0,
                super::super::ListRowState {
                    current: true,
                    decoration: Some("M [2处]".into()),
                    checkbox: Some(super::super::CheckState::Mixed),
                },
            );
        let raw: Panel = serde_json::from_value(serde_json::to_value(&marked).unwrap()).unwrap();
        let encoded = serde_json::to_string(&raw).unwrap();
        marked = serde_json::from_str(&encoded).unwrap();
        cache.resolve(&mut marked).unwrap();
        assert!(!marked.list_snapshots.contains_key("history"));
        let Content::List { rows, .. } = &marked.panes[0].content else {
            panic!()
        };
        assert!(rows[0].current);
        assert_eq!(rows[0].checkbox, Some(super::super::CheckState::Mixed));
        assert_eq!(rows[0].file.as_ref().unwrap().decoration, "M [2处]");
        assert_eq!(cache.memory_bytes(), memory);
        let mut invalid = raw;
        invalid
            .list_snapshots
            .get_mut("history")
            .unwrap()
            .row_states
            .insert(999, Default::default());
        let before = serde_json::to_value(&invalid).unwrap();
        assert!(cache.resolve(&mut invalid).is_err());
        assert_eq!(serde_json::to_value(&invalid).unwrap(), before);
        let mut oversized = panel(1, true);
        oversized
            .list_snapshots
            .get_mut("history")
            .unwrap()
            .row_states
            .insert(
                0,
                super::super::ListRowState {
                    decoration: Some("x".repeat(257)),
                    ..Default::default()
                },
            );
        assert!(
            cache.resolve(&mut oversized).is_err(),
            "compact updates retain file annotation limits"
        );
        let mut cleared = panel(1, true);
        cache.resolve(&mut cleared).unwrap();
        let Content::List { rows, .. } = &cleared.panes[0].content else {
            panic!()
        };
        assert!(!rows[0].current);
        assert_eq!(rows[0].checkbox, Some(super::super::CheckState::Unchecked));
        assert_eq!(rows[0].file.as_ref().unwrap().decoration, "M");
        assert!(super::super::accepts_contract(
            super::super::CONTRACT,
            super::super::PLACEHOLDER_CONTRACT
        ));
        assert!(!super::super::accepts_contract(
            super::super::PLACEHOLDER_CONTRACT,
            super::super::CONTRACT
        ));
        assert!(super::super::accepts_contract(
            super::super::CONTRACT,
            super::super::ROW_STATES_CONTRACT
        ));
        assert!(!super::super::accepts_contract(
            super::super::ROW_STATES_CONTRACT,
            super::super::CONTRACT
        ));
    }

    #[test]
    fn restored_rows_recheck_total_panel_and_cache_budgets() {
        let mut cache = ListSnapshotCache::default();
        let mut first = panel(1, false);
        let Content::List { rows, .. } = &mut first.panes[0].content else {
            panic!()
        };
        rows[0].text = "x".repeat(9 * 1024 * 1024);
        cache.resolve(&mut first).unwrap();
        let retained_bytes = cache.memory_bytes();
        let mut excess = panel(1, true);
        excess.panes.push(Pane {
            id: "other".into(),
            title: String::new(),
            bindings: vec![],
            on_focus: None,
            content: Content::Label {
                text: "x".repeat(8 * 1024 * 1024),
            },
        });
        // Include both panes in the layout so the expansion, rather than layout validity, is tested.
        excess.layout = Layout::Split {
            axis: super::super::Axis::Horizontal,
            children: vec![
                super::super::LayoutItem {
                    size: super::super::Size::Flex(1),
                    node: Layout::Pane {
                        id: "history".into(),
                    },
                },
                super::super::LayoutItem {
                    size: super::super::Size::Flex(1),
                    node: Layout::Pane { id: "other".into() },
                },
            ],
        };
        excess.validate().unwrap();
        assert!(cache.resolve(&mut excess).is_err());
        assert_eq!(cache.memory_bytes(), retained_bytes);
        let mut another = first;
        another.panes[0].id = "another".into();
        another.layout = Layout::Pane {
            id: "another".into(),
        };
        let snapshot = another.list_snapshots.remove("history").unwrap();
        another.list_snapshots.insert("another".into(), snapshot);
        another.validate().unwrap();
        assert!(
            cache
                .resolve(&mut another)
                .unwrap_err()
                .contains("snapshot cache")
        );
        assert_eq!(
            cache.memory_bytes(),
            retained_bytes,
            "failed hidden-cache growth must be atomic"
        );
    }
}
