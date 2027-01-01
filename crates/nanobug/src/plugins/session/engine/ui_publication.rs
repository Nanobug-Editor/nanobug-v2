//! Authenticated SDK publications reuse the pure queue and the existing native window renderer.
use super::*;
use nanobug_plugin_sdk::ui::*;
use nanobug_ui_model::{
    OwnerContext, PublicationTicket, PublishedFrame, SurfaceScene, UiRuntime, panel,
};
mod checkbox;
mod control;
#[cfg(test)]
use checkbox::same_checkbox;
pub(super) mod canvas;
#[cfg(test)]
mod tests;
use control::ControlQueue;

/// One live module incarnation owns its handles, acknowledgement queue and optional observations.
pub(super) struct Channel {
    generation: u64,
    owner: OwnerContext,
    runtime: Arc<Mutex<UiRuntime>>,
    grant: Grant,
    controls: ControlQueue,
    observers: Vec<PublicationTicket>,
    /// Independent user-request streams; a newer action in one pane does not cancel another pane.
    requests: BTreeMap<String, u64>,
    /// Candidate installations publish only after the existing takeover transaction succeeds.
    staged: Option<super::super::Surface>,
    native_resources: BTreeMap<SurfaceHandle, panel::NativeResourceAdapter>,
    /// At most one decoded scene and one background candidate per owner.
    canvas: Option<canvas::Prepared>,
    canvas_pending: Option<u64>,
    canvas_retained: Vec<std::sync::Weak<PreparedCanvas>>,
    checks: checkbox::Paints,
}
impl Drop for Channel {
    fn drop(&mut self) {
        self.runtime
            .lock()
            .expect("UI publication lock")
            .close_owner(self.owner);
    }
}

impl Engine {
    /// A rejected business response still owns an outstanding UI transaction. The
    /// publisher cannot send a later user intent until the old ticket is settled.
    pub(super) fn discard_ui(
        &mut self,
        key: &Key,
        generation: u64,
        session: Option<u64>,
        publication: Option<&Publication>,
    ) {
        let Some(id) = publication.map(|value| value.transaction.id) else {
            return;
        };
        let Some(channel) = self.ui_publications.get_mut(key).filter(|channel| {
            channel.generation == generation && Some(channel.grant.session) == session
        }) else {
            return;
        };
        if channel.controls.can_accept() {
            channel.controls.receipt(UiReceipt::Stale { id });
        } else {
            channel.controls.busy(id);
        }
    }

    pub(super) fn request_ui_maintenance(
        &mut self,
        key: &Key,
        generation: u64,
        requested: bool,
        control: bool,
    ) {
        if let Some(channel) = self
            .ui_publications
            .get_mut(key)
            .filter(|channel| channel.generation == generation)
        {
            channel.controls.request_maintenance(requested, control);
        }
    }
    pub(super) fn ui_control_pending(&self, key: &Key) -> bool {
        self.ui_publications
            .get(key)
            .is_some_and(|channel| channel.controls.priority_pending())
    }
    pub(super) fn open_ui_publication(&mut self, key: &Key, generation: u64, session: u64) {
        if !self.records.get(&key.namespace).is_some_and(|record| {
            record
                .release
                .manifest
                .experiments
                .get("ui_update")
                .is_some_and(|contract| contract == CONTRACT)
        }) {
            return;
        }
        if !self
            .lifecycle
            .runtimes
            .get(&key.namespace)
            .is_some_and(|runtime| runtime.generation == generation)
        {
            return;
        }
        if self
            .ui_publications
            .get(key)
            .is_some_and(|channel| channel.generation == generation)
        {
            return;
        }
        let owner = OwnerContext::new(session, generation);
        let mut runtime = UiRuntime::default();
        let surfaces = (1..=16)
            .map(|id| runtime.open(owner, id).expect("fresh UI owner"))
            .collect();
        self.ui_publications.insert(
            key.clone(),
            Channel {
                generation,
                owner,
                runtime: Arc::new(Mutex::new(runtime)),
                grant: Grant {
                    contract: CONTRACT.into(),
                    session,
                    surfaces,
                    guards: Vec::new(),
                },
                controls: ControlQueue::default(),
                observers: Vec::new(),
                requests: BTreeMap::new(),
                staged: None,
                native_resources: BTreeMap::new(),
                canvas: None,
                canvas_pending: None,
                canvas_retained: Vec::new(),
                checks: Default::default(),
            },
        );
    }

