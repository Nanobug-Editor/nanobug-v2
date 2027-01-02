//! Workspace adapter for manager input.

use super::*;
use crate::grid::windows::plugin_manager::ListTabClose;
use gpui::{Pixels, Point};
use nanobug::commands::{Call, Source};
use serde_json::json;

impl Workspace {
    pub(in crate::grid::workspace) fn open_plugin_manager(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.plugins.session.is_none() {
            return;
        }
        if !self.plugins.open {
            self.plugins.manager_opening = self.plugins.manager_opening.wrapping_add(1);
            self.plugins.manager.reset_list_tabs();
        }
        self.plugins.pending_native_open = None;
        self.plugins.open = true;
        self.clear_canvas_focus();
        self.end_plugin_field_drag();
        if let Some(trace) = &self.plugins.trace {
            trace.mark("manager_open", serde_json::Value::Null);
        }
        self.plugins.surface.focused = false;
        self.plugins.composition.clear();
        self.plugins.manager.all_projects = self.plugins.active.is_none();
        self.plugins.manager.local_project = false;
        if self.plugins.manager.page == Page::Marketplace {
            self.plugins.send(Action::OpenMarketplace);
        }
        self.plugin_refresh(window, cx);
    }

    /// Close the plugin title at `position`, keeping remaining pages and the existing cancel rules.
    pub(in crate::grid::workspace) fn middle_close_plugin_title(
        &mut self,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.plugins.open {
            return false;
        }
        let area = self.plugin_manager_area();
        let outer_title = self
            .plugin_panel()
            .read(cx)
            .title_at(area, position, self.metrics);
        let view = self.plugin_manager_view();
        let page = if view.uses_plugin_list_layout() {
            let (x, row) = self.metrics.cell(position);
            area.contains(x, row)
                .then(|| view.tab_at(area, (x - area.x, row - area.y)))
                .flatten()
                .map(|index| Page::ALL[index])
                .or_else(|| outer_title.then_some(self.plugins.manager.page))
        } else {
            None
        };
        if page.is_none() && !outer_title {
            return false;
        }
        match (self.plugin_manager_mode(), page) {
            ("waiting", _) => {}
            ("credential" | "input", _) => self.manager_prompt_click(true, window, cx),
            ("document", _) => {
                self.manager_command("plugins.close_document", json!({}), window, cx)
            }
            ("review" | "remove", _) => {
                self.manager_command("plugins.cancel_review", json!({}), window, cx)
            }
            ("list" | "detail", Some(page)) => {
                self.manager_command(
                    "plugins.close_tab",
                    json!({"index":page as usize}),
                    window,
                    cx,
                );
            }
            _ => self.manager_command("plugins.back", json!({}), window, cx),
        }
        true
    }

    pub(super) fn close_manager_title(
        &mut self,
        page: Page,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.plugins.manager.focus_source();
        match self.plugins.manager.close_list_tab(page) {
            ListTabClose::Window => self.plugin_back(),
            ListTabClose::Page(Some(action)) => {
                self.plugins.send(*action);
            }
            ListTabClose::Page(None) => {}
        }
        self.plugin_refresh(window, cx);
    }

