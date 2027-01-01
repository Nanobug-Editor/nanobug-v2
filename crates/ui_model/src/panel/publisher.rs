//! Native component declaration adapter over the same acknowledged transaction publisher.
use super::retained_rows::{RetainedRows, RetiredRows};
use super::{Content, ListRowState, Panel};
use crate::*;
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    sync::Arc,
};

#[derive(Clone)]
struct Declaration {
    root: NodeSpec,
    resources: BTreeMap<ResourceRef, ResourceContent>,
    rows: BTreeMap<ResourceRef, RetainedRows>,
}

/// Keeps one in-flight transaction and one coalesced desired view. Business actions never enter
/// this queue: only their resulting presentation is coalesced. Legacy output is not a fallback.
pub struct PanelPublisher {
    publisher: UiPublisher,
    surface: SurfaceHandle,
    next_resource: u64,
    desired: Option<Declaration>,
    accepted: Option<Declaration>,
    pending: Option<(u64, Declaration)>,
    pending_guards: Vec<ViewGuard>,
    rows: BTreeMap<String, (u64, ResourceRef, RetainedRows)>,
    documents: BTreeMap<String, (ResourceRef, super::Shared<super::TextDocument>)>,
    guards: Vec<ViewGuard>,
    retired: RetiredRows,
    busy: bool,
    blocked: bool,
    resync_attempted: bool,
    /// Resource identities survive a lost patch; resync must retire the last confirmed bindings.
    confirmed_resources: BTreeSet<ResourceRef>,
    recent_panes: VecDeque<String>,
}

impl PanelPublisher {
    pub fn set_guards(&mut self, guards: Vec<ViewGuard>) {
        self.guards = guards;
    }
    pub fn update_current(&mut self, panel: Panel) -> Result<Option<UiTransaction>, String> {
        self.update(panel, self.guards.clone())
    }
    /// Reuse validated states for unchanged row baselines while changing layout/focus. Each named
    /// pane carries only new sparse marks; other panes retain the ordinary full-state semantics.
    pub fn update_current_with_row_states(
        &mut self,
        panel: Panel,
        states: &[(&str, &BTreeMap<usize, Property<ListRowState>>)],
    ) -> Result<Option<UiTransaction>, String> {
        self.update_with_row_states(panel, self.guards.clone(), states)
    }
    pub fn new(surface: SurfaceHandle) -> Self {
        Self {
            publisher: UiPublisher::new([surface]),
            surface,
            next_resource: 0,
            desired: None,
            accepted: None,
            pending: None,
            pending_guards: Vec::new(),
            rows: BTreeMap::new(),
            documents: BTreeMap::new(),
            guards: vec![],
            retired: RetiredRows::default(),
            busy: false,
            blocked: false,
            resync_attempted: false,
            confirmed_resources: BTreeSet::new(),
            recent_panes: VecDeque::new(),
        }
    }
    /// Host-scheduled, finite cleanup. The host requests another turn only while this returns true.
    pub fn maintain(&mut self) -> bool {
        self.retired.collect();
        self.maintenance_pending()
    }
    pub fn maintenance_pending(&self) -> bool {
        self.retired.pending()
    }
    fn reference(&mut self, id: String, kind: ResourceKind) -> ResourceRef {
        self.next_resource += 1;
        ResourceRef {
            id,
            kind,
            version: self.next_resource,
        }
    }
    /// Convert existing native components to independently versioned declarations. Retained rows
    /// must match the exact baseline; a malformed partial declaration leaves the desired view alone.
    pub fn update(
        &mut self,
        panel: Panel,
        guards: Vec<ViewGuard>,
    ) -> Result<Option<UiTransaction>, String> {
        self.update_with_row_states(panel, guards, &[])
    }

