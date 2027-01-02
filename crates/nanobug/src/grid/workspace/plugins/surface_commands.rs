//! Commands for the retained legacy scene. Guest actions use the actual painted frame.
use super::{Action, Workspace};
use crate::grid::workspace::{command_bus::HostRegistry, input_fields};
use nanobug::{
    commands::{
        CommandResult, Definition, Execution, Failure, Invocation, NoArgs, Origin, OriginKind,
        Risk, Source, TargetKind,
    },
    plugins::session::{Key, State, Surface},
    shortcuts::bindings::{Binding, Layer},
};
use serde_json::Value;
use std::sync::Arc;

mod canvas;
pub(super) use canvas::Controls;

const SUBMIT: &str = "surface.submit";
const CLOSE: &str = "surface.close";
const HIT: &str = "surface.activate";
const RELEASE: &str = "surface.release_focus";
const TEXT: &str = "surface.text";
const PASTE: &str = "surface.paste";

#[derive(serde::Deserialize)]
struct FieldPosition {
    cursor: usize,
    extend: bool,
}

pub(in crate::grid::workspace) fn default_bindings(keys: &mut Vec<Binding>) {
    keys.extend(
        input_fields::edit_bindings(TEXT)
            .into_iter()
            .map(|b| b.focus("surface")),
    );
    keys.extend(input_fields::paste_bindings(PASTE).map(|b| b.focus("surface")));
    keys.push(
        Binding::new(Layer::Profile, "Escape", RELEASE)
            .unwrap()
            .when("host.canvas_keys")
            .unwrap(),
    );
    for (key, id) in [("Enter", SUBMIT), ("Escape", CLOSE)] {
        let mut binding = Binding::new(Layer::Profile, key, id)
            .unwrap()
            .focus("surface");
        binding.text = Some(true);
        keys.push(binding);
    }
}

pub(in crate::grid::workspace) fn register_commands(
    registry: &mut HostRegistry,
) -> CommandResult<()> {
    use nanobug::commands::{Parameter, Type};
    registry.register_named::<FieldPosition, ()>(
        "surface.place",
        Definition::new("commands.surface_place", TargetKind::Project)
            .permission("surface.text")
            .sources([OriginKind::User])
            .risk(Risk::Low)
            .parameter(Parameter::new("cursor", Type::Unsigned))
            .parameter(Parameter::new("extend", Type::Bool).default_value(false)),
        |ws, req, pos| {
            ws.active_legacy_field(req)?;
            if ws.plugins.protects_input() {
                return Err(inactive());
            }
            if !ws.plugins.surface.draft.is_char_boundary(pos.cursor) {
                return Err(Failure::failed("invalid_position"));
            }
            Ok(())
        },
        |ws, ui, _, pos| {
            let surface = &mut ws.plugins.surface;
            surface.field.place(&surface.draft, pos.cursor, pos.extend);
            ws.plugin_refresh(ui.window, ui.cx);
            Execution::success(())
        },
    )?;
    registry.register_named::<input_fields::FieldArgs, ()>(
        TEXT,
        input_fields::definition(TEXT, "panel_command.surface_text", TargetKind::Project),
        |ws, req, _| ws.active_legacy_field(req),
        |ws, ui, _, args| {
            ws.edit_plugin_field(args.action, args.extend);
            ws.plugin_refresh(ui.window, ui.cx);
            Execution::success(())
        },
    )?;
    registry.register_named::<NoArgs, ()>(
        PASTE,
        input_fields::paste_definition(PASTE, "panel_command.surface_paste", TargetKind::Project),
        |ws, req, _| ws.active_legacy_field(req),
        |ws, ui, _, _| {
            if let Some(text) = ui.cx.read_from_clipboard().and_then(|item| item.text()) {
                ws.plugin_commit(&text, ui.window, ui.cx);
            }
            Execution::success(())
        },
    )?;
    for (id, label, risk) in [
        (SUBMIT, "panel_command.surface_submit", Risk::Medium),
        (CLOSE, "panel_command.surface_close", Risk::Low),
        (HIT, "panel_command.surface_activate", Risk::Medium),
        (RELEASE, "panel_command.surface_release", Risk::Low),
    ] {
        registry.register_named::<NoArgs, ()>(
            id,
            Definition::new(label, TargetKind::Project)
                .permission(id)
                .sources([OriginKind::User])
                .risk(risk),
            |ws, req, _| {
                let key = ws.active_legacy_owner(req)?;
                match req.id.as_str() {
                    SUBMIT => {
                        ws.legacy_submit(key)?;
                    }
                    HIT => {
                        ws.legacy_hit(req, key)?;
                    }
                    RELEASE if ws.canvas_key_owner() != Some(key) => return Err(inactive()),
                    _ => {}
                }
                Ok(())
            },
            |ws, ui, req, _| {
                if req.id == RELEASE {
                    ws.clear_canvas_focus();
                } else if req.id != CLOSE {
                    let action = ws.active_legacy_owner(req).and_then(|key| {
                        if req.id == SUBMIT {
                            ws.legacy_submit(key)
                        } else {
                            ws.legacy_hit(req, key)
                        }
                    });
                    let action = match action {
                        Ok(action) => action,
                        Err(error) => return Execution::failure(error),
                    };
                    if !ws.plugins.send(action) {
                        return Execution::failure(Failure::unavailable("plugin_busy"));
                    }
                } else {
                    ws.close_plugin_surface();
                    ws.plugins.composition.clear();
                }
                ws.plugin_refresh(ui.window, ui.cx);
                Execution::success(())
            },
        )?;
    }
    Ok(())
}

