//! Derive shortcuts from the active Canvas declaration, preserving real event coordinates.
use super::*;
use crate::grid::workspace::plugins::{interaction::modifiers, native_panel::controls::segment};
use gpui::{Context, KeyDownEvent, MouseButton, MouseDownEvent, Pixels, Point, Window};
use nanobug::{
    commands::{Call, Repeat},
    shortcuts::bindings::{Keymap, Modifiers, Stroke},
};
use nanobug_plugin_sdk::canvas::{EventKind, KeyModifiers};
use serde_json::json;
use std::collections::BTreeMap;

const ORIGIN: &str = "canvas-control";

#[derive(Default)]
pub(in crate::grid::workspace::plugins) struct Controls {
    scene: Option<(Key, u64, u64)>,
    declarations: Vec<(String, String)>,
    assignments: Vec<Binding>,
    actions: BTreeMap<String, String>,
    event: Option<StrokeEvent>,
    point: Option<Point<Pixels>>,
}

struct StrokeEvent {
    command: String,
    key: String,
    modifiers: KeyModifiers,
    held: bool,
}

impl Workspace {
    pub(in crate::grid::workspace) fn legacy_shortcut_target(&self) -> Option<Arc<str>> {
        let surface = self.plugins.surface.accepted_legacy()?;
        let key = self.plugins.surface.key.as_ref()?;
        Some(
            format!(
                "{}:{}:{}",
                key.namespace, key.instance.module, surface.generation
            )
            .into(),
        )
    }

    /// Real pointer samples stay local to this synchronous invocation.
    pub(in crate::grid::workspace::plugins) fn activate_surface_hit(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if event.button != MouseButton::Left || self.painted_hit(event.position).is_none() {
            return;
        }
        self.plugins.legacy_controls.point = Some(event.position);
        self.run_user_command(HIT, json!({}), Call::user(Source::Pointer), window, cx);
        self.plugins.legacy_controls.point = None;
    }

    fn painted_hit(&self, point: Point<Pixels>) -> Option<(String, Value)> {
        let painted = self.plugins.surface.painted_legacy()?;
        if !painted.bounds.contains(&point)
            || painted.input.is_some_and(|bounds| bounds.contains(&point))
        {
            return None;
        }
        let offset = point - painted.bounds.origin;
        let (x, y) = (f32::from(offset.x), f32::from(offset.y));
        let hit = painted
            .surface
            .frame
            .canvas
            .as_ref()?
            .hits
            .iter()
            .rev()
            .find(|hit| {
                let [left, top, width, height] = hit.bounds;
                (left..left + width).contains(&x) && (top..top + height).contains(&y)
            })?;
        Some((hit.action.clone(), json!({"x":x,"y":y})))
    }

    pub(super) fn legacy_hit(&self, req: &Invocation, key: &Key) -> CommandResult<Action> {
        if !matches!(req.call.origin(), Origin::User(Source::Pointer)) {
            return Err(inactive());
        }
        let shown = self.current_legacy(key)?;
        let (action, argument) = self
            .plugins
            .legacy_controls
            .point
            .and_then(|point| self.painted_hit(point))
            .ok_or_else(inactive)?;
        Ok(Action::SurfaceAction {
            key: key.clone(),
            generation: shown.generation,
            revision: shown.revision,
            action,
            argument,
        })
    }

    /// Rebinding changes the reported physical key. Do not reconstruct an input from the old default.
    pub(in crate::grid::workspace) fn stage_surface_key(
        &mut self,
        event: Option<(&str, &KeyDownEvent)>,
    ) {
        let controls = &mut self.plugins.legacy_controls;
        controls.event = event.and_then(|(id, event)| {
            controls.actions.contains_key(id).then(|| StrokeEvent {
                command: id.into(),
                key: event.keystroke.key.clone(),
                modifiers: modifiers(event.keystroke.modifiers),
                held: event.is_held,
            })
        });
    }

