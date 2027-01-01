//! Validated resource adapter; row states never invalidate immutable tree geometry or text.
use super::*;
use crate::{ResourceContent, ResourceRef, ResourceSlot, RowOverlay, SurfaceScene};
use std::sync::Arc;

#[derive(Clone, Default)]
pub struct NativeResourceAdapter {
    // One native component bundle per surface. Rows and documents are validated only when changed.
    cached: Option<(Vec<ResourceRef>, Panel)>,
    /// Cached inner Arcs remain charged until the compiled panel itself is retired.
    leases: Vec<Arc<crate::Resource>>,
    projections: BTreeMap<String, (ResourceRef, Vec<String>, u64)>,
    next_projection: u64,
}

impl NativeResourceAdapter {
    /// Prepare a complete native frame before the scene transaction becomes accepted.
    pub fn prepare(&mut self, scene: &SurfaceScene) -> Result<Panel, String> {
        let mut candidate = self.clone();
        let panel = candidate.prepare_candidate(scene)?;
        *self = candidate;
        Ok(panel)
    }

    fn prepare_candidate(&mut self, scene: &SurfaceScene) -> Result<Panel, String> {
        let reference = scene
            .root
            .resources
            .get(&ResourceSlot::Content)
            .ok_or("missing native layout resource")?;
        let ResourceContent::Panel(template) = &scene
            .resource(reference)
            .ok_or("missing native layout")?
            .content
        else {
            return Err("native layout resource has wrong type".into());
        };
        let mut signature = vec![reference.clone()];
        for node in &scene.root.children {
            signature.extend(node.resources.values().cloned());
        }
        let mut panel = if let Some((old, panel)) = &self.cached
            && *old == signature
        {
            panel.clone()
        } else {
            let mut panel = template.as_ref().clone();
            for pane in &mut panel.panes {
                if let Content::Text { document } = &mut pane.content {
                    let node = scene.node(&pane.id).ok_or("missing document node")?;
                    let reference = node
                        .resources
                        .get(&ResourceSlot::Content)
                        .ok_or("missing document binding")?;
                    let ResourceContent::Document(source) = &scene
                        .resource(reference)
                        .ok_or("missing document resource")?
                        .content
                    else {
                        return Err("document resource type mismatch".into());
                    };
                    *document = source.clone().into();
                    continue;
                }
                let Content::List { rows, .. } = &mut pane.content else {
                    continue;
                };
                let node = scene.node(&pane.id).ok_or("missing row node")?;
                let reference = node
                    .resources
                    .get(&ResourceSlot::Content)
                    .ok_or("missing row binding")?;
                let ResourceContent::Rows(baseline) = &scene
                    .resource(reference)
                    .ok_or("missing row resource")?
                    .content
                else {
                    return Err("row resource type mismatch".into());
                };
                let snapshot = panel
                    .list_snapshots
                    .get_mut(&pane.id)
                    .ok_or("missing native row metadata")?;
                if snapshot.collapsed.is_empty()
                    && let Some((base, count)) = &scene.resource(reference).unwrap().row_append
                    && let Some((old, folds, revision)) = self.projections.get(&pane.id)
                    && old == base
                    && folds.is_empty()
                {
                    panel
                        .row_appends
                        .insert(pane.id.clone(), (*revision, *count));
                }
                let revision = if let Some((old, folds, revision)) = self.projections.get(&pane.id)
                    && old == reference
                    && folds == &snapshot.collapsed
                {
                    *revision
                } else {
                    self.next_projection = self
                        .next_projection
                        .checked_add(1)
                        .ok_or("native projection version exhausted")?;
                    self.projections.insert(
                        pane.id.clone(),
                        (
                            reference.clone(),
                            snapshot.collapsed.clone(),
                            self.next_projection,
                        ),
                    );
                    self.next_projection
                };
                let folds: BTreeSet<_> = snapshot.collapsed.iter().map(String::as_str).collect();
                let mut hidden_depth = None;
                let mut projection = Vec::new();
                if !folds.is_empty() {
                    for (index, row) in baseline.iter().enumerate() {
                        if hidden_depth.is_some_and(|depth| row.depth > depth) {
                            continue;
                        }
                        hidden_depth = None;
                        if folds.contains(row.id.as_str()) {
                            hidden_depth = Some(row.depth);
                        }
                        projection.push(index);
                    }
                }
                *rows = baseline.clone();
                if !snapshot.collapsed.is_empty() {
                    lists::project_tree(rows, &snapshot.collapsed)?;
                }
                let projected = !snapshot.collapsed.is_empty();
                snapshot.collapsed.clear();
                snapshot.retain_rows = false;
                snapshot.append_from = None;
                snapshot.row_states.clear();
                // Projection changes require new native navigation indexes; state patches do not.
                snapshot.revision = revision;
                panel.row_overlays.insert(
                    pane.id.clone(),
                    RowOverlay {
                        states: Default::default(),
                        projection: if projected {
                            Arc::new(projection)
                        } else {
                            Arc::default()
                        },
                    },
                );
            }
            panel.validate_resources()?;
            self.leases = signature
                .iter()
                .filter_map(|reference| scene.resource(reference).cloned())
                .collect();
            self.cached = Some((signature, panel.clone()));
            panel
        };
        for pane in &mut panel.panes {
            if let Some(overlay) = panel.row_overlays.get_mut(&pane.id) {
                overlay.states = scene
                    .node(&pane.id)
                    .ok_or("missing row node")?
                    .row_states
                    .clone();
            }
            if let Content::Buttons { items } = &mut pane.content {
                for (index, item) in items.iter_mut().enumerate() {
                    item.disabled = !scene
                        .node(&format!("button:{}/{index}", pane.id))
                        .filter(|node| node.kind == crate::NodeKind::Button)
                        .ok_or("missing native button state")?
                        .props
                        .enabled;
                }
            }
        }
        panel.revision = scene.sequence;
        self.projections
            .retain(|id, _| panel.panes.iter().any(|pane| pane.id == *id));
        Ok(panel)
    }
}
