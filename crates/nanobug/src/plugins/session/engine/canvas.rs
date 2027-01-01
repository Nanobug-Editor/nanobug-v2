//! Prepare complete and incremental plugin Canvas scenes before publishing them.

use super::{Engine, Key, MAX_DRAFT, ResultEvent, resource::surface_bytes};
use crate::plugins::{
    drawing::{self, PreparedCanvas},
    session::Surface,
};
use nanobug_plugin_sdk::{
    GridSurface, PluginEvent,
    canvas::{Delta, Sync, Viewport},
};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
    time::Instant,
};

const CANVAS_RESOURCE_LIMIT: usize = 160 * 1024 * 1024;
const MAX_PENDING_PER_SURFACE: usize = 4;

/// Parallel complete-frame preparation publishes only the newest successful result.
#[derive(Default)]
pub(super) struct Frames {
    pending: BTreeMap<Key, Queue>,
    sync: BTreeMap<Key, Baseline>,
    /// Hidden native list versions, scoped to one runtime generation and panel identity.
    lists: BTreeMap<Key, NativeLists>,
}

/// One module's immutable list baselines; visible snapshots remain independently self-contained.
struct NativeLists {
    /// Runtime generation which originally supplied these rows.
    generation: u64,
    /// Native panel identity, preventing reuse after replacing the whole surface.
    panel: String,
    /// Bounded rows retained across temporary removal of their panes.
    cache: nanobug_ui_model::panel::ListSnapshotCache,
}

#[derive(Default)]
struct Queue {
    jobs: BTreeMap<u64, Pending>,
    /// Coalesce complete frames while this surface has its full share of preparation jobs.
    latest: Option<(u64, GridSurface)>,
}

struct Pending {
    generation: u64,
    layout: Option<u64>,
    delta_epoch: Option<u64>,
    model_bytes: usize,
}

struct Baseline {
    value: Sync,
    needs_resync: bool,
}

impl Frames {
    pub(super) fn sync(&self, key: &Key) -> Option<Sync> {
        self.sync.get(key).map(|baseline| baseline.value)
    }

    pub(super) fn resync_pending(&self, key: &Key) -> bool {
        !self.pending.contains_key(key)
            && self
                .sync
                .get(key)
                .is_some_and(|baseline| baseline.needs_resync)
    }

    pub(super) fn resync_sent(&mut self, key: &Key) {
        if let Some(baseline) = self.sync.get_mut(key) {
            baseline.needs_resync = false;
        }
    }

    pub(super) fn retain(&mut self, wanted: impl Fn(&Key) -> bool) {
        self.pending.retain(|key, _| wanted(key));
        self.sync.retain(|key, _| wanted(key));
        self.lists.retain(|key, _| wanted(key));
    }

    pub(super) fn remove_plugin(&mut self, namespace: &str) {
        self.retain(|key| key.namespace != namespace);
    }

    /// Add queued and in-flight frame model bytes to the owning module's diagnostic total.
    pub(super) fn model_bytes(&self, per_scope: &mut BTreeMap<Key, usize>) {
        for (owner, lists) in &self.lists {
            *per_scope.entry(owner.clone()).or_default() += lists.cache.memory_bytes()
                + std::mem::size_of::<NativeLists>()
                - std::mem::size_of::<nanobug_ui_model::panel::ListSnapshotCache>()
                + lists.panel.capacity();
        }
        for (owner, queue) in &self.pending {
            let bytes = queue
                .jobs
                .values()
                .map(|job| job.model_bytes)
                .sum::<usize>()
                + queue
                    .latest
                    .as_ref()
                    .map_or(0, |(_, frame)| surface_bytes(frame));
            *per_scope.entry(owner.clone()).or_default() += bytes;
        }
    }

