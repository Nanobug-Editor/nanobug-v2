//! Route the launcher and recent-project picker to workspace actions.

use super::{Workspace, editor_close::CloseTarget, recent_projects::missing_project_roots};
use crate::grid::{
    render::{GridLayer, Rect},
    windows::{
        manager::{Entry, Explorer},
        start::{ProjectPicker, RemoveProject, StartAction, StartHit, StartLayout, StartPage},
    },
};
use gpui::{Context, MouseDownEvent, Pixels, Point, Task, Window};
use nanobug::commands::{Call, Execution, Invocation, Source};
use serde_json::json;
use std::path::{Path, PathBuf};

mod commands;
pub(super) mod launcher;
mod remove;
pub(super) use commands::{default_bindings, register_commands};
pub(super) use remove::Removal;

#[cfg(all(test, windows))]
mod tests;

/// One directory scan for the selected project in the visible picker.
pub(super) struct StartPreview {
    /// Directory whose immediate children belong to this scan.
    root: PathBuf,
    /// Completed rows or the scan error. None while loading.
    rows: Option<Result<Vec<Entry>, String>>,
    /// Cancel delivery of the scan when selection or tab changes.
    _load: Task<()>,
}

impl Workspace {
    /// Reuse the launcher picker without leaving a new start page behind on Escape.
    pub(super) fn open_recent_projects(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.picker_operation_pending() {
            return;
        }
        if self.projects.start().is_none() {
            let index = self.projects.add_start();
            self.select_tab(index, window, cx);
            self.projects.start_mut().unwrap().temporary_picker = true;
        }
        let page = self
            .projects
            .start_mut()
            .expect("recent projects need a start page");
        page.status.clear();
        page.select_action(StartAction::Projects);
        self.recent_projects.refresh();
        page.picker = Some(Box::new(ProjectPicker::new(&self.recent_projects.roots)));
        self.sync(window, cx);
    }

    fn recent_picker(&self) -> Option<&ProjectPicker> {
        self.projects.start()?.picker.as_deref()
    }

    /// Both Escape and closing the last pane return to the surface that opened the picker.
    fn close_project_picker(
        &mut self,
        req: &Invocation,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Execution<()> {
        let other_tabs = self.projects.len() > 1;
        let page = self.projects.start_mut().expect("visible project picker");
        if page.temporary_picker && other_tabs {
            return self.close_for_command(CloseTarget::Tab, req, window, cx);
        }
        page.temporary_picker = false;
        page.picker = None;
        page.status.clear();
        self.sync(window, cx);
        Execution::success(())
    }

    /// Open a fresh start tab in `window` and display it through `cx`.
    pub(super) fn open_start_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let index = self.projects.add_start();
        self.select_tab(index, window, cx);
        self.sync(window, cx);
    }

    /// Derive the selected start page's placement and hit regions in its own row geometry.
    pub(super) fn start_layout(&self) -> Option<StartLayout> {
        let page = self.projects.start()?;
        let metrics = StartPage::content_metrics(self.metrics);
        let rows = (self.layout.rows as f32 * self.metrics.lh / metrics.lh) as usize;
        let cols = if page.picker.is_some() {
            self.layout.cols
        } else {
            self.layout.visible_cols
        };
        Some(page.layout(cols, rows, metrics))
    }

    /// Update the selected start page's retained frame through `cx`.
    pub(super) fn refresh_start_page(&self, cx: &mut Context<Self>) {
        if let (Some(page), Some(layout)) = (self.projects.start(), self.start_layout()) {
            let preview = self
                .start_preview
                .as_ref()
                .and_then(|preview| preview.rows.as_ref())
                .map(|result| result.as_deref().map_err(String::as_str));
            let hints = self.command_hints();
            let frame = page.frame(
                layout,
                self.recent_projects.error.as_deref(),
                StartPage::content_metrics(self.metrics),
                &self.spacing,
                |action| hints.primary_for("start.activate", &serde_json::json!({"action":action})),
            );
            if let StartLayout::Projects(area) = layout
                && let Some(picker) = &page.picker
            {
                for (panel, body) in
                    self.start_bodies
                        .iter()
                        .zip(picker.bodies(area, preview, &self.spacing))
                {
                    if let Some(body) = body {
                        panel.update(cx, |panel, cx| panel.set(body, cx));
                    }
                }
            }
            self.start_panel
                .update(cx, |panel, cx| panel.set(frame, cx));
        }
    }