    /// Browse for a local archive in `window` from this profile's last ZIP directory.
    /// Restore the manager through `cx` when the chooser closes.
    pub(super) fn choose_plugin_zip(
        &mut self,
        req: &nanobug::commands::Invocation,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> nanobug::commands::Execution<()> {
        use nanobug::commands::{Execution, Failure};
        let (job, done) = req.pending();
        let initial = self
            .projects
            .active_project()
            .map(|project| project.root.clone());
        let remembered_directory = self
            .plugins
            .session
            .as_ref()
            .map_or_else(|| Arc::clone(&self.plugins.view), Session::view)
            .local_zip_directory
            .clone();
        self.plugins.open = false;
        self.plugins.composition.clear();
        if !self.choose_file(
            initial,
            remembered_directory,
            &["zip"],
            move |workspace, path, window, cx| {
                workspace.plugins.open = true;
                if let Some(path) = path
                    && !done.is_cancelled()
                {
                    workspace.enqueue_package(
                        nanobug::plugins::session::PackageOperation::InspectZip(path),
                        done,
                    );
                } else {
                    done.finish(Err(Failure::cancelled()));
                }
                workspace.plugin_refresh(window, cx);
            },
            window,
            cx,
        ) {
            self.plugins.open = true;
            return Execution::failure(Failure::unavailable("plugin_zip_picker_busy"));
        }
        job
    }

    /// Show document results in the native list with the cursor in command mode.
    pub(in crate::grid::workspace) fn open_document_list(&mut self) {
        self.plugins.open = true;
        self.plugins.manager.prompt = None;
        self.plugins.manager.help = false;
        self.plugins.manager.selection = 0;
        self.plugins.manager.offset = 0;
        self.plugins.composition.clear();
    }

    pub(in crate::grid::workspace) fn plugin_refresh(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.refresh_plugin_shortcut_labels();
        if let Some(trace) = &self.plugins.trace {
            trace.mark(
                "manager_input",
                serde_json::json!({
                    "open": self.plugins.open,
                    "prompt": self.plugins.manager.prompt.is_some(),
                    "page": self.plugins.manager.page as usize,
                    "details": self.plugins.manager.detail.is_some(),
                    "help": self.plugins.manager.help,
                    "search_bytes": self.plugins.manager.search.len(),
                    "selection": self.plugins.manager.selection,
                    "surface_input": self.plugins.surface.focused,
                }),
            );
        }
        self.advance_plugin_list(window, cx);
        // Two selections can change within a single native frame. Retire the old recipient now.
        self.detach_stale_package_requests();
        self.flush_notifications(window, cx);
        self.publish_plugin_ui(window, cx);
    }

    pub(in crate::grid::workspace) fn advance_install_review(&mut self, token: u64, forward: bool) {
        let Some(review) = self
            .plugins
            .view
            .review
            .as_ref()
            .filter(|review| review.token == token)
        else {
            return;
        };
        let (pages, current) = self
            .plugin_manager_view()
            .install_review_page(review, self.plugin_manager_area());
        self.plugins.manager.review_token = Some(token);
        self.plugins.manager.review_page = if forward {
            (current + 1).min(pages.len() - 1)
        } else {
            current.saturating_sub(1)
        };
    }

    /// Use native text entry only for the active prompt or plugin text field.
    pub(in crate::grid::workspace) fn plugin_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.plugins.open && self.native_overlay().is_some() {
            // Native text leaves printable keys for GPUI; do not retry them as legacy field input.
            return self.native_plugin_key(event, window, cx);
        }
        if self.plugins.open && !self.plugins.protects_input() {
            return !self.plugins.manager_accepts_text();
        }
        if self.plugins.file_busy
            || self.plugins.credential_waiting
            || self
                .plugins
                .close_draft
                .as_ref()
                .is_some_and(|close| close.waiting)
        {
            return true;
        }
        self.plugins.open && self.protected_response_key(event, window, cx)
    }

    pub(in crate::grid::workspace) fn plugin_commit(
        &mut self,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.native_plugin_text(text, window, cx) {
            return true;
        }
        if !self.plugins.accepts_text() {
            return false;
        }
        if let Some(input) = &mut self.plugins.manager.prompt {
            let multiline = matches!(input.kind, Prompt::Rule { .. } | Prompt::Setting { .. });
            let clean = || {
                text.chars()
                    .filter(|&ch| !ch.is_control() || multiline && matches!(ch, '\t' | '\n'))
            };
            if clean().next().is_none() {
                return true;
            }
            let accepted = match &mut input.kind {
                Prompt::Search | Prompt::Development => input
                    .field
                    .insert(&mut input.value, &clean().collect::<String>()),
                kind => {
                    let (value, limit) = match kind {
                        Prompt::Credential { value, .. } => (&mut **value, 2048),
                        _ => (&mut input.value, 64 * 1024),
                    };
                    let fits = value.len() + clean().map(char::len_utf8).sum::<usize>() <= limit;
                    if fits {
                        value.extend(clean());
                    }
                    fits
                }
            };
            if !accepted {
                self.warn_plugin_input(
                    nanobug::i18n::text("plugin_feedback.input_kept").into(),
                    window,
                    cx,
                );
            }
        } else {
            let clean = text
                .chars()
                .filter(|ch| !ch.is_control())
                .collect::<String>();
            if clean.is_empty() {
                return true;
            }
            if self
                .plugins
                .surface
                .field
                .insert(&mut self.plugins.surface.draft, &clean)
            {
                self.plugins.request_draft();
            } else {
                self.set_status(nanobug::i18n::text("plugin_feedback.draft_unchanged").into());
            }
        }
        self.plugin_refresh(window, cx);
        true
    }