    /// Resolve row references before publishing, independently of which frames the workspace observed.
    #[cfg(test)]
    fn resolve_lists(
        &mut self,
        key: &Key,
        generation: u64,
        panel: &mut nanobug_plugin_sdk::panel::Panel,
    ) -> Result<(), String> {
        self.resolve_lists_with_retention(key, generation, panel, false)
    }

    /// Checkpoint-enabled panels may seed or retain immutable row baselines while hidden.
    fn resolve_lists_with_retention(
        &mut self,
        key: &Key,
        generation: u64,
        panel: &mut nanobug_plugin_sdk::panel::Panel,
        keep_closed: bool,
    ) -> Result<(), String> {
        if panel.closed && !keep_closed && panel.list_snapshots.is_empty() {
            self.lists.remove(key);
            return Ok(());
        }
        if panel.list_snapshots.is_empty() && !self.lists.contains_key(key) {
            return Ok(());
        }
        // A replacement identity must establish its own baseline. Failed preparation must not
        // destroy the still-visible owner's cache; install the new cache only after success.
        let mut cache = self
            .lists
            .get(key)
            .filter(|saved| saved.generation == generation && saved.panel == panel.id)
            .map(|saved| saved.cache.clone())
            .unwrap_or_default();
        // The shared legacy resolver drops closed baselines. Opted-in checkpoints retain them;
        // the restored closed flag remains part of the published surface, never opening its UI.
        let closed = panel.closed;
        if keep_closed {
            panel.closed = false;
        }
        let resolved = cache.resolve(panel);
        panel.closed = closed;
        resolved?;
        if panel.closed && !keep_closed {
            self.lists.remove(key);
        } else {
            self.lists.insert(
                key.clone(),
                NativeLists {
                    generation,
                    panel: panel.id.clone(),
                    cache,
                },
            );
        }
        Ok(())
    }
}

impl Engine {
    /// Record the new viewport before another callback can reuse an old baseline.
    pub(super) fn resize_canvas(&mut self, key: Key, viewport: Viewport) {
        let previous = self.layouts.insert(key.clone(), viewport);
        if previous.is_some_and(|previous| previous.id == viewport.id) {
            return;
        }
        self.frames.pending.remove(&key);
        if let Some(sync) = self.frames.sync(&key) {
            // An ordinary Layout event already asks the opted-in guest for the new layout.
            self.reset_canvas_sync(&key, sync.generation, false);
        }
    }

    pub(super) fn canvas_sync_for(&self, key: &Key, event: &PluginEvent) -> Option<Sync> {
        if matches!(event, PluginEvent::Open) {
            return None;
        }
        self.frames.sync(key)
    }

    /// Invalidating a chain changes its host epoch while keeping the last valid painted scene.
    fn reset_canvas_sync(&mut self, key: &Key, generation: u64, needs_resync: bool) {
        let epoch = self.next();
        self.frames.sync.insert(
            key.clone(),
            Baseline {
                value: Sync {
                    generation,
                    viewport: self.layout_id(key),
                    epoch,
                    sequence: None,
                },
                needs_resync,
            },
        );
    }

    pub(super) fn reject_canvas_delta(&mut self, key: &Key, generation: u64) {
        // Do not deliver new events to a legacy guest which never opted in.
        if self
            .frames
            .sync(key)
            .is_some_and(|sync| sync.generation == generation && sync.sequence.is_some())
        {
            self.reset_canvas_sync(key, generation, true);
        }
        self.log(
            &key.namespace,
            "Canvas delta rejected. A complete scene is required.",
        );
    }

