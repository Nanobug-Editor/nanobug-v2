//! Route an editor's Vim menu across native keyboard, pointer and retained rendering.

mod commands;
pub(super) use commands::{default_bindings, register_commands};

use super::{
    Workspace,
    layout::{FOOTER_ROWS, Focus},
    viewport::CursorSpace,
};
use crate::grid::{
    render::{Metrics, Rect},
    windows::{
        editor::EditorWindow,
        vim_menu::{CaptionAction, VimMenu},
    },
};
use crate::ui::components::grid_menu::GridMenu;
use gpui::{ClipboardItem, Context, MouseDownEvent, Pixels, Point, ScrollEvent, Window, px};
use nanobug::{
    animation::scroll::ScrollInput,
    commands::{Call, CommandResult, Execution, Failure, Source, Status, TargetKind},
    i18n,
};

impl Workspace {
    pub(super) fn apply_menu_shortcuts(&self, menu: &mut VimMenu) {
        if menu.manager.is_some() {
            return self.explorer_menu_shortcuts(menu);
        }
        let hints = self.command_hints();
        menu.update_shortcuts(
            |id| hints.primary(id),
            |action| self.tab_shortcut(&hints, action),
        );
    }

    pub(super) fn refresh_open_menu_shortcuts(&mut self, cx: &mut Context<Self>) {
        if self
            .vim_menu
            .as_ref()
            .is_some_and(VimMenu::shows_navigation_hint)
        {
            self.refresh_vim_menu(cx);
            return;
        }
        if !self.vim_menu.as_ref().is_some_and(|menu| {
            menu.manager.is_some()
                || menu.tabs.is_some()
                || menu.trust_scope.is_some()
                || menu.caption_recent() == Some(false)
        }) {
            return;
        }
        // Removing the menu for this read recovers the same focus owner used at opening.
        let Some(mut menu) = self.vim_menu.take() else {
            return;
        };
        self.apply_menu_shortcuts(&mut menu);
        self.vim_menu = Some(menu);
        self.refresh_vim_menu(cx);
    }

    pub(super) fn recent_project_menu(&self) -> Option<&GridMenu> {
        self.vim_menu
            .as_ref()
            .filter(|menu| menu.caption_recent() == Some(true))
            .map(|menu| &menu.menu)
    }

    /// The shared row cursor follows the menu's selection, independently of its anchor.
    pub(super) fn cursor_menu(&self) -> Option<&GridMenu> {
        self.vim_menu.as_ref().map(|menu| &menu.menu)
    }

    /// The menu outline is drawn through the center of its first column.
    pub(super) fn vim_menu_metrics(&self) -> Metrics {
        let mut metrics = self.metrics;
        if self.recent_project_menu().is_some() {
            metrics.origin.x = self.project_name_left() - px(metrics.cw / 2.);
        }
        metrics
    }

    /// The grid viewport below the caption and above the status line.
    pub(super) fn vim_menu_viewport(&self) -> Rect {
        let top = if self
            .vim_menu
            .as_ref()
            .is_some_and(|menu| menu.caption_recent().is_some() || menu.manager.is_some())
        {
            self.layout.pane_area().y
        } else {
            self.layout.editor.y
        };
        let y = top.min(self.layout.visible_rows);
        let bottom = self
            .layout
            .visible_rows
            .min(self.layout.rows.saturating_sub(FOOTER_ROWS));
        // Keep the tab visible. A long menu scrolls within the space below its row.
        let y = self
            .vim_menu
            .as_ref()
            .and_then(|m| m.tabs.as_ref())
            .map_or(y, |tabs| {
                tabs.first_row.min(bottom.saturating_sub(3)).max(y)
            });
        // Reserve the caption offset even for a path wider than the remaining viewport.
        let offset = self.vim_menu_metrics().origin.x - self.metrics.origin.x;
        let columns = (f32::from(offset) / self.metrics.cw).ceil() as usize;
        Rect {
            x: 0,
            y,
            w: self.layout.visible_cols.saturating_sub(columns),
            h: bottom.saturating_sub(y),
        }
    }

    /// Fit the current Vim menu inside the visible grid.
    pub(super) fn vim_menu_area(&self) -> Option<Rect> {
        self.vim_menu
            .as_ref()?
            .menu
            .area(self.vim_menu_viewport(), &self.spacing)
    }

    /// Present the configured menu at `path` next to the original editor caret.
    pub(super) fn popup_vim_menu(
        &mut self,
        path: Vec<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let result = self.execute_command(
            "menu.open",
            serde_json::json!({"kind":"popup", "path":path}),
            self.vim_call().sequence_step(TargetKind::Global),
            window,
            cx,
        );
        if result.status() == Status::Unavailable {
            self.set_status(i18n::text("vim_menu.no_entries").into());
        }
        self.follow_ex_command(result, window, cx);
    }