    fn update_with_row_states(
        &mut self,
        mut panel: Panel,
        guards: Vec<ViewGuard>,
        states: &[(&str, &BTreeMap<usize, Property<ListRowState>>)],
    ) -> Result<Option<UiTransaction>, String> {
        panel.validate()?;
        let mut row_cache = self.rows.clone();
        let mut docs = self.documents.clone();
        let mut recent = self.recent_panes.clone();
        for pane in &panel.panes {
            recent.retain(|id| id != &pane.id);
            recent.push_back(pane.id.clone());
        }
        // Match the native pane limit. Hidden panes can be reused without retaining every ID
        // ever visited by a plugin; active panes have just been moved to the newest end.
        while recent.len() > 64 {
            recent.pop_front();
        }
        row_cache.retain(|id, _| recent.contains(id));
        docs.retain(|id, _| recent.contains(id));
        let mut resources = BTreeMap::new();
        let mut nodes = Vec::new();
        for pane in &mut panel.panes {
            let mut node = NodeSpec::new(
                pane.id.clone(),
                match &pane.content {
                    Content::List { header, .. } if header.is_empty() => NodeKind::Tree,
                    Content::List { .. } => NodeKind::List,
                    Content::Text { .. } => NodeKind::Editor,
                    Content::Buttons { .. } => NodeKind::Layout,
                    Content::Label { .. } => NodeKind::Label,
                },
            );
            match &mut pane.content {
                Content::List { rows, .. } => {
                    let snapshot = panel.list_snapshots.entry(pane.id.clone()).or_default();
                    let previous = row_cache.get(&pane.id);
                    let (reference, baseline) = if snapshot.retain_rows {
                        let (_, reference, baseline) = previous
                            .filter(|(revision, _, _)| *revision == snapshot.revision)
                            .ok_or("stale publisher row reference")?;
                        (reference.clone(), baseline.clone())
                    } else {
                        let data = std::mem::take(rows).into_inner();
                        if let Some(base) = snapshot.append_from {
                            let (_, _, old) = previous
                                .filter(|(revision, _, _)| *revision == base)
                                .ok_or("stale publisher append base")?;
                            let baseline = old.append(data)?;
                            (
                                self.reference(format!("rows:{}", pane.id), ResourceKind::Rows),
                                baseline,
                            )
                        } else if let Some((_, reference, baseline)) =
                            previous.filter(|(_, _, old)| old.matches(&data))
                        {
                            (reference.clone(), baseline.clone())
                        } else {
                            (
                                self.reference(format!("rows:{}", pane.id), ResourceKind::Rows),
                                RetainedRows::from_rows(data),
                            )
                        }
                    };
                    node.resources
                        .insert(ResourceSlot::Content, reference.clone());
                    if snapshot.retain_rows
                        && let Some((_, changes)) = states.iter().find(|(id, _)| *id == pane.id)
                    {
                        if !snapshot.row_states.is_empty() {
                            return Err("retained row states also supplied a full map".into());
                        }
                        let old = self
                            .desired
                            .as_ref()
                            .and_then(|view| crate::structure::find(&view.root, &pane.id))
                            .ok_or("missing retained row states")?;
                        if old.resources.get(&ResourceSlot::Content) != Some(&reference) {
                            return Err("retained row states changed their baseline".into());
                        }
                        node.row_states = old
                            .row_states
                            .patched_with(|index| baseline.get(index), changes)?;
                    } else {
                        node.row_states =
                            RowStates::from_map(std::mem::take(&mut snapshot.row_states));
                        node.row_states.validate_with(|index| baseline.get(index))?;
                    }
                    row_cache.insert(pane.id.clone(), (snapshot.revision, reference, baseline));
                    snapshot.retain_rows = true;
                    snapshot.append_from = None;
                }
                Content::Text { document } => {
                    let previous = docs.get(&pane.id);
                    if document.retain_content {
                        let (_, previous) = previous
                            .filter(|(_, old)| {
                                old.id == document.id && old.revision == document.revision
                            })
                            .ok_or("stale publisher text reference")?;
                        let mut full = previous.clone();
                        if full.reveal_line != document.reveal_line
                            || full.reveal_revision != document.reveal_revision
                        {
                            full.reveal_line = document.reveal_line;
                            full.reveal_revision = document.reveal_revision;
                        }
                        *document = full;
                    }
                    let reference =
                        if let Some((reference, _)) = previous.filter(|(_, old)| old == document) {
                            reference.clone()
                        } else {
                            self.reference(format!("document:{}", pane.id), ResourceKind::Document)
                        };
                    resources.insert(
                        reference.clone(),
                        ResourceContent::Document(document.clone().into_arc()),
                    );
                    node.resources
                        .insert(ResourceSlot::Content, reference.clone());
                    docs.insert(pane.id.clone(), (reference, document.clone()));
                    // The real read-only/editable declaration belongs to the resource. The compact
                    // template only carries an inert, bounded placeholder before host hydration.
                    *document = super::TextDocument {
                        id: document.id.clone(),
                        revision: document.revision,
                        read_only: document.read_only,
                        draft: document.draft,
                        ..Default::default()
                    }
                    .into();
                }
                Content::Buttons { items } => {
                    for (index, item) in items.iter().enumerate() {
                        node.children.push(
                            NodeSpec::new(format!("button:{}/{index}", pane.id), NodeKind::Button)
                                .with_props(NodeProps {
                                    enabled: !item.disabled,
                                    ..Default::default()
                                }),
                        );
                    }
                }
                Content::Label { .. } => {}
            }
            nodes.push(node);
        }
        // Presentation sequences belong to UiPublisher; a legacy revision is not resource content.
        panel.revision = 0;
        // Hidden pane rows stay available for the next native page without reusing a retired version.
        let rows = row_cache
            .values()
            .map(|(_, reference, rows)| (reference.clone(), rows.clone()))
            .collect();
        for (reference, document) in docs.values() {
            resources
                .entry(reference.clone())
                .or_insert_with(|| ResourceContent::Document(document.clone().into_arc()));
        }
        let panel = Arc::new(panel);
        let previous = self.desired.as_ref().and_then(|old| {
            old.resources
                .iter()
                .find(|(_, value)| matches!(value, ResourceContent::Panel(_)))
        });
        let reference = if let Some((reference, ResourceContent::Panel(old))) = previous
            && old == &panel
        {
            reference.clone()
        } else {
            self.reference("native-layout".into(), ResourceKind::NativePanel)
        };
        resources.insert(reference.clone(), ResourceContent::Panel(panel));
        let root = NodeSpec::new("native", NodeKind::Layout)
            .with_resource(ResourceSlot::Content, reference)
            .with_children(nodes);
        self.desired = Some(Declaration {
            root,
            resources,
            rows,
        });
        let old_rows = std::mem::replace(&mut self.rows, row_cache);
        for (_, (_, _, rows)) in old_rows {
            self.retired.retire(rows);
        }
        self.documents = docs;
        self.recent_panes = recent;
        self.guards = guards;
        self.blocked = false;
        self.resync_attempted = false;
        self.flush()
    }