    /// Apply a contiguous change against the latest successfully prepared scene only.
    pub(super) fn set_canvas_delta(&mut self, key: &Key, generation: u64, delta: Delta) {
        let Some(sync) = self.frames.sync(key) else {
            self.reject_canvas_delta(key, generation);
            return;
        };
        if (delta.generation, delta.viewport, delta.epoch)
            != (generation, sync.viewport, sync.epoch)
            || sync.generation != generation
            || sync.viewport != self.layout_id(key)
        {
            return;
        }
        // A retry whose sequence is already acknowledged can be safely ignored.
        if sync.sequence.is_some_and(|base| delta.sequence <= base) {
            return;
        }
        if sync.sequence == Some(delta.base)
            && delta.base.checked_add(1) == Some(delta.sequence)
            && self.frames.pending.get(key).is_some_and(|pending| {
                pending
                    .jobs
                    .values()
                    .any(|job| job.delta_epoch == Some(delta.epoch))
            })
        {
            return;
        }
        let frame = self.view.surfaces.get(key).and_then(|surface| {
            let mut frame = surface.frame.as_ref().clone();
            let canvas = frame.canvas.take()?;
            if surface.generation != generation || sync.sequence != Some(delta.base) {
                return None;
            }
            frame.canvas = Some(delta.apply(canvas)?);
            Some(frame)
        });
        let Some(frame) = frame.filter(|_| !self.frames.pending.contains_key(key)) else {
            self.reject_canvas_delta(key, generation);
            return;
        };
        self.prepare_canvas(key, generation, frame, Some(sync.epoch));
    }

    /// Admit a complete frame without hiding the last valid frame while it is prepared.
    pub(super) fn set_surface(&mut self, key: &Key, generation: u64, mut frame: GridSurface) {
        if !valid_grid(&frame) {
            self.log(
                &key.namespace,
                "Plugin frame exceeds the grid drawing budget",
            );
            return;
        }
        if let Some(panel) = &frame.panel {
            let opted_in = self.records.get(&key.namespace).is_some_and(|record| {
                record
                    .release
                    .manifest
                    .experiments
                    .get("native_panel")
                    .is_some_and(|contract| {
                        nanobug_plugin_sdk::panel::accepts_contract(
                            nanobug_plugin_sdk::panel::CONTRACT,
                            contract,
                        )
                    })
            });
            if !opted_in
                || frame.canvas.is_some()
                || frame.input.is_some()
                || !frame.lines.is_empty()
                || panel.validate().is_err()
            {
                self.log(
                    &key.namespace,
                    "Native panel requires its declared contract and a valid exclusive layout",
                );
                return;
            }
            if let Err(error) =
                resolve_native_references(&mut frame, generation, self.view.surfaces.get(key))
            {
                self.log(&key.namespace, &error);
                self.message(error);
                return;
            }
            let keep_closed = self.ui_state_enabled(key);
            if let Err(error) = self.frames.resolve_lists_with_retention(
                key,
                generation,
                frame.panel.as_mut().unwrap(),
                keep_closed,
            ) {
                self.log(&key.namespace, &error);
                self.message(error);
                return;
            }
        } else {
            self.frames.lists.remove(key);
        }
        if frame.canvas.is_none() {
            self.frames.pending.remove(key);
            let revision = self.next();
            self.publish_surface(key, generation, revision, frame, None, None);
            return;
        }
        let layout = self.layout_id(key);
        let canvas = frame.canvas.as_ref().expect("Canvas requested");
        if canvas.viewport.is_some_and(|id| Some(id) != layout)
            || canvas.sequence.is_some() && canvas.viewport != layout
        {
            return;
        }
        if let Some(queue) = self.frames.pending.get_mut(key)
            && queue.jobs.len() >= MAX_PENDING_PER_SURFACE
        {
            queue.latest = Some((generation, frame));
            return;
        }
        self.prepare_canvas(key, generation, frame, None);
    }

