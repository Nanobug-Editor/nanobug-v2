//! Pointer hit testing, selection, pane resizing and wheel input.

mod commands;
mod header;
pub(super) use commands::register_commands;

#[cfg(all(test, windows))]
mod tests;

use super::{
    Workspace,
    editor_splits::{DividerHit, PaneId, SplitAxis},
    layout::{Focus, ShellWindow, pane_border_offsets},
    layout_motion::PaneKey,
};
use crate::grid::render::Rect;
use crate::grid::windows::editor::{EditorWindow, HeaderTarget, MarkdownPreview};
use gpui::{
    Bounds, ClickEvent, Context, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels,
    Point, ScrollEvent, Window, px,
};
use nanobug::animation::scroll::ScrollInput;
use nanobug::commands::{Call, Host, Source, Target, TargetKind};
use nanobug::shortcuts::editor as editor_keys;

/// Divider that owns a pointer resize until the left button is released.
#[derive(Clone, Copy)]
pub(super) enum PaneResize {
    /// Explorer divider and the signed correction from the pressed cell to its seam.
    Explorer(isize),
    /// Settings tree/form divider, independent of the active project's Explorer width.
    Settings(isize),
    /// Split divider and the signed correction along its resize axis.
    Editor(DividerHit, isize),
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct PreviewIdentity {
    pane: PaneId,
    document: (u64, u64),
}

/// Apply the mouse-down `correction` to `cell` along `axis`, preserving the grab position.
fn resize_cell(axis: SplitAxis, cell: (usize, usize), correction: isize) -> (usize, usize) {
    let (x, y) = cell;
    match axis {
        SplitAxis::Columns => (x.saturating_add_signed(correction), y),
        SplitAxis::Rows => (x, y.saturating_add_signed(correction)),
    }
}

/// Tracks Markdown links in the final painted preview and the current left-button gesture.
#[derive(Default)]
pub(super) struct MarkdownPointer {
    /// Geometry for the frame currently shown to the user.
    painted: Vec<PaintedMarkdownLinks>,
    /// Source identity, destination and position at the start of a click.
    pressed: Option<(PreviewIdentity, String, Point<Pixels>)>,
    /// A hit confirmed against both the pressed document and the displayed revision.
    pub(super) confirmed: Option<String>,
    /// Whether the most recent render assigned the pointing-hand cursor.
    hovering: bool,
}

/// A preview and the overlay bounds that can cover its links.
struct PaintedMarkdownLinks {
    /// Pane whose buffer produced the preview.
    pane: PaneId,
    /// Opening identity of the source buffer.
    document: (u64, u64),
    /// Layout used to paint this frame, including the fractional scroll position.
    preview: MarkdownPreview,
    /// Bounds of contextual overlays above the preview.
    blockers: [Option<Bounds<Pixels>>; 3],
}

impl Workspace {
    /// Publish the visible preview and its overlays. Return whether to paint a hand cursor.
    pub(super) fn set_painted_markdown_preview(
        &mut self,
        previews: Vec<(PaneId, MarkdownPreview)>,
        blockers: [Option<Bounds<Pixels>>; 3],
        window: &Window,
    ) -> bool {
        self.markdown_pointer.painted = previews
            .into_iter()
            .filter_map(|(pane, preview)| {
                self.projects.active_project()?.editor_by_id(pane)?;
                Some(PaintedMarkdownLinks {
                    pane,
                    document: preview.document_version(),
                    preview,
                    blockers,
                })
            })
            .collect();
        let hovering =
            window.is_window_hovered() && self.markdown_link_at(window.mouse_position()).is_some();
        self.markdown_pointer.hovering = hovering;
        hovering
    }

    /// Request a frame when the pointer enters or leaves a visible link.
    pub(super) fn update_markdown_pointer(
        &self,
        position: Option<Point<Pixels>>,
        cx: &mut Context<Self>,
    ) {
        let hovering = position.is_some_and(|position| self.markdown_link_at(position).is_some());
        if hovering != self.markdown_pointer.hovering {
            cx.notify();
        }
    }

    /// Resolve a painted link at `position` when its preview still owns that area.
    pub(super) fn markdown_link_at(
        &self,
        position: Point<Pixels>,
    ) -> Option<(PreviewIdentity, &str)> {
        if self.modal_open() {
            return None;
        }
        let (x, y) = self.metrics.cell(self.pane_pointer_position(position));
        let (pane, area) = self.editor_at(x, y)?;
        let painted = self
            .markdown_pointer
            .painted
            .iter()
            .find(|painted| painted.pane == pane)?;
        let editor = self.projects.active_project()?.editor_by_id(pane)?;
        if (editor.vim().doc.opening, editor.vim().doc.revision) != painted.document
            || !self
                .animate_pane_bounds(
                    PaneKey::Editor(pane),
                    editor.markdown_preview_area(area)?.pixels(self.metrics),
                    true,
                    true,
                )
                .contains(&position)
            || painted
                .blockers
                .iter()
                .flatten()
                .any(|bounds| bounds.contains(&position))
        {
            return None;
        }
        painted.preview.link_at(position).map(|link| {
            (
                PreviewIdentity {
                    pane,
                    document: painted.document,
                },
                link,
            )
        })
    }

