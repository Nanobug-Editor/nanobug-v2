//! Execute menu actions against the captured tab, not the current keyboard focus.
use nanobug::filesystem::display_path;
use super::super::{editor_close::CloseTarget, projects::SplitDocument};
use super::{BufferRange, Focus, TabAction, TabTarget, Workspace};
use crate::grid::render::MessageLevel;
use gpui::{ClipboardItem, Context, Window};
use nanobug::i18n;
use std::path::{Path, PathBuf};

pub(super) fn copy_text(action: TabAction, path: &Path, root: &Path) -> Option<String> {
    use TabAction::*;
    let value = match action {
        Name => Path::new(path.file_name()?),
        Absolute => path,
        Relative => path.strip_prefix(root).ok()?,
        Directory => path.parent()?,
        _ => return None,
    };
    Some(display_path(value).into_owned())
}

impl Workspace {
    pub(in crate::grid::workspace) fn activate_tab_action(
        &mut self,
        target: TabTarget,
        action: TabAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Err(error) = self.run_tab_action(target, action, window, cx) {
            self.warn_file_change(format!("{error:#}"), window, cx);
        }
        self.sync(window, cx);
    }

    fn run_tab_action(
        &mut self,
        target: TabTarget,
        action: TabAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> anyhow::Result<()> {
        use TabAction::*;
        let Some(project) = self.projects.active_project() else {
            return Ok(());
        };
        let Some(index) = project.tab_index(target) else {
            return Ok(());
        };
        let editor = project.editor_by_id(target.pane).unwrap();
        let buffer = &editor.buffers()[index];
        let path = buffer.vim.doc.path.as_deref();
        let now = self.scroll_epoch.elapsed().as_secs_f64();
        match action {
            Name | Absolute | Relative | Directory => {
                if let Some(text) = path.and_then(|p| copy_text(action, p, &project.root)) {
                    cx.write_to_clipboard(ClipboardItem::new_string(text));
                    self.show_notice(
                        MessageLevel::Info,
                        i18n::text("tab_menu.copied").into(),
                        window,
                        cx,
                    );
                }
            }
            System => {
                if let Some(path) = path {
                    cx.reveal_path(path);
                }
            }
            Reveal => {
                let Some(path) = path.map(Path::to_owned) else {
                    return Ok(());
                };
                self.finish_editor_input(window, cx);
                let project = self.projects.active_mut();
                if let Some(manager) = project.manager.as_mut() {
                    anyhow::ensure!(manager.reveal_path(&path)?, i18n::text("tab_menu.missing"));
                    project.hidden_pane = project.hidden_pane.filter(|p| *p != Focus::Manager);
                    project.focus_pane(Focus::Manager);
                }
            }
            Save | SaveAs => {
                if action == SaveAs || path.is_none() {
                    self.pick_tab_save_path(target, path.map(Path::to_owned), window, cx);
                } else {
                    self.save_tab(target, None)?;
                }
            }
            Split { stacked, first } => {
                let Some(view) = buffer.split_view() else {
                    return Ok(());
                };
                self.focus_editor_pane(target.pane, window, cx);
                self.open_editor_split_at(
                    stacked,
                    first,
                    SplitDocument::SharedView(Box::new(view)),
                    None,
                    window,
                    cx,
                );
            }
            Move(destination) => {
                self.finish_editor_input(window, cx);
                if self
                    .projects
                    .active_mut()
                    .move_tab_to(target, destination, now)
                {
                    self.reset_tab_view(window, cx);
                }
            }
            Pin(pinned) => {
                self.projects
                    .active_mut()
                    .editor_by_id_mut(target.pane)
                    .unwrap()
                    .set_tab_pinned(target.buffer, pinned);
            }
            Close => self.close_editor_title(target.pane, target.buffer, window, cx),
            Others | Left | Right | Saved | All => {
                let range = match action {
                    Others => BufferRange::Others,
                    Left => BufferRange::Left,
                    Right => BufferRange::Right,
                    Saved => BufferRange::Saved,
                    All => BufferRange::All,
                    _ => unreachable!(),
                };
                if project.active_editor_id() == target.pane
                    && range
                        .indices(editor, target.buffer)
                        .any(|i| i == editor.active_index())
                {
                    self.finish_editor_input(window, cx);
                }
                self.request_close(
                    CloseTarget::BufferRange(target.pane, target.buffer, range),
                    window,
                    cx,
                );
            }
            Reopen => {
                let Some(tab) = project.closed_tabs.back().cloned() else {
                    return Ok(());
                };
                if !tab.path.is_file() {
                    self.projects.active_mut().closed_tabs.pop_back();
                    anyhow::bail!(
                        "{} · {}",
                        i18n::text("tab_menu.missing"),
                        display_path(&tab.path)
                    );
                }
                if !self.allow_file_open(&tab.path) {
                    return Ok(());
                }
                if !self.focus_editor_pane(target.pane, window, cx) {
                    self.finish_editor_input(window, cx);
                }
                let project = self.projects.active_mut();
                let existing = project
                    .editor
                    .buffers()
                    .iter()
                    .any(|b| b.vim.doc.path.as_ref() == Some(&tab.path));
                project.open_editor_file(tab.path, now)?;
                project.closed_tabs.pop_back();
                if !existing {
                    let id = project.editor.buffer().id;
                    project.editor.set_tab_pinned(id, tab.pinned);
                    if !project.editor.is_file_surface() {
                        let text = &project.editor.vim().doc.text;
                        let cursor = text.floor_char_boundary(tab.cursor.min(text.len()));
                        project.editor.jump_to(cursor);
                    }
                }
                self.finish_file_jump();
            }
            Settings => {
                self.open_settings(window, cx);
                if let Some(settings) = &mut self.settings {
                    settings.focus_page("core.appearance.editor_tabs");
                }
            }
        }
        Ok(())
    }

    pub(super) fn save_tab(
        &mut self,
        target: TabTarget,
        path: Option<PathBuf>,
    ) -> anyhow::Result<()> {
        let Some(index) = self
            .projects
            .active_project()
            .and_then(|p| p.tab_index(target))
        else {
            anyhow::bail!(i18n::text("tab_menu.stale"))
        };
        let rename = path.is_some();
        self.projects
            .save_editor_buffer(self.projects.selected, target.pane, index, path)?;
        let project = self.projects.active_mut();
        project.refresh_shared_documents();
        if rename && let Some(manager) = project.manager.as_mut() {
            manager.refresh()?;
        }
        Ok(())
    }

    fn pick_tab_save_path(
        &self,
        target: TabTarget,
        path: Option<PathBuf>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let directory = path
            .as_deref()
            .and_then(Path::parent)
            .unwrap_or(&self.projects.active().root);
        let name = path
            .as_deref()
            .and_then(Path::file_name)
            .and_then(|n| n.to_str());
        let picker = cx.prompt_for_new_path(directory, name);
        cx.spawn_in(window, async move |view, cx| {
            let result = picker
                .await
                .map_err(anyhow::Error::from)
                .and_then(|picked| picked);
            let _ = cx.update(|window, cx| {
                let _ = view.update(cx, |workspace, cx| {
                    let result = result.and_then(|path| match path {
                        Some(path) => workspace.save_tab(target, Some(path)),
                        None => Ok(()),
                    });
                    if let Err(error) = result {
                        workspace.warn_file_change(format!("{error:#}"), window, cx);
                    }
                    workspace.sync(window, cx);
                });
            });
        })
        .detach();
    }
}