    fn prepare_canvas(
        &mut self,
        key: &Key,
        generation: u64,
        frame: GridSurface,
        delta_epoch: Option<u64>,
    ) {
        let store = self.store.clone();
        let release = Arc::clone(&self.releases[&key.namespace]);
        let finish = self.finish.clone();
        let owner = key.clone();
        let ticket = self.next();
        let layout = self.layout_id(key);
        let model_bytes = surface_bytes(&frame);
        if self.io.submit(move || {
            let started = Instant::now();
            let result = drawing::prepare(
                &store,
                &release,
                frame.canvas.as_ref().expect("Canvas requested"),
            );
            let elapsed = u64::try_from(started.elapsed().as_micros()).unwrap_or(u64::MAX);
            let _ = finish.send(ResultEvent::Frame(
                owner, generation, ticket, frame, result, elapsed,
            ));
        }) {
            self.frames
                .pending
                .entry(key.clone())
                .or_default()
                .jobs
                .insert(
                    ticket,
                    Pending {
                        generation,
                        layout,
                        delta_epoch,
                        model_bytes,
                    },
                );
        } else if delta_epoch.is_some() {
            self.reject_canvas_delta(key, generation);
        } else {
            self.log(&key.namespace, "Canvas preparation queue is busy");
        }
    }

    /// Publish a complete prepared transaction only for the live viewport and baseline epoch.
    pub(super) fn canvas_prepared(
        &mut self,
        key: Key,
        generation: u64,
        ticket: u64,
        frame: GridSurface,
        result: anyhow::Result<PreparedCanvas>,
    ) {
        let Some(queue) = self.frames.pending.get_mut(&key) else {
            return;
        };
        let Some(pending) = queue.jobs.remove(&ticket) else {
            return;
        };
        let waiting = queue.latest.take();
        if queue.jobs.is_empty() {
            self.frames.pending.remove(&key);
        }
        self.finish_canvas_preparation(&key, generation, ticket, frame, result, pending);
        if let Some((generation, frame)) = waiting
            && self.lifecycle.wanted.contains_key(&key)
            && self
                .lifecycle
                .runtimes
                .get(&key.namespace)
                .is_some_and(|runtime| runtime.generation == generation && runtime.worker.is_some())
        {
            self.set_surface(&key, generation, frame);
        }
    }

    fn finish_canvas_preparation(
        &mut self,
        key: &Key,
        generation: u64,
        ticket: u64,
        frame: GridSurface,
        result: anyhow::Result<PreparedCanvas>,
        pending: Pending,
    ) {
        if pending.generation != generation
            || !self.lifecycle.wanted.contains_key(key)
            || !self
                .lifecycle
                .runtimes
                .get(&key.namespace)
                .is_some_and(|runtime| runtime.generation == generation && runtime.worker.is_some())
            || !pending.is_current(
                self.layout_id(key),
                ticket,
                self.view.surfaces.get(key).map(|surface| surface.revision),
                self.frames.sync(key).map(|sync| sync.epoch),
            )
        {
            return;
        }
        let published = match result {
            Ok(scene) => self.publish_surface(
                key,
                generation,
                ticket,
                frame,
                Some(Arc::new(scene)),
                pending.delta_epoch,
            ),
            Err(error) => {
                self.log(&key.namespace, &format!("Canvas frame rejected: {error:#}"));
                false
            }
        };
        if !published && pending.delta_epoch.is_some() {
            self.reject_canvas_delta(key, generation);
        }
    }

    fn layout_id(&self, key: &Key) -> Option<u64> {
        self.layouts.get(key).map(|viewport| viewport.id)
    }