    /// No modal currently offers pointer close controls.
    pub(super) fn corner_controls_at(&self, _position: Point<Pixels>) -> Option<ShellWindow> {
        None
    }

    /// Update the corner controls through `cx` when the hovered `target` changes.
    pub(super) fn set_controls_hover(
        &mut self,
        target: Option<ShellWindow>,
        cx: &mut Context<Self>,
    ) {
        if self.hovered_controls != target {
            self.hovered_controls = target;
            if self.help.is_open() {
                self.refresh_help_panels(cx);
            } else {
                self.refresh_panels(cx);
            }
            cx.notify();
        }
    }

    /// Activate `target`'s close button from `event` and repaint `window` through `cx`.
    pub(super) fn click_close_button(
        &mut self,
        target: ShellWindow,
        event: &ClickEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // After a pane expands, its close button can be under the second press of a double click.
        if self.hovered_controls != Some(target)
            || matches!(event, ClickEvent::Mouse(click) if click.down.click_count > 1)
        {
            return;
        }
        if target == ShellWindow::ShortcutHelp {
            self.help_click("shortcuts.close", serde_json::json!({}), window, cx);
        } else {
            self.close_grid_window(target, window, cx);
            self.sync(window, cx);
        }
        cx.stop_propagation();
    }

    /// Use `event` to select or activate an item, place the editor cursor, or begin resizing.
    /// `window` and `cx` update the focus and repaint the selected viewport.
    pub(super) fn mouse_down(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.press_macro_stop(event, window, cx) {
            cx.stop_propagation();
            return;
        }
        #[cfg(windows)]
        if self.system_control_at(event.position) {
            return;
        }
        if self.command_prompt.is_some() {
            self.press_command_prompt(event, window, cx);
            cx.stop_propagation();
            return;
        }
        if self.palette.is_some() {
            self.press_palette(event, window, cx);
            cx.stop_propagation();
            return;
        }
        if self.press_project_trust(event, window, cx) {
            cx.stop_propagation();
            return;
        }
        if self.manager_dialog.is_some() {
            self.press_manager_dialog(event, window, cx);
            cx.stop_propagation();
            return;
        }
        if event.button == MouseButton::Left
            && event.click_count == 1
            && !self.modal_open()
            && (self.hit_restricted_badge(event.position)
                || self.hit_restricted_notice(event.position))
        {
            self.run_user_command(
                "trust.manage",
                serde_json::json!({}),
                nanobug::commands::Call::user(nanobug::commands::Source::Pointer),
                window,
                cx,
            );
            cx.stop_propagation();
            return;
        }
        if let Some(settings) = &self.settings {
            // Give a new confirmation the first press only, before testing the divider or rail.
            if settings.confirming_cleanup() {
                if event.click_count == 1 {
                    self.click_settings(event.position, window, cx);
                }
            } else if event.button == MouseButton::Left
                && let Some((column, bounds)) = self.settings_divider()
                && bounds.contains(&event.position)
            {
                let correction = column as isize - self.metrics.cell(event.position).0 as isize;
                self.pane_resize = Some(PaneResize::Settings(correction));
                cx.notify();
            } else if !self.activity_down(event.position, cx) {
                self.click_settings(event.position, window, cx);
            }
            cx.stop_propagation();
            return;
        }
        if self.vim_menu.is_some() {
            self.click_vim_menu(event.position, window, cx);
            cx.stop_propagation();
            return;
        }
        // The history layout starts at column zero. Hit-test the rail before cell conversion.
        if self.file_history.window.is_some() && self.activity_down(event.position, cx) {
            cx.stop_propagation();
            return;
        }
        if (self.builtin_native_open()
            || self
                .native_overlay()
                .is_some_and(|panel| panel.context_open()))
            && self.native_plugin_click(event, window, cx)
        {
            cx.stop_propagation();
            return;
        }
        if let Some(area) = self.command_window_area() {
            self.dismiss_sequence_hint(cx);
            let (x, y) = self.metrics.cell(event.position);
            if EditorWindow::body(area).contains(x, y)
                && let Some(history) = &mut self.command_window
            {
                history
                    .editor
                    .press(event.position, area, self.metrics, &self.spacing);
                self.sync(window, cx);
            } else {
                self.sync_text_input(window, cx);
            }
            cx.stop_propagation();
            return;
        }
        self.markdown_pointer.pressed = None;
        if self.cancel_layout_drag() {
            self.sync(window, cx);
        }
        self.layout_history.boundary();
        self.pane_resize = None;
        self.dismiss_definition_hover(cx);
        self.refresh_hover_cursor(window, cx);
        if let Some((menu, ..)) = self.completion_menu(window)
            && let Some(index) = menu.hit(event.position, self.metrics)
        {
            self.run_user_command(
                "completion.accept",
                serde_json::json!({"index":index}),
                Call::user(Source::Pointer),
                window,
                cx,
            );
            cx.stop_propagation();
            return;
        }
        self.dismiss_completion(cx);
        if self.activity_down(event.position, cx) {
            cx.stop_propagation();
            return;
        }
        if self.plugin_click(event, window, cx) {
            cx.stop_propagation();
            return;
        }
        #[cfg(feature = "plugin-probe")]
        if self.probe_click(event.position, window, cx) {
            cx.stop_propagation();
            return;
        }
        #[cfg(windows)]
        if event.position.y < self.native_caption_height() {
            // GPUI forwards caption presses here before Windows starts its native move.
            return;
        }
        // The recent picker commits pending text after capturing the row under the pointer.
        if self.projects.start().is_none() || self.shortcut_modal() != Some("recent") {
            self.dismiss_sequence_hint(cx);
        }
        if let Some(manager) = self
            .projects
            .active_project_mut()
            .and_then(|project| project.manager.as_mut())
        {
            manager.clear_count();
        }
        if self.press_editor_close(event, window, cx)
            || self.press_remove_recent_project(event, window, cx)
            || self.press_language_picker(event.position, window, cx)
        {
            cx.stop_propagation();
            return;
        }
        if self.help.is_open() {
            let area = self.help_layout();
            if let Some((row, top)) = self.help.hit(event.position, area, self.metrics) {
                self.help_click(
                    "shortcuts.select",
                    serde_json::json!({"row":row,"top":top}),
                    window,
                    cx,
                );
            }
            cx.stop_propagation();
            return;
        }
        window.focus(&self.focus_handle, cx);
        self.cursor
            .update(cx, |cursor, cx| cursor.activity(window, cx));
        if self.file_picker.is_some() {
            self.press_file_picker(event, window, cx);
            cx.stop_propagation();
            return;
        }
        let (x, y) = self.metrics.cell(event.position);
        if let Some((divider, correction)) = self.editor_divider_at(event.position) {
            self.start_layout_drag(PaneResize::Editor(divider, correction));
            self.set_controls_hover(None, cx);
            cx.notify();
            cx.stop_propagation();
            return;
        }
        if let Some((axis, seam)) = self.explorer_divider()
            && self
                .animated_divider_bounds(self.editor_dividers().len(), axis, seam)
                .contains(&event.position)
        {
            let correction = match axis {
                SplitAxis::Columns => seam.x as isize - x as isize,
                SplitAxis::Rows => seam.y as isize - y as isize,
            };
            self.start_layout_drag(PaneResize::Explorer(correction));
            self.set_controls_hover(None, cx);
            cx.notify();
            cx.stop_propagation();
            return;
        }
        let physical_position = event.position;
        let mapped = MouseDownEvent {
            position: self.pane_pointer_position(event.position),
            ..event.clone()
        };
        let event = &mapped;
        let (x, y) = self.metrics.cell(event.position);
        if let Some((pane, target)) = self.editor_header_target(event.position) {
            match target {
                HeaderTarget::Close(id) => {
                    if event.click_count == 1 {
                        self.close_editor_title(pane, id, window, cx);
                    }
                }
                HeaderTarget::Buffer(id) | HeaderTarget::Overflow(id) => {
                    self.pointer_tab_command(
                        pane,
                        id,
                        "buffer.select",
                        serde_json::json!({}),
                        window,
                        cx,
                    );
                }
            }
            cx.stop_propagation();
            return;
        }
        let editor_hit = self.editor_at(x, y);
        let tree = self.layout.tree;
        let filter_click = event.click_count == 1
            && y == tree.y
            && tree.contains(x, y)
            && crate::grid::windows::manager::ManagerWindow::filter_button(
                tree,
                &self.spacing,
                self.explorer_filter_key().as_deref(),
            )
            .is_some_and(|(_, slot)| slot.contains(&(x - tree.x)));
        let Some(project) = self.projects.active_project_mut() else {
            self.press_start_page(event, window, cx);
            cx.stop_propagation();
            return;
        };
        let first_click = project
            .manager
            .as_mut()
            .and_then(|manager| manager.take_click());
        if project.manager.is_some() && self.layout.tree.contains(x, y) {
            if project.focus != Focus::Manager
                && self
                    .execute_command(
                        "workspace.focus",
                        serde_json::json!({"direction":"explorer"}),
                        Call::user(Source::Pointer),
                        window,
                        cx,
                    )
                    .into_ready()
                    .is_none_or(|r| r.is_err())
            {
                return;
            }
            if filter_click {
                self.run_user_command(
                    "explorer.filter",
                    serde_json::json!({}),
                    Call::user(Source::Pointer),
                    window,
                    cx,
                );
                return;
            }
            let manager = self
                .projects
                .active_mut()
                .manager
                .as_mut()
                .expect("visible Explorer");
            if let Some(selection) = manager.press(
                &MouseDownEvent {
                    position: physical_position,
                    ..event.clone()
                },
                self.layout.tree,
                self.metrics,
                first_click,
                self.scroll_epoch.elapsed().as_secs_f64(),
            ) {
                let call = Call::user(Source::Pointer);
                if self
                    .execute_command(
                        "explorer.select",
                        serde_json::json!({"row":selection.row}),
                        call.clone(),
                        window,
                        cx,
                    )
                    .into_ready()
                    .is_some_and(|r| r.is_ok())
                    && selection.activate
                {
                    self.run_user_command(
                        "explorer.activate",
                        serde_json::json!({}),
                        call,
                        window,
                        cx,
                    );
                }
                return;
            }
        } else if let Some((pane, area)) = editor_hit {
            if (project.focus != Focus::Editor || project.active_editor_id() != pane)
                && self
                    .execute_command(
                        "workspace.focus",
                        serde_json::json!({"pane":pane}),
                        Call::user(Source::Pointer),
                        window,
                        cx,
                    )
                    .into_ready()
                    .is_none_or(|r| r.is_err())
            {
                return;
            }
            if y == area.y || y == area.y + area.h - 1 {
                self.sync(window, cx);
                return;
            }
            if let Some(terminal) = self.projects.active().editor.terminal() {
                let viewport = EditorWindow::terminal_viewport(area);
                let (column, row) = viewport.metrics(self.metrics).cell(event.position);
                if viewport.cells.contains(column, row) {
                    let metrics = viewport.metrics(self.metrics);
                    let column = (f32::from(event.position.x - metrics.origin.x) / metrics.cw
                        - viewport.cells.x as f32
                        + terminal.columns().fraction())
                    .floor()
                    .max(0.) as usize;
                    let row = (f32::from(event.position.y - metrics.origin.y) / metrics.lh
                        - viewport.cells.y as f32
                        + terminal.scroll().fraction())
                    .floor()
                    .max(0.) as usize;
                    if let Ok(target) = self.resolve(
                        TargetKind::Document,
                        &Target {
                            pane: Some(pane),
                            ..Default::default()
                        },
                    ) {
                        self.run_user_command(
                            "terminal.place_cursor",
                            serde_json::json!({"column":column,"row":row}),
                            Call::user(Source::Pointer).with_target(target),
                            window,
                            cx,
                        );
                    }
                    return;
                }
                self.sync(window, cx);
                return;
            }
            if self.press_file_surface(event.position, area) {
                self.sync(window, cx);
                return;
            }
            if self
                .projects
                .active()
                .editor
                .markdown_preview_area(area)
                .is_some_and(|area| area.contains(x, y))
            {
                if event.click_count == 1
                    && let Some((document, destination)) = self.markdown_link_at(physical_position)
                {
                    self.markdown_pointer.pressed =
                        Some((document, destination.to_owned(), physical_position));
                }
            } else {
                self.press_source(event.position, area, window, cx);
                if event.click_count == 2 && self.open_result_at_pointer(window, cx) {
                    return;
                }
            }
        }
        self.sync(window, cx);
    }