    /// Resolve one menu level using the focused editor and show it at `anchor`.
    fn show_vim_menu(
        &mut self,
        path: Vec<String>,
        anchor: (usize, usize),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let viewport = self.vim_menu_viewport();
        if viewport.w < 10 || viewport.h < 3 {
            return false;
        }
        let commands = if path == ["PopUp"] {
            self.plugin_context_commands()
        } else {
            vec![]
        };
        let Some(project) = self.projects.active_project_mut() else {
            return false;
        };
        let editor = &mut project.editor;
        let Ok(menu) =
            VimMenu::with_commands(editor.vim(), editor.register(), path, anchor, commands)
        else {
            return false;
        };
        editor.stop_drag();
        self.dismiss_completion(cx);
        self.dismiss_definition_hover(cx);
        self.dismiss_sequence_hint(cx);
        self.vim_menu = Some(menu);
        self.sync(window, cx);
        true
    }

    /// Exclude start tabs, editor pages and unused caption space from the project menu.
    pub(super) fn context_project_tab(&self, position: Point<Pixels>) -> Option<usize> {
        if self.modal_open() || !self.show_project_caption() {
            return None;
        }
        self.tabs
            .click_targets(self.tab_metrics())
            .find_map(|(target, bounds)| {
                let super::tabs::CaptionTarget::Project(index) = target else {
                    return None;
                };
                (bounds.contains(&position) && self.projects.indexed().any(|(i, _)| i == index))
                    .then_some(index)
            })
    }

    pub(super) fn project_context_menu(
        &mut self,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(index) = self.context_project_tab(position) else {
            return false;
        };
        let scope = self.projects.project(index).plugin_scope;
        self.menu_request(
            serde_json::json!({
                "kind":"project", "project":scope, "column":self.metrics.cell(position).0,
            }),
            Source::Pointer,
            window,
            cx,
        );
        true
    }

    /// Keep a project identity across the switch, even if the visible label moves.
    fn project_menu_target(&self, scope: Option<u64>, call: &Call) -> CommandResult<(usize, u64)> {
        if self.modal_open() || !self.show_project_caption() || self.picker_operation_pending() {
            return Err(Failure::unavailable("menu_unavailable"));
        }
        let scope = scope.unwrap_or_else(|| self.projects.active().plugin_scope);
        let (index, _) = self
            .projects
            .indexed()
            .find(|(_, project)| project.plugin_scope == scope)
            .ok_or_else(|| Failure::unavailable("stale_target"))?;
        self.check_trust_management(scope, call)?;
        if index != self.projects.selected {
            self.command_registry().available(
                "project.select",
                &serde_json::json!({"index":index}),
                call,
                self,
            )?;
        }
        Ok((index, scope))
    }