    fn publish_surface(
        &mut self,
        key: &Key,
        generation: u64,
        revision: u64,
        mut frame: GridSurface,
        drawing: Option<Arc<PreparedCanvas>>,
        delta_epoch: Option<u64>,
    ) -> bool {
        if !self.frame_has_current_layout(key, &frame) {
            return false;
        }
        if let Some(canvas) = &drawing {
            let mut seen = BTreeSet::new();
            let bytes = std::iter::once(canvas)
                .chain(
                    self.view
                        .surfaces
                        .iter()
                        .filter(|(owner, _)| *owner != key)
                        .filter_map(|(_, scene)| scene.drawing.as_ref()),
                )
                .filter(|scene| seen.insert(Arc::as_ptr(scene)))
                .map(|scene| scene.resource_bytes)
                .sum::<usize>();
            if bytes > CANVAS_RESOURCE_LIMIT {
                self.log(
                    &key.namespace,
                    "Canvas frame exceeds the host resource budget",
                );
                return false;
            }
        }
        if self.draft_for(key).is_none()
            && let Some(text) = frame.input.take()
        {
            self.set_draft(key.clone(), text);
            frame.input = Some(String::new());
        }
        let draft = self.draft_for(key).cloned().unwrap_or_default();
        let sequence = frame.canvas.as_ref().and_then(|canvas| canvas.sequence);
        self.view.surfaces.insert(
            key.clone(),
            Surface {
                publication: None,
                generation,
                revision,
                frame: Arc::new(frame),
                drawing,
                draft,
            },
        );
        if let Some(sequence) = sequence {
            self.frames.sync.insert(
                key.clone(),
                Baseline {
                    value: Sync {
                        generation,
                        viewport: self.layout_id(key),
                        epoch: delta_epoch.unwrap_or(revision),
                        sequence: Some(sequence),
                    },
                    needs_resync: false,
                },
            );
        } else {
            self.frames.sync.remove(key);
        }
        self.changed = true;
        true
    }

    /// A viewport-independent legacy frame remains usable after a resize.
    fn frame_has_current_layout(&self, key: &Key, frame: &GridSurface) -> bool {
        frame.canvas.as_ref().is_none_or(|canvas| {
            if canvas.sequence.is_some() {
                canvas.viewport == self.layout_id(key)
            } else {
                canvas
                    .viewport
                    .is_none_or(|id| Some(id) == self.layout_id(key))
            }
        })
    }

    /// The current live scene is the only source of plugin UI actions.
    pub(super) fn current_surface_revision(&self, key: &Key, revision: u64) -> Option<&Surface> {
        if self.active != Some(key.instance.project) || !self.lifecycle.wanted.contains_key(key) {
            return None;
        }
        self.view.surfaces.get(key).filter(|surface| {
            surface.revision == revision
                && self.frame_has_current_layout(key, &surface.frame)
                && self
                    .lifecycle
                    .runtimes
                    .get(&key.namespace)
                    .is_some_and(|runtime| {
                        runtime.generation == surface.generation && runtime.worker.is_some()
                    })
        })
    }
}

/// Resolve compact native documents before storing the latest scene: UI consumers may miss frames.
/// References belong to the same `generation`, panel, pane and immutable document version only.
fn resolve_native_references(
    frame: &mut GridSurface,
    generation: u64,
    previous: Option<&Surface>,
) -> Result<(), String> {
    use nanobug_plugin_sdk::panel::Content;
    let Some(panel) = frame.panel.as_mut() else {
        return Ok(());
    };
    let previous = previous
        .filter(|surface| surface.generation == generation)
        .and_then(|surface| surface.frame.panel.as_ref())
        .filter(|previous| previous.id == panel.id);
    for pane in &mut panel.panes {
        let Content::Text { document } = &mut pane.content else {
            continue;
        };
        if !document.retain_content {
            continue;
        }
        let saved = previous
            .and_then(|panel| panel.panes.iter().find(|old| old.id == pane.id))
            .and_then(|pane| match &pane.content {
                Content::Text { document } => Some(document),
                _ => None,
            })
            .filter(|saved| {
                saved.id == document.id
                    && saved.revision == document.revision
                    && saved.read_only
                    && !saved.draft
                    && !saved.retain_content
                    && document.read_only
                    && !document.draft
            })
            .ok_or_else(|| {
                "Native panel content reference is stale; reopen the file or reload the plugin"
                    .to_owned()
            })?;
        let (reveal_line, reveal_revision) = (document.reveal_line, document.reveal_revision);
        *document = saved.clone();
        document.reveal_line = reveal_line;
        document.reveal_revision = reveal_revision;
    }
    // An individually valid reference frame can expand past the complete scene's content budget.
    panel.validate()
}