    pub(in crate::grid::workspace) fn plugin_click(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.native_plugin_click(event, window, cx) {
            return true;
        }
        let (x, y) = self.metrics.cell(event.position);
        if self.plugins.open {
            if self.plugins.file_busy
                || self.plugins.credential_waiting
                || self
                    .plugins
                    .close_draft
                    .as_ref()
                    .is_some_and(|close| close.waiting)
            {
                return true;
            }
            let area = self.plugin_manager_area();
            if area.contains(x, y) && event.button == gpui::MouseButton::Left {
                self.plugin_manager_click(area, event, window, cx);
            }
            self.plugin_refresh(window, cx);
            return true;
        }
        if let Some(area) = self.plugin_surface_area()
            && self
                .plugins
                .surface
                .painted_legacy()
                .is_some_and(|painted| painted.bounds.contains(&event.position))
        {
            if self
                .plugin_input_bounds(area)
                .is_some_and(|input| input.contains(&event.position))
            {
                self.clear_canvas_focus();
                self.plugins.surface.focused = true;
                let input = self.plugin_surface_input_area(area);
                self.press_plugin_field(input, event.position, event.modifiers.shift, window, cx);
            } else if !self.plugin_canvas_down(event) {
                self.activate_surface_hit(event, window, cx);
            }
            self.plugin_refresh(window, cx);
            return true;
        }
        self.clear_canvas_focus();
        self.end_plugin_field_drag();
        if self.plugins.surface.focused {
            self.plugins.surface.focused = false;
            self.plugins.composition.clear();
            self.plugin_refresh(window, cx);
        }
        false
    }

    /// Inline inputs share clicks with the browser. Secondary prompts remain modal.
    pub(in crate::grid::workspace) fn plugin_manager_click(
        &mut self,
        area: Rect,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let p = event.position - area.pixels(self.metrics).origin;
        let visual_y = f32::from(p.y) / self.metrics.lh;
        let visual_x = f32::from(p.x) / self.metrics.cw;
        let (x, row) = (visual_x.floor() as usize, visual_y.floor() as usize);
        if self.plugins.manager.help {
            return;
        }
        let view = self.plugin_manager_view();
        if view.uses_plugin_list_layout() {
            if self.plugins.manager.prompt.is_some() {
                let layout = view.plugin_list_layout(area);
                if layout.filter.bounds().contains(x, row) {
                    if self.plugins.composition.is_empty() {
                        let draft = view.plugin_list_prompt(&layout.filter);
                        let byte = layout.filter.byte_at(&draft, visual_x, &self.spacing);
                        self.manager_command(
                            "plugins.place_caret",
                            json!({"byte":byte,"extend":event.modifiers.shift}),
                            window,
                            cx,
                        );
                    }
                    return;
                }
                // The visible confirmation row covers Commands and ZIP while editing.
                if layout.action_area().contains(x, row)
                    && let Some(cancel) = layout.prompt_actions(&self.spacing).cancel_at(x)
                {
                    self.manager_prompt_click(cancel, window, cx);
                    return;
                }
            }
            // Resolve the original target before blurring. Discard only the uncommitted draft.
            let hit = view.browser_hit(area, x, row, visual_y);
            if self.plugins.manager.prompt.is_some() {
                self.manager_prompt_click(true, window, cx);
            }
            if let Some(hit) = hit {
                self.click_browser(hit, event.click_count > 1, window, cx);
            }
            return;
        }
        if self.plugins.view.review.is_some() || self.plugins.manager.confirm_remove.is_some() {
            if row == 2
                && let Some(review) = &self.plugins.view.review
                && !review.readmes.documents().is_empty()
            {
                self.manager_command("plugins.review_document", json!({}), window, cx);
                return;
            }
            if let Some(accept) = view
                .response_buttons(area)
                .click(self.metrics.cell(event.position), event.click_count)
            {
                self.manager_command(
                    if accept {
                        "plugins.accept_review"
                    } else {
                        "plugins.cancel_review"
                    },
                    json!({}),
                    window,
                    cx,
                );
            }
            return;
        }

        if self.plugins.manager.prompt.is_some() {
            if let Some(accept) = view
                .response_buttons(area)
                .click(self.metrics.cell(event.position), event.click_count)
            {
                self.manager_prompt_click(!accept, window, cx);
            }
            return;
        }
        if let Some(tab) = view.tab_at(area, (x, row)) {
            self.manager_command("plugins.detail", json!({"index":tab}), window, cx);
            return;
        }
        let entries = view.entries_area(area);
        if entries.contains(x, row) {
            let list = view.plugin_list(entries.h, view.plugin_row_count(area));
            if let Some(index) = list.hit(visual_y - entries.y as f32) {
                self.select_manager_list_row(index, event.click_count > 1, window, cx);
            }
        }
    }