    /// Identify the editor title at pane-mapped `position`, following its painted border offsets.
    pub(super) fn editor_header_target(
        &self,
        position: Point<Pixels>,
    ) -> Option<(PaneId, HeaderTarget)> {
        let project = self.projects.active_project()?;
        let panes = self.workspace_pane_areas();
        self.editor_rects().into_iter().find_map(|(pane, area)| {
            let top = pane_border_offsets(area, &panes, self.metrics).0;
            let position = position - gpui::point(px(0.), top);
            if !EditorWindow::grid_window(area)
                .title()
                .pixels(self.metrics)
                .contains(&position)
            {
                return None;
            }
            project
                .editor_by_id(pane)?
                .header(area, &self.spacing, self.layout.visible_cols)
                .target_at_position(position, self.metrics)
                .map(|target| (pane, target))
        })
    }

    /// Close the title under a middle-click, preserving Canvas input outside the title.
    pub(super) fn middle_mouse_down(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let physical_event = event;
        let mapped = MouseDownEvent {
            position: self.pane_pointer_position(event.position),
            ..event.clone()
        };
        let event = &mapped;
        if self.command_prompt.is_some()
            || self.palette.is_some()
            || self.settings.is_some()
            || self.vim_menu.is_some()
        {
            cx.stop_propagation();
            return;
        }
        self.dismiss_definition_hover(cx);
        self.refresh_hover_cursor(window, cx);
        self.dismiss_completion(cx);
        if !self.modal_open()
            && self.projects.active_project().is_some_and(|project| {
                project.focus == Focus::Editor && project.editor.vim().awaits_bracket_paste()
            })
            && EditorWindow::body(self.active_editor_area())
                .pixels(self.metrics)
                .contains(&event.position)
        {
            let id = if self.projects.active().editor.vim().command_position() == "[" {
                "vim.bracket.previous_put"
            } else {
                "vim.bracket.next_put"
            };
            self.execute_command(
                id,
                serde_json::json!({}),
                Call::user(Source::Pointer),
                window,
                cx,
            );
            self.sync(window, cx);
            cx.stop_propagation();
            return;
        }
        if event.click_count == 1 && self.middle_close_title(event.position, window, cx) {
            cx.stop_propagation();
            return;
        }
        if self.plugin_canvas_down(physical_event) {
            cx.stop_propagation();
        }
    }

