//! Coordinate viewport scrolling, frame invalidation and the logical/animated cursor positions.

use crate::grid::{
    render::{CursorCell, CursorContent, Rect},
    windows::{
        editor::{EditorWindow, MarkdownViewMode},
        help::HelpWindow,
        manager::ManagerWindow,
        settings::CursorRegion,
        start::{StartFocus, StartPage},
    },
};

use super::{Workspace, language::language_list_bounds, layout::Focus};
use crate::ui::{text::UNITS_PER_COLUMN, theme::ThemeComponent};
use gpui::{Context, Window};
use nanobug::{
    animation::{
        cursor::{Geometry, Vec2},
        scroll::{GridScroll, ScrollInput},
    },
    vim::Mode,
};

/// Coordinate space owning the logical caret, used to rebase cursor animation during scrolling.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum CursorSpace {
    /// Scrolling rows of a menu that owns the shared cursor.
    Menu,
    /// Tree, form or floating selector in the settings overlay.
    Settings(CursorRegion),
    /// Start page menu, selected project row or project filter.
    Start(StartFocus),
    /// File manager viewport.
    Manager,
    /// One document viewport, identified by its buffer index.
    Document(usize),
    /// Shaped Markdown and the fixed search field in a focused definition popup.
    HoverBody,
    HoverSearch,
    /// Fixed command/search row.
    CommandLine,
    /// Editable command-line history viewport.
    CommandWindow,
    /// Fixed prompt row within the command-line history window.
    CommandWindowPrompt,
    /// Shortcut-help list viewport.
    HelpList,
    /// Fixed description filter prompt.
    HelpFilter,
    /// Fixed language choices in the lower-right popup.
    LanguageList,
    /// Highlighted row of the file picker.
    FilePicker,
    /// Editable filter, path, or filename prompt.
    FilePickerInput,
    /// Selected row of the plugin manager.
    PluginManager,
    /// Text prompt inside the plugin manager.
    PluginPrompt,
    /// Focused input provided by a plugin surface.
    PluginInput,
    /// Independently scrolling native pane, popup, or fixed command row.
    NativePlugin(gpui::EntityId),
    /// The experiment's locally owned text input.
    #[cfg(feature = "plugin-probe")]
    PluginProbe,
    /// Read-only editor viewport in the two-column file preview.
    FilePreviewText,
    /// Fixed search or command line for the read-only preview.
    FilePreviewInput,
}

impl Workspace {
    /// Resolve the logical caret's position and width in visual grid columns, plus its input state.
    pub(super) fn caret(&self) -> (f32, f32, f32, bool, bool) {
        if let Some((prompt, area)) = self.command_prompt.as_ref().zip(self.command_prompt_area()) {
            return prompt.caret(area, &self.spacing);
        }
        if let Some((palette, area)) = self.palette.as_ref().zip(self.palette_area()) {
            return palette.caret(area, &self.spacing);
        }
        if let Some((dialog, area)) = self.manager_dialog.as_ref().zip(self.manager_dialog_area()) {
            return dialog.caret(area, &self.spacing);
        }
        if let Some(menu) = self.cursor_menu() {
            let Some((body, selected, scroll)) =
                menu.row_position(self.vim_menu_viewport(), &self.spacing)
            else {
                return (0., 0., 1., false, false);
            };
            let left = body.pixels(self.vim_menu_metrics()).left();
            let row = selected as f32 - scroll;
            return (
                f32::from(left - self.metrics.origin.x) / self.metrics.cw,
                body.y as f32 + row,
                1.,
                false,
                body.w > 0 && row >= -0.001 && row + 1. <= body.h as f32 + 0.001,
            );
        }
        if let Some(settings) = &self.settings {
            let insert = settings.accepts_text();
            return settings
                .caret(self.settings_area(), &self.spacing)
                .map_or((0., 0., 1., insert, false), |(x, y)| {
                    (x, y, 1., insert, true)
                });
        }
        if let Some((history, area)) = self.command_window.as_ref().zip(self.command_window_area())
        {
            return history.caret(area, &self.spacing);
        }
        if let Some(caret) = self.plugin_caret() {
            return caret;
        }
        #[cfg(feature = "plugin-probe")]
        if let Some((x, y)) = self.probe_caret() {
            return (x, y, 1., true, true);
        }
        if let Some(list) = &self.help.list {
            let area = self.help_layout();
            if let Some((x, y)) = self.help.filter_caret(area, &self.spacing, self.metrics) {
                return (x, y, 1., true, true);
            }
            let body = self.help.body(area);
            let origin = body
                .pixels(HelpWindow::content_metrics(self.metrics))
                .origin;
            let top = f32::from(origin.y - self.metrics.origin.y) / self.metrics.lh;
            let row = list.selected_line() as f32 - list.scroll.y().position();
            return (
                body.x as f32,
                top + row,
                1.,
                false,
                !list.selected_lines().is_empty()
                    && row + list.selected_lines().len() as f32 > 0.
                    && row < body.h as f32,
            );
        }
        if let Some((x, y)) = self.language_caret() {
            return (x, y, 1., false, true);
        }
        if let Some(session) = &self.file_picker {
            if session.previewing_file() {
                return session
                    .focused_editor()
                    .map_or((0., 0., 1., false, false), |editor| {
                        self.file_preview_caret(editor)
                    });
            }
            return session
                .state
                .caret(self.file_picker_layout(), &self.spacing);
        }
        let Some(project) = self.projects.active_project() else {
            return (0., 0., 1., false, false);
        };
        if project.focus == Focus::Manager
            && let Some(manager) = &project.manager
        {
            let body = ManagerWindow::body(self.layout.tree);
            let viewport = manager.viewport(self.layout.tree);
            let row = viewport.row_y(manager.tree().selected);
            let y = body.y as f32 + row.unwrap_or(0.);
            // The row caret starts in the same column at every nesting depth.
            return (
                body.x as f32,
                y,
                1.,
                false,
                row.is_some_and(|row| {
                    viewport.is_pinned(manager.tree().selected)
                        || row >= viewport.pinned_count() as f32
                }) && y + 1. <= (body.y + body.h) as f32 + 0.001,
            );
        }
        let buffer = project.editor.buffer();
        let vim = &buffer.vim;
        if matches!(vim.mode, Mode::Command | Mode::Search) {
            let slot = self.footer_slots().left;
            let units = self
                .spacing
                .fitting_cells(
                    &project.editor.command_caret_text(),
                    slot.len() * UNITS_PER_COLUMN,
                )
                .last()
                .map_or(0, |cell| cell.end);
            let (x, y) = self
                .footer_caret_position(slot.start as f32 + units as f32 / UNITS_PER_COLUMN as f32);
            return (x, y, 1., true, true);
        }
        project
            .editor
            .body_caret(self.active_editor_area(), &self.spacing)
    }