impl Pending {
    /// A newer successful frame wins even if its worker completed first.
    fn is_current(
        &self,
        layout: Option<u64>,
        ticket: u64,
        displayed: Option<u64>,
        epoch: Option<u64>,
    ) -> bool {
        self.layout == layout
            && displayed.is_none_or(|revision| revision < ticket)
            && self
                .delta_epoch
                .is_none_or(|expected| epoch == Some(expected))
    }
}

fn valid_grid(frame: &GridSurface) -> bool {
    frame.lines.len() <= 200
        && frame.title.len() <= 512
        && !frame.title.chars().any(char::is_control)
        && frame
            .lines
            .iter()
            .all(|line| line.len() <= 4096 && !line.contains(['\r', '\n']))
        && frame
            .input
            .as_ref()
            .is_none_or(|text| text.len() <= MAX_DRAFT && !text.chars().any(char::is_control))
}

#[cfg(test)]
mod tests {
    use super::*;
    use nanobug_plugin_sdk::panel::{Content, TextDocument};
    use serde_json::json;

    /// A small immutable table used to exercise generation and hidden-pane cache ownership.
    fn list_panel(retained: bool) -> nanobug_plugin_sdk::panel::Panel {
        serde_json::from_value(json!({
            "id":"lists", "layout":{"type":"pane","id":"history"},
            "list_snapshots":{"history":{"revision":8,"retain_rows":retained}},
            "panes":[{"id":"history","title":"History","content":{"type":"list",
                "rows":if retained { json!([]) } else { json!([{"id":"a","text":"first"}]) },
                "selected":"a"}}]
        }))
        .unwrap()
    }

    #[test]
    fn failed_native_identity_switch_preserves_the_last_valid_baseline() {
        let key = Key {
            namespace: "fixture".into(),
            instance: nanobug_plugin_sdk::Instance {
                project: 1,
                module: "ui".into(),
            },
        };
        let mut frames = Frames::default();
        frames
            .resolve_lists(&key, 4, &mut list_panel(false))
            .unwrap();
        let mut wrong_panel = list_panel(true);
        wrong_panel.id = "replacement".into();
        assert!(frames.resolve_lists(&key, 4, &mut wrong_panel).is_err());
        frames
            .resolve_lists(&key, 4, &mut list_panel(true))
            .expect("failure must not consume the current baseline");
    }

    /// Latest frames are complete even if the UI misses the baseline and an intermediate detail page.
    #[test]
    fn checkpoint_panels_seed_closed_baselines_and_reopen_without_republishing_rows() {
        let key = Key {
            namespace: "fixture".into(),
            instance: nanobug_plugin_sdk::Instance {
                project: 1,
                module: "ui".into(),
            },
        };
        let mut frames = Frames::default();
        let mut closed = list_panel(false);
        closed.closed = true;
        frames
            .resolve_lists_with_retention(&key, 1, &mut closed, true)
            .unwrap();
        let mut open = list_panel(true);
        frames
            .resolve_lists_with_retention(&key, 1, &mut open, true)
            .unwrap();
        let Content::List { rows, .. } = &open.panes[0].content else {
            panic!()
        };
        assert_eq!(rows[0].id, "a");
        assert!(
            frames
                .resolve_lists_with_retention(&key, 2, &mut list_panel(true), true)
                .is_err()
        );
    }