    /// Let the topmost modal own title presses.
    fn middle_close_title(
        &mut self,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.plugin_popup_area().is_some() || self.docked_plugins() {
            return self.middle_close_plugin_title(position, window, cx);
        }
        if self.help.is_open() {
            return true;
        }
        let popup_title = |area| {
            self.popup_panel
                .read(cx)
                .title_at(area, position, self.metrics)
        };
        if let Some(area) = self.project_trust_area() {
            let hit = popup_title(area);
            if hit {
                self.cancel_project_trust(Source::Pointer, window, cx);
            }
            return hit;
        }
        if let Some(area) = self.editor_close_area() {
            let hit = popup_title(area);
            if hit {
                self.cancel_editor_close(Source::Pointer, window, cx);
            }
            return hit;
        }
        if let Some(area) = self.remove_recent_project_area() {
            let hit = popup_title(area);
            if hit {
                self.finish_remove_recent_project(false, window, cx);
            }
            return hit;
        }
        if let Some(area) = self.language_picker_area() {
            let hit = popup_title(area);
            if hit {
                self.request_locale(None, nanobug::commands::Source::Pointer, window, cx);
            }
            return hit;
        }
        if let Some(area) = self.file_picker_prompt_area() {
            let hit = popup_title(area);
            if hit {
                self.picker_response(false, Source::Pointer, window, cx);
            }
            return hit;
        }
        if let Some(session) = &self.file_picker {
            let hit = session.panel.read(cx).title_at(
                self.file_picker_layout().area,
                position,
                self.metrics,
            );
            if hit {
                self.run_user_command(
                    "picker.close",
                    serde_json::json!({}),
                    Call::user(Source::Pointer),
                    window,
                    cx,
                );
            }
            return hit;
        }
        if self.plugins.open {
            return self.middle_close_plugin_title(position, window, cx);
        }
        if self.plugins.file_busy {
            return false;
        }
        if let Some(area) = self.sequence_hint_area()
            && area.pixels(self.metrics).contains(&position)
        {
            let hit = popup_title(area);
            if hit {
                self.dismiss_sequence_hint(cx);
                self.sync_text_input(window, cx);
            }
            return hit;
        }
        if let Some(area) = self.plugin_surface_area()
            && area.pixels(self.metrics).contains(&position)
        {
            let hit = self
                .plugin_panel()
                .read(cx)
                .title_at(area, position, self.metrics);
            if hit {
                let command = if self.native_overlay().is_some() {
                    "panel.close"
                } else {
                    "surface.close"
                };
                self.run_user_command(
                    command,
                    serde_json::json!({}),
                    Call::user(Source::Pointer),
                    window,
                    cx,
                );
            }
            return hit;
        }
        if self.projects.start().is_some() {
            return self.middle_close_start_title(position, window, cx);
        }
        if self
            .manager_chrome
            .read(cx)
            .title_at(self.layout.tree, position, self.metrics)
        {
            self.close_grid_window(ShellWindow::Pane(Focus::Manager), window, cx);
            self.sync(window, cx);
            return true;
        }
        let Some((pane, id)) = self.editor_title_at(position) else {
            return false;
        };
        self.close_editor_title(pane, id, window, cx);
        true
    }

