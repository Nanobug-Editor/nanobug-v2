//! Bounded Canvas preparation; only the supervisor can commit a background result.
use super::*;
use nanobug_plugin_sdk::canvas::Canvas;

#[derive(Clone)]
pub(in crate::plugins::session::engine) struct Prepared {
    pub reference: ResourceRef,
    pub canvas: Arc<Canvas>,
    pub drawing: Arc<PreparedCanvas>,
}

impl Engine {
    /// Complete declarations share the existing I/O pool; a busy owner gets the normal Ready flow.
    pub(super) fn prepare_ui_canvas(
        &mut self,
        key: &Key,
        generation: u64,
        publication: &Publication,
    ) -> bool {
        let Some(channel) = self
            .ui_publications
            .get_mut(key)
            .filter(|c| c.generation == generation)
        else {
            return true;
        };
        let id = publication.transaction.id;
        if channel.canvas_pending.is_some() || !channel.controls.can_accept() {
            channel.controls.busy(id);
            return true;
        }
        let resources: Vec<_> = publication
            .transaction
            .resources
            .iter()
            .filter_map(|resource| match resource {
                ResourceChange::Provide {
                    resource,
                    content: ResourceContent::Canvas(encoded),
                } => Some((resource.clone(), encoded.clone())),
                _ => None,
            })
            .collect();
        if resources.is_empty() {
            return false;
        }
        if resources.len() != 1 || resources[0].1.len() > 8 * 1024 * 1024 {
            channel.controls.receipt(UiReceipt::Rejected {
                id,
                reason: "one bounded Canvas resource per publication".into(),
            });
            return true;
        }
        let Some(release) = self.releases.get(&key.namespace).cloned() else {
            return true;
        };
        let store = self.store.clone();
        let finish = self.finish.clone();
        let owner = key.clone();
        let publication = publication.clone();
        let (reference, encoded) = resources.into_iter().next().unwrap();
        if self.io.submit(move || {
            let result = (|| -> anyhow::Result<Prepared> {
                let canvas: Canvas = serde_json::from_str(&encoded)?;
                anyhow::ensure!(canvas.validate(), "invalid Canvas declaration");
                let drawing = drawing::prepare(&store, &release, &canvas)?;
                anyhow::ensure!(
                    drawing.resource_bytes <= 48 * 1024 * 1024,
                    "Canvas prepared resource budget exceeded"
                );
                Ok(Prepared {
                    reference,
                    canvas: Arc::new(canvas),
                    drawing: Arc::new(drawing),
                })
            })()
            .map_err(|error| format!("{error:#}"));
            let _ = finish.send(ResultEvent::UiCanvas(
                owner,
                generation,
                publication,
                result,
            ));
        }) {
            channel.canvas_pending = Some(id);
        } else {
            channel.controls.busy(id);
        }
        true
    }

    pub(in crate::plugins::session::engine) fn ui_canvas_prepared(
        &mut self,
        key: Key,
        generation: u64,
        publication: Publication,
        result: Result<Prepared, String>,
    ) {
        let Some(channel) = self.ui_publications.get_mut(&key).filter(|c| {
            c.generation == generation && c.canvas_pending == Some(publication.transaction.id)
        }) else {
            return;
        };
        channel.canvas_pending = None;
        self.publish_prepared_ui(&key, generation, publication, Some(result), false);
    }
}

/// A Canvas owns the full native region. Same resource references reuse the prepared asset Arc.
pub(super) fn resolve(
    scenes: &BTreeMap<SurfaceHandle, Arc<SurfaceScene>>,
    cached: Option<&Prepared>,
    layout: Option<u64>,
) -> Result<Option<Prepared>, String> {
    let active: Vec<_> = scenes.values().filter(|scene| !scene.hidden).collect();
    let Some(scene) = active
        .iter()
        .find(|scene| scene.root.kind == NodeKind::Canvas)
    else {
        return Ok(None);
    };
    if active.len() != 1 || !scene.root.children.is_empty() {
        return Err("Canvas owns one complete native surface".into());
    }
    let reference = scene
        .root
        .resources
        .get(&ResourceSlot::Content)
        .ok_or("Canvas requires a scene resource")?;
    let prepared = cached
        .filter(|cached| &cached.reference == reference)
        .ok_or("Canvas resource was not prepared")?;
    if prepared
        .canvas
        .viewport
        .is_some_and(|id| Some(id) != layout)
    {
        return Err("Canvas viewport changed during preparation".into());
    }
    Ok(Some(prepared.clone()))
}