    /// Latest frames are complete even if the UI misses the baseline and an intermediate detail page.
    #[test]
    fn native_list_snapshots_are_scoped_and_hidden_rows_survive_coalescing() {
        let key = Key {
            namespace: "fixture.graph".into(),
            instance: nanobug_plugin_sdk::Instance {
                project: 1,
                module: "git".into(),
            },
        };
        let mut frames = Frames::default();
        let mut latest = list_panel(false);
        frames.resolve_lists(&key, 4, &mut latest).unwrap();
        let mut bytes = BTreeMap::new();
        frames.model_bytes(&mut bytes);
        assert!(bytes[&key] > 0);
        let mut hidden: nanobug_plugin_sdk::panel::Panel = serde_json::from_value(json!({
            "id":"lists", "layout":{"type":"pane","id":"details"},
            "panes":[{"id":"details","title":"Details","content":{"type":"label","text":"details"}}]
        }))
        .unwrap();
        frames.resolve_lists(&key, 4, &mut hidden).unwrap();
        for revision in 2..5 {
            let mut compact = list_panel(true);
            compact.revision = revision;
            frames.resolve_lists(&key, 4, &mut compact).unwrap();
            latest = compact;
            let Content::List { rows, selected, .. } = &latest.panes[0].content else {
                panic!()
            };
            assert_eq!(rows[0].text, "first");
            assert_eq!(selected.as_deref(), Some("a"));
            assert!(!latest.list_snapshots["history"].retain_rows);
        }
        let original = serde_json::to_value(&latest).unwrap();
        let mut stale = list_panel(true);
        stale.list_snapshots.get_mut("history").unwrap().revision = 7;
        assert!(frames.resolve_lists(&key, 4, &mut stale).is_err());
        assert_eq!(serde_json::to_value(&latest).unwrap(), original);
        assert!(
            frames
                .resolve_lists(&key, 5, &mut list_panel(true))
                .is_err()
        );
        assert_eq!(
            frames.lists[&key].generation, 4,
            "a failed new generation cannot consume the accepted baseline"
        );
        frames
            .resolve_lists(&key, 5, &mut list_panel(false))
            .unwrap();
        frames.remove_plugin("fixture.graph");
        assert!(!frames.lists.contains_key(&key));
        frames
            .resolve_lists(&key, 5, &mut list_panel(false))
            .unwrap();
        let mut closing = list_panel(true);
        closing.closed = true;
        frames.resolve_lists(&key, 5, &mut closing).unwrap();
        assert!(!frames.lists.contains_key(&key));
        let mut bytes = BTreeMap::new();
        frames.model_bytes(&mut bytes);
        assert!(!bytes.contains_key(&key));
    }

    /// The latest Session snapshot must stand alone even when no workspace consumed earlier frames.
    #[test]
    fn native_latest_snapshot_resolves_references_before_coalescing() {
        let panel = serde_json::from_value(json!({
            "id":"diff", "revision":1,"layout":{"type":"pane","id":"new"},
            "panes":[{"id":"new","title":"New","content":{"type":"text","document":{
                "id":"version-a","revision":7,"read_only":true,"text":"first\nsecond\n","path":"src/a.rs",
                "presentation":{"gutter":"right","rows":[0,null,1],"marks":[{"start":0,"end":1,"kind":"modified"}],"scroll_group":"diff"}
            }}}]
        })).unwrap();
        let mut latest = Surface {
            publication: None,
            generation: 4,
            revision: 1,
            frame: Arc::new(GridSurface {
                panel: Some(panel),
                ..Default::default()
            }),
            drawing: None,
            draft: String::new(),
        };
        let original = latest.frame.panel.as_ref().unwrap().panes[0]
            .content
            .clone();
        for revision in 2..=4 {
            let mut compact = latest.frame.as_ref().clone();
            let panel = compact.panel.as_mut().unwrap();
            panel.revision = revision;
            panel.panes[0].content = Content::Text {
                document: TextDocument {
                    id: "version-a".into(),
                    revision: 7,
                    read_only: true,
                    retain_content: true,
                    reveal_line: Some(1),
                    reveal_revision: revision,
                    ..Default::default()
                }
                .into(),
            };
            panel.validate().unwrap();
            resolve_native_references(&mut compact, 4, Some(&latest)).unwrap();
            latest = Surface {
                frame: Arc::new(compact),
                revision,
                ..latest
            };
            let Content::Text { document } = &latest.frame.panel.as_ref().unwrap().panes[0].content
            else {
                panic!()
            };
            let Content::Text { document: original } = &original else {
                panic!()
            };
            assert_eq!(document.text, original.text);
            assert_eq!(document.path, original.path);
            assert_eq!(
                serde_json::to_value(&document.presentation).unwrap(),
                serde_json::to_value(&original.presentation).unwrap()
            );
            assert_eq!(document.reveal_revision, revision);
            assert!(!document.retain_content);
        }
        let mut stale = latest.frame.as_ref().clone();
        let Content::Text { document } = &mut stale.panel.as_mut().unwrap().panes[0].content else {
            panic!()
        };
        **document = TextDocument {
            id: "version-a".into(),
            revision: 7,
            read_only: true,
            retain_content: true,
            ..Default::default()
        };
        assert!(resolve_native_references(&mut stale.clone(), 5, Some(&latest)).is_err());
        assert!(resolve_native_references(&mut stale.clone(), 4, None).is_err());
        let Content::Text { document } = &mut stale.panel.as_mut().unwrap().panes[0].content else {
            panic!()
        };
        document.revision += 1;
        assert!(resolve_native_references(&mut stale, 4, Some(&latest)).is_err());
        assert_eq!(latest.frame.panel.as_ref().unwrap().revision, 4);
    }

