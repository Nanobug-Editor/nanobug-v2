//! Bind versioned file-preview policy to editor-owned image canvases and input.

#[cfg(all(test, windows))]
mod tests;
#[cfg(all(test, windows))]
mod open_tests;

use super::super::{Workspace, layout::Focus, layout_motion::PaneKey};
use crate::{
    grid::windows::editor::{EditorWindow, image::ImageScene},
    ui::keys::normal_character,
};
use gpui::{Context, KeyDownEvent, MouseMoveEvent, Pixels, Point, ScrollEvent, Window, px};
use nanobug::{plugins::session::State, vim::Mode};
use nanobug_plugin_sdk::FilePreview;
use std::{path::Path, sync::Arc};

impl Workspace {
    /// Check preview capability before opening `path`; denied files only queue a warning.
    pub(in crate::grid::workspace) fn allow_file_open(&mut self, path: &Path) -> bool {
        if !nanobug::document::is_image_path(path) {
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

    /// Prepare every visible image using only policy tied to its exact opening and file path.
    pub(in crate::grid::workspace) fn prepare_image_previews(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<ImageScene> {
        let now = self.scroll_epoch.elapsed().as_secs_f64();
        let mut scenes = Vec::new();
        let mut rasters = Vec::new();
        for (pane, area) in self.editor_rects() {
            let bounds = EditorWindow::image_area(area).pixels(self.metrics);
            let displayed = self.animate_pane_bounds(PaneKey::Editor(pane), bounds, true, true);
            let Some(project) = self.projects.active_project_mut() else {
                break;
            };
            let scope = project.plugin_scope;
            let Some(editor) = project.editor_by_id_mut(pane) else {
                continue;
            };
            if !editor.is_image() {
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
                        .then_some(&preview.preview)
                    });
            let minimum = policy.map(|policy| match policy {
                FilePreview::Image { minimum_short_edge } => *minimum_short_edge,
            });
            let image = editor.image_mut().expect("image buffer");
            image.configure(minimum);
            let mut scene = image.prepare(bounds, now, window.scale_factor(), cx);
            scene.set_bounds(displayed);
            scenes.push(scene);
            if let Some(raster) = image.raster()
                && !rasters.iter().any(|live| Arc::ptr_eq(live, &raster))
            {
                rasters.push(raster);
            }
        }
        let retired: Vec<_> = std::mem::replace(&mut self.image_rasters, rasters)
            .into_iter()
            .filter(|old| !self.image_rasters.iter().any(|live| Arc::ptr_eq(old, live)))
            .collect();
        if !retired.is_empty() {
            let weak = cx.weak_entity();
            window.on_next_frame(move |window, cx| {
                let _ = weak.update(cx, |workspace, _| {
                    for image in retired {
                        if !workspace
                            .image_rasters
                            .iter()
                            .any(|live| Arc::ptr_eq(&image, live))
                        {
                            let _ = window.drop_image(image);
                        }
                    }
                });
            });
        }
        self.schedule_scroll(window, cx);
        scenes
    }

    /// Request animation frames only for visible image panes whose controls or frames are moving.
    pub(in crate::grid::workspace) fn image_previews_animating(&self) -> bool {
        if self.file_picker.is_some() || self.help.is_open() || self.plugin_popup_area().is_some() {
            return false;
        }
        let Some(project) = self.projects.active_project() else {
            return false;
        };
        self.editor_rects().iter().any(|(pane, _)| {
            project
                .editor_by_id(*pane)
                .and_then(EditorWindow::image)
                .is_some_and(|image| image.animating())
        })
    }

    /// Image commands precede normal Vim commands, while ':' still opens the shared command line.
    pub(in crate::grid::workspace) fn image_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.help.is_open() || self.prefix.is_some() {
            return false;
        }
        let now = self.scroll_epoch.elapsed().as_secs_f64();
        let Some(project) = self.projects.active_project_mut() else {
            return false;
        };
        if project.focus != Focus::Editor
            || project.editor.vim().mode != Mode::Normal
            || !project.editor.is_image()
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
        let image = project.editor.image_mut().expect("image buffer");
        image.key(key, now);
        self.schedule_scroll(window, cx);
        cx.notify();
        // Other printable editing commands are consumed so the image never enters Insert mode.
        true
    }

    /// Zoom the image under the mapped pointer, leaving neighboring text and keyboard focus intact.
    pub(in crate::grid::workspace) fn wheel_image_preview(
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
        let Some(image) = self
            .projects
            .active_project_mut()
            .and_then(|project| project.editor_by_id_mut(pane))
            .and_then(EditorWindow::image_mut)
        else {
            return false;
        };
        let delta = event.delta.pixel_delta(px(self.metrics.lh));
        let delta = if delta.y != px(0.) { delta.y } else { delta.x };
        image.wheel(
            delta.into(),
            self.scroll_epoch.elapsed().as_secs_f64(),
        );
        self.schedule_scroll(window, cx);
        cx.notify();
        true
    }

    /// Start image dragging after the owning pane has been focused and coordinates mapped.
    pub(in crate::grid::workspace) fn press_image_preview(
        &mut self,
        position: Point<Pixels>,
        area: crate::grid::render::Rect,
    ) -> bool {
        let bounds = EditorWindow::image_area(area).pixels(self.metrics);
        let Some(image) = self
            .projects
            .active_project_mut()
            .and_then(|project| project.editor.image_mut())
        else {
            return false;
        };
        if bounds.contains(&position) && image.matches_painted_bounds(bounds) {
            let local = position - bounds.origin;
            image.press(
                [local.x.into(), local.y.into()],
                self.scroll_epoch.elapsed().as_secs_f64(),
            );
        }
        true
    }

    /// Continue image capture across pane boundaries, cancelling it when a modal takes input.
    pub(in crate::grid::workspace) fn drag_image_preview(
        &mut self,
        event: &MouseMoveEvent,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(project) = self.projects.active_project() else {
            return false;
        };
        if !project.editor.image().is_some_and(|image| image.dragging()) {
            return false;
        }
        let blocked = self.modal_open();
        let translation = self.pane_translation(PaneKey::Editor(project.active_editor_id()));
        let bounds = EditorWindow::image_area(self.active_editor_area()).pixels(self.metrics);
        let local = event.position - translation - bounds.origin;
        let image = self
            .projects
            .active_mut()
            .editor
            .image_mut()
            .expect("captured image");
        if blocked || event.pressed_button != Some(gpui::MouseButton::Left) {
            image.release();
        } else {
            image.drag(
                [local.x.into(), local.y.into()],
                self.scroll_epoch.elapsed().as_secs_f64(),
            );
        }
        cx.notify();
        true
    }
}