fn inactive() -> Failure {
    Failure::unavailable("inactive_focus")
}

impl Workspace {
    fn active_legacy_field(&self, req: &Invocation) -> CommandResult<()> {
        self.active_legacy_owner(req)?;
        // A local draft remains editable while the guest handles a resize.
        input_fields::permit(
            self,
            req,
            self.plugins.surface.focused && self.displayed_plugin_surface().is_some(),
        )
    }

    fn active_legacy_owner(&self, req: &Invocation) -> CommandResult<&Key> {
        if req.call.chain().count() != 1
            || !req.call.interactive()
            || self.modal_open()
            || self.plugins.open
            || self.plugins.file_busy
            || self.native_overlay().is_some()
            || self.plugin_surface_area().is_none()
            || !(self.plugins.surface.focused
                || self.canvas_key_owner().is_some()
                || matches!(req.call.origin(), Origin::User(Source::Pointer)))
        {
            return Err(inactive());
        }
        let project = self.projects.active_project().ok_or_else(inactive)?;
        self.plugins
            .surface
            .key
            .as_ref()
            .filter(|key| {
                key.instance.project == project.plugin_scope
                    && req.target.project == Some(project.plugin_scope)
            })
            .ok_or_else(inactive)
    }

    fn current_legacy(&self, owner: &Key) -> CommandResult<Arc<Surface>> {
        let shown = self.plugins.surface.painted_legacy().ok_or_else(inactive)?;
        let accepted = self.current_plugin_surface().ok_or_else(inactive)?;
        let view = self.plugins.session.as_ref().ok_or_else(inactive)?.view();
        let current = view.surfaces.get(owner).ok_or_else(inactive)?;
        if view.modules.get(owner) != Some(&State::Ready)
            || ![accepted, current].iter().all(|surface| {
                surface.revision == shown.surface.revision
                    && surface.generation == shown.surface.generation
            })
            || self
                .plugin_surface_area()
                .is_none_or(|area| area.pixels(self.metrics) != shown.bounds)
        {
            return Err(inactive());
        }
        Ok(shown.surface)
    }

    fn legacy_submit(&self, owner: &Key) -> CommandResult<Action> {
        let shown = self.current_legacy(owner)?;
        if !self.plugins.surface.focused
            || !self.plugins.composition.is_empty()
            || !(shown.frame.input.is_some()
                || shown
                    .frame
                    .canvas
                    .as_ref()
                    .is_some_and(|scene| scene.has_input()))
        {
            return Err(inactive());
        }
        Ok(Action::SurfaceAction {
            key: owner.clone(),
            generation: shown.generation,
            revision: shown.revision,
            action: "submit".into(),
            argument: Value::Null,
        })
    }
}