    /// Conditions come from current host state, not values copied back from a guest declaration.
    fn ui_guards(&self, key: &Key) -> Vec<ViewGuard> {
        let document = self.active_document(key);
        let mut guards = vec![
            ViewGuard {
                stream: "document_opening".into(),
                version: document.map_or(0, |document| document.opening),
            },
            ViewGuard {
                stream: "document_revision".into(),
                version: document.map_or(0, |document| document.revision),
            },
            ViewGuard {
                stream: "layout".into(),
                version: self.layouts.get(key).map_or(0, |layout| layout.id),
            },
        ];
        for (index, version) in self
            .config
            .settings_revision(key.instance.project)
            .into_iter()
            .enumerate()
        {
            guards.push(ViewGuard {
                stream: format!("configuration_{index}"),
                version,
            });
        }
        if let Some(channel) = self.ui_publications.get(key) {
            guards.extend(channel.requests.iter().map(|(stream, version)| ViewGuard {
                stream: stream.clone(),
                version: *version,
            }));
        }
        guards
    }

    pub(super) fn ui_request(&mut self, key: &Key, event: &PluginEvent, token: u64) {
        let Some(channel) = self.ui_publications.get_mut(key) else {
            return;
        };
        let name = match event {
            PluginEvent::Ui { action, argument } => argument
                .get("pane")
                .and_then(serde_json::Value::as_str)
                .unwrap_or(action),
            PluginEvent::Command { id, .. } => id,
            _ => return,
        };
        channel.checks.invalidate();
        if name.len() > 192 {
            return;
        }
        let stream = format!("request:{name}");
        if channel.requests.len() < 32 || channel.requests.contains_key(&stream) {
            channel.requests.insert(stream, token);
        }
    }

    pub(super) fn ui_grant(&self, key: &Key) -> Option<Grant> {
        let mut grant = self.ui_publications.get(key)?.grant.clone();
        grant.guards = self.ui_guards(key);
        Some(grant)
    }

    /// Preparation, validation and acceptance happen on the supervisor. Native painting only holds
    /// a small frame lease and never rebuilds the guest declaration or waits for worker output.
    pub(super) fn publish_ui(
        &mut self,
        key: &Key,
        generation: u64,
        publication: Publication,
        user_action: bool,
    ) {
        if self.prepare_ui_canvas(key, generation, &publication) {
            return;
        }
        self.publish_prepared_ui(key, generation, publication, None, user_action);
    }

    fn publish_prepared_ui(
        &mut self,
        key: &Key,
        generation: u64,
        publication: Publication,
        candidate: Option<Result<canvas::Prepared, String>>,
        user_action: bool,
    ) {
        let guards = self.ui_guards(key);
        let Some(channel) = self
            .ui_publications
            .get_mut(key)
            .filter(|channel| channel.generation == generation)
        else {
            return;
        };
        let id = publication.transaction.id;
        if !channel.controls.can_accept()
            || publication.observe_presented && channel.observers.len() >= 64
        {
            channel.controls.busy(id);
            return;
        }
        let mut runtime = channel.runtime.lock().expect("UI publication lock");
        for guard in &guards {
            runtime
                .store_mut()
                .set_guard(channel.owner, guard.stream.clone(), guard.version);
        }
        let ticket = match runtime.submit(channel.owner, publication.transaction) {
            Ok(ticket) => ticket,
            Err(_) => {
                channel.controls.busy(id);
                return;
            }
        };
        let mut prepared = None;
        let mut prepared_canvas = None;
        let mut native_resources = channel.native_resources.clone();
        channel
            .canvas_retained
            .retain(|scene| scene.strong_count() > 0);
        runtime.accept_pending_checked(|scenes| {
            if let Some(Err(error)) = &candidate {
                return Err(error.clone());
            }
            if let Some(Ok(new)) = &candidate {
                let held: usize = channel
                    .canvas_retained
                    .iter()
                    .filter_map(std::sync::Weak::upgrade)
                    .map(|drawing| drawing.resource_bytes)
                    .sum();
                if held.saturating_add(new.drawing.resource_bytes) > 64 * 1024 * 1024 {
                    return Err("retained Canvas asset budget exceeded".into());
                }
            }
            let cached = candidate
                .as_ref()
                .and_then(|result| result.as_ref().ok())
                .or(channel.canvas.as_ref());
            if let Some(scene) = canvas::resolve(
                scenes,
                cached,
                self.layouts.get(key).map(|layout| layout.id),
            )? {
                prepared_canvas = Some(scene);
                native_resources.clear();
            } else {
                prepared = Some(prepare_panel(scenes, id, &mut native_resources)?);
            }
            Ok(())
        });
        let receipt = runtime
            .receipt(ticket)
            .expect("accepted queue produced receipt")
            .clone();
        let accepted = matches!(receipt, UiReceipt::Accepted { .. });
        channel.controls.receipt(receipt);
        if !accepted {
            return;
        }
        channel.native_resources = native_resources;
        if publication.observe_presented {
            channel.observers.push(ticket);
        }
        drop(runtime);
        let frame =
            PublishedFrame::capture(&channel.runtime).expect("accepted publication has a frame");
        let revision = frame.snapshot().epoch;
        if let Some(panel) = &mut prepared {
            panel.revision = revision;
            // The invocation, not a guest declaration or presentation receipt, authorizes navigation.
            if !user_action {
                panel.open_file = None;
            }
        }
        channel.canvas = prepared_canvas.clone();
        if candidate.is_some()
            && let Some(scene) = &channel.canvas
        {
            channel.canvas_retained.push(Arc::downgrade(&scene.drawing));
        }
        let drawing = prepared_canvas.as_ref().map(|scene| scene.drawing.clone());
        let source = super::super::Surface {
            publication: Some(frame),
            generation,
            revision,
            frame: Arc::new(GridSurface {
                title: "Plugin UI".into(),
                panel: prepared,
                canvas: prepared_canvas.map(|scene| (*scene.canvas).clone()),
                ..Default::default()
            }),
            drawing,
            draft: self.draft_for(key).cloned().unwrap_or_default(),
        };
        self.ui_publications
            .get_mut(key)
            .unwrap()
            .checks
            .accept(&source, guards);
        if self.installation.ready_candidates.contains(&key.namespace) {
            self.ui_publications.get_mut(key).unwrap().staged = Some(source);
        } else {
            self.view.surfaces.insert(key.clone(), source);
            self.changed = true;
        }
    }

