//! Bind versioned file-preview policy to editor-owned surface canvases and input.

#[cfg(all(test, windows))]
mod open_tests;
#[cfg(all(test, windows))]
mod tests;

use super::super::{Workspace, layout::Focus, layout_motion::PaneKey};
use crate::{
    grid::windows::editor::{EditorWindow, file_surface::SurfaceScene},
    ui::keys::normal_character,
};
use gpui::{Context, KeyDownEvent, MouseMoveEvent, Pixels, Point, ScrollEvent, Window, px};
use nanobug::{plugins::session::State, vim::Mode};
use std::{path::Path, sync::Arc};

impl Workspace {
    /// Share one immutable session snapshot across all embedded file surfaces in a paint.
    pub(in crate::grid::workspace) fn preview_session_view(
        &self,
    ) -> Arc<nanobug::plugins::session::View> {
        self.plugins.view.clone()
    }

    /// Check preview capability before opening `path`; denied files only queue a warning.
    pub(in crate::grid::workspace) fn allow_file_open(&mut self, path: &Path) -> bool {
        if !nanobug::document::is_preview_path(path) {
            return true;
        }
        let available = if let Some(session) = &self.plugins.session {
            session.can_preview_file(path)
        } else if let Some(options) = &self.plugins.options {
            options.can_preview_file(path)
        } else {
            Ok(false)
        };
        if available.unwrap_or(false) {
            return true;
        }
        self.warn_file_open(path);
        false
    }

    /// Resolve `source` before a split or Tabpage can change focus or topology.
    pub(in crate::grid::workspace) fn allow_split_file_open(
        &mut self,
        source: &super::super::projects::SplitDocument,
    ) -> bool {
        use super::super::projects::SplitDocument;
        let project = self.projects.active();
        let path = match source {
            SplitDocument::File(path, _) | SplitDocument::Include(Some(path), _, _) => {
                Some(path.as_path())
            }
            SplitDocument::SessionBuffer(number) => project
                .session_buffer(*number)
                .and_then(|buffer| buffer.vim.doc.path.as_deref()),
            SplitDocument::Current | SplitDocument::Include(None, _, _) => {
                project.editor.vim().doc.path.as_deref()
            }
            SplitDocument::SharedView(buffer) => buffer.vim.doc.path.as_deref(),
            SplitDocument::Alternate(index) => {
                let editor = &project.editor;
                let index = index.map(|index| index.saturating_sub(1)).or_else(|| {
                    editor
                        .alternate_buffer_id()
                        .and_then(|id| editor.buffer_index(id))
                });
                index
                    .and_then(|index| editor.buffers().get(index))
                    .and_then(|buffer| buffer.vim.doc.path.as_deref())
            }
            _ => None,
        }
        .map(Path::to_owned);
        path.is_none_or(|path| self.allow_file_open(&path))
    }