    fn show_project_menu(
        &mut self,
        scope: Option<u64>,
        column: Option<usize>,
        call: &Call,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> CommandResult<()> {
        let (index, scope) = self.project_menu_target(scope, call)?;
        if self.projects.selected != index {
            self.execute_command(
                "project.select",
                serde_json::json!({"index":index}),
                call.clone(),
                window,
                cx,
            )
            .into_ready()
            .expect("project selection is synchronous")?;
        }
        let project = self
            .projects
            .active_project()
            .filter(|p| p.plugin_scope == scope)
            .ok_or_else(|| Failure::unavailable("stale_target"))?;
        self.command_registry()
            .available("trust.manage", &serde_json::json!({}), call, self)?;
        let column = column.unwrap_or_else(|| {
            self.metrics
                .cell(gpui::point(self.project_name_left(), px(0.)))
                .0
        });
        let anchor = (column, self.vim_menu_viewport().y + 1);
        let mut menu = VimMenu::project(scope, project.name().into_owned(), anchor)
            .map_err(|_| Failure::failed("menu_unavailable"))?;
        self.apply_menu_shortcuts(&mut menu);
        self.dismiss_sequence_hint(cx);
        self.dismiss_completion(cx);
        self.dismiss_definition_hover(cx);
        self.vim_menu = Some(menu);
        self.sync(window, cx);
        Ok(())
    }

    /// Route a fresh right click to PopUp without changing the editor's selection.
    pub(super) fn right_mouse_down(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.command_prompt.is_some()
            || self.palette.is_some()
            || self.settings.is_some()
            || self.manager_dialog.is_some()
        {
            cx.stop_propagation();
            return;
        }
        if self.vim_menu.is_some() {
            self.run_user_command(
                "menu.dismiss",
                serde_json::json!({}),
                Call::user(Source::Pointer),
                window,
                cx,
            );
            cx.stop_propagation();
            return;
        }
        if self.open_pointer_tab_menu(event.position, window, cx)
            || self.project_context_menu(event.position, window, cx)
            || self.native_plugin_context_click(event, window, cx)
        {
            cx.stop_propagation();
            return;
        }
        let (x, y) = self
            .metrics
            .cell(self.pane_pointer_position(event.position));
        if !self.modal_open()
            && EditorWindow::body(self.active_editor_area()).contains(x, y)
            && self
                .projects
                .active_project()
                .is_some_and(|project| project.focus == Focus::Editor)
        {
            self.activate_input_mappings();
            if self.menu_request(
                serde_json::json!({"kind":"popup","column":x,"row":y}),
                Source::Pointer,
                window,
                cx,
            ) {
                cx.stop_propagation();
                return;
            }
        }
        if !self.modal_open()
            && crate::grid::windows::manager::ManagerWindow::body(self.layout.tree).contains(x, y)
        {
            self.open_manager_menu(Some(event), window, cx);
            cx.stop_propagation();
            return;
        }
        if self.has_canvas_button_callbacks() {
            self.plugin_canvas_aux_down(event, window, cx);
        }
    }

    /// Enter the selected submenu or dispatch its action against the menu's original editor.
    fn activate_vim_menu(&mut self, call: Call, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(menu) = &mut self.vim_menu
            && menu.manager.is_some()
            && menu.menu.open_submenu()
        {
            self.sync(window, cx);
            return;
        }
        let Some(menu) = &self.vim_menu else { return };
        if let Some(tabs) = &menu.tabs {
            let Some(item) = menu.menu.selected().filter(|item| item.enabled) else {
                return;
            };
            if let Some(action) = tabs.action(&item.id) {
                let target = tabs.target;
                let call = call.with_target(tabs.command_target.clone());
                self.vim_menu = None;
                self.activate_tab_action(target, action, call, window, cx);
            } else if self.vim_menu.as_mut().unwrap().menu.open_submenu() {
                self.sync(window, cx);
            }
            return;
        }
        if let Some(manager) = &menu.manager
            && let Some(action) = menu
                .menu
                .selected()
                .and_then(|entry| manager.action(&entry.id))
        {
            self.activate_manager_action(action, call, window, cx);
            return;
        }
        if let Some(action) = menu.selected_caption().cloned() {
            self.vim_menu = None;
            match action {
                CaptionAction::Current(scope) => {
                    if self
                        .projects
                        .active_project()
                        .is_some_and(|p| p.plugin_scope == scope)
                    {
                        self.run_user_command(
                            "project.close_tab",
                            serde_json::json!({}),
                            call,
                            window,
                            cx,
                        );
                    }
                }
                CaptionAction::All => self.run_user_command(
                    "project.close_all",
                    serde_json::json!({}),
                    call,
                    window,
                    cx,
                ),
                CaptionAction::Update(id, version) => self.run_user_command(
                    id,
                    serde_json::json!({"version":version}),
                    call,
                    window,
                    cx,
                ),
                CaptionAction::Command(id) => {
                    self.run_user_command(id, serde_json::json!({}), call, window, cx)
                }
                CaptionAction::Quit => {
                    self.run_user_command("app.quit", serde_json::json!({}), call, window, cx)
                }
                CaptionAction::Open(root) => {
                    if let Some(path) = root.to_str() {
                        self.run_user_command(
                            "project.open",
                            serde_json::json!({"path":path}),
                            call,
                            window,
                            cx,
                        );
                    }
                }
            }
            if !self.main_window_removing {
                self.sync(window, cx);
            }
            return;
        }
        if let Some(scope) = menu.trust_scope {
            self.vim_menu = None;
            if self
                .projects
                .active_project()
                .is_some_and(|p| p.plugin_scope == scope)
            {
                self.run_user_command("trust.manage", serde_json::json!({}), call, window, cx);
            }
            self.sync(window, cx);
            return;
        }
        if let Some(command) = menu.selected_command().cloned() {
            self.vim_menu = None;
            let execution = self.invoke_plugin_menu(command, call, window, cx);
            self.follow_ex_command(execution, window, cx);
            self.sync(window, cx);
            return;
        }
        let Some(entry) = menu.selected().cloned() else {
            return;
        };
        if !self.projects.active_project().is_some_and(|project| {
            project.focus == Focus::Editor && project.editor.vim().doc.opening == menu.opening
        }) {
            self.vim_menu = None;
            self.set_vim_result(Execution::failure(Failure::unavailable("stale_target")));
            self.sync(window, cx);
            return;
        }
        if entry.submenu {
            self.vim_menu.as_mut().unwrap().menu.open_submenu();
            self.sync(window, cx);
            return;
        }
        self.vim_menu = None;
        let execution = self.execute_command(
            "vim.menu.execute",
            serde_json::json!({"path": entry.path}),
            call,
            window,
            cx,
        );
        self.follow_ex_command(execution, window, cx);
        self.sync(window, cx);
    }

    fn execute_vim_menu_leaf(
        &mut self,
        path: &[String],
        call: &Call,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let area = self.active_editor_area();
        let editor = &mut self.projects.active_mut().editor;
        let yank = editor.register().yank_revision();
        let edit = editor.activate_vim_menu(path, area, &self.spacing);
        if editor.register().yank_revision() != yank && call.permits("clipboard.write") {
            cx.write_to_clipboard(ClipboardItem::new_string(editor.register().text.clone()));
        }
        self.apply_edit(edit, window, cx);
        self.sync(window, cx);
        self.track_mapping_timeout(window, cx);
        self.sync_sequence_hint_delay(cx);
    }

    /// Select the menu item pointed at by `point` in the currently painted, scrolling rows.
    fn point_at_vim_menu(&mut self, point: Point<Pixels>) -> bool {
        let viewport = self.vim_menu_viewport();
        let metrics = self.vim_menu_metrics();
        self.vim_menu.as_mut().is_some_and(|menu| {
            menu.menu
                .select_point(point, viewport, &self.spacing, metrics)
        })
    }

    /// Hover over an item under `point`, keeping other editor pointer handling suspended.
    pub(super) fn hover_vim_menu(
        &mut self,
        point: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let viewport = self.vim_menu_viewport();
        let metrics = self.vim_menu_metrics();
        let ticket = self.vim_menu.as_mut().and_then(|menu| {
            menu.menu.hover(
                point,
                viewport,
                &self.spacing,
                metrics,
                std::time::Instant::now(),
            )
        });
        self.refresh_menu_hover(window, cx);
        if let Some(ticket) = ticket {
            let task = cx.spawn_in(window, async move |workspace, cx| {
                ticket.wait(cx.background_executor()).await;
                let _ = cx.update(|window, cx| {
                    let _ = workspace.update(cx, |workspace, cx| {
                        let now = std::time::Instant::now();
                        if workspace
                            .vim_menu
                            .as_mut()
                            .is_some_and(|menu| menu.menu.finish_hover(ticket, now))
                        {
                            workspace.refresh_menu_hover(window, cx);
                        }
                    });
                });
            });
            if let Some(menu) = &mut self.vim_menu {
                menu.hover_task = Some(task);
            }
        }
    }

    /// A delayed submenu opening moves the cursor even if the pointer stays still.
    fn refresh_menu_hover(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.refresh_vim_menu(cx);
        if self.cursor_menu().is_some() {
            self.update_cursor(window, cx);
        }
        cx.notify();
    }

    /// Activate the enabled row at `point` or dismiss the menu on an outside click.
    pub(super) fn click_vim_menu(
        &mut self,
        point: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.point_at_vim_menu(point) {
            self.run_user_command(
                "menu.activate",
                serde_json::json!({}),
                Call::user(Source::Pointer),
                window,
                cx,
            );
        } else if self.vim_menu.as_ref().is_none_or(|menu| {
            !menu.menu.contains(
                point,
                self.vim_menu_viewport(),
                &self.spacing,
                self.vim_menu_metrics(),
            )
        }) {
            self.run_user_command(
                "menu.dismiss",
                serde_json::json!({}),
                Call::user(Source::Pointer),
                window,
                cx,
            );
        }
    }

    /// Scroll the menu under `event`, consuming the wheel while the popup owns input.
    pub(super) fn wheel_vim_menu(
        &mut self,
        event: &ScrollEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.shortcut_modal() != Some("menu") {
            return;
        }
        let viewport = self.vim_menu_viewport();
        let metrics = self.vim_menu_metrics();
        let delta = f32::from(event.delta.pixel_delta(px(self.metrics.lh)).y);
        let Some(rows) = self
            .vim_menu
            .as_mut()
            .expect("visible Vim menu")
            .menu
            .wheel_rows(
                event.position,
                -delta / self.metrics.lh,
                viewport,
                &self.spacing,
                metrics,
            )
        else {
            return;
        };
        self.run_user_command(
            "menu.move",
            serde_json::json!({"to":if rows > 0 { "next" } else { "previous" }, "wheel_rows":rows}),
            Call::user(Source::Pointer),
            window,
            cx,
        );
        if let Some(menu) = &mut self.vim_menu {
            menu.menu.finish_wheel();
        }
    }

    /// Advance menu scroll from the shared frame loop with the row `input`.
    pub(super) fn advance_vim_menu(&mut self, input: ScrollInput, cx: &mut Context<Self>) {
        let viewport = self.vim_menu_viewport();
        let previous = self
            .cursor_menu()
            .and_then(GridMenu::cursor_viewport)
            .map(|body| body.scroll.position());
        if let Some(menu) = self.vim_menu.as_mut() {
            let target = menu.menu.navigation_target();
            menu.menu.advance(
                input,
                viewport,
                &self.spacing,
                self.scroll_epoch.elapsed().as_secs_f64(),
            );
            if target != menu.menu.navigation_target()
                && self.keymap.resolver.prefix().is_some()
                && self.shortcut_modal() == Some("menu")
            {
                self.cancel_registered_prefix(cx);
            }
        }
        if self.last_cursor_space == Some(CursorSpace::Menu)
            && let Some(previous) = previous
            && let Some(body) = self.cursor_menu().and_then(GridMenu::cursor_viewport)
        {
            self.follow_cursor_scroll(body.scroll, body.scroll.position() - previous, None, cx);
        }
    }

    /// Resolve navigation from the menu itself, including any mnemonic that owns j or k.
    fn menu_navigation_hint(&self) -> String {
        let hints = self.command_hints();
        let movement = ["previous", "next"]
            .into_iter()
            .filter_map(|to| hints.primary_for("menu.move", &serde_json::json!({"to":to})))
            .collect::<Vec<_>>();
        let close = self
            .vim_menu
            .as_ref()
            .filter(|menu| menu.menu.root_active())
            .and_then(|_| hints.primary("menu.escape"))
            .or_else(|| hints.primary("menu.dismiss"));
        [
            (
                "vim_menu.move_hint",
                (!movement.is_empty()).then(|| movement.join("/")),
            ),
            ("vim_menu.activate_hint", hints.primary("menu.activate")),
            ("vim_menu.close_hint", close),
        ]
        .into_iter()
        .filter_map(|(label, key)| key.map(|key| i18n::format(label, &[("key", &key)])))
        .collect::<Vec<_>>()
        .join(" | ")
    }

    /// Redraw the retained menu frames for the current position and geometry through `cx`.
    pub(super) fn refresh_vim_menu(&mut self, cx: &mut Context<Self>) {
        let viewport = self.vim_menu_viewport();
        let metrics = self.vim_menu_metrics();
        let hint = self
            .vim_menu
            .as_ref()
            .filter(|menu| menu.shows_navigation_hint())
            .map(|_| self.menu_navigation_hint());
        if let Some(menu) = self.vim_menu.as_mut() {
            if let Some(hint) = hint {
                menu.menu.set_hint(hint);
            }
            menu.menu.refresh(viewport, &self.spacing, metrics, cx);
        }
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use crate::grid::workspace::native_test;
    use anyhow::{Context as _, Result, ensure};
    use gpui::{AppContext, EntityInputHandler, KeyDownEvent, Keystroke, MouseButton};
    use nanobug::{plugins::session::Options, vim::Mode};
    use std::{fs, time::Duration};

    /// Send one native `key` to the workspace.
    fn press(
        workspace: &mut Workspace,
        key: &'static str,
        window: &mut Window,
        cx: &mut Context<Workspace>,
    ) -> Result<()> {
        workspace.key_down(
            &KeyDownEvent {
                keystroke: Keystroke::parse(key)?,
                is_held: false,
                prefer_character_input: false,
            },
            window,
            cx,
        );
        Ok(())
    }

    /// Enter an Ex `command` using the same keyboard and text input paths as the app.
    fn ex(
        workspace: &mut Workspace,
        command: &str,
        window: &mut Window,
        cx: &mut Context<Workspace>,
    ) -> Result<()> {
        press(workspace, ":", window, cx)?;
        workspace.replace_text_in_range(None, command, window, cx);
        press(workspace, "enter", window, cx)
    }

    /// Select a menu entry with the mouse at its actual rendered row on the current level.
    fn click(
        workspace: &mut Workspace,
        path: &[String],
        label: &str,
        window: &mut Window,
        cx: &mut Context<Workspace>,
    ) -> Result<()> {
        let area = workspace.vim_menu_area().context("Vim menu not visible")?;
        let editor = &workspace.projects.active().editor;
        let row = editor
            .vim()
            .menu_entries(editor.register(), path)
            .iter()
            .position(|entry| entry.label == label)
            .context("Vim menu row missing")?;
        ensure!(
            row + 2 < area.h,
            "Fixture row lies outside the menu viewport"
        );
        workspace.mouse_down(
            &MouseDownEvent {
                button: MouseButton::Left,
                position: workspace
                    .metrics
                    .at(area.x as f32 + 2.5, (area.y + row) as f32 + 1.5),
                click_count: 1,
                ..Default::default()
            },
            window,
            cx,
        );
        Ok(())
    }

    /// Keep the parent menu reachable while a child is open, consuming navigation locally.
    #[test]
    #[ignore = "opens a native Windows workspace"]
    fn native_vim_cascade_navigation_keeps_parent_and_does_not_activate_on_right() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let project = temp.path().join("project");
        fs::create_dir(&project)?;
        fs::write(project.join("README.md"), "abcdef\n")?;
        let options = Options::take(&mut vec!["--no-plugins".into()], temp.path())?;
        native_test::run_async(
            project,
            options,
            |workspace| workspace.projects.active_mut().focus_pane(Focus::Editor),
            async move |handle, app| {
                let _keep_temp = temp;
                native_test::prepare_project_layout(handle, app).await?;
                handle.update(app, |workspace, window, cx| -> Result<()> {
                    workspace.sync(window, cx);
                    ex(workspace, "nnoremenu Tools.Edit.Step l", window, cx)?;
                    ex(workspace, "popup Tools", window, cx)?;
                    let parent = workspace.vim_menu_area().context("Parent menu missing")?;
                    native_test::check_menu_cursor(workspace, cx, 0)?;
                    press(workspace, "right", window, cx)?;
                    let child = workspace.vim_menu_area().context("Child menu missing")?;
                    native_test::check_menu_cursor(workspace, cx, 0)?;
                    ensure!(
                        child.x >= parent.x + parent.w,
                        "Submenu must appear beside its parent"
                    );
                    press(workspace, "right", window, cx)?;
                    ensure!(
                        workspace.vim_menu.is_some(),
                        "Right on a leaf must not execute it"
                    );
                    ensure!(workspace.projects.active().editor.vim().doc.cursor == 0);
                    press(workspace, "escape", window, cx)?;
                    ensure!(
                        workspace.vim_menu.is_some(),
                        "Esc must return to the parent menu"
                    );
                    let restored = workspace.vim_menu_area().context("Parent not restored")?;
                    ensure!(restored == parent);
                    native_test::check_menu_cursor(workspace, cx, 0)?;
                    press(workspace, "left", window, cx)?;
                    ensure!(workspace.vim_menu.is_some(), "Left at root is consumed");
                    press(workspace, "enter", window, cx)?;
                    press(workspace, "enter", window, cx)?;
                    ensure!(workspace.vim_menu.is_none());
                    ensure!(
                        workspace.projects.active().editor.vim().doc.cursor == 1,
                        "Action must execute once"
                    );
                    // An explicitly marked key takes precedence over the movement alias.
                    ex(workspace, "nnoremenu Choose.Chec&kpoint l", window, cx)?;
                    ex(workspace, "nnoremenu Choose.Slot&2 l", window, cx)?;
                    for (key, cursor) in [("k", 2), ("2", 3)] {
                        ex(workspace, "popup Choose", window, cx)?;
                        press(workspace, key, window, cx)?;
                        ensure!(workspace.vim_menu.is_none(), "menu did not activate {key}");
                        ensure!(workspace.projects.active().editor.vim().doc.cursor == cursor);
                    }
                    Ok(())
                })?
            },
        )
    }

    /// Hover opens a side menu without another key, and outside clicks never reach the editor.
    #[test]
    #[ignore = "opens a native Windows workspace"]
    fn native_vim_cascade_hover_flip_and_outside_click() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let project = temp.path().join("project");
        fs::create_dir(&project)?;
        fs::write(project.join("README.md"), "abcdef\nsecond line\n")?;
        let options = Options::take(&mut vec!["--no-plugins".into()], temp.path())?;
        native_test::run_async(
            project,
            options,
            |workspace| workspace.projects.active_mut().focus_pane(Focus::Editor),
            async move |handle, app| {
                let _keep_temp = temp;
                native_test::prepare_project_layout(handle, app).await?;
                app.update_window(handle.into(), |_, window, cx| {
                    window.draw(cx).clear(cx);
                })?;
                let parent = handle.update(app, |workspace, window, cx| -> Result<Rect> {
                    workspace.sync(window, cx);
                    for command in [
                        "nnoremenu PopUp.Disabled l",
                        "nmenu disable PopUp.Disabled",
                        "nnoremenu PopUp.-sep- l",
                        "nnoremenu PopUp.Child.Step l",
                    ] {
                        ex(workspace, command, window, cx)?;
                    }
                    let editor = workspace.active_editor_area();
                    workspace.right_mouse_down(
                        &MouseDownEvent {
                            button: MouseButton::Right,
                            position: workspace.metrics.at(
                                (editor.x + editor.w - 3) as f32,
                                (editor.y + editor.h - 3) as f32,
                            ),
                            click_count: 1,
                            ..Default::default()
                        },
                        window,
                        cx,
                    );
                    let parent = workspace.vim_menu_area().context("Root missing")?;
                    ensure!(
                        workspace
                            .vim_menu
                            .as_ref()
                            .unwrap()
                            .selected()
                            .unwrap()
                            .label
                            == "Child",
                        "Initial selection must skip disabled rows and separators"
                    );
                    let position = workspace
                        .metrics
                        .at(parent.x as f32 + 2.5, parent.y as f32 + 3.5);
                    // Check the timer boundary without depending on the native timer resolution.
                    let viewport = workspace.vim_menu_viewport();
                    let metrics = workspace.vim_menu_metrics();
                    let disabled = metrics.at(parent.x as f32 + 2.5, parent.y as f32 + 1.5);
                    let now = std::time::Instant::now();
                    let menu = &mut workspace.vim_menu.as_mut().unwrap().menu;
                    let old = menu
                        .hover(position, viewport, &workspace.spacing, metrics, now)
                        .context("right-edge submenu was not under pointer after resize")?;
                    ensure!(!menu.finish_hover(old, old.deadline - Duration::from_micros(1)));
                    menu.hover(disabled, viewport, &workspace.spacing, metrics, now);
                    ensure!(
                        !menu.finish_hover(old, old.deadline),
                        "disabled row kept a stale timer"
                    );
                    let ticket = menu
                        .hover(position, viewport, &workspace.spacing, metrics, now)
                        .context("return to the submenu must arm a fresh timer")?;
                    ensure!(!menu.finish_hover(old, old.deadline + Duration::from_secs(1)));
                    ensure!(menu.finish_hover(ticket, ticket.deadline));
                    ensure!(menu.back(), "opened submenu must return to its parent");
                    menu.hover(disabled, viewport, &workspace.spacing, metrics, now);
                    workspace.mouse_move(
                        &gpui::MouseMoveEvent {
                            position,
                            pressed_button: None,
                            modifiers: Default::default(),
                        },
                        window,
                        cx,
                    );
                    ensure!(
                        workspace.vim_menu_area() == Some(parent),
                        "Hover opens after its delay"
                    );
                    Ok(parent)
                })??;
                let until = std::time::Instant::now() + Duration::from_secs(3);
                while handle.update(app, |ws, _, _| ws.vim_menu_area() == Some(parent))?
                    && std::time::Instant::now() < until
                {
                    app.background_executor()
                        .timer(Duration::from_millis(20))
                        .await;
                }
                handle.update(app, |workspace, window, cx| -> Result<()> {
                    let child = workspace.vim_menu_area().context("Hover submenu missing")?;
                    ensure!(child != parent, "200 ms elapsed but the submenu is still closed at {parent:?}, viewport {:?}", workspace.vim_menu_viewport());
                    ensure!(
                        child.x + child.w <= parent.x,
                        "Right-edge submenu must flip left, got {child:?} beside {parent:?}, viewport {:?}", workspace.vim_menu_viewport()
                    );
                    let viewport = workspace.vim_menu_viewport();
                    ensure!(child.y >= viewport.y && child.y + child.h <= viewport.y + viewport.h);
                    // Menus expose the window material; no underlying retained glyphs may
                    // survive under either level, including a left-flipped child.
                    let owner = workspace.footer_panel.entity_id();
                    let menu = &workspace.vim_menu.as_ref().unwrap().menu;
                    let underlay = crate::grid::render::GridLayer {
                        panel: workspace.footer_panel.clone(), bounds: viewport.pixels(workspace.metrics), clip: None, feather: Default::default(),
                    };
                    let layers = menu.layers_over(vec![underlay], viewport, &workspace.spacing, workspace.metrics, window, cx);
                    let levels: Vec<_> = layers.iter().filter(|layer| menu.owns_layer(layer)).collect();
                    ensure!(levels.len() == 4 && levels.iter().all(|layer| layer.feather.is_empty()),
                        "a flipped child must preserve the parent's entire border and text");
                    for mask in menu.masks(workspace.metrics, window, cx) {
                        // Every edge of the envelope hides its underlay, including the corners.
                        let interior = mask.bounds.inset(px(0.5 / window.scale_factor()));
                        ensure!(layers.iter().filter(|layer| layer.panel.entity_id() == owner)
                            .all(|layer| {
                                let overlap = layer.clip.unwrap_or(layer.bounds).intersect(&interior);
                                overlap.size.width <= px(0.001) || overlap.size.height <= px(0.001)
                            }), "retained content leaked into a menu");
                    }
                    let editor_cursor = workspace.projects.active().editor.vim().doc.cursor;
                    workspace.mouse_down(
                        &MouseDownEvent {
                            button: MouseButton::Left,
                            position: workspace
                                .metrics
                                .at(viewport.x as f32 + 4.5, viewport.y as f32 + 2.5),
                            click_count: 1,
                            ..Default::default()
                        },
                        window,
                        cx,
                    );
                    ensure!(workspace.vim_menu.is_none());
                    ensure!(
                        workspace.projects.active().editor.vim().doc.cursor == editor_cursor,
                        "Dismissal click must not move the underlying editor caret"
                    );
                    press(workspace, "l", window, cx)?;
                    ensure!(
                        workspace.projects.active().editor.vim().doc.cursor == editor_cursor + 1,
                        "First normal-mode key after dismissal must reach the editor"
                    );
                    Ok(())
                })?
            },
        )
    }