    /// Receipts are control events delivered after the originating call ends. Painting observations
    /// are sent once on request; there is no second animation clock or per-frame guest callback.
    pub(super) fn advance_ui_publications(&mut self) {
        self.ui_publications.retain(|key, _| {
            self.lifecycle.wanted.contains_key(key)
                && self.projects.contains_key(&key.instance.project)
        });
        let mut ready = Vec::new();
        let draining: BTreeSet<_> = self
            .projects
            .keys()
            .copied()
            .filter(|project| self.is_draining(*project))
            .collect();
        for (key, channel) in &mut self.ui_publications {
            let live = self.lifecycle.runtimes.get(&key.namespace);
            if draining.contains(&key.instance.project)
                || live.is_none_or(|runtime| runtime.generation != channel.generation)
            {
                continue;
            }
            if !self.installation.ready_candidates.contains(&key.namespace)
                && let Some(source) = channel.staged.take()
            {
                self.view.surfaces.insert(key.clone(), source);
                self.changed = true;
            }
            let mut runtime = channel.runtime.lock().expect("UI publication lock");
            channel.observers.retain(|ticket| {
                if let Some(observation) = runtime.presentation(*ticket)
                    && channel
                        .controls
                        .observe(ticket.transaction_id(), observation.clone())
                {
                    false
                } else {
                    true
                }
            });
            if live.is_some_and(|runtime| {
                !runtime
                    .calls
                    .values()
                    .any(|call| call.instance == key.instance)
                    && runtime
                        .instances
                        .get(&key.instance)
                        .is_some_and(|live| live.opened && live.failure.is_none())
            }) && !self.installation.ready_candidates.contains(&key.namespace)
                && let Some(notice) = channel.controls.next_ready(|id| {
                    runtime.can_retry(channel.owner, id)
                        && channel.observers.len() < 64
                        && channel.canvas_pending.is_none()
                })
            {
                ready.push((key.clone(), notice));
            }
        }
        for (key, notice) in ready {
            if self.invoke_with_kind(
                key.clone(),
                PluginEvent::UiPublication {
                    notice: notice.clone(),
                },
                None,
                PREPARE_TIMEOUT,
                CallKind::UiControl,
                None,
            ) && let Some(channel) = self.ui_publications.get_mut(&key)
            {
                channel.controls.sent(&notice);
            }
        }
    }
}