    /// Coordinate system that should move with a scrolling viewport.
    pub(super) fn cursor_space(&self) -> CursorSpace {
        if self.command_prompt.is_some() || self.palette.is_some() || self.manager_dialog.is_some()
        {
            return CursorSpace::FilePickerInput;
        }
        if self.cursor_menu().is_some() {
            return CursorSpace::Menu;
        }
        if let Some(settings) = &self.settings {
            return CursorSpace::Settings(settings.cursor_region());
        }
        if let Some(history) = &self.command_window {
            return if matches!(history.editor.vim().mode, Mode::Command | Mode::Search) {
                CursorSpace::CommandWindowPrompt
            } else {
                CursorSpace::CommandWindow
            };
        }
        if self.plugins.manager_accepts_text() {
            return CursorSpace::PluginPrompt;
        }
        if self.plugins.open {
            return CursorSpace::PluginManager;
        }
        if self.native_overlay_focused() || self.plugins.surface.focused {
            if let Some(panel) = self.native_overlay() {
                if panel
                    .editor()
                    .is_some_and(|editor| matches!(editor.vim().mode, Mode::Command | Mode::Search))
                {
                    return CursorSpace::NativePlugin(self.footer_panel.entity_id());
                }
                if let Some(viewport) = panel.cursor_viewport(self.metrics) {
                    return CursorSpace::NativePlugin(viewport.panel.entity_id());
                }
            }
            return CursorSpace::PluginInput;
        }
        #[cfg(feature = "plugin-probe")]
        if self.probe_has_focus() {
            return CursorSpace::PluginProbe;
        }
        if self.help.is_filtering() {
            CursorSpace::HelpFilter
        } else if self.help.is_open() {
            CursorSpace::HelpList
        } else if self.language_selection.is_some() {
            CursorSpace::LanguageList
        } else if let Some(session) = &self.file_picker {
            if let Some(editor) = session.focused_editor() {
                if matches!(editor.vim().mode, Mode::Command | Mode::Search) {
                    CursorSpace::FilePreviewInput
                } else {
                    CursorSpace::FilePreviewText
                }
            } else if session.state.prompt.is_some() {
                CursorSpace::FilePickerInput
            } else {
                CursorSpace::FilePicker
            }
        } else if let Some(page) = self.projects.start() {
            CursorSpace::Start(page.cursor_focus())
        } else if let Some(nav) = self.hover_navigation() {
            if nav.composition().is_some() {
                CursorSpace::HoverSearch
            } else {
                CursorSpace::HoverBody
            }
        } else if self.projects.active().focus == Focus::Manager {
            CursorSpace::Manager
        } else if matches!(
            self.projects.active().editor.vim().mode,
            Mode::Command | Mode::Search
        ) {
            CursorSpace::CommandLine
        } else {
            CursorSpace::Document(self.projects.active().editor.active_index())
        }
    }

    /// Rebuild changed panel cells and retarget the independent animated cursor.
    pub(super) fn sync(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.flush_plugin_open_files(window, cx);
        self.check_macro_focus(window, cx);
        self.sync_file_history(window, cx);
        self.apply_noswapfile_to_loaded();
        self.sync_auxiliary_editing();
        if let Some(project) = self.projects.active_project_mut() {
            for editor in project.editors_mut() {
                if editor.vim().is_plain() == self.keymap.vim_enabled {
                    editor.set_vim_enabled(self.keymap.vim_enabled);
                }
            }
        }
        self.observe_script_buffer(window, cx);
        if let Some(project) = self.projects.active_project_mut() {
            project.set_input_mappings(&self.input_mappings);
            project.refresh_shared_documents();
        }
        self.update_layout(window, cx);
        self.refresh_document_presentation();
        #[cfg(feature = "plugin-probe")]
        self.sync_probe_projects();
        self.sync_start_preview(window, cx);
        self.repaint([ScrollInput::Reveal; 3], window, cx);
    }

