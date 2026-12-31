//! File-tab context menus are scoped to a project, a pane and a retained buffer identity.
mod actions;
mod commands;
mod operations;
pub(super) use commands::register_commands;
pub(super) use operations::{default_bindings, register_operations};
mod history;
#[cfg(test)]
mod tests;

use super::{
    Workspace, buffer_management::BufferRange, editor_splits::SplitAxis, layout::Focus,
    projects::Project,
};
use crate::grid::windows::{
    editor::{Buffer, HeaderTarget},
    vim_menu::{
        VimMenu,
        tabs::{TabAction, TabOptions, TabTarget},
    },
};
use gpui::{Context, Pixels, Point, Window};
pub(super) use history::ClosedTab;
use nanobug::{
    commands::{Call, Source},
    i18n,
};

fn caption(buffer: &Buffer) -> String {
    if buffer.terminal().is_some() {
        return i18n::text("terminal.title").into();
    }
    buffer
        .vim
        .doc
        .path
        .as_deref()
        .and_then(|p| p.file_name())
        .map(|name| name.to_string_lossy().replace(['\r', '\n', '\t'], " "))
        .unwrap_or_else(|| i18n::text("editor.untitled").into())
}

impl Project {
    /// Revalidate before an action, including when a native save picker returns.
    fn tab_index(&self, target: TabTarget) -> Option<usize> {
        if target.scope != self.plugin_scope || !self.splits().ids().contains(&target.pane) {
            return None;
        }
        self.editor_by_id(target.pane)?.buffer_index(target.buffer)
    }

    fn tab_options(
        &self,
        target: TabTarget,
        area: crate::grid::render::Rect,
    ) -> Option<TabOptions> {
        let index = self.tab_index(target)?;
        let editor = self.editor_by_id(target.pane)?;
        let buffer = &editor.buffers()[index];
        let path = buffer
            .vim
            .doc
            .path
            .as_deref()
            .filter(|_| buffer.terminal().is_none());
        let exists = path.is_some_and(|path| path.is_file());
        let relative = path.is_some_and(|path| path.starts_with(&self.root));
        let can_split = buffer.supports_file_view() || buffer.terminal().is_some();
        let available = |range: BufferRange| range.indices(editor, target.buffer).next().is_some();
        Some(TabOptions {
            save: buffer.supports_shared_view() && !buffer.vim.file_read_only(),
            save_as: buffer.supports_shared_view(),
            path: path.is_some(),
            relative,
            reveal: exists && relative && self.manager.is_some(),
            system: exists,
            columns: can_split
                && self
                    .splits()
                    .can_split(target.pane, SplitAxis::Columns, area),
            rows: can_split && self.splits().can_split(target.pane, SplitAxis::Rows, area),
            destinations: self
                .page_editors()
                .filter(|(id, _)| *id != target.pane && can_split)
                .map(|(id, other)| (id, caption(other.buffer())))
                .collect(),
            pinned: buffer.pinned(),
            pin_disabled: false,
            left: available(BufferRange::Left),
            right: available(BufferRange::Right),
            saved: available(BufferRange::Saved),
            all: available(BufferRange::All),
            reopen: !self.closed_tabs.is_empty(),
        })
    }
}

impl Workspace {
    pub(super) fn tab_shortcut(
        &self,
        hints: &super::keymap::Hints<'_>,
        action: TabAction,
    ) -> Option<String> {
        if let Some((id, args)) = super::file_operations::tab_path_command(action) {
            return hints.primary_for(id, &args);
        }
        match action {
            TabAction::Pin(pinned) => {
                hints.primary_for(commands::PIN.id, &serde_json::json!({"pinned":pinned}))
            }
            TabAction::Save if self.command_registry().definition("file.save").is_some() => {
                hints.primary("file.save")
            }
            TabAction::Save if self.keymap.vim_enabled => Some(":w".into()),
            _ => operations::tab_operation(action)
                .and_then(|(id, args)| hints.primary_for(id, &args)),
        }
    }

    pub(super) fn open_active_tab_menu(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.modal_open() || self.plugins.owns_input() || self.builtin_native_open() {
            return false;
        }
        let Some(project) = self
            .projects
            .active_project()
            .filter(|p| p.focus == Focus::Editor && p.hidden_pane != Some(Focus::Editor))
        else {
            return false;
        };
        let pane = project.active_editor_id();
        let editor = &project.editor;
        let buffer = editor.buffer().id;
        // A manual title scroll can leave the selected tab outside the viewport.
        editor.reset_header_browse();
        self.show_tab_menu(pane, buffer, window, cx)
    }

    pub(super) fn open_pointer_tab_menu(
        &mut self,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.modal_open() || self.plugins.owns_input() || self.builtin_native_open() {
            return false;
        }
        let Some((pane, HeaderTarget::Buffer(buffer) | HeaderTarget::Close(buffer))) =
            self.editor_header_target(position)
        else {
            return false;
        };
        self.menu_request(
            serde_json::json!({"kind":"tab","pane":pane,"buffer":buffer}),
            Source::Pointer,
            window,
            cx,
        )
    }

    pub(super) fn show_tab_menu(
        &mut self,
        pane: usize,
        buffer: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        self.finish_text_input(window, cx);
        let Some(project) = self.projects.active_project() else {
            return false;
        };
        let target = TabTarget {
            scope: project.plugin_scope,
            pane,
            buffer,
        };
        let Some(mut options) = project.tab_options(target, self.visible_editor_region()) else {
            return false;
        };
        let Some((_, area)) = self.editor_rects().into_iter().find(|(id, _)| *id == pane) else {
            return false;
        };
        let Some(editor) = project.editor_by_id(pane) else {
            return false;
        };
        let anchor = editor
            .header(area, &self.spacing, self.layout.visible_cols)
            .tab_anchor(buffer)
            .unwrap_or((area.x + 1, area.y + 1));
        let request = Call::user(Source::Menu).with_target(target.into());
        let captured = self.command_registry().capture(
            commands::PIN.id,
            &serde_json::json!({"pinned": !options.pinned}),
            &request,
            self,
        );
        options.pin_disabled = captured.is_err();

        let mut menu = match VimMenu::editor_tabs(target, anchor, options) {
            Ok(menu) => menu,
            Err(error) => {
                self.warn_file_change(error, window, cx);
                return true;
            }
        };
        if let (Some(tabs), Ok(captured)) = (&mut menu.tabs, captured) {
            tabs.command_target = captured.target().clone();
        }
        self.projects.active_mut().editor.stop_drag();
        self.dismiss_completion(cx);
        self.dismiss_definition_hover(cx);
        self.dismiss_sequence_hint(cx);
        self.apply_menu_shortcuts(&mut menu);
        self.vim_menu = Some(menu);
        self.sync(window, cx);
        true
    }
}