/// Compile bounded shared primitive nodes into existing native components. Advanced resources use
/// dedicated adapters; unsupported kinds reject the whole candidate rather than drawing placeholders.
fn prepare_panel(
    scenes: &BTreeMap<SurfaceHandle, Arc<SurfaceScene>>,
    revision: u64,
    adapters: &mut BTreeMap<SurfaceHandle, panel::NativeResourceAdapter>,
) -> Result<panel::Panel, String> {
    adapters.retain(|handle, _| {
        scenes.get(handle).is_some_and(|scene| {
            scene
                .root
                .resources
                .get(&ResourceSlot::Content)
                .is_some_and(|resource| resource.kind == ResourceKind::NativePanel)
        })
    });
    if let Some((handle, scene)) = scenes.iter().find(|(_, scene)| {
        scene
            .root
            .resources
            .get(&ResourceSlot::Content)
            .is_some_and(|r| r.kind == ResourceKind::NativePanel)
    }) {
        if scenes.values().filter(|scene| !scene.hidden).count() > 1 {
            return Err("native panel bundle owns the complete workspace surface".into());
        }
        let mut panel = adapters.entry(*handle).or_default().prepare(scene)?;
        panel.closed |= scene.hidden;
        return Ok(panel);
    }
    let mut panel = panel::Panel {
        id: "ui-update".into(),
        revision,
        ..Default::default()
    };
    let mut children = Vec::new();
    for (handle, scene) in scenes.iter().filter(|(_, scene)| !scene.hidden) {
        children.push(panel::LayoutItem {
            size: panel::Size::Flex(1),
            node: prepare_node(*handle, &scene.root, scene, &mut panel)?,
        });
    }
    if children.is_empty() {
        panel.closed = true;
        panel.panes.push(panel::Pane {
            id: "empty".into(),
            title: String::new(),
            content: panel::Content::Label {
                text: String::new(),
            },
            on_focus: None,
            bindings: Vec::new(),
        });
        panel.layout = panel::Layout::Pane { id: "empty".into() };
    } else {
        panel.layout = panel::Layout::Split {
            axis: panel::Axis::Vertical,
            children,
        };
    }
    panel.validate()?;
    Ok(panel)
}

fn prepare_node(
    handle: SurfaceHandle,
    node: &NodeSpec,
    scene: &SurfaceScene,
    panel: &mut panel::Panel,
) -> Result<panel::Layout, String> {
    // A stable semantic node retains its native instance, while explicit Replace retires it.
    let id = format!(
        "{}:{}:{}",
        handle.id,
        scene.instance(&node.id).ok_or("missing node instance")?,
        node.id
    );
    if node.kind == NodeKind::Layout {
        if !node.resources.is_empty() || node.children.is_empty() {
            return Err("layout requires supported child declarations".into());
        }
        let children = node
            .children
            .iter()
            .map(|child| {
                Ok(panel::LayoutItem {
                    size: panel::Size::Flex(1),
                    node: prepare_node(handle, child, scene, panel)?,
                })
            })
            .collect::<Result<_, String>>()?;
        return Ok(panel::Layout::Split {
            axis: panel::Axis::Vertical,
            children,
        });
    }
    if panel.panes.len() >= 64 {
        return Err("native component budget exceeded".into());
    }
    let content = match node.kind {
        NodeKind::Label => panel::Content::Label {
            text: node.props.text.clone(),
        },
        NodeKind::Button => panel::Content::Buttons {
            items: vec![panel::MenuItem {
                label: node.props.text.clone(),
                action: node.props.action.clone().ok_or("button needs an action")?,
                disabled: !node.props.enabled,
                argument: serde_json::Value::Null,
            }],
        },
        NodeKind::Checkbox => panel::Content::List {
            rows: vec![panel::Row {
                id: node.id.clone(),
                text: node.props.text.clone(),
                disabled: !node.props.enabled,
                checkbox: Some(match node.props.checked.unwrap_or(CheckState::Unchecked) {
                    CheckState::Unchecked => panel::CheckState::Unchecked,
                    CheckState::Mixed => panel::CheckState::Mixed,
                    CheckState::Checked => panel::CheckState::Checked,
                }),
                ..Default::default()
            }]
            .into(),
            header: Vec::new(),
            selected: Some(node.id.clone()),
            on_select: None,
            on_activate: node.props.action.clone(),
            on_reach_end: None,
        },
        NodeKind::Editor => {
            let text = if let Some(reference) = node.resources.get(&ResourceSlot::Content) {
                match &scene
                    .resource(reference)
                    .ok_or("missing text resource")?
                    .content
                {
                    ResourceContent::Text(text) => text.clone(),
                    _ => return Err("unsupported editor resource".into()),
                }
            } else {
                node.props.text.clone()
            };
            panel::Content::Text {
                document: panel::TextDocument {
                    id: id.clone(),
                    revision: scene.sequence,
                    text,
                    read_only: true,
                    ..Default::default()
                }
                .into(),
            }
        }
        _ => return Err("node kind requires a dedicated resource adapter".into()),
    };
    let mut bindings = Vec::new();
    if node.props.enabled
        && let Some(action) = &node.props.action
    {
        let keys: &[&str] = match node.kind {
            NodeKind::Button => &["Enter"],
            NodeKind::Checkbox => &["Space", "Checkbox"],
            _ => &[],
        };
        bindings.extend(keys.iter().map(|key| panel::KeyBinding {
            key: (*key).into(),
            action: action.clone(),
            argument: serde_json::Value::Null,
        }));
    }
    panel.panes.push(panel::Pane {
        id: id.clone(),
        title: String::new(),
        content,
        on_focus: None,
        bindings,
    });
    Ok(panel::Layout::Pane { id })
}