    /// Prepare every visible surface using only policy tied to its exact opening and file path.
    pub(in crate::grid::workspace) fn prepare_file_surfaces(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<SurfaceScene> {
        let now = self.scroll_epoch.elapsed().as_secs_f64();
        let mut scenes = Vec::new();
        for (pane, area) in self.editor_rects() {
            let bounds = EditorWindow::surface_area(area).pixels(self.metrics);
            let displayed = self.animate_pane_bounds(PaneKey::Editor(pane), bounds, true, true);
            let Some(project) = self.projects.active_project_mut() else {
                break;
            };
            let scope = project.plugin_scope;
            let Some(editor) = project.editor_by_id_mut(pane) else {
                continue;
            };
            if !editor.is_file_surface() {
                continue;
            }
            let doc = &editor.vim().doc;
            let policy =
                self.plugins
                    .view
                    .file_previews
                    .iter()
                    .find_map(|((key, opening), preview)| {
                        (key.instance.project == scope
                            && *opening == doc.opening
                            && preview.version == (doc.opening, doc.revision)
                            && doc.path.as_ref() == Some(&preview.path)
                            && self.plugins.view.modules.get(key) == Some(&State::Ready))
                        .then(|| self.plugins.view.preview_providers.get(key).cloned())
                        .flatten()
                    });
            let surface = editor.file_surface_mut().expect("surface buffer");
            surface.configure(policy);
            let mut scene = surface.prepare(bounds, now, window.scale_factor(), cx);
            scene.set_bounds(displayed);
            scenes.push(scene);
        }
        self.schedule_scroll(window, cx);
        scenes
    }

    /// Retire GPU resources for both file tabs and embedded plugin surfaces after paint.
    pub(in crate::grid::workspace) fn retain_surface_textures(
        &mut self,
        scenes: &[SurfaceScene],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let leases = scenes
            .iter()
            .filter_map(|scene| scene.lease.clone())
            .collect();
        let old = std::mem::replace(&mut self.surface_leases, leases);
        if old.iter().any(|item| {
            !self
                .surface_leases
                .iter()
                .any(|lease| Arc::ptr_eq(lease, item))
        }) {
            cx.background_executor()
                .spawn(async move { drop(old) })
                .detach();
        }
        let mut rasters = Vec::new();
        for texture in scenes.iter().filter_map(SurfaceScene::texture) {
            if !rasters.iter().any(|old| Arc::ptr_eq(old, &texture)) {
                rasters.push(texture);
            }
        }
        let retired: Vec<_> = std::mem::replace(&mut self.surface_rasters, rasters)
            .into_iter()
            .filter(|old| {
                !self
                    .surface_rasters
                    .iter()
                    .any(|live| Arc::ptr_eq(old, live))
            })
            .collect();
        if !retired.is_empty() {
            let weak = cx.weak_entity();
            window.on_next_frame(move |window, cx| {
                let _ = weak.update(cx, |workspace, _| {
                    for surface in retired {
                        if !workspace
                            .surface_rasters
                            .iter()
                            .any(|live| Arc::ptr_eq(&surface, live))
                        {
                            let _ = window.drop_image(surface);
                        }
                    }
                });
            });
        }
    }

    /// Request animation frames only for visible surface panes whose controls or frames are moving.
    pub(in crate::grid::workspace) fn file_surfaces_animating(&self) -> bool {
        if self.file_picker.is_some() || self.help.is_open() || self.plugin_popup_area().is_some() {
            return false;
        }
        let Some(project) = self.projects.active_project() else {
            return false;
        };
        self.editor_rects().iter().any(|(pane, _)| {
            project
                .editor_by_id(*pane)
                .and_then(EditorWindow::file_surface)
                .is_some_and(|surface| surface.animating())
        })
    }

    /// Surface commands precede normal Vim commands, while ':' still opens the shared command line.
    pub(in crate::grid::workspace) fn surface_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.help.is_open() || self.prefix.is_some() {
            return false;
        }
        let Some(project) = self.projects.active_project_mut() else {
            return false;
        };
        if project.focus != Focus::Editor
            || project.editor.vim().mode != Mode::Normal
            || !project.editor.is_file_surface()
        {
            return false;
        }
        let modifiers = event.keystroke.modifiers;
        if modifiers.control || modifiers.alt || modifiers.platform {
            return false;
        }
        let character = normal_character(&event.keystroke);
        let key = character.as_deref().unwrap_or(&event.keystroke.key);
        if matches!(key, ":" | "escape") {
            return false;
        }
        let surface = project.editor.file_surface_mut().expect("surface buffer");
        surface.key(key);
        self.schedule_scroll(window, cx);
        cx.notify();
        // Other printable editing commands are consumed so the surface never enters Insert mode.
        true
    }

    /// Forward wheel deltas to the surface under the mapped pointer, leaving neighboring text and keyboard focus intact.
    pub(in crate::grid::workspace) fn wheel_file_surface(
        &mut self,
        event: &ScrollEvent,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.modal_open() {
            return false;
        }
        let (x, y) = self.metrics.cell(event.position);
        let Some((pane, _)) = self.editor_at(x, y) else {
            return false;
        };
        let Some(surface) = self
            .projects
            .active_project_mut()
            .and_then(|project| project.editor_by_id_mut(pane))
            .and_then(EditorWindow::file_surface_mut)
        else {
            return false;
        };
        let delta = event.delta.pixel_delta(px(self.metrics.lh));
        surface.wheel([delta.x.into(), delta.y.into()]);
        self.schedule_scroll(window, cx);
        cx.notify();
        true
    }

    /// Start surface dragging after the owning pane has been focused and coordinates mapped.
    pub(in crate::grid::workspace) fn press_file_surface(
        &mut self,
        position: Point<Pixels>,
        area: crate::grid::render::Rect,
    ) -> bool {
        let bounds = EditorWindow::surface_area(area).pixels(self.metrics);
        let Some(surface) = self
            .projects
            .active_project_mut()
            .and_then(|project| project.editor.file_surface_mut())
        else {
            return false;
        };
        if bounds.contains(&position) && surface.matches_painted_bounds(bounds) {
            let local = position - bounds.origin;
            surface.press([local.x.into(), local.y.into()]);
        }
        true
    }

    /// Continue surface capture across pane boundaries, cancelling it when a modal takes input.
    pub(in crate::grid::workspace) fn drag_file_surface(
        &mut self,
        event: &MouseMoveEvent,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(project) = self.projects.active_project() else {
            return false;
        };
        if !project
            .editor
            .file_surface()
            .is_some_and(|surface| surface.dragging())
        {
            return false;
        }
        let blocked = self.modal_open();
        let translation = self.pane_translation(PaneKey::Editor(project.active_editor_id()));
        let bounds = EditorWindow::surface_area(self.active_editor_area()).pixels(self.metrics);
        let local = event.position - translation - bounds.origin;
        let surface = self
            .projects
            .active_mut()
            .editor
            .file_surface_mut()
            .expect("captured surface");
        if blocked || event.pressed_button != Some(gpui::MouseButton::Left) {
            surface.release();
        } else {
            surface.drag([local.x.into(), local.y.into()]);
        }
        cx.notify();
        true
    }
}