    /// This bounded path handles s/S without rebuilding a native panel, history or document.
    pub fn patch_row_states(
        &mut self,
        pane: &str,
        revision: u64,
        changes: &BTreeMap<usize, Property<ListRowState>>,
        buttons: &BTreeMap<String, bool>,
    ) -> Result<Option<UiTransaction>, String> {
        let (_, _, rows) = self
            .rows
            .get(pane)
            .filter(|(base, _, _)| *base == revision)
            .ok_or("stale row patch structure")?;
        let mut desired = self.desired.clone().ok_or("missing initial view")?;
        let node = crate::structure::find_mut(&mut desired.root, pane).ok_or("missing row pane")?;
        node.row_states = node
            .row_states
            .patched_with(|index| rows.get(index), changes)?;
        for (id, enabled) in buttons {
            let node = crate::structure::find_mut(&mut desired.root, id)
                .filter(|node| node.kind == NodeKind::Button)
                .ok_or("missing button")?;
            node.props.enabled = *enabled;
        }
        self.desired = Some(desired);
        self.blocked = false;
        self.resync_attempted = false;
        self.flush()
    }

    pub fn acknowledge(&mut self, receipt: &UiReceipt) -> Result<Option<UiTransaction>, String> {
        if self
            .pending
            .as_ref()
            .is_none_or(|(id, _)| *id != receipt.id())
        {
            return Ok(None);
        }
        if let Some(mut transaction) = self.publisher.acknowledge_retained(receipt)? {
            // PatchRows owns copied edits for exact Busy retries. Once acknowledged, destroying
            // a large replacement belongs to bounded maintenance, not this small control event.
            for surface in &mut transaction.surfaces {
                if let SurfaceChange::Patch { operations, .. } = &mut surface.change {
                    for operation in operations {
                        if let UiOp::PatchRows { edits, .. } = operation {
                            for edit in edits {
                                if !edit.rows.is_empty() {
                                    self.retired.retire(RetainedRows::from_rows(std::mem::take(
                                        &mut edit.rows,
                                    )));
                                }
                            }
                        }
                    }
                }
            }
        }
        if matches!(receipt, UiReceipt::Busy { .. }) {
            self.busy = true;
            return Ok(None);
        }
        if self
            .pending
            .as_ref()
            .is_some_and(|(id, _)| *id == receipt.id())
        {
            let (_, declaration) = self.pending.take().unwrap();
            // An old rejection must not suppress a newer coalesced user intent.
            let newer_target = self
                .desired
                .as_ref()
                .is_some_and(|desired| desired.root != declaration.root)
                || self.guards != self.pending_guards;
            if matches!(
                receipt,
                UiReceipt::Accepted { .. } | UiReceipt::Duplicate { .. }
            ) {
                self.accepted = Some(declaration);
                let accepted = self.accepted.as_ref().unwrap();
                self.confirmed_resources = accepted
                    .resources
                    .keys()
                    .chain(accepted.rows.keys())
                    .cloned()
                    .collect();
                self.resync_attempted = false;
            } else {
                // Stale/rejected transactions are atomic: the host still owns the previous
                // accepted scene and resources. Losing that baseline would resend every file
                // row on the next focus gesture, potentially exhausting a WASM UI turn.
                // Only an explicit sequence resynchronization requires a full declaration.
                if matches!(receipt, UiReceipt::NeedSnapshot { .. }) {
                    self.accepted = None;
                }
                self.blocked = !newer_target
                    && (!matches!(receipt, UiReceipt::NeedSnapshot { .. })
                        || self.resync_attempted);
                self.resync_attempted = matches!(receipt, UiReceipt::NeedSnapshot { .. });
            }
        }
        self.busy = false;
        self.flush()
    }