    /// Apply `inputs` for the manager rows, editor rows and editor columns in order.
    /// Rebase cursor effects through `cx` and report whether retained cells need rebuilding.
    pub(super) fn advance_scrolling(
        &mut self,
        inputs: [ScrollInput; 3],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.file_picker.is_some() {
            let changed = self.advance_file_preview([inputs[1], inputs[2]], cx);
            if self
                .file_picker
                .as_ref()
                .is_some_and(|session| !session.previewing_file() || session.state.scrolling())
            {
                self.refresh_file_picker(cx);
                return true;
            }
            return changed;
        }
        if self.plugins.open {
            self.advance_plugin_list(window, cx);
        }
        if self.projects.start().is_some() {
            self.advance_start_lists();
            return true;
        }
        let now = self.scroll_epoch.elapsed().as_secs_f64();
        let [tree_input, document_input, column_input] = inputs;
        let area = self.active_editor_area();
        let committed = self.flush_text_before_scroll(area, document_input, now, window, cx);
        let Some(project) = self.projects.active_project_mut() else {
            return false;
        };
        let column_input = match column_input {
            ScrollInput::Reveal if project.focus == Focus::Manager => ScrollInput::Advance,
            input => input,
        };
        let first_tree_row = project
            .manager
            .as_ref()
            .map_or(0, |manager| manager.scroll().first_cell());
        let header_changed = project.editor.advance_header_scroll(now);
        let (tree_changed, tree_delta) = project.manager.as_mut().map_or((false, 0.), |manager| {
            manager.track_view(tree_input, ManagerWindow::body(self.layout.tree).h, now)
        });

        let bound_correction = if project.focus == Focus::Editor {
            project.editor.scrollbind_focus_correction()
        } else {
            0
        };
        let bound_before = (project.focus == Focus::Editor)
            .then(|| project.editor.scrollbind_target())
            .flatten();
        let (document_changed, document_delta, column_delta) = project.editor.track_view(
            area,
            project.focus == Focus::Editor,
            &self.spacing,
            [document_input, column_input],
            now,
        );
        let (preview_source_changed, preview_source_delta) = project
            .editor
            .advance_markdown_preview(&self.markdown_cache, area, now);
        let bound_shift = bound_before
            .zip(project.editor.scrollbind_target())
            .map_or(bound_correction, |(before, after)| {
                bound_correction.saturating_add(after as isize - before as isize)
            });

        // The wheel can carry the selection to another file on a later frame,
        // including while a different pane owns the keyboard.
        if tree_changed
            && self.keymap.resolver.prefix().is_some()
            && self.shortcut_focus_for(self.shortcut_modal()) == "explorer"
        {
            self.cancel_registered_prefix(cx);
        }
        let space = self.cursor_space();
        let project = self.projects.active();
        let buffer = project.editor.buffer();
        if self.last_cursor_space == Some(space) {
            let owned = match space {
                CursorSpace::Manager => project
                    .manager
                    .as_ref()
                    .map(|manager| (manager.scroll(), tree_delta, None)),
                CursorSpace::Document(_) => {
                    Some(if let Some(terminal) = project.editor.terminal() {
                        (
                            terminal.scroll(),
                            document_delta,
                            Some((terminal.columns(), column_delta)),
                        )
                    } else {
                        (
                            buffer.scroll.y(),
                            document_delta + preview_source_delta,
                            Some((buffer.scroll.x(), column_delta)),
                        )
                    })
                }
                CursorSpace::Settings(_)
                | CursorSpace::Menu
                | CursorSpace::HoverBody
                | CursorSpace::HoverSearch
                | CursorSpace::Start(_)
                | CursorSpace::CommandLine
                | CursorSpace::CommandWindow
                | CursorSpace::CommandWindowPrompt
                | CursorSpace::HelpList
                | CursorSpace::HelpFilter
                | CursorSpace::FilePicker
                | CursorSpace::FilePickerInput
                | CursorSpace::PluginManager
                | CursorSpace::PluginPrompt
                | CursorSpace::PluginInput
                | CursorSpace::NativePlugin(_)
                | CursorSpace::FilePreviewText
                | CursorSpace::FilePreviewInput
                | CursorSpace::LanguageList => None,
                #[cfg(feature = "plugin-probe")]
                CursorSpace::PluginProbe => None,
            };
            let pinned_manager = space == CursorSpace::Manager
                && project.manager.as_ref().is_some_and(|manager| {
                    manager
                        .viewport(self.layout.tree)
                        .is_pinned(manager.tree().selected)
                });
            if pinned_manager {
                self.cursor.update(cx, |cursor, cx| {
                    cursor.follow_scroll(Vec2::default(), Vec2::default(), false, true, cx)
                });
            } else if let Some((rows, delta, columns)) = owned {
                self.follow_cursor_scroll(rows, delta, columns, cx);
            }
        }
        let changed = committed
            || tree_changed
            || document_changed
            || preview_source_changed
            || first_tree_row
                != project
                    .manager
                    .as_ref()
                    .map_or(0, |manager| manager.scroll().first_cell());
        if bound_shift != 0 {
            self.shift_scrollbound_editors(bound_shift, None);
        }
        self.advance_inactive_editor_scrolling() || changed || header_changed
    }

