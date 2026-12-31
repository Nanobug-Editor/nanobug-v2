//! Execute menu actions against the captured tab, not the current keyboard focus.
use super::{TabAction, TabTarget, Workspace};
use gpui::{Context, Window};
use nanobug::commands::{Cancellation, Failure};
use nanobug::filesystem::display_path;
use nanobug::i18n;
use std::path::{Path, PathBuf};

impl Workspace {
    pub(in crate::grid::workspace) fn activate_tab_action(
        &mut self,
        target: TabTarget,
        action: TabAction,
        call: nanobug::commands::Call,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let request = call.cancellation().clone();
        if let Err(error) = self.run_tab_action(target, action, call, window, cx) {
            self.show_tab_error(&request, error, window, cx);
        } else if matches!(action, TabAction::Pin(_)) {
            return; // The pin command already synchronized the workspace.
        }
        self.sync(window, cx);
    }

    fn show_tab_error(
        &mut self,
        request: &Cancellation,
        error: anyhow::Error,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        if error.downcast_ref::<Failure>().is_some_and(|failure| {
            failure.code == super::super::file_commands::UNFORMATTED
                || self.notifications.reported(request, failure)
        }) {
            return;
        }
        self.warn_file_change(format!("{error:#}"), window, cx);
    }

    fn run_tab_action(
        &mut self,
        target: TabTarget,
        action: TabAction,
        call: nanobug::commands::Call,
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
        if let Some((id, args)) = super::operations::tab_operation(action) {
            self.run_user_command(id, args, call, window, cx);
            return Ok(());
        }
        match action {
            Name | Absolute | Relative | Directory | System | Reveal => {
                let (id, args) = super::super::file_operations::tab_path_command(action).unwrap();
                self.execute_command(id, args, call, window, cx)
                    .into_ready()
                    .unwrap()?;
            }
            Save | SaveAs => {
                if action == SaveAs || path.is_none() {
                    self.pick_tab_save_path(call, path.map(Path::to_owned), window, cx);
                } else {
                    self.save_tab(call, None, window, cx)?;
                }
            }
            Pin(pinned) => {
                let result = self.invoke_command(
                    super::commands::PIN,
                    super::commands::Pin { pinned },
                    call,
                    window,
                    cx,
                );
                if result.into_ready().is_some_and(|result| result.is_err()) {
                    anyhow::bail!(i18n::text("tab_menu.stale"));
                }
            }
            Settings => {
                // The original tab was validated above. The settings window is global, so
                // inherit authorization and cancellation without attaching the document.
                self.execute_command(
                    "settings.open",
                    serde_json::json!({"page":"core.appearance.editor_tabs"}),
                    call.with_target(Default::default()),
                    window,
                    cx,
                )
                .into_ready()
                .expect("opening a settings page is synchronous")?;
            }
            _ => unreachable!("routed above"),
        }
        Ok(())
    }

    pub(super) fn reopen_tab(
        &mut self,
        target: TabTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> anyhow::Result<()> {
        let now = self.scroll_epoch.elapsed().as_secs_f64();
        let project = self.projects.active();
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
        anyhow::ensure!(
            self.allow_file_open(&tab.path),
            i18n::text("tab_menu.stale")
        );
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

        Ok(())
    }

    pub(super) fn save_tab(
        &mut self,
        call: nanobug::commands::Call,
        path: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> anyhow::Result<()> {
        use super::super::file_commands::{SAVE, SaveArgs, SaveMode, UNFORMATTED};
        let args = SaveArgs {
            mode: if path.is_some() {
                SaveMode::As
            } else {
                SaveMode::Write
            },
            path,
            ..Default::default()
        };
        let target = call.target().clone();
        let request = call.cancellation().clone();
        let execution = self.invoke_command(SAVE, args, call, window, cx);
        if execution.status() == nanobug::commands::Status::Running {
            cx.spawn_in(window, async move |view, cx| {
                if let Err(error) = execution.wait().await
                    && error.status != nanobug::commands::Status::Cancelled
                    && error.code != UNFORMATTED
                {
                    let _ = cx.update(|window, cx| {
                        let _ = view.update(cx, |ws, cx| {
                            if !ws.notifications.reported(&request, &error)
                                && ws
                                    .projects
                                    .active_project()
                                    .is_some_and(|p| Some(p.plugin_scope) == target.project)
                            {
                                ws.warn_file_change(
                                    i18n::text("tab_menu.stale").into(),
                                    window,
                                    cx,
                                );
                            }
                        });
                    });
                }
            })
            .detach();
        } else if let Some(Err(error)) = execution.into_ready() {
            // A specific toast only replaces the generic UI message, never the failure.
            if error.code == UNFORMATTED || self.notifications.reported(&request, &error) {
                return Err(error.into());
            }
            anyhow::bail!(i18n::text("tab_menu.stale"));
        }
        Ok(())
    }

    fn pick_tab_save_path(
        &self,
        call: nanobug::commands::Call,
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
                    let request = call.cancellation().clone();
                    let result = result.and_then(|path| match path {
                        Some(destination)
                            if workspace
                                .file_buffer(call.target())
                                .is_some_and(|buffer| buffer.vim.doc.path == path) =>
                        {
                            workspace.save_tab(call, Some(destination), window, cx)
                        }
                        Some(_) => Err(anyhow::anyhow!(i18n::text("tab_menu.stale"))),
                        None => Ok(()),
                    });
                    if let Err(error) = result {
                        workspace.show_tab_error(&request, error, window, cx);
                    }
                    workspace.sync(window, cx);
                });
            });
        })
        .detach();
    }
}