    /// Sample both picker scroll offsets before drawing or resolving its next pointer event.
    pub(super) fn advance_start_lists(&mut self) {
        let Some(StartLayout::Projects(layout)) = self.start_layout() else {
            return;
        };
        let count = self.start_preview_rows();
        if let Some(picker) = self.projects.start_mut().and_then(|p| p.picker.as_mut()) {
            picker.track(
                layout.project_rows(),
                layout.preview_rows(),
                count,
                self.scroll_epoch.elapsed().as_secs_f64(),
            );
        }
    }

    fn start_preview_rows(&self) -> usize {
        self.start_preview
            .as_ref()
            .and_then(|preview| preview.rows.as_ref()?.as_ref().ok())
            .map_or(0, Vec::len)
    }

    /// Fixed chrome followed by the clipped bodies that belong to this start tab.
    pub(super) fn start_layers(&self, layout: Option<StartLayout>) -> Vec<GridLayer> {
        let Some(layout) = layout else {
            return Vec::new();
        };
        let metrics = StartPage::content_metrics(self.metrics);
        let mut layers = vec![GridLayer {
            panel: self.start_panel.clone(),
            bounds: layout.frame_area().pixels(metrics),
            clip: None,
            feather: Default::default(),
        }];
        if let StartLayout::Projects(area) = layout
            && let Some(picker) = self.projects.start().and_then(|p| p.picker.as_ref())
        {
            for (panel, viewport) in self.start_bodies.iter().zip(picker.body_viewports(area)) {
                if let Some((rect, fraction)) = viewport {
                    layers.push(GridLayer::scrolled(panel, rect, fraction, metrics));
                }
            }
        }
        layers
    }

    /// Check the full list once on entry. Leaving the picker cancels delivery.
    fn sync_recent_paths(&mut self, cx: &mut Context<Self>) {
        let Some(picker) = self.recent_picker() else {
            self.start_path_check = None;
            return;
        };
        if self.start_path_check.is_some() {
            return;
        }
        let roots = picker.roots();
        let scan = cx
            .background_executor()
            .spawn(async move { missing_project_roots(roots) });
        self.start_path_check = Some(cx.spawn(async move |view, cx| {
            let missing = scan.await;
            let _ = view.update(cx, |ws, cx| {
                if let Some(picker) = ws.projects.start_mut().and_then(|p| p.picker.as_mut()) {
                    picker.set_missing(missing);
                    ws.refresh_start_page(cx);
                    cx.notify();
                }
            });
        }));
    }

    /// Scan the visible selection off the UI thread, replacing stale preview requests.
    pub(super) fn sync_start_preview(&mut self, window: &Window, cx: &mut Context<Self>) {
        self.refresh_recent_hints();
        self.sync_recent_paths(cx);
        let selected = self
            .recent_picker()
            .filter(|picker| picker.shows_preview())
            .and_then(|picker| picker.selected_root());
        if selected
            == self
                .start_preview
                .as_ref()
                .map(|preview| preview.root.as_path())
        {
            return;
        }
        self.start_preview = selected.map(Path::to_path_buf).map(|root| {
            let requested = root.clone();
            let scan = cx.background_executor().spawn(async move {
                Explorer::preview(requested).map_err(|error| error.root_cause().to_string())
            });
            let requested = root.clone();
            let load = cx.spawn_in(window, async move |view, cx| {
                let rows = scan.await;
                let _ = cx.update(|_, cx| {
                    let _ = view.update(cx, |workspace, cx| {
                        if let Some(preview) = workspace
                            .start_preview
                            .as_mut()
                            .filter(|preview| preview.root == requested)
                        {
                            preview.rows = Some(rows);
                            workspace.refresh_start_page(cx);
                            cx.notify();
                        }
                    });
                });
            });
            StartPreview {
                root,
                rows: None,
                _load: load,
            }
        });
    }

    /// Return the bounds of an active recent-project confirmation in workspace cells.
    pub(super) fn remove_recent_project_area(&self) -> Option<Rect> {
        self.remove_recent_project
            .as_ref()
            .map(|prompt| prompt.area(self.layout.cols, self.layout.rows))
    }

    /// Paint the current recent-project confirmation into the shared popup panel through `cx`.
    pub(super) fn refresh_remove_recent_project(&self, cx: &mut Context<Self>) {
        if let (Some(prompt), Some(area)) = (
            &self.remove_recent_project,
            self.remove_recent_project_area(),
        ) {
            let frame = prompt.frame(area, &self.spacing, self.removal_keys());
            self.popup_panel
                .update(cx, |panel, cx| panel.set(frame, cx));
        }
    }