    /// Synchronize bound editors' relative offsets in the selected Tabpage.
    pub(super) fn sync_scrollbound_editors(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(project) = self.projects.active_project() else {
            return;
        };
        let align = project.editor.scrollbind_target().or_else(|| {
            project
                .page_editors()
                .find_map(|(_, editor)| editor.scrollbind_target())
        });
        if let Some(row) = align {
            self.shift_scrollbound_editors(0, Some(row));
            self.repaint([ScrollInput::Advance; 3], window, cx);
        }
    }

    /// Retarget independently animated views using the focused editor's scroll delta.
    fn shift_scrollbound_editors(&mut self, shift: isize, align: Option<usize>) {
        let areas = self.editor_rects();
        let now = self.scroll_epoch.elapsed().as_secs_f64();
        let project = self.projects.active_mut();
        let active = project.active_editor_id();
        for (pane, area) in areas {
            if (pane != active || align.is_some())
                && let Some(editor) = project.editor_by_id_mut(pane)
            {
                editor.scrollbind_rows(area, &self.spacing, shift, align, now);
            }
        }
    }

    /// Keep the animated cursor in its scrolling viewport through `cx`.
    /// `rows`, `delta` and optional `columns` describe the animated movement in cells.
    pub(super) fn follow_cursor_scroll(
        &self,
        rows: &GridScroll,
        delta: f32,
        columns: Option<(&GridScroll, f32)>,
        cx: &mut Context<Self>,
    ) {
        let shift = Vec2::new(
            columns.map_or(0., |(_, delta)| -delta * self.metrics.cw),
            -delta * self.metrics.lh,
        );
        let speed = Vec2::new(
            columns.map_or(0., |(scroll, _)| -scroll.velocity() * self.metrics.cw),
            -rows.velocity() * self.metrics.lh,
        );
        let active = rows.is_active() || columns.is_some_and(|(scroll, _)| scroll.is_active());
        let settling = rows.settling() && columns.is_none_or(|(scroll, _)| scroll.settling());
        self.cursor.update(cx, |cursor, cx| {
            cursor.follow_scroll(shift, speed, active, settling, cx)
        });
    }

    /// Apply popup scroll `input` and rebase its list caret through `cx`.
    /// Return whether retained rows or selection changed.
    fn advance_help_scrolling(&mut self, input: ScrollInput, cx: &mut Context<Self>) -> bool {
        let body = self.help.body(self.help_layout());
        let now = self.scroll_epoch.elapsed().as_secs_f64();
        let Some(list) = &mut self.help.list else {
            return false;
        };
        list.reflow(body.w, &self.spacing);
        let (changed, delta) = list.track(input, body.h, now);
        if self.last_cursor_space == Some(CursorSpace::HelpList)
            && let Some(list) = &self.help.list
            && !list.is_filtering()
        {
            self.follow_cursor_scroll(list.scroll.y(), delta, None, cx);
        }
        changed
    }

    /// Retarget the shared cursor in `window` using the active surface and its geometry through `cx`.
    pub(super) fn update_cursor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        use super::layout_motion::PaneKey;