    /// Match file title cells after the same seam offset used to paint stacked panes.
    fn editor_title_at(&self, position: Point<Pixels>) -> Option<(PaneId, u64)> {
        let (pane, target) = self.editor_header_target(position)?;
        match target {
            HeaderTarget::Buffer(id) | HeaderTarget::Close(id) => Some((pane, id)),
            HeaderTarget::Overflow(_) => None,
        }
    }

    /// Use the same clipped, animated target as a left click.
    pub(super) fn update_tab_close_hover(
        &mut self,
        position: Option<Point<Pixels>>,
        cx: &mut Context<Self>,
    ) {
        let target = position.and_then(|position| {
            if !self.appearance.tab_close_buttons || self.modal_open() || self.pane_resize.is_some()
            {
                return None;
            }
            let (pane, HeaderTarget::Close(id)) = self.editor_header_target(position)? else {
                return None;
            };
            Some((pane, id))
        });
        if self.hovered_tab_close != target {
            self.hovered_tab_close = target;
            self.refresh_panels(cx);
            cx.notify();
        }
    }

    /// Update close button hover from `event` or continue resizing or selection in `window`.
    pub(super) fn mouse_move(
        &mut self,
        event: &MouseMoveEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.update_tab_close_hover(Some(event.position), cx);
        if self.activity_move(event, cx) || self.drag_file_surface(event, cx) {
            cx.stop_propagation();
            return;
        }
        if self.settings.is_some() {
            if let Some(PaneResize::Settings(correction)) = self.pane_resize {
                if event.dragging() {
                    self.resize_settings(event.position, correction, window, cx);
                } else {
                    self.pane_resize = None;
                    cx.notify();
                }
                cx.stop_propagation();
            }
            return;
        }
        if self.vim_menu.is_some() {
            self.hover_vim_menu(event.position, window, cx);
            cx.stop_propagation();
            return;
        }
        if self.hover_native_context_menu(event.position, window, cx) {
            cx.stop_propagation();
            return;
        }
        if let Some(area) = self.command_window_area()
            && let Some(history) = &mut self.command_window
        {
            if event.pressed_button != Some(MouseButton::Left) {
                history.editor.stop_drag();
            } else if history
                .editor
                .drag(event.position, area, self.metrics, &self.spacing)
            {
                self.sync(window, cx);
            }
            cx.stop_propagation();
            return;
        }
        if let Some(PaneResize::Editor(divider, correction)) = self.pane_resize {
            if event.pressed_button == Some(MouseButton::Left) && !self.modal_open() {
                let (x, y) =
                    resize_cell(divider.axis, self.metrics.cell(event.position), correction);
                if self.move_editor_divider(divider, x, y) {
                    self.sync(window, cx);
                }
                cx.stop_propagation();
                return;
            }
            if self.cancel_layout_drag() {
                self.sync(window, cx);
            }
            cx.notify();
        }
        self.update_markdown_pointer(Some(event.position), cx);
        if self.file_picker.is_some() {
            if !self.help.is_open() && !self.small_modal_open() {
                let area = self.file_picker_layout().preview_editor_area();
                if let Some(editor) = self
                    .file_picker
                    .as_mut()
                    .and_then(|session| session.focused_editor_mut())
                {
                    if !event.dragging() {
                        editor.stop_drag();
                    } else if editor.drag(event.position, area, self.metrics, &self.spacing) {
                        self.sync(window, cx);
                        return;
                    }
                }
            }
            self.set_controls_hover(self.corner_controls_at(event.position), cx);
            return;
        }
        if self.drag_native_plugin(event, window, cx) || self.drag_plugin_field(event, window, cx) {
            cx.stop_propagation();
            return;
        }
        let active_area = self.active_editor_area();
        let content_position = if let Some(project) = self.projects.active_project()
            && project.editor.is_dragging()
        {
            // Selection remains owned by the pressed editor even across another moving pane.
            event.position - self.pane_translation(PaneKey::Editor(project.active_editor_id()))
        } else {
            self.pane_pointer_position(event.position)
        };
        if !event.dragging() && self.cancel_layout_drag() {
            self.sync(window, cx);
        }
        if let Some(PaneResize::Explorer(correction)) = self.pane_resize {
            let (x, y) = self.metrics.cell(event.position);
            let position = if self.projects.active().stacked { y } else { x };
            self.set_explorer_divider(position.saturating_add_signed(correction));
            self.sync(window, cx);
            return;
        }
        let Some(project) = self.projects.active_project_mut() else {
            return;
        };
        if !event.dragging() {
            project.editor.stop_drag();
        }
        if project.editor.is_dragging() {
            let Some((anchor, cursor)) = project.editor.drag_offsets(
                content_position,
                active_area,
                self.metrics,
                &self.spacing,
            ) else {
                return;
            };
            self.extend_source(anchor, cursor, window, cx);
        } else {
            self.plugin_canvas_move(event);
            self.set_controls_hover(self.corner_controls_at(event.position), cx);
            return;
        }
        self.sync(window, cx);
    }