    /// A capacity signal permits one exact retry. Repeated signals or old IDs cannot duplicate it.
    pub fn ready(&mut self, id: u64) -> Option<UiTransaction> {
        if !self.busy
            || self
                .pending
                .as_ref()
                .is_none_or(|(pending, _)| *pending != id)
        {
            return None;
        }
        self.busy = false;
        self.publisher.retry(id).cloned()
    }

    fn flush(&mut self) -> Result<Option<UiTransaction>, String> {
        if self.pending.is_some() || self.blocked {
            return Ok(None);
        }
        let Some(desired) = &self.desired else {
            return Ok(None);
        };
        if self
            .accepted
            .as_ref()
            .is_some_and(|old| old.root == desired.root)
        {
            return Ok(None);
        }
        let operations = self
            .accepted
            .as_ref()
            .and_then(|old| declaration_diff(&old.root, &desired.root, &old.rows, &desired.rows));
        let produced: std::collections::BTreeSet<_> = operations
            .iter()
            .flatten()
            .filter_map(|operation| {
                if let UiOp::PatchRows { resource, .. } = operation {
                    Some(resource.clone())
                } else {
                    None
                }
            })
            .collect();
        let transaction = self.publisher.batch(|batch| {
            if let Some(operations) = operations {
                batch.patch(self.surface, operations)?;
            } else {
                batch.snapshot(self.surface, desired.root.clone())?;
            }
            for (reference, content) in &desired.resources {
                if !produced.contains(reference)
                    && self
                        .accepted
                        .as_ref()
                        .is_none_or(|old| !old.resources.contains_key(reference))
                {
                    batch.resource(ResourceChange::Provide {
                        resource: reference.clone(),
                        content: content.clone(),
                    })?;
                }
            }
            for (reference, rows) in &desired.rows {
                if !produced.contains(reference)
                    && self
                        .accepted
                        .as_ref()
                        .is_none_or(|old| !old.rows.contains_key(reference))
                {
                    batch.resource(ResourceChange::Provide {
                        resource: reference.clone(),
                        content: ResourceContent::Rows(rows.snapshot().into()),
                    })?;
                }
            }
            for reference in &self.confirmed_resources {
                if !desired.resources.contains_key(reference)
                    && !desired.rows.contains_key(reference)
                {
                    batch.resource(ResourceChange::Release {
                        resource: reference.clone(),
                    })?;
                }
            }
            for guard in &self.guards {
                batch.guard(self.surface, guard.clone())?;
            }
            Ok(())
        })?;
        if let Some(accepted) = &mut self.accepted {
            // The exact retry transaction now owns everything needed in flight. Retire superseded
            // payloads while preparing the data update, not on its ordinary-budget receipt. The
            // confirmed root/sequence remain unchanged until acknowledgement; rejection resyncs.
            let obsolete: Vec<_> = accepted
                .rows
                .keys()
                .filter(|reference| !desired.rows.contains_key(*reference))
                .cloned()
                .collect();
            for reference in obsolete {
                self.retired
                    .retire(accepted.rows.remove(&reference).unwrap());
            }
            accepted
                .resources
                .retain(|reference, _| desired.resources.contains_key(reference));
        }
        self.pending = Some((transaction.id, desired.clone()));
        self.pending_guards = self.guards.clone();
        Ok(Some(transaction))
    }
}

