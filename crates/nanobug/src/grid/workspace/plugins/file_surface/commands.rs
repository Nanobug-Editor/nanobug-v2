//! A command always targets the focused, currently authorized surface.
//! A ready provider in another tab or another project is not a fallback.
use super::*;
use crate::grid::windows::editor::file_surface::FileSurface;
use nanobug::{
    commands::{CommandResult, Execution, Failure, Invocation, Ui},
    plugins::session::{Key, RegisteredCommand, View},
};
use nanobug_plugin_sdk::preview::Command;
use serde_json::{Value, json};

impl Workspace {
    fn preview_surface(&self, focus: &str) -> Option<&FileSurface> {
        match focus {
            "native" if self.native_overlay_focused() => self.native_overlay()?.focused_surface(),
            "editor" if !self.native_overlay_focused() => {
                let project = self.projects.active_project()?;
                (project.focus == Focus::Editor
                    && matches!(project.editor.vim().mode, Mode::Normal | Mode::Plain))
                .then(|| project.editor.file_surface())
                .flatten()
            }
            _ => None,
        }
    }

    fn preview_surface_mut(&mut self, embedded: bool) -> Option<&mut FileSurface> {
        if embedded {
            self.native_overlay_mut()?.focused_surface_mut()
        } else {
            self.projects
                .active_project_mut()?
                .editor
                .file_surface_mut()
        }
    }

    pub(in crate::grid::workspace) fn preview_input_id(&self, focus: &str) -> Option<Arc<str>> {
        let surface = self.preview_surface(focus)?;
        surface.command_provider()?;
        Some(surface.input_id())
    }

    fn preview_key<'a>(&self, focus: &str, view: &'a View) -> Option<&'a Key> {
        let surface = self.preview_surface(focus)?;
        let provider = surface.command_provider()?;
        let project = self.projects.active_project()?;
        let (key, _) = view.preview_providers.iter().find(|(key, p)| {
            key.instance.project == project.plugin_scope && Arc::ptr_eq(p, provider)
        })?;
        if view.modules.get(key) != Some(&State::Ready) {
            return None;
        }
        if focus == "editor" {
            let doc = &project.editor.vim().doc;
            let preview = view.file_previews.get(&(key.clone(), doc.opening))?;
            if preview.version != (doc.opening, doc.revision)
                || Some(&preview.path) != doc.path.as_ref()
            {
                return None;
            }
        }
        Some(key)
    }

    pub(in crate::grid::workspace) fn preview_fact(&self, focus: &str) -> Option<String> {
        let key = self.preview_key(focus, &self.plugins.view)?;
        Some(format!("preview.{}.{}", key.namespace, key.instance.module))
    }

    pub(in crate::grid::workspace::plugins) fn check_preview_command(
        &self,
        command: &RegisteredCommand,
        preview: &Command,
        invocation: &Invocation,
    ) -> CommandResult<()> {
        let unavailable = || Failure::unavailable("inactive_target");
        let context = self.shortcut_context();
        let embedded = context.focus == "native";
        if context.modal.is_some()
            || context.text
            || !preview.scope.accepts(embedded)
            || self.preview_key(context.focus, &self.plugins.view) != Some(command.key())
        {
            return Err(unavailable());
        }
        let live = self
            .plugins
            .session
            .as_ref()
            .ok_or_else(unavailable)?
            .view();
        if !command.is_current(&live)
            || self.preview_key(context.focus, &live) != Some(command.key())
        {
            return Err(Failure::unavailable("stale_plugin_command"));
        }
        if embedded {
            if self.history_view_active() {
                if !self.history_view_available(invocation.target.project) {
                    return Err(unavailable());
                }
            } else if !self.builtin_native_open() {
                let key = self.plugins.surface.key.as_ref().ok_or_else(unavailable)?;
                let shown = self
                    .plugins
                    .surface
                    .accepted_surface()
                    .ok_or_else(unavailable)?;
                if Some(key.instance.project) != invocation.target.project
                    || live.modules.get(key) != Some(&State::Ready)
                    || !live.surfaces.get(key).is_some_and(|frame| {
                        frame.generation == shown.generation
                            && frame.revision == shown.revision
                            && frame.frame.panel.as_ref().is_some_and(|panel| {
                                !panel.closed
                                    && self
                                        .native_overlay()
                                        .is_some_and(|p| p.frame().id == panel.id)
                            })
                    })
                {
                    return Err(unavailable());
                }
            }
        }
        Ok(())
    }

    pub(in crate::grid::workspace::plugins) fn invoke_preview_command(
        &mut self,
        command: &RegisteredCommand,
        ui: Ui<'_, '_, Self>,
    ) -> Execution {
        let embedded = self.native_overlay().is_some() && self.native_overlay_focused();
        if !self
            .preview_surface_mut(embedded)
            .is_some_and(|s| s.command(&command.declaration().id))
        {
            return Execution::failure(Failure::unavailable("inactive_target"));
        }
        self.schedule_scroll(ui.window, ui.cx);
        ui.cx.notify();
        Execution::success(Value::Null)
    }

    pub(in crate::grid::workspace) fn sync_preview_shortcuts(
        &mut self,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        if self.preview_surface("editor").is_none() && self.preview_surface("native").is_none() {
            return;
        }
        let context = self.shortcut_context();
        let Some(surface) = self.preview_surface(context.focus) else {
            return;
        };
        let generation = self.keymap_generation();
        if context.modal.is_some() || context.text || !surface.needs_shortcuts(generation, &context)
        {
            return;
        }
        let Some(key) = self.preview_key(context.focus, &self.plugins.view) else {
            return;
        };
        let embedded = context.focus == "native";
        let hints = self.command_hints_for(&context);
        let labels = self
            .plugins
            .registrations
            .iter()
            .filter(|(_, command)| {
                command.key() == key
                    && command
                        .declaration()
                        .preview
                        .as_ref()
                        .is_some_and(|p| p.scope.accepts(embedded))
            })
            .map(|(id, cmd)| (cmd.declaration().id.clone(), hints.keys(id, &json!({}))))
            .collect();
        if let Some(surface) = self.preview_surface_mut(embedded) {
            surface.set_shortcuts(generation, context, labels);
            self.schedule_scroll(window, cx);
            cx.notify();
        }
    }
}