    fn resize_settings(
        &mut self,
        position: Point<Pixels>,
        correction: isize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let area = self.settings_area();
        let column = self
            .metrics
            .cell(position)
            .0
            .saturating_add_signed(correction);
        if let Some(settings) = &mut self.settings
            && settings.move_divider(area, column)
        {
            self.repaint_settings(window, cx);
        }
    }

    /// End pointer resizing/selection, including releases outside the native client bounds.
    pub(super) fn mouse_up(
        &mut self,
        event: &MouseUpEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.activity_up(event.position, window, cx) {
            cx.stop_propagation();
            return;
        }
        if self.settings.is_some() {
            if let Some(PaneResize::Settings(correction)) = self.pane_resize.take() {
                self.resize_settings(event.position, correction, window, cx);
                cx.notify();
                cx.stop_propagation();
            }
            return;
        }
        if let Some(history) = &mut self.command_window {
            history.editor.stop_drag();
            #[cfg(windows)]
            if self.system_control_at(event.position) {
                return;
            }
            cx.stop_propagation();
            return;
        }
        let resize = self.pane_resize.take();
        if resize.is_some() {
            // Remove the captured cursor layer as soon as either kind of divider is released.
            cx.notify();
        }
        let mut native_drag = self
            .native_overlay_mut()
            .is_some_and(|panel| panel.stop_drag())
            || self.end_plugin_field_drag()
            || resize.is_some();
        if let Some(resize) = resize {
            self.finish_layout_drag(resize, self.metrics.cell(event.position), window, cx);
            cx.stop_propagation();
        }
        if let Some(editor) = self
            .file_picker
            .as_mut()
            .and_then(|session| session.focused_editor_mut())
        {
            editor.stop_drag();
        }
        if let Some(project) = self.projects.active_project_mut() {
            native_drag |= project.editor.stop_drag();
        }
        let pressed = self.markdown_pointer.pressed.take();
        if !native_drag
            && let Some((document, destination, position)) = pressed
            && f32::from(position.x - event.position.x)
                .abs()
                .max(f32::from(position.y - event.position.y).abs())
                < 4.
            && self.markdown_link_at(event.position) == Some((document, destination.as_str()))
        {
            self.markdown_pointer.confirmed = Some(destination);
            self.run_user_command(
                "markdown.open_link",
                serde_json::json!({}),
                Call::user(Source::Pointer),
                window,
                cx,
            );
            self.markdown_pointer.confirmed = None;
            cx.stop_propagation();
        } else if !native_drag {
            self.plugin_canvas_up(event, window, cx);
        }
    }