    /// Use `event` to answer the confirmation in `window` through `cx` and consume clicks behind it.
    pub(super) fn press_remove_recent_project(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(area) = self.remove_recent_project_area() else {
            return false;
        };
        if event.click_count == 1
            && let Some(confirm) = RemoveProject::click_choice(
                area,
                self.metrics.cell(event.position),
                &self.spacing,
                self.removal_keys(),
            )
        {
            self.finish_remove_recent_project(confirm, window, cx);
        }
        true
    }

    /// Close the recent-project pane named by a middle click, returning to the launcher after both close.
    pub(super) fn middle_close_start_title(
        &mut self,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(StartLayout::Projects(layout)) = self.start_layout() else {
            return false;
        };
        let metrics = StartPage::content_metrics(self.metrics);
        let Some(pane) = self
            .recent_picker()
            .and_then(|picker| picker.pane_title_at(layout, position, metrics, &self.spacing))
        else {
            return false;
        };
        self.run_user_command(
            "project.recent_close_pane",
            json!({"pane":pane}),
            Call::user(Source::Pointer),
            window,
            cx,
        );
        true
    }

    fn start_hit(&self, position: Point<Pixels>) -> Option<(StartLayout, StartHit)> {
        let metrics = StartPage::content_metrics(self.metrics);
        let (x, _) = metrics.cell(position);
        let y = f32::from(position.y - metrics.origin.y) / metrics.lh;
        let layout = self.start_layout()?;
        let hit = layout.hit(self.projects.start()?, x, y)?;
        Some((layout, hit))
    }

    fn recent_project_at(&self, position: Point<Pixels>) -> Option<(usize, &Path)> {
        let (_, StartHit::Project(index)) = self.start_hit(position)? else {
            return None;
        };
        Some((index, self.recent_picker()?.row_root(index)?))
    }

    /// Root capture must remember the painted row before the filter can reorder it.
    /// Consume a stale press so it cannot arm a double click on its replacement.
    pub(super) fn flush_recent_hit(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if event.button != gpui::MouseButton::Left
            || self.pending_text_opening().is_none()
            || self.shortcut_modal() != Some("recent")
        {
            return false;
        }
        let row = self
            .recent_project_at(event.position)
            .map(|(index, path)| (index, path.to_owned()));
        self.flush_pending_text(window, cx);
        self.recent_project_at(event.position)
            != row.as_ref().map(|(index, path)| (*index, path.as_path()))
    }

    /// Apply a press to a launcher row, the project filter, or a project row in `window`.
    pub(super) fn press_start_page(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.flush_recent_hit(event, window, cx) {
            return;
        }
        let Some((layout, hit)) = self.start_hit(event.position) else {
            return;
        };
        let metrics = StartPage::content_metrics(self.metrics);
        if let StartLayout::Projects(_) = layout {
            self.flush_pending_text(window, cx);
        }
        let call = Call::user(Source::Pointer);
        match (layout, hit, event.click_count) {
            (_, StartHit::Menu(action), 1) => {
                self.run_user_command("start.activate", json!({"action":action}), call, window, cx)
            }
            (StartLayout::Projects(layout), StartHit::Filter, 1) => {
                let Some(picker) = self.recent_picker() else {
                    return;
                };
                let args =
                    match picker.filter_byte_at(layout, event.position, metrics, &self.spacing) {
                        Some(byte) => json!({"byte":byte, "extend":event.modifiers.shift}),
                        None => json!({}),
                    };
                self.run_user_command("project.recent_filter", args, call, window, cx);
            }
            (StartLayout::Projects(_), StartHit::Project(index), 1) => {
                self.run_user_command(
                    "project.recent_select",
                    json!({"index":index}),
                    call,
                    window,
                    cx,
                );
            }
            (StartLayout::Projects(_), StartHit::Project(index), 2)
                if self.recent_picker().is_some_and(|p| p.clicked_row(index)) =>
            {
                self.run_user_command("project.open", json!({}), call, window, cx);
            }
            _ => {}
        }
    }

    /// Scroll the picker pane under `position` by `offset` rows in `window`.
    pub(super) fn scroll_start_page(
        &mut self,
        position: Point<Pixels>,
        offset: isize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if offset == 0 {
            return;
        }
        let Some(StartLayout::Projects(projects)) = self.start_layout() else {
            return;
        };
        let (x, y) = StartPage::content_metrics(self.metrics).cell(position);
        let (id, args) = if projects.over_preview(x, y) {
            ("project.recent_scroll_preview", json!({"rows": offset}))
        } else if projects.over_list(x, y) {
            let to = if offset < 0 { "up" } else { "down" };
            (
                "project.recent_move",
                json!({"to": to, "count": offset.unsigned_abs().min(9999)}),
            )
        } else {
            return;
        };
        self.run_user_command(id, args, Call::user(Source::Pointer), window, cx);
    }
}