/// Stable nodes change bindings and row ranges without retransmitting unrelated content resources.
fn declaration_diff(
    old: &NodeSpec,
    new: &NodeSpec,
    old_resources: &BTreeMap<ResourceRef, RetainedRows>,
    new_resources: &BTreeMap<ResourceRef, RetainedRows>,
) -> Option<Vec<UiOp>> {
    if old.id != new.id
        || old.kind != new.kind
        || old.resources.keys().ne(new.resources.keys())
        || old.children.len() != new.children.len()
    {
        return None;
    }
    let mut operations = Vec::new();
    let mut state_baseline = old.row_states.clone();
    for (slot, reference) in &new.resources {
        let base = &old.resources[slot];
        if base == reference {
            continue;
        }
        if *slot == ResourceSlot::Content
            && reference.kind == ResourceKind::Rows
            && base.id == reference.id
        {
            let before = old_resources.get(base)?;
            let after = new_resources.get(reference)?;
            let edit = if let Some(tail) = after.tail_after(before) {
                RowEdit {
                    at: before.len(),
                    delete: 0,
                    rows: tail,
                }
            } else {
                // Compare immutable pages in place. Only the changed middle is serialized;
                // cloning the old branch here would make a tiny replacement scale with history.
                let prefix = before
                    .iter()
                    .zip(after.iter())
                    .take_while(|(a, b)| a == b)
                    .count();
                let suffix = before
                    .iter()
                    .rev()
                    .zip(after.iter().rev())
                    .take(before.len().min(after.len()) - prefix)
                    .take_while(|(a, b)| a == b)
                    .count();
                RowEdit {
                    at: prefix,
                    delete: before.len() - prefix - suffix,
                    rows: after
                        .iter()
                        .skip(prefix)
                        .take(after.len() - prefix - suffix)
                        .cloned()
                        .collect(),
                }
            };
            operations.push(UiOp::PatchRows {
                node: new.id.clone(),
                base: base.clone(),
                resource: reference.clone(),
                edits: vec![edit],
            });
            if !state_baseline.is_empty() {
                let states: BTreeMap<_, _> = state_baseline
                    .iter()
                    .filter_map(|(index, state)| {
                        before
                            .get(*index)
                            .map(|row| (row.id.as_str(), state.clone()))
                    })
                    .collect();
                state_baseline = RowStates::from_map(
                    after
                        .iter()
                        .enumerate()
                        .filter_map(|(index, row)| {
                            states
                                .get(row.id.as_str())
                                .map(|state| (index, state.clone()))
                        })
                        .collect(),
                );
            }
        } else {
            operations.push(UiOp::BindResource {
                node: new.id.clone(),
                slot: *slot,
                resource: reference.clone(),
            });
        }
    }
    if state_baseline != new.row_states {
        let changes = new.row_states.changes_from(&state_baseline);
        operations.push(UiOp::PatchRowStates {
            node: new.id.clone(),
            rows_revision: new.resources.get(&ResourceSlot::Content)?.version,
            changes,
        });
    }
    if old.props != new.props {
        let mut patch = NodePropsPatch::default();
        if old.props.enabled != new.props.enabled {
            patch.enabled = Some(Property::Set(new.props.enabled));
        }
        let mut check = old.props.clone();
        patch.apply(&mut check);
        if check != new.props {
            return None;
        }
        operations.push(UiOp::SetProps {
            node: new.id.clone(),
            patch,
        });
    }
    for (old, new) in old.children.iter().zip(&new.children) {
        operations.extend(declaration_diff(old, new, old_resources, new_resources)?);
    }
    Some(operations)
}