    /// Accumulate native pixel deltas until a whole grid-row step is available.
    pub(super) fn take_wheel_rows(&mut self, event: &ScrollEvent) -> isize {
        self.wheel += f32::from(event.delta.pixel_delta(px(self.metrics.lh)).y) / self.metrics.lh;
        let rows = self.wheel.trunc() as isize;
        self.wheel -= rows as f32;
        rows
    }

    /// Route `event` to the panel under the pointer and retain partial steps on each axis.
    /// Shift pans editor text horizontally. `window` and `cx` drive viewport animation.
    pub(super) fn scroll(
        &mut self,
        event: &ScrollEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.palette.is_some() {
            self.wheel_palette(event, window, cx);
            cx.stop_propagation();
            return;
        }
        if let Some((filter, area)) = self.tree_filter().zip(self.manager_dialog_area()) {
            if filter
                .body(area)
                .pixels(self.metrics)
                .contains(&event.position)
                && !self.has_active_composition()
            {
                let rows = self.take_wheel_rows(event).saturating_neg();
                if rows != 0 {
                    self.run_user_command(
                        "explorer.filter_scroll",
                        serde_json::json!({"rows":rows}),
                        Call::user(Source::Pointer),
                        window,
                        cx,
                    );
                }
            }
            cx.stop_propagation();
            return;
        }
        if self.settings.is_some() {
            if !self.activity_wheel(event, window, cx) {
                self.wheel_settings(event, window, cx);
            }
            cx.stop_propagation();
            return;
        }
        if self.vim_menu.is_some() {
            self.wheel_vim_menu(event, window, cx);
            cx.stop_propagation();
            return;
        }
        if self.command_window.is_some() {
            self.wheel_command_window(event, window, cx);
            cx.stop_propagation();
            return;
        }
        if self.activity_wheel(event, window, cx)
            || self.wheel_completion_list(event, window, cx)
            || self.wheel_plugin_list(event, window, cx)
        {
            cx.stop_propagation();
            return;
        }
        self.wheel_outside_completion(event, window, cx);
        if self.small_modal_open() {
            cx.stop_propagation();
            return;
        }
        if self.native_plugin_scroll(event, window, cx) || self.plugin_canvas_scroll(event) {
            cx.stop_propagation();
            return;
        }
        if self.wheel_definition_hover(event, window, cx) {
            cx.stop_propagation();
            return;
        }
        self.cursor
            .update(cx, |cursor, cx| cursor.activity(window, cx));
        let mapped = ScrollEvent {
            position: self.pane_pointer_position(event.position),
            ..event.clone()
        };
        let event = &mapped;
        if self.wheel_editor_header(event, window, cx) {
            cx.stop_propagation();
            return;
        }
        let (x, y) = self.metrics.cell(event.position);
        let delta = event.delta.pixel_delta(px(self.metrics.cw));
        if self.wheel_file_surface(event, window, cx) {
            cx.stop_propagation();
            return;
        }
        let horizontal = editor_keys::wheel_matches(editor_keys::HORIZONTAL, event.modifiers.shift)
            || (delta.x != px(0.) && delta.y == px(0.));
        let preview_delta = event.delta.pixel_delta(px(self.metrics.lh)).y;
        if self.wheel_markdown_preview(event.position, preview_delta, horizontal, window, cx) {
            cx.stop_propagation();
            return;
        }
        if self.file_picker.is_none()
            && !self.help.is_open()
            && let Some((pane, area)) = self.editor_at(x, y)
        {
            if !horizontal && self.wheel_terminal(pane, event, window, cx) {
                cx.stop_propagation();
                return;
            }
            if pane != self.projects.active().active_editor_id() {
                self.wheel_inactive_editor(pane, area, event, horizontal, window, cx);
                cx.stop_propagation();
                return;
            }
        }
        let horizontal_area = if self.file_picker.is_some() {
            EditorWindow::body(self.file_picker_layout().preview_editor_area())
        } else {
            self.active_editor_area()
        };
        if !self.help.is_open()
            && horizontal
            && horizontal_area.contains(x, y)
            && let Some(editor) = if let Some(session) = &mut self.file_picker {
                session.focused_editor_mut()
            } else {
                self.projects
                    .active_project_mut()
                    .map(|project| &mut project.editor)
            }
        {
            if editor.composition().is_empty() {
                // GPUI on Windows has already converted Shift+wheel to an X delta.
                let delta = if delta.x != px(0.) { delta.x } else { delta.y };
                let columns = editor.wheel_columns(f32::from(delta) / self.metrics.cw);
                if columns != 0 {
                    self.scroll_frame(
                        [
                            ScrollInput::Advance,
                            ScrollInput::Advance,
                            ScrollInput::Wheel(columns.saturating_neg()),
                        ],
                        window,
                        cx,
                    );
                }
            }
            cx.stop_propagation();
            return;
        }
        let rows = self.take_wheel_rows(event);
        if rows == 0 {
            return;
        }
        let wheel = ScrollInput::Wheel(rows.saturating_neg());
        if self.help.is_open() {
            self.help_click(
                "shortcuts.scroll",
                serde_json::json!({"rows":rows.saturating_neg()}),
                window,
                cx,
            );
            cx.stop_propagation();
            return;
        }
        if self.file_picker.is_some() {
            self.scroll_file_picker(x, y, rows.saturating_neg(), window, cx);
            cx.stop_propagation();
            return;
        }
        if self.projects.start().is_some() {
            self.scroll_start_page(event.position, rows.saturating_neg(), window, cx);
            cx.stop_propagation();
            return;
        }
        let inputs = if self.layout.tree.contains(x, y) {
            self.run_user_command(
                "explorer.scroll",
                serde_json::json!({"rows":rows.saturating_neg()}),
                Call::user(Source::Pointer),
                window,
                cx,
            );
            return;
        } else if self.active_editor_area().contains(x, y)
            && self.projects.active().editor.composition().is_empty()
        {
            [ScrollInput::Advance, wheel, ScrollInput::Advance]
        } else {
            return;
        };
        self.scroll_frame(inputs, window, cx);
    }