    fn canvas_key_action(&self, req: &Invocation) -> CommandResult<Action> {
        let owner = self.active_legacy_owner(req)?;
        if !matches!(req.call.origin(), Origin::User(Source::Keyboard))
            || self.canvas_key_owner() != Some(owner)
            || self.accepts_native_text()
        {
            return Err(inactive());
        }
        let shown = self.current_legacy(owner)?;
        let controls = &self.plugins.legacy_controls;
        let event = controls
            .event
            .as_ref()
            .filter(|e| e.command == req.id)
            .ok_or_else(inactive)?;
        let action = controls.actions.get(&req.id).ok_or_else(inactive)?;
        let viewport = self.plugins.surface.viewport.ok_or_else(inactive)?.id;
        if !shown
            .frame
            .canvas
            .as_ref()
            .is_some_and(|scene| scene.interaction.declares(EventKind::KeyDown, action))
        {
            return Err(inactive());
        }
        Ok(Action::CanvasAction {
            key: owner.clone(),
            generation: shown.generation,
            revision: shown.revision,
            viewport,
            action: action.clone(),
            kind: EventKind::KeyDown,
            argument: json!({"event":EventKind::KeyDown,"key":event.key,"held":event.held,"modifiers":event.modifiers}),
        })
    }

    pub(in crate::grid::workspace::plugins) fn sync_surface_controls(&mut self) {
        let owner = self.canvas_key_owner().and_then(|key| {
            let surface = self.canvas_surface()?;
            (self.plugins.view.modules.get(key) == Some(&State::Ready)).then_some((
                key.clone(),
                surface.generation,
                surface.revision,
            ))
        });
        let old = &self.plugins.legacy_controls;
        if old.scene == owner {
            return;
        }
        let mut next = Controls {
            scene: owner,
            ..Default::default()
        };
        if let Some((key, _, _)) = &next.scene {
            let canvas = self
                .canvas_surface()
                .unwrap()
                .frame
                .canvas
                .as_ref()
                .unwrap();
            for binding in &canvas.interaction.keys {
                let m = binding.modifiers;
                let Ok(stroke) = Stroke::from_platform(
                    &binding.key,
                    Modifiers {
                        control: m.control,
                        alt: m.alt,
                        shift: m.shift,
                        platform: m.platform,
                        function: m.function,
                    },
                ) else {
                    continue;
                };
                let id = format!(
                    "surface.control.{}.{}.key.{}",
                    key.namespace,
                    segment(&key.instance.module),
                    segment(&binding.action)
                );
                next.actions.insert(id.clone(), binding.action.clone());
                next.declarations.push((id, stroke.into_string()));
            }
        }
        // Frame-only repaints preserve a pending multi-stroke shortcut in the same instance.
        if old
            .scene
            .as_ref()
            .zip(next.scene.as_ref())
            .is_some_and(|(a, b)| a.0 == b.0 && a.1 == b.1)
            && old.declarations == next.declarations
        {
            self.plugins.legacy_controls.scene = next.scene;
            return;
        }
        let registry = Arc::make_mut(&mut self.command_registry);
        for id in old.actions.keys() {
            registry.unregister(id);
        }
        next.actions.retain(|id, action| {
            let definition = Definition::new(action.clone(), TargetKind::Project)
                .permission(HIT)
                .sources([OriginKind::User])
                .risk(Risk::Medium)
                .repeat(Repeat::Allowed);
            registry
                .register_named::<NoArgs, ()>(
                    id,
                    definition,
                    |ws, req, _| ws.canvas_key_action(req).map(drop),
                    |ws, _, req, _| {
                        Execution::ready(ws.canvas_key_action(req).and_then(|action| {
                            ws.plugins
                                .send(action)
                                .then_some(())
                                .ok_or_else(|| Failure::unavailable("plugin_busy"))
                        }))
                    },
                )
                .is_ok()
        });
        for (id, stroke) in &next.declarations {
            if next.actions.contains_key(id)
                && let Ok(binding) = Binding::new(Layer::Plugin, stroke, id)
            {
                let mut binding = binding.when("host.canvas_keys").unwrap();
                binding.origin = Some(ORIGIN.into());
                binding.text = Some(false);
                next.assignments.push(binding);
            }
        }
        self.plugins.legacy_controls = next;
        self.reapply_surface_bindings();
    }

    pub(in crate::grid::workspace) fn reapply_surface_bindings(&mut self) {
        let map = self.keymap.resolver.map();
        let assignments = &self.plugins.legacy_controls.assignments;
        if assignments.is_empty() && !map.bindings().any(|b| b.origin.as_deref() == Some(ORIGIN)) {
            return;
        }
        let keys = assignments.iter().chain(
            map.bindings()
                .filter(|b| b.origin.as_deref() != Some(ORIGIN)),
        );
        self.keymap.resolver.replace(Keymap::new(keys.cloned()));
    }
}