        self.update_canvas_text_layout(window);
        let (x, y, width, insert, visible) = self.caret();
        let space = self.cursor_space();
        let hover = self.hover_navigation().and_then(|nav| {
            let popup = self.definition_hover_popup(window, cx)?;
            let bounds = nav.caret(&popup, self.metrics, &self.spacing)?;
            let clip = if space == CursorSpace::HoverSearch {
                popup.footer_bounds(self.metrics.lh)
            } else {
                popup.body_bounds()
            };
            Some((bounds, clip, nav.cursor_text(&popup, self.metrics.lh)))
        });
        let native_viewport = self
            .native_overlay()
            .and_then(|panel| panel.cursor_viewport(self.metrics))
            .filter(|viewport| space == CursorSpace::NativePlugin(viewport.panel.entity_id()));
        let pane = match space {
            CursorSpace::Manager => Some(PaneKey::Manager),
            CursorSpace::Document(_) => self
                .projects
                .active_project()
                .map(|project| PaneKey::Editor(project.active_editor_id())),
            _ => None,
        };
        let translation = pane.map_or_else(Default::default, |key| self.pane_translation(key));
        let pane_origin = pane.map(|key| {
            let area = match key {
                PaneKey::Manager => self.layout.tree,
                PaneKey::Editor(_) => self.active_editor_area(),
            };
            (key, area.pixels(self.metrics).origin + translation)
        });
        let space_changed = self.last_cursor_space != Some(space)
            || self.last_cursor_pane_origin.map(|(key, _)| key) != pane;
        // Rebase by displayed movement; a new target grid origin can change the
        // translation in the opposite direction while the pane itself stays still.
        let pane_delta = pane_origin
            .zip(self.last_cursor_pane_origin)
            .filter(|_| !space_changed)
            .map_or_else(Vec2::default, |((_, current), (_, previous))| {
                let delta = current - previous;
                Vec2::new(f32::from(delta.x), f32::from(delta.y))
            });
        let start = if matches!(space, CursorSpace::Start(_)) {
            self.start_layout()
        } else {
            None
        };
        let metrics = start.map_or(self.metrics, |_| StartPage::content_metrics(self.metrics));
        let start_caret = start
            .zip(self.projects.start())
            .map(|(layout, page)| page.caret(layout, metrics, &self.spacing));
        let (target, width, insert, visible) = if let Some((bounds, _, _)) = &hover {
            (
                bounds.origin,
                f32::from(bounds.size.width) / metrics.cw,
                space == CursorSpace::HoverSearch,
                true,
            )
        } else if let Some((cell, width)) = start_caret {
            (
                cell.origin,
                width,
                space == CursorSpace::Start(StartFocus::Filter),
                !self.small_modal_open() && space != CursorSpace::Start(StartFocus::Preview),
            )
        } else {
            let target = metrics.at(x, y);
            (target, width, insert, visible)
        };
        let target = target + translation;
        let mut clip_metrics = if space == CursorSpace::HelpList {
            HelpWindow::content_metrics(self.metrics)
        } else {
            self.metrics
        };
        let viewport = match space {
            CursorSpace::Menu => {
                clip_metrics = self.vim_menu_metrics();
                self.cursor_menu()
                    .and_then(|menu| menu.cursor_viewport())
                    .map(|body| (body.panel, body.area, body.scroll, body.rows, 0.))
            }
            CursorSpace::Manager => self.projects.active().manager.as_ref().map(|manager| {
                (
                    &self.manager_body,
                    ManagerWindow::body(self.layout.tree),
                    manager.scroll(),
                    manager.tree().entries.len(),
                    0.,
                )
            }),
            CursorSpace::Document(_) => {
                let editor = &self.projects.active().editor;
                let area = self.active_editor_area();
                Some(if let Some(terminal) = editor.terminal() {
                    let viewport = EditorWindow::terminal_viewport(area);
                    clip_metrics = viewport.metrics(self.metrics);
                    (
                        &self.editor_panels.text,
                        viewport.cells,
                        terminal.scroll(),
                        terminal.line_count(),
                        terminal.columns().fraction() - viewport.offset_x,
                    )
                } else {
                    (
                        &self.editor_panels.text,
                        editor.text_area(area),
                        editor.buffer().scroll.y(),
                        editor.vim().line_count(),
                        editor.buffer().text_displacement(),
                    )
                })
            }
            CursorSpace::CommandWindow => self
                .command_window
                .as_ref()
                .zip(self.command_window_area())
                .map(|(history, area)| {
                    let buffer = history.editor.buffer();
                    (
                        history.text_panel(),
                        history.editor.text_area(area),
                        buffer.scroll.y(),
                        buffer.vim.line_count(),
                        buffer.text_displacement(),
                    )
                }),
            CursorSpace::FilePreviewText => self.file_picker.as_ref().and_then(|session| {
                let editor = session.focused_editor()?;
                let buffer = editor.buffer();
                Some((
                    &session.text_panel,
                    editor.text_area(self.file_picker_layout().preview_editor_area()),
                    buffer.scroll.y(),
                    buffer.vim.line_count(),
                    buffer.text_displacement(),
                ))
            }),
            CursorSpace::HelpList => self.help.list.as_ref().map(|list| {
                (
                    &self.help.body,
                    self.help.body(self.help_layout()),
                    list.scroll.y(),
                    list.line_count(),
                    0.,
                )
            }),
            CursorSpace::NativePlugin(_) => native_viewport.as_ref().and_then(|viewport| {
                viewport.scroll.map(|scroll| {
                    (
                        viewport.panel,
                        viewport.area,
                        scroll,
                        viewport.rows,
                        viewport.text_displacement,
                    )
                })
            }),
            CursorSpace::Settings(_)
            | CursorSpace::HoverBody
            | CursorSpace::HoverSearch
            | CursorSpace::Start(_)
            | CursorSpace::CommandLine
            | CursorSpace::CommandWindowPrompt
            | CursorSpace::HelpFilter
            | CursorSpace::FilePicker
            | CursorSpace::FilePickerInput
            | CursorSpace::PluginManager
            | CursorSpace::PluginPrompt
            | CursorSpace::PluginInput
            | CursorSpace::FilePreviewInput
            | CursorSpace::LanguageList => None,
            #[cfg(feature = "plugin-probe")]
            CursorSpace::PluginProbe => None,
        };
        let cell_width = metrics.cw;
        let mut painted_width = cell_width * width;
        let mut text_cell = None;
        if insert {
            painted_width = 2.;
        } else if native_viewport
            .as_ref()
            .is_some_and(|viewport| viewport.row_cursor)
            || matches!(
                space,
                CursorSpace::Settings(_)
                    | CursorSpace::Menu
                    | CursorSpace::Manager
                    | CursorSpace::HelpList
                    | CursorSpace::LanguageList
                    | CursorSpace::FilePicker
                    | CursorSpace::PluginManager
                    | CursorSpace::Start(StartFocus::Projects)
            )
        {
            painted_width *= 0.5;
        } else if visible {
            text_cell = start_caret.map(|(cell, _)| cell).or_else(|| {
                viewport.map(|(_, rect, scroll, _, displacement)| {
                    // Undo the panel's inset and scroll offsets to find its retained glyph.
                    CursorCell {
                        row: (y - rect.y as f32 + scroll.fraction()).round() as usize,
                        column: x - rect.x as f32 + displacement,
                        origin: target,
                    }
                })
            });
        }
        // The popup owns the cursor even while its animation crosses from the previous pane.
        let (body, clip, head_clip) = if let Some((_, clip, _)) = &hover {
            (None, Some(*clip), Some(*clip))
        } else if let Some(settings) = &self.settings {
            let viewport = settings.cursor_viewport(self.settings_area());
            // Apply the focused pane's clip during scrolling; focus moves can cross its border.
            (
                Some(viewport.panel.clone()),
                Some(viewport.clip(metrics)),
                None,
            )
        } else if let Some(layout) = start {
            (
                Some(self.start_panel.clone()),
                Some(layout.area().pixels(metrics)),
                None,
            )
        } else if let Some(area) = self
            .command_prompt_area()
            .or_else(|| self.palette_area())
            .or_else(|| self.manager_dialog_area())
        {
            (
                Some(self.popup_panel.clone()),
                Some(area.pixels(metrics)),
                None,
            )
        } else if let Some(session) = &self.file_picker
            && matches!(
                space,
                CursorSpace::FilePicker | CursorSpace::FilePickerInput
            )
        {
            let floating = self.file_picker_prompt_area();
            (
                Some(if floating.is_some() {
                    self.popup_panel.clone()
                } else if space == CursorSpace::FilePicker {
                    session.content_panel.clone()
                } else {
                    session.panel.clone()
                }),
                Some(
                    floating
                        .unwrap_or(self.file_picker_layout().area)
                        .pixels(self.metrics),
                ),
                None,
            )
        } else if space == CursorSpace::CommandWindowPrompt {
            let clip = self
                .command_window_area()
                .map(|area| area.pixels(self.metrics));
            (None, clip, clip)
        } else if space == CursorSpace::FilePreviewInput {
            let bounds = self.footer_bounds();
            (
                self.file_picker
                    .as_ref()
                    .map(|session| session.footer_panel.clone()),
                Some(bounds),
                Some(bounds),
            )
        } else if space == CursorSpace::HelpFilter {
            let clip = Some(self.help_layout().pixels(self.metrics));
            (None, clip, clip)
        } else if space == CursorSpace::LanguageList {
            let clip = self
                .language_picker_area()
                .map(|area| language_list_bounds(area, self.metrics));
            // The choices own nearby-text effects while the cursor can travel across the workspace.
            (Some(self.language_list.clone()), clip, None)
        } else if space == CursorSpace::Manager {
            self.projects
                .active()
                .manager
                .as_ref()
                .map_or((None, None, None), |manager| {
                    let [pinned, scrolling] = manager.content_areas(self.layout.tree);
                    if manager
                        .viewport(self.layout.tree)
                        .is_pinned(manager.tree().selected)
                    {
                        (
                            Some(self.manager_pinned.clone()),
                            Some(pinned.pixels(self.metrics)),
                            None,
                        )
                    } else {
                        (
                            Some(self.manager_body.clone()),
                            Some(scrolling.pixels(self.metrics)),
                            None,
                        )
                    }
                })
        } else if let Some(viewport) = &native_viewport {
            let area = viewport.area;
            let head_clip = viewport.scroll.and_then(|scroll| {
                let (above, below) = scroll.wheel_row_insets(area.h, viewport.rows);
                (above + below > 0).then(|| {
                    Rect {
                        y: area.y + above,
                        h: area.h - above - below,
                        ..area
                    }
                    .pixels(self.metrics)
                })
            });
            (Some(viewport.panel.clone()), Some(viewport.clip), head_clip)
        } else if space == CursorSpace::CommandLine
            || space == CursorSpace::NativePlugin(self.footer_panel.entity_id())
        {
            let bounds = self.footer_bounds();
            (Some(self.footer_panel.clone()), Some(bounds), Some(bounds))
        } else if matches!(
            space,
            CursorSpace::PluginManager
                | CursorSpace::PluginPrompt
                | CursorSpace::PluginInput
                | CursorSpace::NativePlugin(_)
        ) {
            self.plugin_cursor_panel()
                .map_or((None, None, None), |(panel, area, field)| {
                    (Some(panel), Some(area.pixels(self.metrics)), field)
                })
        } else {
            viewport.map_or((None, None, None), |(panel, rect, scroll, rows, _)| {
                let list = matches!(space, CursorSpace::HelpList | CursorSpace::Menu);
                let (above, below) = if list {
                    (0, 0)
                } else {
                    scroll.wheel_row_insets(rect.h, rows)
                };
                let constrain = space == CursorSpace::HelpList
                    || space == CursorSpace::Menu && scroll.is_active();
                let head_clip = (above + below > 0 || constrain).then(|| {
                    Rect {
                        y: rect.y + above,
                        h: rect.h - above - below,
                        ..rect
                    }
                    .pixels(clip_metrics)
                });
                (
                    Some(panel.clone()),
                    Some(rect.pixels(clip_metrics)),
                    head_clip,
                )
            })
        };
        let (clip, head_clip) = pane.map_or((clip, head_clip), |key| {
            let resize_width = !matches!(space, CursorSpace::Document(_))
                || self.projects.active().editor.markdown_view_mode()
                    != Some(MarkdownViewMode::Split);
            let displayed_clip = |bounds| {
                let bounds = self.animate_pane_bounds(key, bounds, resize_width, true);
                self.layout_motion
                    .pane(key)
                    .map_or(bounds, |pane| bounds.intersect(&pane))
            };
            (clip.map(displayed_clip), head_clip.map(displayed_clip))
        });
        if width > 1.
            && let (Some(cell), Some(panel)) = (text_cell, body.as_ref())
            && let Some(ink) =
                panel
                    .read(cx)
                    .glyph_width(cell.row, cell.column, window, self.glyphs.as_ref())
        {
            let scale = window.scale_factor();
            painted_width = painted_width.min((ink * scale).ceil() / scale);
        }
        let height = if let Some((bounds, _, _)) = &hover {
            f32::from(bounds.size.height)
        } else if space == CursorSpace::HelpList {
            metrics.lh
                * self
                    .help
                    .list
                    .as_ref()
                    .map_or(1, |list| list.selected_lines().len().max(1)) as f32
        } else if space == CursorSpace::PluginInput {
            self.canvas_input_caret_bounds()
                .map_or(metrics.lh, |bounds| f32::from(bounds.size.height))
        } else {
            metrics.lh
        };
        let geometry = Geometry::new(
            f32::from(target.x),
            f32::from(target.y),
            painted_width,
            height,
        );
        let content = match hover {
            Some((_, _, text)) => text.map(CursorContent::Shaped),
            None => text_cell.map(CursorContent::Cell),
        };
        self.cursor.update(cx, |cursor, cx| {
            cursor.translate_layout(pane_delta, cx);
            let component = match space {
                CursorSpace::Document(_)
                | CursorSpace::Menu
                | CursorSpace::HoverBody
                | CursorSpace::HoverSearch
                | CursorSpace::FilePreviewText
                | CursorSpace::CommandWindow => Some(ThemeComponent::Editor),
                CursorSpace::Manager => Some(ThemeComponent::ExplorerTree),
                CursorSpace::CommandLine
                | CursorSpace::FilePreviewInput
                | CursorSpace::CommandWindowPrompt => Some(ThemeComponent::Footer),
                CursorSpace::NativePlugin(_) => native_viewport
                    .as_ref()
                    .map_or(Some(ThemeComponent::Footer), |viewport| {
                        viewport.theme_component
                    }),
                _ => None,
            };
            cursor.set_theme_component(component, cx);
            cursor.set_viewport(body, clip, head_clip, content, space_changed, cx);
            if self.command_prompt.is_some() && !visible {
                // A review has no input field. Its placeholder coordinates are not a destination.
                return cursor.hide(window, cx);
            }
            cursor.set(
                geometry,
                visible && !self.sleep_hides_caret(),
                cell_width,
                !insert,
                window,
                cx,
            )
        });
        self.last_cursor_space = Some(space);
        self.last_cursor_pane_origin = pane_origin;
        window.notify_text_input_changed(&self.focus_handle);
    }

    /// Publish the current document to plugins and repaint `window` through `cx` using `inputs`.
    pub(super) fn repaint(
        &mut self,
        inputs: [ScrollInput; 3],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Explorer opens files through this path to preserve its own scroll position.
        self.flush_notifications(window, cx);
        self.sync_plugin_projects();
        self.sync_plugin_bindings(window, cx);
        self.sync_readme_syntax(window, cx);
        self.sync_text_input(window, cx);
        self.resize_visible_terminals();
        #[cfg(windows)]
        if let Some(shortcut) = &self.alt_escape {
            shortcut.set_enabled(self.editor_accepts_alt_escape());
        }
        if self.hovered_controls.is_some() {
            self.hovered_controls = if self.pane_resize.is_some()
                || self
                    .projects
                    .active_project()
                    .is_some_and(|project| project.editor.is_dragging())
            {
                None
            } else {
                self.corner_controls_at(window.mouse_position())
            };
        }
        // A text commit normally reveals the edit. During a wheel frame that would
        // cancel the current animation before it could move the new caret.
        if self.committing_scroll_text && matches!(inputs[1], ScrollInput::Reveal) {
            return;
        }
        if self.palette.is_some() {
            self.advance_palette(ScrollInput::Advance, window, cx);
        } else if self.tree_filter().is_some() {
            self.advance_tree_filter(ScrollInput::Advance, window, cx);
        } else if self.settings.is_some() {
            self.advance_settings(cx);
        } else if self.vim_menu.is_some() {
            self.advance_vim_menu(ScrollInput::Reveal, cx);
        } else if self.command_window.is_some() {
            self.advance_command_window(inputs, window, cx);
        } else if self.help.is_open() {
            self.advance_help_scrolling(ScrollInput::Advance, cx);
        } else {
            self.advance_scrolling(inputs, window, cx);
        }
        self.refresh_panels(cx);
        self.sync_pane_translations(cx);
        #[cfg(feature = "plugin-probe")]
        self.refresh_probe(cx);
        self.finish_scroll_frame(window, cx);
    }

    pub(super) fn repaint_tree_filter(
        &mut self,
        input: ScrollInput,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.sync_text_input(window, cx);
        self.advance_tree_filter(input, window, cx);
        self.refresh_manager_dialog(cx);
        self.finish_scroll_frame(window, cx);
    }

    pub(super) fn repaint_palette(
        &mut self,
        input: ScrollInput,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.sync_text_input(window, cx);
        self.advance_palette(input, window, cx);
        self.refresh_palette(cx);
        self.finish_scroll_frame(window, cx);
    }

    /// Apply popup `input`, syncing native input and refreshing its foreground in `window` through `cx`.
    pub(super) fn repaint_help(
        &mut self,
        input: ScrollInput,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.sync_text_input(window, cx);
        #[cfg(windows)]
        if let Some(shortcut) = &self.alt_escape {
            shortcut.set_enabled(self.editor_accepts_alt_escape());
        }
        self.advance_help_scrolling(input, cx);
        self.refresh_help_panels(cx);
        self.finish_scroll_frame(window, cx);
    }

    /// Dismiss the help filter in `window` through `cx`, restoring its old query on `cancel`.
    pub(super) fn finish_help_filter(
        &mut self,
        cancel: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self
            .help
            .finish_filter(cancel, self.scroll_epoch.elapsed().as_secs_f64())
        {
            self.repaint_help(ScrollInput::Advance, window, cx);
        }
    }

    /// Apply scroll-only `inputs` to `window`, rebuilding cells through `cx` only when they change.
    pub(super) fn scroll_frame(
        &mut self,
        inputs: [ScrollInput; 3],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // PTY damage joins this frame without revealing the cursor or resetting review scroll.
        let terminal_dirty = std::mem::take(&mut self.terminal_frame_pending);
        self.layout_motion
            .advance(self.scroll_epoch.elapsed().as_secs_f64());
        self.sync_pane_translations(cx);
        self.advance_definition_hover_scroll(window, cx);
        self.advance_activity(ScrollInput::Advance);
        if self.palette.is_some() {
            if self.advance_palette(ScrollInput::Advance, window, cx) {
                self.refresh_palette(cx);
            }
        } else if self.tree_filter().is_some() {
            if self.advance_tree_filter(ScrollInput::Advance, window, cx) {
                self.refresh_manager_dialog(cx);
            }
        } else if self.native_overlay().is_some() && !self.modal_open() {
            self.advance_native_plugin(ScrollInput::Advance, ScrollInput::Advance, cx);
            self.follow_history_scroll(window, cx);
        } else if self.settings.is_some() {
            self.advance_settings(cx);
            self.refresh_settings(cx);
        } else if self.vim_menu.is_some() {
            self.advance_vim_menu(inputs[1], cx);
            self.refresh_vim_menu(cx);
        } else if self.command_window.is_some() {
            if self.advance_command_window(inputs, window, cx) {
                self.refresh_panels(cx);
            }
        } else if self.help.is_open() {
            if self.advance_help_scrolling(ScrollInput::Advance, cx) {
                self.refresh_help_panels(cx);
            }
        } else if self.advance_scrolling(inputs, window, cx) || terminal_dirty {
            self.refresh_panels(cx);
        }
        self.finish_scroll_frame(window, cx);
    }

    /// Retarget the active cursor and publish the viewport update in `window` through `cx`.
    fn finish_scroll_frame(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.update_cursor(window, cx);
        self.schedule_scroll(window, cx);
        cx.notify();
    }

    /// Animate body transforms in `window` through `cx`, retaining cells between grid steps.
    pub(super) fn schedule_scroll(&mut self, window: &Window, cx: &mut Context<Self>) {
        let active = if let Some(palette) = &self.palette {
            palette.scrolling()
        } else if let Some(filter) = self.tree_filter() {
            filter.scrolling()
        } else if let Some(settings) = &self.settings {
            settings.scrolling()
        } else if let Some(menu) = &self.vim_menu {
            menu.scrolling()
        } else if let Some(history) = &self.command_window {
            let buffer = history.editor.buffer();
            buffer.scroll.is_active()
        } else if let Some(list) = &self.help.list {
            list.scroll.is_active()
        } else if let Some(session) = &self.file_picker {
            session.state.scrolling()
                || session.focused_editor().is_some_and(|editor| {
                    let buffer = editor.buffer();
                    buffer.scroll.is_active()
                })
        } else if !self.plugins.open && self.native_overlay().is_some() {
            self.native_overlay().is_some_and(|panel| panel.scrolling())
        } else if self.plugins.open {
            self.plugin_list_scrolling()
        } else if let Some(picker) = self.projects.start().and_then(|page| page.picker.as_ref()) {
            picker.scrolling()
        } else if let Some(project) = self.projects.active_project() {
            let buffer = project.editor.buffer();
            project
                .manager
                .as_ref()
                .is_some_and(|manager| manager.scroll().is_active())
                || project
                    .editor
                    .terminal()
                    .is_some_and(|terminal| terminal.scrolling())
                || project.editor.markdown_view_mode() != Some(MarkdownViewMode::Preview)
                    && buffer.scroll.is_active()
                || project
                    .editor
                    .markdown_scroll_active(self.active_editor_area())
                || project.editor.header_scrolling()
                || self.inactive_editor_scroll_active()
        } else {
            false
        };
        if self.scroll_scheduled.pending()
            || !(self.activity.scrolling() && self.activity_width() > 0.
                || self.terminal_frame_pending
                || active
                || self.layout_motion.is_active()
                || self.file_surfaces_animating()
                || (self.completion_scrolling() && self.completion_menu(window).is_some())
                || self.definition_hover_scroll_active())
        {
            return;
        }
        let weak = cx.entity().downgrade();
        self.scroll_scheduled.schedule(window, move |window, cx| {
            let _ = weak.update(cx, |workspace, cx| {
                workspace.scroll_scheduled.begin();
                workspace.scroll_frame([ScrollInput::Advance; 3], window, cx);
            });
        });
    }
}