    /// Scroll an unfocused editor's own viewport while keeping keyboard input in the active pane.
    fn wheel_inactive_editor(
        &mut self,
        pane: PaneId,
        area: Rect,
        event: &ScrollEvent,
        horizontal: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let editor = self
            .projects
            .active_mut()
            .editor_by_id_mut(pane)
            .expect("visible editor");
        let now = self.scroll_epoch.elapsed().as_secs_f64();
        let inputs = if horizontal {
            let delta = event.delta.pixel_delta(px(self.metrics.cw));
            let delta = if delta.x != px(0.) { delta.x } else { delta.y };
            let columns = editor.wheel_columns(f32::from(delta) / self.metrics.cw);
            [
                ScrollInput::Advance,
                ScrollInput::Wheel(columns.saturating_neg()),
            ]
        } else {
            self.wheel +=
                f32::from(event.delta.pixel_delta(px(self.metrics.lh)).y) / self.metrics.lh;
            let rows = self.wheel.trunc() as isize;
            self.wheel -= rows as f32;
            [
                ScrollInput::Wheel(rows.saturating_neg()),
                ScrollInput::Advance,
            ]
        };
        let (changed, _, _) = editor.track_view(area, false, &self.spacing, inputs, now);
        if changed {
            self.refresh_panels(cx);
        }
        self.scroll_frame([ScrollInput::Advance; 3], window, cx);
    }
}