    /// Clicks and wheel steps share the pointer command. Only a double click can activate.
    pub(super) fn select_manager_list_row(
        &mut self,
        index: usize,
        activate: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.plugins.protects_input() {
            self.protected_response(
                "credential.select",
                json!({"index":index,"activate":activate}),
                Call::user(Source::Pointer),
                window,
                cx,
            );
        } else {
            self.click_manager_row("list", index, activate, window, cx);
        }
    }

    fn manager_prompt_click(&mut self, cancel: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.plugins.protects_input() {
            self.protected_response(
                if cancel {
                    "credential.cancel"
                } else {
                    "credential.confirm"
                },
                json!({}),
                Call::user(Source::Pointer),
                window,
                cx,
            );
        } else if cancel || self.plugins.composition.is_empty() {
            self.manager_command(
                if cancel {
                    "plugins.cancel_input"
                } else {
                    "plugins.finish_input"
                },
                json!({}),
                window,
                cx,
            );
        }
    }

    pub(in crate::grid::workspace) fn plugin_tab(&mut self, index: u8) {
        if self.plugins.credential_draft.is_none()
            && let Some(action) = self.plugins.manager.select_tab(index)
        {
            self.plugins.send(action);
        }
    }

    pub(in crate::grid::workspace) fn plugin_back(&mut self) {
        if self.plugins.credential_draft.is_some() {
            self.edit_plugin_credential();
            return;
        }
        if self.plugins.formatting.choices.take().is_some() {
            self.plugins.open = false;
            return;
        }
        if self.plugins.file_plan.take().is_some() || !self.plugins.file_report.is_empty() {
            self.plugins.file_report.clear();
            return;
        }
        if self.plugins.language.take().is_some() || self.plugins.outline.take().is_some() {
            self.plugins.open = false;
            return;
        }
        if self.plugins.edit_plan.take().is_some() || self.plugins.edit_check.take().is_some() {
            return;
        }
        if self.plugins.close_draft.take().is_some() {
            self.settle_close(Err(nanobug::commands::Failure::cancelled()));
            self.forced_editor_close = None;
            self.plugins.open = false;
            self.plugins.resume_project_windows_after_close();
            return;
        }
        if !self.plugins.manager.navigate_back() {
            self.plugins.open = false;
        }
    }

    pub(super) fn selected_manager_action(&self) -> Option<Target> {
        let row = self
            .plugin_manager_view()
            .into_action_rows()
            .into_iter()
            .nth(self.plugins.manager.selection)?;
        (!row.disabled).then_some(row.target)
    }

    pub(super) fn manager_can_activate(&self) -> bool {
        let view = self.plugin_manager_view();
        if self.plugins.manager.showing_commands() && !self.plugins.has_operation_rows() {
            return self
                .plugins
                .manager
                .selected_command(&self.plugins.view, self.plugins.active)
                .is_some();
        }
        if view.uses_plugin_list_layout() && self.plugins.manager.detail.is_some() {
            if view.market_index().is_some() {
                return true;
            }
            if view.browser_state(self.plugin_manager_area()).document {
                return false;
            }
        }
        view.comparison_preview().is_none()
            && view
                .rows()
                .get(self.plugins.manager.selection)
                .is_some_and(|row| !row.disabled && !matches!(row.target, Target::None))
    }