    /// Exercise actual right-click activation in Select mode, then open a nested menu via :popup.
    #[test]
    #[ignore = "opens a native Windows workspace"]
    fn native_vim_menu_click_preserves_or_exits_select_with_gv() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let project = temp.path().join("project");
        fs::create_dir(&project)?;
        fs::write(project.join("README.md"), "abcdef\n")?;
        let options = Options::take(&mut vec!["--no-plugins".into()], temp.path())?;
        native_test::run_async(
            project,
            options,
            |workspace| workspace.projects.active_mut().focus_pane(Focus::Editor),
            async move |handle, app| {
                let _keep_temp = temp;
                native_test::prepare_project_layout(handle, app).await?;
                handle.update(app, |workspace, window, cx| -> Result<()> {
                    workspace.sync(window, cx);
                    for command in [
                        "vnoremenu PopUp.&Keep <Esc>",
                        "vnoremenu PopUp.&Exit <Esc>gV",
                        "nnoremenu Tools.Edit.Step l",
                        "tmenu PopUp.Exit Finish the selection",
                    ] {
                        ex(workspace, command, window, cx)?;
                    }
                    for key in ["g", "h", "right", "right"] {
                        press(workspace, key, window, cx)?;
                    }
                    let vim = workspace.projects.active().editor.vim();
                    let selected = vim.selection().context("Select region missing")?;
                    ensure!(vim.accepts_text());
                    let popup = |workspace: &mut Workspace,
                                 window: &mut Window,
                                 cx: &mut Context<Workspace>| {
                        let editor = workspace.active_editor_area();
                        workspace.right_mouse_down(
                            &MouseDownEvent {
                                button: MouseButton::Right,
                                position: workspace
                                    .metrics
                                    .at(editor.x as f32 + 4.5, editor.y as f32 + 2.5),
                                click_count: 1,
                                ..Default::default()
                            },
                            window,
                            cx,
                        );
                    };
                    let path = vec!["PopUp".into()];
                    popup(workspace, window, cx);
                    ensure!(!workspace.accepts_native_text());
                    let area = workspace.vim_menu_area().context("Vim menu not visible")?;
                    ensure!(
                        area.h == 5,
                        "The tips need their own row below both entries"
                    );
                    workspace.hover_vim_menu(
                        workspace
                            .metrics
                            .at(area.x as f32 + 2.5, area.y as f32 + 2.5),
                        window,
                        cx,
                    );
                    ensure!(
                        workspace
                            .vim_menu
                            .as_ref()
                            .and_then(|menu| menu.selected())
                            .and_then(|entry| entry.tooltip.as_deref())
                            == Some("Finish the selection")
                    );
                    click(workspace, &path, "Keep", window, cx)?;
                    let vim = workspace.projects.active().editor.vim();
                    ensure!(vim.accepts_text() && vim.selection().as_ref() == Some(&selected));
                    popup(workspace, window, cx);
                    click(workspace, &path, "Exit", window, cx)?;
                    let vim = workspace.projects.active().editor.vim();
                    ensure!(vim.mode == Mode::Normal && vim.selection().is_none());
                    for key in ["g", "v"] {
                        press(workspace, key, window, cx)?;
                    }
                    ensure!(
                        workspace
                            .projects
                            .active()
                            .editor
                            .vim()
                            .selection()
                            .as_ref()
                            == Some(&selected)
                    );
                    ex(workspace, "popup PopUp", window, cx)?;
                    ensure!(workspace.vim_menu.is_some());
                    press(workspace, "escape", window, cx)?;
                    ensure!(
                        workspace
                            .projects
                            .active()
                            .editor
                            .vim()
                            .selection()
                            .as_ref()
                            == Some(&selected)
                    );
                    press(workspace, "escape", window, cx)?;
                    press(workspace, "0", window, cx)?;
                    ex(workspace, "popup Tools", window, cx)?;
                    click(workspace, &["Tools".into()], "Edit", window, cx)?;
                    click(
                        workspace,
                        &["Tools".into(), "Edit".into()],
                        "Step",
                        window,
                        cx,
                    )?;
                    ensure!(workspace.vim_menu.is_none());
                    ensure!(workspace.projects.active().editor.vim().doc.cursor == 1);
                    for index in 0..24 {
                        ex(
                            workspace,
                            &format!("nnoremenu Long.Row{index:02} l"),
                            window,
                            cx,
                        )?;
                    }
                    ex(workspace, "popup Long", window, cx)?;
                    press(workspace, "pagedown", window, cx)?;
                    ensure!(workspace.vim_menu.as_ref().unwrap().scrolling());
                    press(workspace, "end", window, cx)?;
                    let menu = workspace
                        .vim_menu
                        .as_ref()
                        .context("Long menu not visible")?;
                    ensure!(menu.selected().is_some_and(|entry| entry.label == "Row23"));
                    // End reveals the final row at the only valid offset; it may already be settled.
                    press(workspace, "down", window, cx)?;
                    ensure!(
                        workspace
                            .vim_menu
                            .as_ref()
                            .and_then(VimMenu::selected)
                            .is_some_and(|entry| entry.label == "Row23")
                    );
                    press(workspace, "home", window, cx)?;
                    ensure!(
                        workspace
                            .vim_menu
                            .as_ref()
                            .and_then(VimMenu::selected)
                            .is_some_and(|entry| entry.label == "Row00")
                    );
                    press(workspace, "escape", window, cx)?;
                    ensure!(workspace.projects.active().editor.vim().doc.cursor == 1);
                    Ok(())
                })?
            },
        )
    }
}