    /// A compact envelope cannot use old text to evade the complete native panel content limit.
    #[test]
    fn native_reference_expansion_rechecks_complete_content_budget() {
        let panel = serde_json::from_value(json!({
            "id":"budget","layout":{"type":"split","axis":"vertical","children":[
                {"size":{"type":"flex","value":1},"node":{"type":"pane","id":"text"}},
                {"size":{"type":"fixed","value":1},"node":{"type":"pane","id":"label"}}
            ]},"panes":[
                {"id":"text","title":"","content":{"type":"text","document":{"id":"large","text":"x".repeat(16 * 1024 * 1024 - 20),"read_only":true}}},
                {"id":"label","title":"","content":{"type":"label","text":""}}
            ]
        })).unwrap();
        let latest = Surface {
            publication: None,
            generation: 1,
            revision: 1,
            frame: Arc::new(GridSurface {
                panel: Some(panel),
                ..Default::default()
            }),
            drawing: None,
            draft: String::new(),
        };
        latest.frame.panel.as_ref().unwrap().validate().unwrap();
        let mut compact = latest.frame.as_ref().clone();
        let panel = compact.panel.as_mut().unwrap();
        panel.panes[0].content = Content::Text {
            document: TextDocument {
                id: "large".into(),
                read_only: true,
                retain_content: true,
                ..Default::default()
            }
            .into(),
        };
        panel.panes[1].content = Content::Label {
            text: "x".repeat(40),
        };
        panel.validate().unwrap();
        assert!(resolve_native_references(&mut compact, 1, Some(&latest)).is_err());
        assert!(
            matches!(&latest.frame.panel.as_ref().unwrap().panes[1].content, Content::Label { text } if text.is_empty())
        );
    }

    #[test]
    fn canvas_preparations_drop_old_completions_and_keep_candidates_after_rejection() {
        let mut current = Pending {
            generation: 7,
            layout: Some(3),
            delta_epoch: None,
            model_bytes: 0,
        };
        assert!(current.is_current(Some(3), 21, Some(19), None));
        // A later request rejected off-thread does not advance the displayed revision.
        assert!(current.is_current(Some(3), 20, Some(19), None));
        assert!(!current.is_current(Some(3), 20, Some(21), None));
        assert!(!current.is_current(Some(4), 22, Some(21), None));
        current.delta_epoch = Some(9);
        assert!(current.is_current(Some(3), 22, Some(21), Some(9)));
        assert!(!current.is_current(Some(3), 22, Some(21), Some(10)));
    }
}