    pub(super) fn activate_manager_selection(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // A result publication can arrive between paint and Enter. Reconcile the stable selection
        // before rebuilding the owned action, rather than activating a different positional row.
        let _ = self.plugin_manager_view().rows();
        self.plugins.manager.reconcile_result_selection();
        if self.plugin_manager_view().comparison_preview().is_some() {
            return;
        }
        let rows = self.plugin_manager_view().into_action_rows();
        let selected = self
            .plugins
            .manager
            .selection
            .min(rows.len().saturating_sub(1));
        let Some(row) = rows.into_iter().nth(selected) else {
            return;
        };
        match row.target {
            Target::None => {}
            Target::ToggleModules => self.plugins.manager.toggle_modules(),
            Target::Details(namespace) => {
                let page = self.plugins.manager.detail_page;
                self.plugins.manager.focus_detail(namespace, page);
            }
            // These rows need the original caller and the actual asynchronous receipt.
            Target::Action(_) | Target::RetryModule(_) | Target::ConfigureShortcut(_) => {}
            Target::Surface(key) => {
                let Some(surface) = self.plugins.view.surfaces.get(&key) else {
                    return;
                };
                self.plugins.open = false;
                self.plugins.pending_project_surface = None;
                self.plugins.surface.attach(key, surface, true);
                self.plugins.interaction = Default::default();
            }
            Target::Scope => {
                if self.plugins.active.is_some() {
                    let manager = &mut self.plugins.manager;
                    if manager.detail_page == Detail::Settings
                        && !manager.all_projects
                        && !manager.local_project
                    {
                        manager.local_project = true;
                    } else {
                        manager.all_projects = !manager.all_projects;
                        manager.local_project = false;
                    }
                }
            }
            Target::Detail(detail) => {
                if detail == Detail::Compare {
                    let configurations = Arc::clone(&self.plugins.view.configurations);
                    let Some(scope) = self
                        .plugins
                        .scope()
                        .filter(|scope| configurations.contains_key(scope))
                    else {
                        return;
                    };
                    let Some(target) = self.selected_config_target(scope) else {
                        return;
                    };
                    self.plugins
                        .manager
                        .begin_comparison(target, configurations, selected);
                } else {
                    self.plugins.manager.open_detail_page(detail);
                }
            }
            Target::Compare(source) => {
                self.plugins.manager.preview_comparison(source, selected);
            }
            Target::Retained => {
                self.plugins.manager.retained_open = !self.plugins.manager.retained_open
            }
            Target::CleanCredentials => {
                self.plugins.manager.toggle_cleanup(true);
            }
            Target::CleanLocal => {
                self.plugins.manager.toggle_cleanup(false);
            }
            Target::Prompt(input) => self.plugins.manager.prompt = Some(input),
            Target::RetryDraftClose | Target::DiscardDraftClose => {}
            Target::ExportDraft => {
                self.plugins.manager.prompt = Some(Input::new(Prompt::ExportDraft, String::new()))
            }
            Target::CancelDraftClose => self.plugin_back(),
            // Only a protected response to the current credential review may act on these.
            Target::ApplyCredential | Target::EditCredential | Target::DiscardCredential => {}
            // The manager command handler waits for these dedicated operations.
            Target::Command(..) | Target::ApplyEdits | Target::ApplyFiles => {}
            Target::Formatter(key) => self.choose_formatter(key, window, cx),
            Target::Completion(text) => {
                if let Some(edit) = self
                    .plugins
                    .language
                    .as_ref()
                    .map(|results| results.insertion(text))
                {
                    self.use_language_result(Some(edit), None, window, cx);
                }
            }
            Target::CompletionEdit(edit) => self.use_language_result(Some(edit), None, window, cx),
            Target::Diagnostic(offset) => self.use_language_result(None, Some(offset), window, cx),
            Target::Definition(item) => self.use_definition(item, window, cx),
            Target::Symbol(offset) => self.jump_to_symbol(offset, window, cx),
        }
    }
}
